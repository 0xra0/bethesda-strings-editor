//! Port of `gui/nexusmods_uploader.py` — NexusMods v3 multipart upload client.
//!
//! Six-step flow (release CI drives this; there is no in-app upload UI):
//! 1. `POST /uploads/multipart` → upload id + presigned part URLs
//! 2. `PUT` each presigned URL → upload chunks, collect ETags
//! 3. `POST` the complete URL → S3 multipart completion (XML body)
//! 4. `POST /uploads/{id}/finalise`
//! 5. Poll `GET /uploads/{id}` until `state == available`
//! 6. `POST /mod-file-update-groups/{group}/versions` to attach metadata
//!
//! Pure HTTP over `ureq`, no Qt — a CI script can use it. Note step 5's
//! purpose: a *truncated* upload would never become available, so the state
//! poll is what actually verifies the bytes arrived.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::poison;

const BASE_URL: &str = "https://api.nexusmods.com/v3";
const POLL_INITIAL_DELAY: f64 = 2.0;
const POLL_MAX_DELAY: f64 = 30.0;
const POLL_MAX_ATTEMPTS: u32 = 60;
const MAX_CONCURRENT_PARTS: usize = 4;

#[derive(Debug)]
pub struct NexusUploadError(pub String);

impl std::fmt::Display for NexusUploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub type ProgressCallback<'a> = &'a (dyn Fn(u64, u64, &str) + Sync);

pub struct NexusModsUploader {
    api_key: String,
    base: String,
    /// bytes uploaded so far, for callers that poll from another thread
    pub progress_bytes: Arc<AtomicU64>,
}

#[derive(Debug, Clone)]
pub struct PartUpload {
    pub part_number: u64,
    pub etag: String,
    pub bytes: u64,
}

impl NexusModsUploader {
    pub fn new(api_key: &str) -> Self {
        Self {
            api_key: api_key.to_string(),
            base: BASE_URL.to_string(),
            progress_bytes: Arc::new(AtomicU64::new(0)),
        }
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build()
    }

