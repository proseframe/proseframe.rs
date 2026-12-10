//! Print the text of a saved document, or save a plain-text file as one.
//!
//! ```text
//! cargo run -p proseframe-examples --no-default-features --bin document_text -- --text <file.automerge>
//! cargo run -p proseframe-examples --no-default-features --bin document_text -- --lines <file.txt> <out.automerge>
//! ```
//!
//! `--text` loads a saved document and prints its text on stdout, one line
//! per block, with each inline atom's fallback text in its place and a hard
//! break as a space. A saved document is compressed, so its text is
//! invisible to anything that reads raw bytes;
//! `scripts/check-no-private-data.sh` uses this mode to scan tracked
//! `.automerge` files for private text.
//!
//! `--lines` builds a document through the document handle, one
//! paragraph per line of the input, and saves it. The guard's self-test
//! uses it to plant a canary inside a compressed document.

use std::{env, fs, process};

use proseframe::document::{Initial, Profile, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::model::{Fragment, Schema};
use proseframe::{Automerge, Document};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--text") => {
            let Some(input) = args.get(1) else { usage() };
            let bytes = fs::read(input).unwrap_or_else(|e| fail(&format!("{input}: {e}")));
            let document = Document::open(Automerge, profile(), session(), bytes.as_slice())
                .unwrap_or_else(|e| fail(&format!("{input}: {e}")));
            document
                .read(|read| {
                    for block in read.blocks() {
                        let mut line = String::new();
                        for run in block.runs() {
                            match run.atom() {
                                Some(id) => {
                                    if let Some(text) =
                                        read.atom(id).and_then(|a| a.meta.text().map(str::to_owned))
                                    {
                                        line.push_str(&text);
                                    }
                                }
                                None => line.extend(
                                    run.text().chars().map(|c| if c == '\n' { ' ' } else { c }),
                                ),
                            }
                        }
                        println!("{line}");
                    }
                })
                .unwrap_or_else(|e| fail(&e.to_string()));
        }
        Some("--lines") => {
            let (Some(input), Some(output)) = (args.get(1), args.get(2)) else {
                usage()
            };
            let text = fs::read_to_string(input).unwrap_or_else(|e| fail(&format!("{input}: {e}")));
            let content = Fragment::build(|f| {
                for line in text.lines() {
                    f.paragraph().text(line);
                }
            });
            let document = Document::create(
                Automerge,
                profile(),
                session(),
                Initial::new().content(content),
            )
            .unwrap_or_else(|e| fail(&e.to_string()));
            let saved = document
                .checkpoint()
                .unwrap_or_else(|e| fail(&e.to_string()));
            fs::write(output, saved.snapshot()).unwrap_or_else(|e| fail(&format!("{output}: {e}")));
        }
        _ => usage(),
    }
}

/// The built-in schema, which any saved document opens under.
fn profile() -> Profile {
    Profile::new(
        "document_text",
        Schema::builtin(),
        SurfaceConfig::rich_text(),
    )
}

fn session() -> Session {
    Session::new("document_text")
}

fn usage() -> ! {
    eprintln!(
        "usage: document_text --text <file.automerge>\n       document_text --lines <file.txt> <out.automerge>"
    );
    process::exit(2)
}

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    process::exit(1)
}
