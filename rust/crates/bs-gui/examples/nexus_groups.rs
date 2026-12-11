//! Read-only check of the NexusMods v3 upload-group state:
//! `cargo run --release --example nexus_groups -- "<api-key>"`
//! Queries the mod's files (v1) and probes the configured group IDs (v3 HEAD).

use bs_gui::nexusmods::NexusClient;

fn main() {
    let key = std::env::args()
        .nth(2)
        .expect("usage: nexus_groups <api-key>");
    let client = NexusClient::new(&key).expect("client");
    let domain = "starfield";

    // what files does the mod page currently list?
    // the editor's mod id — same one the CI group IDs belong to
    let mod_id: i64 = std::env::var("NEXUS_MOD_ID")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if mod_id > 0 {
        match client.mod_files(domain, mod_id) {
            Ok(files) => {
                println!("mod {mod_id}: {} file(s)", files.len());
                for f in files.iter().take(6) {
                    println!("  {} v{}", f.file_name, f.version);
                }
            }
            Err(e) => println!("mod_files({mod_id}) failed: {e}"),
        }
    }

    // probe the two configured group ids with a plain GET (read-only)
    let agent = ureq::AgentBuilder::new().build();
    for id in ["7468052", "7468058"] {
        let url = format!("https://api.nexusmods.com/v3/mod-file-update-groups/{id}");
        let resp = agent
            .get(&url)
            .set("apikey", &key)
            .set("Accept", "application/json")
            .call();
        match resp {
            Ok(r) => {
                let status = r.status();
                let body = r.into_string().unwrap_or_default();
                println!("group {id}: GET {status} → {} bytes", body.len());
                println!("  {}", body.chars().take(300).collect::<String>());
            }
            Err(ureq::Error::Status(code, r)) => {
                let text = r.into_string().unwrap_or_default();
                println!(
                    "group {id}: GET {code} {}",
                    text.chars().take(200).collect::<String>()
                );
            }
            Err(e) => println!("group {id}: {e}"),
        }
    }
}
