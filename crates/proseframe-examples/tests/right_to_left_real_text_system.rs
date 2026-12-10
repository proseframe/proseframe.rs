//! Right-to-left text through GPUI's shaper on the platform's **real**
//! text system (CoreText on macOS), headless: what `GpuiShaper` gets from
//! it for Hebrew, Arabic and mixed paragraphs is what crashed the GPUI
//! front end when such a paragraph wrapped to three rows or more. What
//! must hold is that nothing panics, that carets, hit tests and selections
//! agree with each other, that rows break between words, and that every
//! glyph paints inside the cells of the characters it draws: CoreText
//! hangs a right-to-left run's trailing space left of the line's origin
//! and counts it in the line's width, which a run placed by its width puts
//! a space too far left.
//!
//! A `harness = false` test: its `main` is the process's main thread,
//! which the macOS platform has to be created on. The window is GPUI's
//! headless one; nothing appears on screen.

#[path = "../../proseframe/tests/view/common/geometry.rs"]
mod geometry;
#[path = "../../proseframe/tests/view/common/right_to_left.rs"]
mod right_to_left;

use gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render, Styled,
    Window, div, px, size,
};
use proseframe::document::{Initial, Kit, Session};
use proseframe::extension::layout::DocumentLayout;
use proseframe::gpui::EditorView;
use proseframe::gpui::shaper::{GpuiLine, GpuiShaper};
use proseframe::model::{Alignment, Block, Fragment, TextDirection, builtin};
use proseframe::view::typography::{HangEnd, HangingPunctuation, Typography};
use proseframe::{Document, Memory};

use right_to_left::{ARABIC, HEBREW, MIXED, MIXED_RTL_BASE, long_hebrew};

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A window whose whole content is one editor view.
struct Page {
    view: Entity<EditorView>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.view.clone())
    }
}

