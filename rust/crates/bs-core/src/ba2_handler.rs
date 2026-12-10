//! Port of `bethesda_strings/ba2_handler.py` — pure BA2 archive handler for
//! Fallout 4 and Starfield.
//!
//! Supports GNRL (general) archives only — this is the archive type that
//! contains `.strings`/`.dlstrings`/`.ilstrings` files. DX10 texture archives
//! are detected and rejected with a clear error.
//!
//! FO4 v1 header (24 bytes): BTDX + version(u32) + type(4s) + count(u32) + names_offset(u64)
//! Starfield v2/v3 header (32 bytes): same + two unknown u32s.
//!
//! GNRL file record (36 bytes per file):
//! file_hash(u32) + ext(4s) + dir_hash(u32) + flags(u32) +
//! data_offset(u64) + packed_size(u32) + unpacked_size(u32) + sentinel(u32=0xBAADF00D)

use crate::error::{Error, Result};
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"BTDX";
const GNRL: &[u8; 4] = b"GNRL";
const DX10: &[u8; 4] = b"DX10";
const SENTINEL: u32 = 0xBAAD_F00D;

const HDR_BASE_SIZE: usize = 24;
const HDR_SF_EXTRA_SIZE: usize = 8;
const GNRL_ENTRY_SIZE: usize = 36;

const STRINGS_EXTS: [&str; 3] = [".strings", ".dlstrings", ".ilstrings"];

#[derive(Debug, Clone, Default)]
struct GnrlEntry {
    file_hash: u32,
    #[allow(dead_code)]
    ext: [u8; 4],
    dir_hash: u32,
    flags: u32,
    data_offset: u64,
    /// 0 means uncompressed
    packed_size: u32,
    unpacked_size: u32,
    name: String,
}

/// Read and repack Bethesda BA2 archives (GNRL type).
pub struct Ba2File {
    path: PathBuf,
    version: u32,
    archive_type: [u8; 4],
    /// Starfield header extras
    sf_unknowns: (u32, u32),
    entries: Vec<GnrlEntry>,
    fh: Option<std::fs::File>,
}

