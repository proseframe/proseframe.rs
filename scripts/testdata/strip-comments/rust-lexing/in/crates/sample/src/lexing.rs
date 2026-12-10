//! Module docs go: this crate is not proseframe.
//!
//! A second paragraph.

use std::fmt; // trailing comment on a use

/// A doc comment on a private item.
/// It has two lines.
#[derive(Debug)]
pub struct Strings {
    /// Field docs go too.
    pub url: &'static str,
}

//// Four slashes is a plain comment.
pub fn strings() -> Vec<&'static str> {
    // A comment before the first statement.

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
    let _quote = '"'; // a char that is a quote
    let _slash = '/';
    let _escaped = '\'';
    let _unicode = '\u{2014}';
    'outer: for _ in text.chars() {
        break 'outer;
    }
    ['/', '*', '"', '\\', '#']
}

/* A block comment
/* with a nested block comment */
that ends here. */
pub fn nested() -> u8 {
    let x = add(/* first */ 1, 2 /* second */);
    x /* trailing block */
}

fn add(a: u8, b: u8) -> u8 {
    // commented-out code goes too:
    // let c = a * b;
    a + b
}

pub fn blank_lines() {
    let one = 1;

    // A comment between two blank lines.

    let two = 2;
    drop((one, two));
    // A comment before the closing brace.
}

pub fn empty_body() {
    // Only a comment.
}

pub fn else_branch(x: bool) -> u8 {
    if x {
        // Nothing here.
    } else {
        return 1;
    }
    0
}

#[cfg(test)]
// A comment between an attribute and its item.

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
        write!(f, "{}", self.url) // trailing
    }
}

// A comment run at the end of the file.

// And another after a blank line.
