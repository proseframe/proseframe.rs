use std::path::{Path, PathBuf};

use proseframe_cosmic::pages;
use tiny_skia::{Pixmap, PremultipliedColorU8};

const TOLERANCE: u8 = 2;

const WHERE_GOLDENS_LIVE: &str = "crates/proseframe-cosmic/tests/golden";

fn golden_dir() -> PathBuf {
    PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("tests/golden")
}

fn failure_dir() -> PathBuf {
    pages::default_output_dir().join("failures")
}

fn blessing() -> bool {
    std::env::var("PROSEFRAME_BLESS").is_ok_and(|v| v != "0")
}

#[test]
fn every_page_matches_its_golden() {
    let bless = blessing();
    let dir = golden_dir();
    std::fs::create_dir_all(&dir).expect("the golden directory");
    let mut failures: Vec<String> = Vec::new();
    for page in pages::every_page() {
        let rendered = page.surface().render();
        let path = dir.join(format!("{}.png", page.name));
        if bless {
            let png = rendered.encode_png().expect("a page encodes");
            std::fs::write(&path, png).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            println!("blessed {}", path.display());
            continue;
        }
        match compare(&rendered, &path, page.name) {
            Ok(()) => {}
            Err(why) => failures.push(format!("{}: {why}", page.name)),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of the rendered pages differ from their goldens:\n  {}\n\
         Look at the actual and the diff under {}, and if the change is \
         wanted, re-run `cargo run -p proseframe-cosmic --example render_png \
         -- --bless`. The goldens live in {}.",
        failures.len(),
        failures.join("\n  "),
        failure_dir()
            .canonicalize()
            .unwrap_or_else(|_| failure_dir())
            .display(),
        WHERE_GOLDENS_LIVE,
    );
}

#[test]
fn the_page_list_has_no_duplicates_and_every_page_has_a_golden() {
    let pages = pages::every_page();
    let mut names: Vec<&str> = pages.iter().map(|p| p.name).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "two pages share a name");
    if blessing() {
        return;
    }
    for page in &pages {
        let path = golden_dir().join(format!("{}.png", page.name));
        assert!(
            path.exists(),
            "{} has no golden; run the suite with `-- --bless`",
            page.name
        );
    }
}

#[test]
fn the_goldens_are_under_a_megabyte_altogether() {
    let Ok(entries) = std::fs::read_dir(golden_dir()) else {
        return;
    };
    let total: u64 = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum();
    assert!(
        total < 1_000_000,
        "the golden pages are {total} bytes; keep them under a megabyte \
         by cropping a page rather than by dropping the tolerance"
    );
}

fn compare(rendered: &Pixmap, golden: &Path, name: &str) -> Result<(), String> {
    let Ok(expected) = Pixmap::load_png(golden) else {
        write_failure(rendered, None, name);
        return Err(format!("no golden at {}", golden.display()));
    };
    if expected.width() != rendered.width() || expected.height() != rendered.height() {
        write_failure(rendered, None, name);
        return Err(format!(
            "size changed: golden {}x{}, rendered {}x{}",
            expected.width(),
            expected.height(),
            rendered.width(),
            rendered.height()
        ));
    }
    let mut moved = 0usize;
    let mut worst = 0u8;
    let mut diff = expected.clone();
    for (i, (a, b)) in expected
        .pixels()
        .iter()
        .zip(rendered.pixels().iter())
        .enumerate()
    {
        let d = distance(*a, *b);
        if d > worst {
            worst = d;
        }
        if d > TOLERANCE {
            moved += 1;
            diff.pixels_mut()[i] =
                PremultipliedColorU8::from_rgba(220, 0, 0, 255).expect("an opaque red");
        } else {
            let gray = a.red() / 3 + a.green() / 3 + a.blue() / 3;
            let pale = 200 + gray / 5;
            diff.pixels_mut()[i] =
                PremultipliedColorU8::from_rgba(pale, pale, pale, 255).expect("an opaque gray");
        }
    }
    if moved == 0 {
        return Ok(());
    }
    write_failure(rendered, Some(&diff), name);
    Err(format!(
        "{moved} pixels differ (worst channel {worst}, tolerance {TOLERANCE})"
    ))
}

fn distance(a: PremultipliedColorU8, b: PremultipliedColorU8) -> u8 {
    let d = |x: u8, y: u8| x.abs_diff(y);
    d(a.red(), b.red())
        .max(d(a.green(), b.green()))
        .max(d(a.blue(), b.blue()))
        .max(d(a.alpha(), b.alpha()))
}

fn write_failure(actual: &Pixmap, diff: Option<&Pixmap>, name: &str) {
    let dir = failure_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(png) = actual.encode_png() {
        let _ = std::fs::write(dir.join(format!("{name}.actual.png")), png);
    }
    if let Some(diff) = diff
        && let Ok(png) = diff.encode_png()
    {
        let _ = std::fs::write(dir.join(format!("{name}.diff.png")), png);
    }
}