    fn api(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, NexusUploadError> {
        let url = format!("{}{path}", self.base);
        let request = match method {
            "GET" => self.agent().get(&url),
            "POST" => self.agent().post(&url),
            other => return Err(NexusUploadError(crate::trf!("unsupported method {other}", other = other))),
        };
        let mut request = request
            .set("apikey", &self.api_key)
            .set("Accept", "application/json");
        let response = if let Some(body) = body {
            request = request.set("Content-Type", "application/json");
            request.send_json(body)
        } else {
            request.call()
        };
        match response {
            Ok(resp) => resp
                .into_json::<Value>()
                .map_err(|e| NexusUploadError(crate::trf!("{method} {path}: {e}", method = method, path = path, e = e))),
            Err(ureq::Error::Status(code, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(NexusUploadError(crate::trf!("{method} {path} returned {code}: {arg0}", method = method, path = path, code = code, arg0 = text.chars().take(400).collect::<String>())))
            }
            Err(e) => Err(NexusUploadError(crate::trf!("{method} {path}: {e}", method = method, path = path, e = e))),
        }
    }

    /// Run the whole six-step flow. Returns the created file-update id.
    #[allow(clippy::too_many_arguments)]
    pub fn upload_file(
        &self,
        file_path: &Path,
        group_id: &str,
        name: &str,
        version: &str,
        description: &str,
        file_category: &str,
        progress: Option<ProgressCallback<'_>>,
    ) -> Result<String, NexusUploadError> {
        let size = std::fs::metadata(file_path)
            .map_err(|e| NexusUploadError(crate::trf!("stat {arg0}: {e}", arg0 = file_path.display(), e = e)))?
            .len();

        // 1. initiate
        let data = self
            .api(
                "POST",
                "/uploads/multipart",
                Some(serde_json::json!({
                    "filename": file_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    "size_bytes": size.to_string(),
                })),
            )?
            .get("data")
            .cloned()
            .ok_or_else(|| NexusUploadError("no data in initiate response".into()))?;
        let upload_id = data
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| NexusUploadError("no upload id".into()))?
            .to_string();
        let part_size = data
            .get("part_size_bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| NexusUploadError("no part_size_bytes".into()))?;
        let presigned: Vec<String> = data
            .get("part_presigned_urls")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let complete_url = data
            .get("complete_presigned_url")
            .and_then(Value::as_str)
            .ok_or_else(|| NexusUploadError("no complete_presigned_url".into()))?
            .to_string();

        // 2. upload parts (bounded parallelism)
        let etags = self.upload_parts(file_path, &presigned, part_size, size, progress)?;

        // 3. complete multipart
        self.complete_multipart(&complete_url, &etags)?;

        // 4. finalise
        self.api("POST", &format!("/uploads/{upload_id}/finalise"), None)?;

        // 5. poll until available
        self.poll_until_available(&upload_id, size, progress)?;

        // 6. attach metadata
        self.create_version(
            group_id,
            &upload_id,
            name,
            version,
            description,
            file_category,
        )
    }

    fn upload_parts(
        &self,
        file_path: &Path,
        presigned: &[String],
        part_size: u64,
        total: u64,
        progress: Option<ProgressCallback<'_>>,
    ) -> Result<Vec<PartUpload>, NexusUploadError> {
        let etags: Arc<Mutex<Vec<PartUpload>>> = Arc::new(Mutex::new(Vec::new()));
        let errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let next_part = Arc::new(AtomicU64::new(0));

        std::thread::scope(|scope| {
            for _ in 0..MAX_CONCURRENT_PARTS.min(presigned.len().max(1)) {
                let etags = etags.clone();
                let errors = errors.clone();
                let next_part = next_part.clone();
                let presigned: &[String] = presigned;
                scope.spawn(move || loop {
                    let idx = next_part.fetch_add(1, Ordering::Relaxed);
                    if idx as usize >= presigned.len() {
                        return;
                    }
                    let url = &presigned[idx as usize];
                    let offset = idx * part_size;
                    let chunk = match read_chunk(file_path, offset, part_size) {
                        Ok(c) => c,
                        Err(e) => {
                            poison::lock(&errors).push(e);
                            return;
                        }
                    };
                    match put_part(url, &chunk) {
                        Ok(etag) => {
                            poison::lock(&etags).push(PartUpload {
                                part_number: idx + 1,
                                etag,
                                bytes: chunk.len() as u64,
                            });
                            let done = self
                                .progress_bytes
                                .fetch_add(chunk.len() as u64, Ordering::Relaxed)
                                + chunk.len() as u64;
                            if let Some(progress) = progress {
                                progress(
                                    done,
                                    total,
                                    &crate::trf!(
                                        "Uploaded part {index}/{n}",
                                        index = idx + 1,
                                        n = presigned.len(),
                                    ),
                                );
                            }
                        }
                        Err(e) => {
                            poison::lock(&errors).push(crate::trf!("part {arg0} upload failed: {e}", arg0 = idx + 1, e = e));
                        }
                    }
                });
            }
        });

        let errors = poison::lock(&errors);
        if !errors.is_empty() {
            return Err(NexusUploadError(errors.join("; ")));
        }
        drop(errors);
        let mut parts = poison::lock(&etags).clone();
        parts.sort_by_key(|p| p.part_number);
        Ok(parts)
    }

    fn complete_multipart(
        &self,
        complete_url: &str,
        etags: &[PartUpload],
    ) -> Result<(), NexusUploadError> {
        let mut xml = String::from("<CompleteMultipartUpload>");
        for part in etags {
            xml.push_str(&format!(
                "<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>",
                part.part_number, part.etag
            ));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let response = self
            .agent()
            .post(complete_url)
            .set("Content-Type", "application/xml")
            .send_string(&xml);
        match response {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(code, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(NexusUploadError(crate::trf!("Multipart completion failed: {code}: {arg0}", code = code, arg0 = text.chars().take(200).collect::<String>())))
            }
            Err(e) => Err(NexusUploadError(crate::trf!("multipart completion: {e}", e = e))),
        }
    }

    fn poll_until_available(
        &self,
        upload_id: &str,
        total: u64,
        progress: Option<ProgressCallback<'_>>,
    ) -> Result<(), NexusUploadError> {
        let mut delay = POLL_INITIAL_DELAY;
        for _attempt in 1..=POLL_MAX_ATTEMPTS {
            std::thread::sleep(Duration::from_secs_f64(delay));
            let data = self
                .api("GET", &format!("/uploads/{upload_id}"), None)?
                .get("data")
                .cloned()
                .unwrap_or_default();
            let state = data
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            if let Some(progress) = progress {
                progress(total, total, &crate::trf!("Processing… (state: {state})", state = state));
            }
            if state == "available" {
                return Ok(());
            }
            if state == "error" || state == "failed" {
                return Err(NexusUploadError(format!(
                    "NexusMods processing failed (state={state:?})"
                )));
            }
            delay = (delay * 1.5).min(POLL_MAX_DELAY);
        }
        Err(NexusUploadError(
            "Timed out waiting for upload to become available".into(),
        ))
    }

    fn create_version(
        &self,
        file_id: &str,
        upload_id: &str,
        name: &str,
        version: &str,
        description: &str,
        file_category: &str,
    ) -> Result<String, NexusUploadError> {
        // Nexus removed `/mod-file-update-groups/{group_id}/versions` on
        // 2026-09-09; the replacement is `/mod-files/{file_id}/versions` with
        // the same body and the id nested under data.version
        let data = self
            .api(
                "POST",
                &format!("/mod-files/{file_id}/versions"),
                Some(serde_json::json!({
                    "upload_id": upload_id,
                    "name": name,
                    "description": description,
                    "version": version,
                    "file_category": file_category,
                    "archive_existing_file": false,
                    "primary_mod_manager_download": true,
                    "allow_mod_manager_download": true,
                    "show_requirements_pop_up": false,
                })),
            )?
            .get("data")
            .cloned()
            .unwrap_or_default();
        Ok(data
            .get("version")
            .and_then(|v| v.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                data.get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        data.get("id")
                            .and_then(Value::as_u64)
                            .map(|v| v.to_string())
                    })
            })
            .unwrap_or_default())
    }
}

