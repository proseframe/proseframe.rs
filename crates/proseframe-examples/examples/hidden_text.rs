//! Hidden text in a GPUI window: a conversation as speech recognition
//! might have written it down, with three layers of words that can be
//! left out of the view one at a time, and a section that folds away.
//!
//! ```text
//! cargo run -p proseframe-examples --example hidden_text
//! cargo run -p proseframe-examples --example hidden_text -- --dark
//! ```
//!
//! The text is invented for this example. Its filler words, repeated
//! words and false starts are annotations of three kinds (`filler`,
//! `repeat`, `false-start`); each switch at the top puts on or takes off
//! a feature that hides one kind (`HideAnnotations`), so the document
//! never changes and every word stays in it. "Fold notes" folds the
//! blocks under the "Notes" heading: one feature's provider reads which
//! headings are folded from the example's own state, and a band stands in
//! their place, painted by the same feature's small extension below; a
//! click on the band unfolds them again.
//!
//! What to try by hand: switch the layers on and off and watch lines
//! re-break; arrow through where a hidden word was (one move steps over
//! it); Backspace right after one (the visible character beyond goes,
//! the hidden word stays); select across a hidden word and copy, then
//! paste into another application (the copy holds only what is visible);
//! select across the folded section and copy (the folded paragraphs come
//! along); type at either edge of a hidden word.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Entity, Render, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{EditOptions, Error, Feature, Initial, Kit, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::{
    HiddenKind, HiddenRange, HiddenText, HideAnnotations, Placeholder,
};
use proseframe::extension::layout::PlaceholderBox;
use proseframe::extension::{
    Canvas, Extension, Frame, Handled, Host, Layer, Painter, PointerEvent, Slot,
};
use proseframe::gpui::EditorView;
use proseframe::model::{
    Annotation, BlockType, Contents, Fragment, MarkSpec, Range, RunsBuilder, Schema, builtin,
};
use proseframe::view::{Color, Rect, Theme};
use proseframe::{Automerge, Document};

/// The three layers: the annotation kind and the switch's label.
const LAYERS: [(&str, &str); 3] = [
    ("filler", "Fillers"),
    ("repeat", "Repeats"),
    ("false-start", "False starts"),
];

/// The heading whose section folds.
const FOLDING: &str = "Notes";

