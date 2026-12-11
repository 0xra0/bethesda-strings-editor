//! Live NexusMods API smoke: search + mod files with the SSO-issued key.
//! `cargo run --release --example nexus_live -- "<api-key>"`
//! Read-only endpoints only.

use bs_gui::nexusmods::NexusClient;

fn main() {
    let key = std::env::args()
        .nth(2)
        .expect("usage: nexus_live <api-key>");
    let client = NexusClient::new(&key).expect("client");
    let domain = "starfield";

    let results = client
        .search("ukrainian translation", 4853, domain)
        .expect("search failed");
    println!("search: {} result(s)", results.len());
    for r in results.iter().take(5) {
        println!(
            "  [{}] {} — by {} (↓ {}, ★ {})",
            r.mod_id, r.name, r.author, r.downloads, r.endorsements
        );
    }

    if let Some(first) = results.first() {
        let files = client.mod_files(domain, first.mod_id).expect("mod_files");
        println!(
            "\nmod {}: {} file(s); translation-like: {}",
            first.mod_id,
            files.len(),
            files.iter().filter(|f| f.likely_translation()).count()
        );
        for f in files.iter().take(3) {
            println!(
                "  {} v{} ({} KB, {})",
                f.file_name, f.version, f.size_kb, f.category
            );
        }
    }
    println!("\nOK — live API round-trip complete");
}