/// Read one `part_size` chunk at `offset` (S3 parts are byte ranges).
fn read_chunk(path: &Path, offset: u64, part_size: u64) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let mut chunk = Vec::with_capacity(part_size as usize);
    file.take(part_size)
        .read_to_end(&mut chunk)
        .map_err(|e| e.to_string())?;
    Ok(chunk)
}

/// PUT one part and return its ETag (quotes stripped).
fn put_part(url: &str, chunk: &[u8]) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(300))
        .build();
    let response = agent
        .put(url)
        .set("Content-Type", "application/octet-stream")
        .send_bytes(chunk);
    match response {
        Ok(resp) => {
            let etag = resp
                .header("ETag")
                .unwrap_or_default()
                .trim_matches('"')
                .to_string();
            Ok(etag)
        }
        Err(ureq::Error::Status(code, _)) => Err(crate::trf!("HTTP {code}", code = code)),
        Err(e) => Err(e.to_string()),
    }
}

/// Convenience for tests: the XML body built for a set of parts.
pub fn complete_multipart_xml(etags: &[(u64, &str)]) -> String {
    let mut xml = String::from("<CompleteMultipartUpload>");
    for (part, etag) in etags {
        xml.push_str(&format!(
            "<Part><PartNumber>{part}</PartNumber><ETag>{etag}</ETag></Part>"
        ));
    }
    xml.push_str("</CompleteMultipartUpload>");
    xml
}

/// Group parts by number into a map (used by the XML builder and tests).
pub fn parts_by_number(parts: &[PartUpload]) -> BTreeMap<u64, String> {
    parts
        .iter()
        .map(|p| (p.part_number, p.etag.clone()))
        .collect()
}