fn norm(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

impl Ba2File {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut this = Self {
            path,
            version: 0,
            archive_type: [0; 4],
            sf_unknowns: (0, 0),
            entries: Vec::new(),
            fh: None,
        };
        this.parse()?;
        Ok(this)
    }

    /// Return all internal file paths stored in the archive.
    pub fn list_files(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.name.clone()).collect()
    }

    /// Return internal paths whose extension is .strings/.dlstrings/.ilstrings.
    pub fn list_strings_files(&self) -> Vec<String> {
        self.list_files()
            .into_iter()
            .filter(|n| {
                let lowered = n.replace('\\', "/");
                Path::new(&lowered)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e.to_lowercase()))
                    .map(|ext| STRINGS_EXTS.contains(&ext.as_str()))
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Return the decompressed bytes for `name`.
    pub fn extract(&mut self, name: &str) -> Result<Vec<u8>> {
        let target = norm(name);
        let idx = self
            .entries
            .iter()
            .position(|e| norm(&e.name) == target)
            .ok_or_else(|| Error::Parse(format!("'{name}' not found in {:?}", self.path)))?;
        let entry = self.entries[idx].clone();
        self.read_entry(&entry)
    }

    /// Write a new BA2 archive replacing specific files with new content.
    ///
    /// `replacements` maps internal archive names to new uncompressed bytes.
    /// All other files are copied verbatim (re-read and re-compressed if they
    /// were originally compressed).
    pub fn save_with_replacement(
        &mut self,
        out_path: impl AsRef<Path>,
        replacements: &std::collections::HashMap<String, Vec<u8>>,
    ) -> Result<()> {
        let out_path = out_path.as_ref().to_path_buf();
        let norm_rep: std::collections::HashMap<String, Vec<u8>> = replacements
            .iter()
            .map(|(k, v)| (norm(k), v.clone()))
            .collect();
        self.write_archive(&out_path, &norm_rep)
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn archive_type(&self) -> String {
        String::from_utf8_lossy(&self.archive_type)
            .trim_end_matches('\0')
            .to_string()
    }

    pub fn close(&mut self) {
        self.fh = None;
    }

    fn parse(&mut self) -> Result<()> {
        let mut fh = std::fs::File::open(&self.path)?;

        // Base header (24 bytes)
        let mut raw = [0u8; HDR_BASE_SIZE];
        fh.read_exact(&mut raw)
            .map_err(|_| Error::Parse(format!("{:?}: file too small to be a BA2 archive", self.path)))?;
        if &raw[0..4] != MAGIC {
            return Err(Error::Parse(format!(
                "{:?}: bad magic (expected BTDX)",
                self.path
            )));
        }
        let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        let arch_type: [u8; 4] = [raw[8], raw[9], raw[10], raw[11]];
        if &arch_type == DX10 {
            return Err(Error::Parse(format!(
                "{:?} is a DX10 (texture) archive — only GNRL archives contain string files.",
                self.path
            )));
        }
        if &arch_type != GNRL {
            return Err(Error::Parse(format!(
                "{:?}: unknown archive type",
                self.path
            )));
        }
        let file_count = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);
        let names_offset = u64::from_le_bytes([
            raw[16], raw[17], raw[18], raw[19], raw[20], raw[21], raw[22], raw[23],
        ]);

        self.version = version;
        self.archive_type = arch_type;

        // Starfield (version >= 2) has two extra uint32 fields in the header
        if version >= 2 {
            let mut extra = [0u8; HDR_SF_EXTRA_SIZE];
            if fh.read_exact(&mut extra).is_ok() {
                self.sf_unknowns = (
                    u32::from_le_bytes([extra[0], extra[1], extra[2], extra[3]]),
                    u32::from_le_bytes([extra[4], extra[5], extra[6], extra[7]]),
                );
            }
        }

        // File records
        self.entries = Vec::with_capacity(file_count as usize);
        for _ in 0..file_count {
            let mut rec = [0u8; GNRL_ENTRY_SIZE];
            if fh.read_exact(&mut rec).is_err() {
                break;
            }
            self.entries.push(GnrlEntry {
                file_hash: u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]),
                ext: [rec[4], rec[5], rec[6], rec[7]],
                dir_hash: u32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]),
                flags: u32::from_le_bytes([rec[12], rec[13], rec[14], rec[15]]),
                data_offset: u64::from_le_bytes([
                    rec[16], rec[17], rec[18], rec[19], rec[20], rec[21], rec[22], rec[23],
                ]),
                packed_size: u32::from_le_bytes([rec[24], rec[25], rec[26], rec[27]]),
                unpacked_size: u32::from_le_bytes([rec[28], rec[29], rec[30], rec[31]]),
                name: String::new(),
            });
        }

        // Name table
        fh.seek(SeekFrom::Start(names_offset))?;
        for entry in &mut self.entries {
            let mut len_raw = [0u8; 2];
            if fh.read_exact(&mut len_raw).is_err() {
                break;
            }
            let name_len = u16::from_le_bytes(len_raw) as usize;
            let mut name_bytes = vec![0u8; name_len];
            if fh.read_exact(&mut name_bytes).is_err() {
                break;
            }
            entry.name = String::from_utf8_lossy(&name_bytes).into_owned();
        }

        self.fh = Some(fh);
        Ok(())
    }

    fn read_entry(&mut self, entry: &GnrlEntry) -> Result<Vec<u8>> {
        let fh = self
            .fh
            .as_mut()
            .ok_or_else(|| Error::Parse("BA2 file is closed".into()))?;
        fh.seek(SeekFrom::Start(entry.data_offset))?;
        if entry.packed_size == 0 {
            let mut buf = vec![0u8; entry.unpacked_size as usize];
            fh.read_exact(&mut buf)?;
            return Ok(buf);
        }
        let mut compressed = vec![0u8; entry.packed_size as usize];
        fh.read_exact(&mut compressed)?;
        let mut out = Vec::with_capacity(entry.unpacked_size as usize);
        ZlibDecoder::new(&compressed[..])
            .read_to_end(&mut out)
            .map_err(|e| Error::Parse(format!("zlib decompress failed: {e}")))?;
        Ok(out)
    }

    fn write_archive(
        &mut self,
        out_path: &Path,
        norm_rep: &std::collections::HashMap<String, Vec<u8>>,
    ) -> Result<()> {
        let mut out = std::fs::File::create(out_path)?;
        // --- Header ---
        out.write_all(MAGIC)?;
        out.write_all(&self.version.to_le_bytes())?;
        out.write_all(&self.archive_type)?;
        out.write_all(&(self.entries.len() as u32).to_le_bytes())?;
        let names_offset_pos = out.stream_position()?;
        out.write_all(&0u64.to_le_bytes())?; // placeholder; patched at end
        if self.version >= 2 {
            out.write_all(&self.sf_unknowns.0.to_le_bytes())?;
            out.write_all(&self.sf_unknowns.1.to_le_bytes())?;
        }

        // --- File record placeholders ---
        let mut record_positions: Vec<u64> = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            record_positions.push(out.stream_position()?);
            let mut rec = Vec::with_capacity(GNRL_ENTRY_SIZE);
            rec.extend_from_slice(&entry.file_hash.to_le_bytes());
            rec.extend_from_slice(&entry.ext);
            rec.extend_from_slice(&entry.dir_hash.to_le_bytes());
            rec.extend_from_slice(&entry.flags.to_le_bytes());
            rec.extend_from_slice(&0u64.to_le_bytes()); // data_offset placeholder
            rec.extend_from_slice(&0u32.to_le_bytes()); // packed placeholder
            rec.extend_from_slice(&entry.unpacked_size.to_le_bytes());
            rec.extend_from_slice(&SENTINEL.to_le_bytes());
            out.write_all(&rec)?;
        }

        // --- File data ---
        let mut final_offsets: Vec<u64> = Vec::with_capacity(self.entries.len());
        let mut final_packed: Vec<u32> = Vec::with_capacity(self.entries.len());
        let mut final_unpacked: Vec<u32> = Vec::with_capacity(self.entries.len());

        for entry in &self.entries.clone() {
            let data_pos = out.stream_position()?;
            final_offsets.push(data_pos);

            let key = norm(&entry.name);
            if let Some(raw) = norm_rep.get(&key) {
                let packed = zlib_compress(raw)?;
                if packed.len() < raw.len() {
                    out.write_all(&packed)?;
                    final_packed.push(packed.len() as u32);
                } else {
                    out.write_all(raw)?;
                    final_packed.push(0);
                }
                final_unpacked.push(raw.len() as u32);
            } else {
                let raw = self.read_entry(entry)?;
                if entry.packed_size > 0 {
                    let packed = zlib_compress(&raw)?;
                    out.write_all(&packed)?;
                    final_packed.push(packed.len() as u32);
                } else {
                    out.write_all(&raw)?;
                    final_packed.push(0);
                }
                final_unpacked.push(raw.len() as u32);
            }
        }

        // --- Name table ---
        let names_offset = out.stream_position()?;
        for entry in &self.entries {
            let name_bytes = entry.name.as_bytes();
            out.write_all(&(name_bytes.len() as u16).to_le_bytes())?;
            out.write_all(name_bytes)?;
        }

        // --- Patch header: names_offset ---
        out.seek(SeekFrom::Start(names_offset_pos))?;
        out.write_all(&names_offset.to_le_bytes())?;

        // --- Patch file records: offsets / sizes ---
        for (i, rec_pos) in record_positions.iter().enumerate() {
            out.seek(SeekFrom::Start(rec_pos + 16))?;
            out.write_all(&final_offsets[i].to_le_bytes())?;
            out.write_all(&final_packed[i].to_le_bytes())?;
            out.write_all(&final_unpacked[i].to_le_bytes())?;
            out.write_all(&SENTINEL.to_le_bytes())?;
        }
        Ok(())
    }
}

fn zlib_compress(data: &[u8]) -> Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data)?;
    Ok(enc.finish()?)
}
