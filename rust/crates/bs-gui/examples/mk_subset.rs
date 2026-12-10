//! Write a valid `<n>`-entry subset of a strings file, for exercising the GUI
//! on a realistic but quick batch.
//!
//! ```bash
//! cargo run --release -p bs-gui --example mk_subset -- <in file> <out file> <n>
//! ```

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: mk_subset <in> <out> <n>");
        std::process::exit(2);
    }
    let n: usize = args[2].parse().expect("n");
    let mut file = bs_core::strings_file::BethesdaStringFile::load(std::path::Path::new(&args[0]))
        .expect("load");
    file.strings.truncate(n);
    file.save(std::path::Path::new(&args[1])).expect("save");
    let back = bs_core::strings_file::BethesdaStringFile::load(std::path::Path::new(&args[1]))
        .expect("reload");
    println!("wrote {} ({} entries)", args[1], back.strings.len());
}
