//! Compare two plugins field-by-field: every translatable entry, in order, with
//! the original text and the saved text side by side. Catches occurrence drift.
//!
//! ```bash
//! cargo run --release -p bs-gui --example diff_esp -- <original> <saved> [max]
//! ```

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: diff_esp <original> <saved> [max]");
        std::process::exit(2);
    }
    let max: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let load = |p: &str| {
        let mut f = bs_core::esp_handler::EspFile::default();
        f.load(std::path::Path::new(p), "utf-8").expect("load");
        f
    };
    let a = load(&args[0]);
    let b = load(&args[1]);
    println!("original  {} field(s)", a.strings.len());
    println!("saved     {} field(s)", b.strings.len());
    if a.strings.len() != b.strings.len() {
        println!("✗ COUNT MISMATCH");
        std::process::exit(1);
    }
    let mut changed = 0usize;
    let mut moved = 0usize;
    for (i, (x, y)) in a.strings.iter().zip(b.strings.iter()).enumerate() {
        if x.form_id != y.form_id || x.field_sig != y.field_sig {
            println!(
                "✗ structure drift at row {i}: {:08X}/{} → {:08X}/{}",
                x.form_id, x.field_sig, y.form_id, y.field_sig
            );
            std::process::exit(1);
        }
        if x.original != y.original {
            changed += 1;
            if changed <= max {
                println!(
                    "  {:08X} {}:{}\n    - {}\n    + {}",
                    y.form_id, y.record_sig, y.field_sig, x.original, y.original
                );
            }
        }
        if y.edid != x.edid {
            moved += 1;
        }
    }
    println!("changed {changed} field(s), {moved} edid drift(s)");
}
