use std::fmt;

#[derive(Debug)]
pub struct Strings {
    pub url: &'static str,
}

pub fn strings() -> Vec<&'static str> {
    let a = "a // not a comment";
    let b = "b /* not a comment */";
    let c = r"raw // not a comment";
    let d = r#"raw "with" quotes // and /* this */"#;
    let e = r##"two hashes "# still inside // here"##;
    let f = "escaped \" quote // still a string";
    let g = "https://example.com/path";
    let h = "multi-line
    // still in the string
    end";
    let bytes = b"bytes // in a byte string";
    let raw_bytes = br#"raw bytes // in here"#;
    vec![a, b, c, d, e, f, g, h, utf8(bytes), utf8(raw_bytes)]
}

fn utf8(bytes: &'static [u8]) -> &'static str {
    std::str::from_utf8(bytes).unwrap()
}

pub fn chars<'a>(text: &'a str) -> [char; 5] {
    let _quote = '"';
    let _slash = '/';
    let _escaped = '\'';
    let _unicode = '\u{2014}';
    'outer: for _ in text.chars() {
        break 'outer;
    }
    ['/', '*', '"', '\\', '#']
}

pub fn nested() -> u8 {
    let x = add(1, 2);
    x
}

fn add(a: u8, b: u8) -> u8 {
    a + b
}

pub fn blank_lines() {
    let one = 1;

    let two = 2;
    drop((one, two));
}

pub fn empty_body() {}

pub fn else_branch(x: bool) -> u8 {
    if x {
    } else {
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {}

pub fn safe_call() -> i32 {
    // SAFETY: `abs` has no preconditions; this block only shows the rule.
    unsafe { libc_abs(-1) }
}

/// # Safety
///
/// Docs on an unsafe fn stay: clippy reads them.
pub unsafe fn libc_abs(x: i32) -> i32 {
    x.abs()
}

pub fn timed() -> std::time::Instant {
    std::time::Instant::now() // wall-clock: a directive the test-clock check reads
}

// Ported from Example Project 1.2 (MIT): `src/sample.rs`.
// Copyright (c) 2024 Example Authors.
pub fn ported() {}

/// Story docs are what the storybook shows.
#[story::story("Section")]
pub struct SampleStory;

#[derive(clap::Parser)]
/// The CLI's about text.
struct Cli {
    /// The --help text of a flag.
    #[arg(long)]
    verbose: bool,
}

impl fmt::Display for Strings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.url)
    }
}
