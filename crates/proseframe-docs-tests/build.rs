use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
}

fn main() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../proseframe/docs");
    println!("cargo:rerun-if-changed={}", docs.display());
    let mut pages = Vec::new();
    collect(&docs, &mut pages);
    pages.sort();
    let mut src = String::new();
    for page in &pages {
        println!("cargo:rerun-if-changed={}", page.display());
        let name = page.strip_prefix(&docs).unwrap().display().to_string();
        let ident: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        src.push_str(&format!(
            "#[doc = include_str!({:?})]\npub struct {ident};\n",
            page.display()
        ));
    }
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("pages.rs"),
        src,
    )
    .unwrap();
}
