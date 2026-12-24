//! **The GPUI front end asks the host's run fields for what upstream GPUI
//! cannot do.** Letter and word spacing, the size of inline code, the size and rise of a
//! superscript or subscript the face has no glyphs for, and capitals
//! scaled down for small capitals all go through the host's
//! `proseframe::gpui::runs::RunFields`; with none installed the text still
//! shapes, at the line's size and unspaced.
//!
//! In a binary of its own: the fields are one for the process.

use std::sync::{Arc, Mutex, MutexGuard};

use gpui::{
    AppContext, HeadlessAppContext, IntoElement, NoopTextSystem, Pixels, Render, TextRun, Window,
    div, px, size,
};
use proseframe::extension::layout::DocumentLayout;
use proseframe::gpui::runs::{RunFields, set_run_fields};
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::model::{Document, Mark, Range, builtin, testing};
use proseframe::view::typography::{TextSpacing, Typography};

#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Spacing(f32),
    Size { len: usize, size: f32, rise: f32 },
    Scaled { line: f32, scale: f32 },
}

static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Recording;

impl RunFields for Recording {
    fn set_size(&self, run: &mut TextRun, font_size: Pixels, baseline_shift: Pixels) {
        ASKED.lock().unwrap().push(Asked::Size {
            len: run.len,
            size: f32::from(font_size),
            rise: f32::from(baseline_shift),
        });
    }

    fn set_letter_spacing(&self, _: &mut TextRun, letter_spacing: f32) {
        ASKED.lock().unwrap().push(Asked::Spacing(letter_spacing));
    }

    fn scaled(&self, run: &TextRun, line: Pixels, scale: f32) -> Option<TextRun> {
        ASKED.lock().unwrap().push(Asked::Scaled {
            line: f32::from(line),
            scale,
        });
        Some(run.clone())
    }
}

static RECORDING: Recording = Recording;

fn installed(fields: bool) -> MutexGuard<'static, ()> {
    let guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_run_fields(fields.then_some(&RECORDING as &'static dyn RunFields));
    ASKED.lock().unwrap().clear();
    guard
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

fn document(text: &str, marked: &[(std::ops::Range<usize>, &str)]) -> Document {
    let mut doc = testing::fresh();
    doc.insert(doc.len(), text).unwrap();
    for (range, mark) in marked {
        doc.set_mark(
            Range::new(1 + range.start, 1 + range.end),
            &Mark::flag(*mark),
            true,
        )
        .unwrap();
    }
    doc.take_changes();
    doc
}

fn carets(doc: &Document, t: &Typography) -> Vec<f32> {
    let mut cx = HeadlessAppContext::new(Arc::new(NoopTextSystem));
    let window = cx
        .open_window(size(px(800.0), px(600.0)), |_, cx| cx.new(|_| Blank))
        .expect("a headless window");
    cx.update_window(window.into(), |_, window, _| {
        let shaper = GpuiShaper {
            window,
            typography: t.clone(),
        };
        let mut layout = DocumentLayout::new(t.clone());
        layout.set_width(800.0);
        layout.sync(doc);
        layout.layout_all(doc, &shaper);
        layout.block_layout(0).expect("laid out").fragments[0]
            .xs
            .clone()
    })
    .expect("the window is there")
}

fn asked() -> Vec<Asked> {
    ASKED.lock().unwrap().clone()
}

fn mono() -> Typography {
    Typography::with_family("Mono", None)
}

#[test]
fn letters_and_spaces_are_spaced_by_the_host() {
    let _one = installed(true);
    let mut t = mono();
    t.body_spacing = TextSpacing {
        letter: 0.1,
        word: 0.5,
    };
    carets(&document("ab cd", &[]), &t);
    let mut spacings: Vec<f32> = asked()
        .into_iter()
        .filter_map(|a| match a {
            Asked::Spacing(s) if s != 0.0 => Some(s),
            _ => None,
        })
        .collect();
    spacings.sort_by(f32::total_cmp);
    spacings.dedup();
    let letter = 0.1 * t.body_size;
    assert!(
        spacings.iter().any(|s| (s - letter).abs() < 0.001),
        "letters spaced by {letter}: {spacings:?}"
    );
}

#[test]
fn scripts_the_face_cannot_draw_take_their_size_and_rise_from_the_host() {
    let _one = installed(true);
    let t = mono();
    for (mark, script) in [
        (builtin::SUPERSCRIPT, t.superscript),
        (builtin::SUBSCRIPT, t.subscript),
    ] {
        ASKED.lock().unwrap().clear();
        carets(&document("x12 y3", &[(1..3, mark), (5..6, mark)]), &t);
        let sized: Vec<Asked> = asked()
            .into_iter()
            .filter(|a| matches!(a, Asked::Size { .. }))
            .collect();
        let want = |len| Asked::Size {
            len,
            size: script.size(t.body_size),
            rise: script.rise(t.body_size),
        };
        assert_eq!(sized, [want(2), want(1)], "{mark}");
    }
}

#[test]
fn inline_code_takes_its_size_from_the_host() {
    let _one = installed(true);
    let code = |code_size| {
        let mut t = mono();
        t.code_size = code_size;
        t
    };
    let t = code(0.9);
    let small = 0.9 * t.body_size;
    let size = |len, size, rise| Asked::Size { len, size, rise };
    let raised = size(2, t.superscript.size(small), t.superscript.rise(small));
    for (t, marks, want) in [
        (code(1.0), vec![(1..3, builtin::CODE)], vec![]),
        (
            t.clone(),
            vec![(1..3, builtin::CODE)],
            vec![size(2, small, 0.0)],
        ),
        (
            t.clone(),
            vec![(1..3, builtin::CODE), (1..3, builtin::SUPERSCRIPT)],
            vec![size(2, small, 0.0), raised],
        ),
    ] {
        ASKED.lock().unwrap().clear();
        carets(&document("x12 y3", &marks), &t);
        let sized: Vec<Asked> = asked()
            .into_iter()
            .filter(|a| matches!(a, Asked::Size { .. }))
            .collect();
        assert_eq!(sized, want, "{marks:?} at {}", t.code_size);
    }
}

#[test]
fn small_capitals_the_face_cannot_draw_are_scaled_by_the_host() {
    let _one = installed(true);
    let t = mono();
    carets(&document("Smith and", &[(0..5, builtin::SMALL_CAPS)]), &t);
    assert!(
        asked().contains(&Asked::Scaled {
            line: t.body_size,
            scale: t.small_caps,
        }),
        "{:?}",
        asked()
    );
}

#[test]
fn plain_text_asks_for_no_size_and_no_scale() {
    let _one = installed(true);
    carets(&document("plain text", &[]), &mono());
    assert!(
        asked()
            .iter()
            .all(|a| matches!(a, Asked::Spacing(s) if *s == 0.0)),
        "{:?}",
        asked()
    );
}

#[test]
fn with_no_fields_installed_marked_and_spaced_text_shapes_unspaced() {
    let _one = installed(false);
    let mut spaced = mono();
    spaced.body_spacing = TextSpacing {
        letter: 0.1,
        word: 0.5,
    };
    let marks = [(0..2, builtin::SMALL_CAPS), (3..5, builtin::SUPERSCRIPT)];
    let doc = document("ab cd", &marks);
    assert_eq!(carets(&doc, &spaced), carets(&doc, &mono()));
    assert!(asked().is_empty());
}
