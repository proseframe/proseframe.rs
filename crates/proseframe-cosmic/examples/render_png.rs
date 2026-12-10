use std::path::PathBuf;

use proseframe_cosmic::pages;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("usage: render_png [--out DIR] [--bless]");
        return;
    }
    let bless = args.iter().any(|a| a == "--bless");
    let out = if bless {
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("tests/golden")
    } else {
        args.iter()
            .position(|a| a == "--out")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .unwrap_or_else(pages::default_output_dir)
            .join("pages")
    };

    for page in pages::every_page() {
        let path = out.join(format!("{}.png", page.name));
        let mut surface = page.surface();
        surface
            .write_png(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        println!("{}  — {}", path.display(), page.what);
    }
}