fn document(texts: &[&str]) -> Document<Memory> {
    let content = Fragment::build(|f| {
        for text in texts {
            f.paragraph().text(text);
        }
    });
    Document::create(
        Memory,
        Kit::rich_text().profile("right-to-left"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}

fn glyphs_in_their_cells(laid: &proseframe::extension::layout::BlockLayout, width: f32) {
    use proseframe::extension::layout::Affinity::{Downstream, Upstream};
    for frag in &laid.fragments {
        let glyphs: Vec<_> =
            proseframe::adapter::front_end::row_glyphs(laid, 0.0, frag.row).collect();
        let starts: Vec<usize> = glyphs
            .iter()
            .map(|g| laid.text[..g.byte_index].chars().count())
            .collect();
        for (glyph, &c) in glyphs.iter().zip(&starts) {
            let end = starts
                .iter()
                .copied()
                .filter(|&s| s > c)
                .min()
                .unwrap_or(frag.char_range.end)
                .min(frag.char_range.end);
            let edges: Vec<f32> = (c..end.max(c + 1))
                .flat_map(|k| {
                    [
                        laid.caret_at(k, Downstream).1,
                        laid.caret_at(k + 1, Upstream).1,
                    ]
                })
                .collect();
            let left = laid.text_x + edges.iter().copied().fold(f32::MAX, f32::min);
            let right = laid.text_x + edges.iter().copied().fold(f32::MIN, f32::max);
            assert!(
                glyph.x >= left - 0.5 && glyph.x <= right + 0.5,
                "{width}: the glyph of character {c} ({:?}) paints at {}, outside {left}..{right}",
                laid.text.chars().nth(c),
                glyph.x
            );
        }
    }
}

fn justified_rows_reach_both_edges(laid: &proseframe::extension::layout::BlockLayout, width: f32) {
    use proseframe::extension::layout::Affinity::{Downstream, Upstream};
    let chars: Vec<char> = laid.text.chars().collect();
    let rows = laid.fragments.len();
    for (k, frag) in laid
        .fragments
        .iter()
        .enumerate()
        .take(rows.saturating_sub(1))
    {
        let indent = if k == 0 { laid.first_line_indent } else { 0.0 };
        let edges: Vec<f32> = frag
            .char_range
            .clone()
            .filter(|&c| !chars[c].is_whitespace() && c != 0)
            .flat_map(|c| {
                [
                    laid.caret_at(c, Downstream).1,
                    laid.caret_at(c + 1, Upstream).1,
                ]
            })
            .collect();
        let left = edges.iter().copied().fold(f32::MAX, f32::min);
        let right = edges.iter().copied().fold(f32::MIN, f32::max);
        assert!(
            left.abs() < 0.5 && (right - (laid.text_width - indent)).abs() < 0.5,
            "{width}: justified row {k} spans {left}..{right} in {} less {indent}",
            laid.text_width
        );
    }
}

fn main() {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::new(text_system);
    let window = cx
        .open_window(size(px(800.0), px(600.0)), |_, cx| cx.new(|_| Blank))
        .expect("a headless window");
    let typography = Typography::with_family("Helvetica", None);
    let long = long_hebrew(30);
    let arabic_long = [ARABIC; 12].join(" ");
    let mixed_long = format!("{MIXED} {long} {MIXED_RTL_BASE} done.");
    let texts = [
        HEBREW,
        ARABIC,
        MIXED,
        MIXED_RTL_BASE,
        &long,
        &arabic_long,
        &mixed_long,
    ];
    for width in [2000.0, 400.0, 250.0, 150.0, 90.0] {
        cx.update_window(window.into(), |_, window, _| {
            let shaper = GpuiShaper {
                window,
                typography: typography.clone(),
            };
            let doc = document(&texts);
            doc.read(|doc| {
                let mut layout = DocumentLayout::new(typography.clone());
                layout.set_width(width);
                layout.sync(&doc);
                geometry::rows_tile(&mut layout, &doc, &shaper)
                    .unwrap_or_else(|e| panic!("{width}: {e}"));
                geometry::carets_round_trip(&mut layout, &doc, &shaper)
                    .unwrap_or_else(|e| panic!("{width}: {e}"));
                let mut rows = 0;
                for block in 0..doc.block_count() {
                    let laid_out = layout.ensure_block(&doc, block, &shaper);
                    rows += laid_out.fragments.len();
                    glyphs_in_their_cells(&laid_out, width);
                    for frag in &laid_out.fragments {
                        if frag.soft_wrapped(laid_out.char_count) {
                            assert!(
                                laid_out.text[frag.byte_range.clone()].ends_with(' '),
                                "{width}: block {block} breaks a row inside a word: {:?}",
                                &laid_out.text[frag.byte_range.clone()]
                            );
                        }
                    }
                    for paint in &laid_out.paint {
                        let line = paint.line.downcast::<GpuiLine>().expect("GPUI's own line");
                        assert_eq!(
                            line.line().wrap_boundaries().len() + 1,
                            paint.rows,
                            "{width}: block {block} paints as many rows as it has"
                        );
                    }
                }
                println!(
                    "width {width}: {rows} rows over {} paragraphs",
                    doc.block_count()
                );
            })
            .unwrap();
        })
        .expect("the window is there");

        // And the front end's whole frame over the same paragraphs: a
        // window of that width drawing a view of them.
        let doc = document(&texts);
        let page = cx
            .open_window(size(px(width), px(600.0)), |_, cx| {
                let view = cx.new(|cx| {
                    let mut view = EditorView::new(doc, cx);
                    view.style_mut().set_typography(typography.clone());
                    view
                });
                cx.new(|_| Page { view })
            })
            .expect("a headless window");
        let drawn = cx
            .update_window(page.into(), |root, window, cx| {
                window.draw(cx).clear(cx);
                let page = root.downcast::<Page>().expect("the page");
                page.read(cx).view.read(cx).bounds()
            })
            .expect("the window is there");
        assert!(drawn.is_some(), "{width}: the view drew a frame");
    }
    let mut hung = typography.clone();
    hung.body_hanging_punctuation = HangingPunctuation {
        first: true,
        last: true,
        end: HangEnd::Allow,
    };
    hung.first_line_indent = 20.0;
    hung.indent_openings = true;
    let quoted = format!("\u{201C}{long}.\u{201D}");
    for width in [400.0, 250.0] {
        cx.update_window(window.into(), |_, window, _| {
            let shaper = GpuiShaper {
                window,
                typography: hung.clone(),
            };
            let content = Fragment::build(|f| {
                f.block(
                    Block::new(builtin::PARAGRAPH)
                        .with_attr(builtin::DIR, TextDirection::Rtl)
                        .with_attr(builtin::ALIGN, Alignment::Justify),
                )
                .text(&quoted);
            });
            let doc = Document::create(
                Memory,
                Kit::rich_text().profile("right-to-left"),
                Session::new("reader"),
                Initial::new().content(content),
            )
            .unwrap();
            doc.read(|doc| {
                let mut layout = DocumentLayout::new(hung.clone());
                layout.set_width(width);
                layout.sync(&doc);
                let laid_out = layout.ensure_block(&doc, 0, &shaper);
                glyphs_in_their_cells(&laid_out, width);
                justified_rows_reach_both_edges(&laid_out, width);
            })
            .unwrap();
        })
        .expect("the window is there");
    }
    println!("right_to_left_real_text_system: ok");
}
