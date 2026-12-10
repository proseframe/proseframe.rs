//! Open a document in an egui window.
//!
//! ```text
//! cargo run -p proseframe-examples --example egui_view -- fixtures/documents/article.automerge
//! cargo run -p proseframe-examples --example egui_view -- --marks          # every mark, built in
//! cargo run -p proseframe-examples --example egui_view -- --tables         # a table, built in
//! cargo run -p proseframe-examples --example egui_view -- --review         # an extension, built in
//! cargo run -p proseframe-examples --example egui_view -- <file> --dark    # force a scheme
//! ```
//!
//! The same flags as `proseframe-examples`' `document_view` where they make
//! sense. `--marks`, `--tables` and `--review` need no file: they build
//! the documents `proseframe-cosmic`'s pages render, so the same page can be
//! compared between egui and the PNG renderer.
//!
//! `--review` adds `proseframe-review`'s feature, which is written against the
//! neutral extension API and knows nothing about egui: review comments
//! with a wash and a squiggly underline, a marker per comment in the
//! right margin, inline date pills and a callout panel. Try hovering a
//! marker (the pointer changes), clicking one (it selects what the
//! comment covers), double-clicking one (it copies that text), selecting
//! some text and pressing `cmd-alt-m` (a new comment, one `cmd-z` to
//! take it back), and escape while a marker is hovered.
//!
//! **The egui front end is experimental** (see `proseframe::egui`), and the
//! window says so.
//!
//! What to try by hand: click to put the caret, double
//! click for a word, triple click for the paragraph, drag to select,
//! shift-click to extend, drag off the bottom to autoscroll; type,
//! backspace, `cmd-z` and `cmd-shift-z`, `cmd-b` and `cmd-i`; the input
//! rules `# `, `- `, `> ` and `--- `; in `--tables`, Tab between cells,
//! drag from one cell to another for a cell selection, escape to drop it,
//! and drag a column's right edge to resize it (the cursor changes over
//! the edge, the width is previewed while the button is down and written
//! once when it comes up); `cmd-c` then `cmd-v` keeps the formatting
//! inside this window and loses it across applications — see
//! `proseframe::egui::clipboard` for why.
//!
//! Two more cannot be checked without a human:
//!
//! - **An input method.** Switch to a Japanese or a Pinyin keyboard and
//!   type: the candidate string should appear underlined at the caret,
//!   the candidate window should sit under it, choosing a candidate
//!   should replace the underlined text, and one `cmd-z` should take the
//!   whole composition back out. On macOS, `option-e` then `e` should
//!   give `é` on the second keystroke and not the third.
//! - **A screen reader.** Turn VoiceOver on (`cmd-F5`) and move into the
//!   window: it should read the paragraph under the caret, move by word
//!   and by character with `option-arrow` and `arrow`, follow the caret
//!   as the arrows move it, and — in `--tables` — announce a cell's row
//!   and column after its text. The accessibility tree is built only
//!   while a screen reader is attached.

use std::process;

use proseframe::document::{Initial, Profile, Session};
use proseframe::egui::EditorWidget;
use proseframe::engine::SurfaceConfig;
use proseframe::model::Schema;
use proseframe::view::theme::Theme;
use proseframe::{Automerge, Document};
use proseframe_cosmic::documents::{Sample, sample};

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("{USAGE}");
        return Ok(());
    }
    let marks = args.iter().any(|a| a == "--marks");
    let tables = args.iter().any(|a| a == "--tables");
    let review = args.iter().any(|a| a == "--review");
    let theme = if args.iter().any(|a| a == "--dark") {
        Theme::dark()
    } else {
        Theme::light()
    };
    let path = args.iter().find(|a| !a.starts_with("--")).cloned();

    let built = if review {
        // The whole of hosting an extension: one feature, in the colors
        // the demonstration hands it, in the kit the document is created
        // under. Nothing of this crate is involved after that.
        let kit = proseframe_review::sample::kit(proseframe_review::sample::colors());
        let sample = sample(proseframe_review::sample::reviewed_document().document);
        Some((kit.profile("egui-view"), sample.content))
    } else if tables {
        let Sample { schema, content } = sample(proseframe_cosmic::documents::table_document());
        Some((profile(schema), content))
    } else if marks {
        let Sample { schema, content } = sample(proseframe_cosmic::documents::marks_document());
        Some((profile(schema), content))
    } else {
        None
    };
    let doc = match built {
        // The constructed documents start with their content.
        Some((profile, content)) => Document::create(
            Automerge,
            profile,
            session(),
            Initial::new().content(content),
        )
        .unwrap_or_else(|e| fail(&format!("building the document: {e}"))),
        None => {
            let Some(path) = path else {
                eprintln!("{USAGE}");
                process::exit(2);
            };
            let bytes = std::fs::read(&path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
            Document::open(
                Automerge,
                profile(Schema::builtin()),
                session(),
                bytes.as_slice(),
            )
            .unwrap_or_else(|e| fail(&format!("{path}: {e}")))
        }
    };
    let (blocks, positions) = doc
        .read(|read| (read.block_count(), read.len()))
        .expect("no other call is running");
    println!("document: {blocks} blocks, {positions} positions");

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([900.0, 760.0])
            .with_title(TITLE),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            let mut widget = EditorWidget::new(doc, &cc.egui_ctx);
            widget.style_mut().set_theme(theme);
            Ok(Box::new(App { widget }))
        }),
    )
}

const USAGE: &str = "usage: egui_view <file.automerge> [--dark|--light]\n       egui_view --marks|--tables|--review [--dark|--light]";

/// The profile the document is created or opened under: `schema`, and
/// everything on.
fn profile(schema: Schema) -> Profile {
    Profile::new("egui-view", schema, SurfaceConfig::rich_text())
}

fn session() -> Session {
    Session::new("reader")
}

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    process::exit(2);
}

/// The window says what it is: egui's own text stack, not the editor's.
const TITLE: &str = "proseframe — egui front end (experimental)";

struct App {
    widget: EditorWidget,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        self.widget.ui(ui);
    }
}
