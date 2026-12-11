//! Report on a strings file: entries, non-empty count, ID order, ja/ru/uk letter
//! stats and any leaked placeholder — the checks used to verify a GUI save.
//!
//! ```bash
//! cargo run --release -p bs-gui --example inspect_file -- <file> [show]
//! ```

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: inspect_file <file> [show]");
        std::process::exit(2);
    };
    let show: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let file =
        bs_core::strings_file::BethesdaStringFile::load(std::path::Path::new(path)).expect("load");
    let enc = file.encoding.clone();
    let mut non_empty = 0;
    let mut cyr = 0usize;
    let mut latin = 0usize;
    let mut russian_only = 0usize;
    let mut leaks = 0usize;
    let mut ids_sorted = true;
    let mut previous = None;
    const RU_ONLY: &str = "ыэъёЫЭЪЁ";

    for entry in &file.strings {
        let text = entry.get_string(&enc);
        if !text.trim().is_empty() {
            non_empty += 1;
        }
        cyr += text
            .chars()
            .filter(|c| c.is_alphabetic() && !c.is_ascii())
            .count();
        latin += text.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if text.chars().any(|c| RU_ONLY.contains(c)) {
            russian_only += 1;
            if show > 0 && russian_only <= show {
                println!("  RU-only {:08X}: {}", entry.id, text);
            }
        }
        if bs_gui::quality::find_leaked_token(&text).is_some() {
            leaks += 1;
            println!("  LEAK     {:08X}: {}", entry.id, text);
        }
        if let Some(p) = previous {
            if entry.id < p {
                ids_sorted = false;
            }
        }
        previous = Some(entry.id);
    }

    println!("file        {path}");
    println!(
        "encoding    {enc} (confidence {:.0}%)",
        file.encoding_confidence * 100.0
    );
    println!("entries     {} ({non_empty} non-empty)", file.strings.len());
    println!("ids ordered {ids_sorted}");
    println!("letters     {cyr} non-ASCII alphabetic, {latin} ASCII");
    println!("ru-only     {russian_only} string(s) contain ы/э/ъ/ё");
    println!("leaks       {leaks}");

    for entry in file.strings.iter().take(show) {
        println!(
            "{:08X}  {}",
            entry.id,
            entry.get_string(&enc).replace('\n', "⏎")
        );
    }
}
