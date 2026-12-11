//! Report on an ESP/ESM/ESL plugin: record counts, translatable field stats,
//! localized-flag state, VMAD strings, and any resource-path skips.
//!
//! ```bash
//! cargo run --release -p bs-gui --example inspect_esp -- <file> [show]
//! ```

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: inspect_esp <file> [show]");
        std::process::exit(2);
    };
    let show: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let path = std::path::Path::new(path);
    let bytes = std::fs::read(path).expect("read");
    if bytes.len() < 24 {
        eprintln!("✗ file too small to be a plugin");
        std::process::exit(1);
    }
    println!("file      {}", path.display());
    println!("size      {} bytes", bytes.len());
    println!("magic     {:?}", &bytes[0..4]);
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    println!("version   {version}");
    let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    println!(
        "flags     {flags:#010x} (bit 0x80 set = localized: {})",
        flags & 0x80 != 0
    );

    // the translatable-field path (what the editor table shows)
    let mut esp = bs_core::esp_handler::EspFile::default();
    let enc = if flags & 0x80 != 0 {
        "utf-8"
    } else {
        "windows-1252"
    };
    let started = std::time::Instant::now();
    esp.load(path, enc)
        .map_err(|e| {
            eprintln!("✗ EspFile::load: {e}");
            std::process::exit(1)
        })
        .ok();
    let strings = esp.strings.clone();
    println!(
        "table     {} translatable field(s) in {:.1}s (localized={})",
        strings.len(),
        started.elapsed().as_secs_f32(),
        esp.is_localized
    );
    let mut by_field: std::collections::BTreeMap<String, usize> = Default::default();
    let mut by_record: std::collections::BTreeMap<String, usize> = Default::default();
    let mut non_empty = 0usize;
    let mut cyr = 0usize;
    let mut latin = 0usize;
    for entry in &strings {
        *by_field.entry(entry.field_sig.clone()).or_insert(0) += 1;
        *by_record.entry(entry.record_sig.clone()).or_insert(0) += 1;
        if !entry.original.trim().is_empty() {
            non_empty += 1;
        }
        cyr += entry
            .original
            .chars()
            .filter(|c| c.is_alphabetic() && !c.is_ascii())
            .count();
        latin += entry
            .original
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .count();
    }
    println!(
        "non-empty {non_empty}/{}, letters: {cyr} non-ASCII + {latin} ASCII",
        strings.len()
    );
    let top = |m: &std::collections::BTreeMap<String, usize>, label| {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        println!(
            "{label}: {}",
            v.iter()
                .take(8)
                .map(|(k, n)| format!("{k}×{n}"))
                .collect::<Vec<_>>()
                .join("  ")
        );
    };
    top(&by_record, "records   ");
    top(&by_field, "fields    ");
    for entry in strings
        .iter()
        .filter(|e| !e.original.trim().is_empty())
        .take(show)
    {
        println!(
            "   {:08X} {}:{} {}",
            entry.form_id, entry.record_sig, entry.field_sig, entry.original
        );
    }

    // module-level scan of script-property strings (works on both kinds)
    let started = std::time::Instant::now();
    let scan = bs_core::esp_handler::scan_vmad(path, "utf-8");
    match scan {
        Ok(result) => {
            println!(
                "vmad      {} string propert(ies) across {} record(s) in {:.1}s (warnings {})",
                result.entries.len(),
                result.records_with_vmad,
                started.elapsed().as_secs_f32(),
                result.parse_warnings
            );
            for entry in result.entries.iter().take(show) {
                println!(
                    "   {:08X} {} · {} = {:?} [{}{}]",
                    entry.form_id,
                    entry.script_name,
                    entry.prop_name,
                    entry.original,
                    entry.risk,
                    if entry.reason.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", entry.reason)
                    }
                );
            }
        }
        Err(e) => println!("vmad      ✗ {e}"),
    }
}
