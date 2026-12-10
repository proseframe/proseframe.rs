//! The editor takes its fonts from the GPUI element it is placed in, the
//! way a web editor inherits CSS.
//!
//! ```text
//! cargo run -p proseframe-examples --example inherited_fonts
//! ```
//!
//! Two editors over the same text, side by side, and neither loads a
//! font: `EditorView::new(doc, cx)` is the whole setup.
//!
//! - **Left**, in a plain `div`: GPUI's default text style, the platform's
//!   UI font (`.SystemUIFont`, SF Pro on macOS).
//! - **Right**, in a `div` with `.font_family("Georgia")`: the editor picks
//!   the family up from there, as any GPUI text inside that `div` would.
//!
//! Code, inline and in the code block, is in the platform's monospace
//! (Menlo on macOS) in both. Sizes, spacing and colors are the plain
//! defaults; a host that wants its own sets a `Typography` with
//! `view.style_mut().set_typography(..)`.

use gpui::{
    App, AppContext, Bounds, Context, Entity, FontWeight, Render, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{Initial, Kit, Session};
use proseframe::gpui::EditorView;
use proseframe::model::{BlockType, Fragment, FragmentBuilder, ListKind, Mark, builtin};
use proseframe::{Automerge, Document};

fn main() {
    application().run(|cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds {
            origin: point(px(120.0), px(80.0)),
            size: size(px(1280.0), px(820.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("inherited fonts".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| {
                // One call per view: nothing else to set up.
                let plain = cx.new(|cx| EditorView::new(document(), cx));
                let georgia = cx.new(|cx| EditorView::new(document(), cx));
                cx.new(|_| SideBySide { plain, georgia })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// The window: one editor in a plain `div`, one in a `div` that sets a
/// family.
struct SideBySide {
    plain: Entity<EditorView>,
    georgia: Entity<EditorView>,
}

impl Render for SideBySide {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(pane(
                "A plain div: GPUI's default text style",
                div().size_full().child(self.plain.clone()),
            ))
            .child(div().w(px(1.0)).h_full().bg(rgb(0xd0d0d0)))
            .child(pane(
                "div().font_family(\"Georgia\")",
                div()
                    .size_full()
                    .font_family("Georgia")
                    .child(self.georgia.clone()),
            ))
    }
}

/// A caption over an editor's container.
fn pane(caption: &'static str, body: gpui::Div) -> gpui::Div {
    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(16.0))
                .py(px(8.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0x666666))
                .bg(rgb(0xf4f4f4))
                .child(caption),
        )
        .child(div().flex_1().child(body))
}

/// A page with every kind of text the families reach: headings, body
/// text in every weight and slant, a link, inline code, a list, a quote
/// and a code block.
fn document() -> Document<Automerge> {
    let plain: &[Mark] = &[];
    let bold = Mark::flag(builtin::BOLD);
    let italic = Mark::flag(builtin::ITALIC);
    let code = Mark::flag(builtin::CODE);
    let link = Mark::with_attr(builtin::LINK, "href", "https://example.com");
    let content = Fragment::build(|f| {
        block(
            f,
            BlockType::Heading { level: 1 },
            &[("Inherited fonts", plain)],
        );
        block(
            f,
            BlockType::Paragraph,
            &[
                (
                    "The editor sets its text in the family of the element it sits in: ",
                    plain,
                ),
                ("bold", std::slice::from_ref(&bold)),
                (", ", plain),
                ("italic", std::slice::from_ref(&italic)),
                (", ", plain),
                ("bold italic", &[bold.clone(), italic.clone()]),
                (" and ", plain),
                ("a link", std::slice::from_ref(&link)),
                (" alike, while ", plain),
                ("inline code", std::slice::from_ref(&code)),
                (" is in the platform's monospace.", plain),
            ],
        );
        block(
            f,
            BlockType::Heading { level: 2 },
            &[("A second-level heading", plain)],
        );
        for item in [
            "Nothing to load before the first window",
            "No font files shipped with the crate",
            "A host styles it like any other GPUI content",
        ] {
            block(
                f,
                BlockType::ListItem {
                    kind: ListKind::Bullet,
                    depth: 0,
                },
                &[(item, plain)],
            );
        }
        block(
            f,
            BlockType::Blockquote,
            &[(
                "A quotation, in the same family, set off by its bar and inset.",
                plain,
            )],
        );
        block(
            f,
            BlockType::CodeBlock,
            &[("let view = cx.new(|cx| EditorView::new(doc, cx));", plain)],
        );
        block(
            f,
            BlockType::Paragraph,
            &[(
                "Click into either side and type: both are ordinary editors.",
                plain,
            )],
        );
    });
    Document::create(
        Automerge,
        Kit::rich_text().profile("inherited-fonts"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}

/// Add a block of `kind` holding `parts`, each with its marks.
fn block(f: &mut FragmentBuilder, kind: BlockType, parts: &[(&str, &[Mark])]) {
    let runs = f.block(kind);
    for (part, marks) in parts {
        runs.marked(part, marks);
    }
}