fn main() {
    let dark = std::env::args().any(|a| a == "--dark");
    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds {
            origin: point(px(120.0), px(80.0)),
            size: size(px(820.0), px(900.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("hidden text".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| {
                let folded: Folded = Rc::new(RefCell::new(BTreeSet::new()));
                let doc = document(sections(&folded));
                let view = cx.new(|cx| {
                    let mut view = EditorView::new(doc.clone(), cx);
                    view.style_mut().set_theme_override(dark.then(Theme::dark));
                    view.set_a11y_label("Conversation".to_owned());
                    view
                });
                cx.new(|_| Demo {
                    doc,
                    view,
                    layers: [false; 3],
                    folded,
                    dark,
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// The headings folded, shared by the switch, the provider and the band.
type Folded = Rc<RefCell<BTreeSet<String>>>;

/// The schema: the built-in one and the three layers' annotation kinds.
fn schema() -> Schema {
    let mut schema = Schema::builtin();
    for (kind, _) in LAYERS {
        schema.add_mark(MarkSpec::flag(kind).annotated()).unwrap();
    }
    schema
}

/// The folding section: which headings are folded, the provider that
/// hides what is under them, and the band painted in their place, as one
/// feature.
fn sections(folded: &Folded) -> Feature {
    let band_folds = folded.clone();
    Feature::new("sections")
        .hide(Sections {
            folded: folded.clone(),
        })
        .extension(move || FoldBand {
            folded: band_folds.clone(),
            bands: Vec::new(),
        })
}

/// The conversation, with every annotation kind allowed and `sections`
/// on. In each line `{f:..}` is a filler, `{r:..}` a repeated word and
/// `{s:..}` a false start: the text between the braces goes in,
/// annotated with the layer's kind.
fn document(sections: Feature) -> Document<Automerge> {
    let blocks: [(BlockType, &str); 13] = [
        (BlockType::heading(1).unwrap(), "Down by the river"),
        (
            BlockType::Paragraph,
            "A: So {f:um, }we went down to {r:the }the river on {f:uh }Saturday, early.",
        ),
        (BlockType::Paragraph, "B: {s:Did you — }Was it cold?"),
        (
            BlockType::Paragraph,
            "A: {f:Um. }{s:It was, it — }It was freezing, {f:like, }properly freezing, and {r:we we }we had forgotten the flask.",
        ),
        (BlockType::Paragraph, "{f:Uh.}"),
        (
            BlockType::Paragraph,
            "B: And you stayed {r:the }the whole morning anyway? {s:I would have — }I would not have lasted an hour.",
        ),
        (
            BlockType::Paragraph,
            "A: {f:Well, }{s:we — }The light was too good to leave. {f:You know. }The mist sat on the water until almost ten.",
        ),
        (BlockType::heading(1).unwrap(), FOLDING),
        (
            BlockType::Paragraph,
            "Recorded on a phone in a coat pocket, so the wind is loud in places.",
        ),
        (
            BlockType::Paragraph,
            "Names are left out; the river is not named either.",
        ),
        (BlockType::Paragraph, "Times are approximate."),
        (BlockType::heading(1).unwrap(), "Afterwards"),
        (
            BlockType::Paragraph,
            "B: {r:So, so, }So what did you do with the photographs? A: {f:Uh, }printed two of them.",
        ),
    ];
    let content = Fragment::build(|f| {
        for (kind, line) in &blocks {
            let mut runs = Vec::new();
            let mut rest = *line;
            while !rest.is_empty() {
                let Some(open) = rest.find('{') else {
                    runs.push((None, rest));
                    break;
                };
                runs.push((None, &rest[..open]));
                let close = open + rest[open..].find('}').expect("a closing brace");
                let (tag, words) = rest[open + 1..close].split_once(':').expect("a tag");
                let kind = match tag {
                    "f" => "filler",
                    "r" => "repeat",
                    "s" => "false-start",
                    other => panic!("unknown layer {other}"),
                };
                runs.push((Some(f.annotation(Annotation::of_kind(kind))), words));
                rest = &rest[close + 1..];
            }
            let block: &mut RunsBuilder = f.block(kind.clone());
            for (annotation, text) in runs {
                match annotation {
                    Some(key) => block.annotated(&key, text),
                    None => block.text(text),
                };
            }
        }
    });
    let mut config = SurfaceConfig::rich_text();
    config.annotations = SurfaceConfig::every_annotation_of(&schema());
    let kit = Kit::new(schema(), config).with(sections).unwrap();
    Document::create(
        Automerge,
        kit.profile("hidden-text"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}

/// Folds the blocks under each folded heading, up to the next heading,
/// with a band in their place: derived from the document every time it
/// is asked, so the section follows edits.
struct Sections {
    folded: Folded,
}

impl HiddenText for Sections {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let folded = self.folded.borrow();
        let blocks: Vec<_> = doc.blocks().collect();
        let mut out = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            if block.block.type_name != builtin::HEADING {
                continue;
            }
            let title = doc.block_text(block.index).unwrap_or_default();
            if !folded.contains(&title) {
                continue;
            }
            let under: Vec<_> = blocks[i + 1..]
                .iter()
                .take_while(|b| b.block.type_name != builtin::HEADING)
                .collect();
            let Some(last) = under.last() else {
                continue;
            };
            let label = match under.len() {
                1 => "1 paragraph folded".to_owned(),
                n => format!("{n} paragraphs folded"),
            };
            out.push(
                HiddenRange::folded(Range::new(block.range.end, last.range.end))
                    .with_placeholder(Placeholder::block(30.0, label).with_key(block.index as u64)),
            );
        }
        out
    }
}

/// Paints the band a folded section leaves, and unfolds it on a click.
struct FoldBand {
    folded: Folded,
    bands: Vec<PlaceholderBox>,
}

impl Extension for FoldBand {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowText.into()]
    }

    fn prepaint(&mut self, frame: &Frame, host: &mut Host<'_>) {
        self.bands = host
            .placeholders(frame.viewport)
            .into_iter()
            .filter(|p| p.band)
            .collect();
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        let dark = canvas.theme().dark;
        let (fill, ink) = if dark {
            (Color::rgb(0x2a2a2e), Color::rgb(0xb0b0b8))
        } else {
            (Color::rgb(0xeeeef2), Color::rgb(0x5a5a66))
        };
        let family = canvas.typography().family.clone();
        for band in &self.bands {
            let rect = Rect::new(
                band.rect.x,
                band.rect.y + 3.0,
                band.rect.width,
                band.rect.height - 6.0,
            );
            canvas.fill_rect(rect, 6.0, fill);
            canvas.draw_label(
                rect,
                &format!("▸ {}", band.placeholder.label),
                &family,
                12.0,
                ink,
            );
        }
    }

    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        let (x, y) = event.point;
        let Some(band) = self.bands.iter().find(|band| {
            x >= band.rect.x && x < band.rect.right() && y >= band.rect.y && y < band.rect.bottom()
        }) else {
            return Handled::Pass;
        };
        // The band's key is the heading's index; unfold that heading.
        let heading = band.placeholder.key as usize;
        let title = host.document().block_text(heading).unwrap_or_default();
        self.folded.borrow_mut().remove(&title);
        host.rehide();
        Handled::Consumed
    }
}

/// The window: the switches over the view.
struct Demo {
    doc: Document<Automerge>,
    view: Entity<EditorView>,
    layers: [bool; 3],
    folded: Folded,
    dark: bool,
}

impl Demo {
    /// Switch layer `i` on or off: put on or take off the feature that
    /// hides its kind. The view hears of it and draws again.
    fn toggle_layer(&mut self, i: usize, cx: &mut Context<Self>) {
        self.layers[i] = !self.layers[i];
        let (kind, _) = LAYERS[i];
        if self.layers[i] {
            let hide = HideAnnotations::new(HiddenKind::Omitted, [kind]);
            self.doc.add_feature(Feature::new(kind).hide(hide)).unwrap();
        } else {
            self.doc.remove_feature(kind).unwrap();
        }
        cx.notify();
    }

    /// Fold or unfold the notes: the provider's answer changed.
    fn toggle_fold(&mut self, cx: &mut Context<Self>) {
        {
            let mut folded = self.folded.borrow_mut();
            if !folded.remove(FOLDING) {
                folded.insert(FOLDING.to_owned());
            }
        }
        // Nothing in the document changed, so the providers are asked
        // again by hand, and the view drawn again.
        self.doc
            .edit(EditOptions::maintenance("Fold the notes"), |edit| {
                edit.redraw();
                Ok::<_, Error>(())
            })
            .unwrap();
        self.view.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn switch(
        &self,
        id: usize,
        label: &str,
        on: bool,
        cx: &mut Context<Self>,
        click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let (on_bg, off_bg, ink) = if self.dark {
            (rgb(0x3d5a80), rgb(0x2a2a2e), rgb(0xe6e6ea))
        } else {
            (rgb(0xc9daf0), rgb(0xf0f0f3), rgb(0x22222a))
        };
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(0x9a9aa6))
            .bg(if on { on_bg } else { off_bg })
            .text_color(ink)
            .child(format!("{} {label}", if on { "●" } else { "○" }))
            .on_click(cx.listener(move |this: &mut Self, _, _, cx| click(this, cx)))
    }
}

impl Render for Demo {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folded = self.folded.borrow().contains(FOLDING);
        let mut bar = div().flex().flex_row().gap_2().p_2();
        for (i, (_, label)) in LAYERS.iter().enumerate() {
            let on = self.layers[i];
            bar =
                bar.child(self.switch(i, label, on, cx, move |this, cx| this.toggle_layer(i, cx)));
        }
        bar = bar.child(
            self.switch(LAYERS.len(), "Fold notes", folded, cx, |this, cx| {
                this.toggle_fold(cx)
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(if self.dark {
                rgb(0x1c1c1f)
            } else {
                rgb(0xffffff)
            })
            .child(bar)
            .child(div().flex_1().child(self.view.clone()))
    }
}
