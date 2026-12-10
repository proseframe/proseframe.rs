use crate::common;

use common::shaper;
use proseframe::adapter::front_end::paint::Step;
use proseframe::document::Feature;
use proseframe::model::{Mark, MarkSpec, Schema, builtin, testing};
use proseframe::view::look::{Ink, Look, Shadow};
use proseframe::view::theme::{Color, Theme};
use proseframe::view::typography::{LineStyle, TextCase};
use proseframe_cosmic::render::Surface;
#[cfg(feature = "skip-ink")]
use tiny_skia::Pixmap;

const SIZE: (f32, f32) = (700.0, 120.0);
const LINE: Color = Color::rgb(0xff0000);

fn surface(text: &str, mark: Option<&Mark>, skip_ink: bool, text_ink: Color) -> Surface {
    let mut doc = testing::fresh();
    doc.insert(1, text).unwrap();
    if let Some(mark) = mark {
        doc.set_mark(1..1 + text.chars().count(), mark, true)
            .unwrap();
    }
    doc.take_changes();
    let mut shaper = shaper();
    shaper.typography.decoration.skip_ink = skip_ink;
    shaper.typography.decoration.thickness = 2.0;
    let mut theme = Theme::light();
    theme.text = text_ink;
    theme.decoration = LINE;
    Surface::new(doc, shaper, theme, SIZE)
}

#[cfg(feature = "skip-ink")]
fn is_line(pixmap: &Pixmap, x: u32, y: u32) -> bool {
    pixmap
        .pixel(x, y)
        .is_some_and(|p| p.red() > 200 && p.green() < 90 && p.blue() < 90)
}

#[cfg(feature = "skip-ink")]
fn is_ink(pixmap: &Pixmap, x: u32, y: u32) -> bool {
    pixmap
        .pixel(x, y)
        .is_some_and(|p| p.red() < 200 || p.green() < 200)
}

#[cfg(feature = "skip-ink")]
fn line_rows(pixmap: &Pixmap) -> Vec<u32> {
    (0..pixmap.height())
        .filter(|&y| {
            (0..pixmap.width())
                .filter(|&x| is_line(pixmap, x, y))
                .count()
                > 20
        })
        .collect()
}

#[cfg(feature = "skip-ink")]
fn ink_columns(pixmap: &Pixmap, rows: &[u32]) -> Vec<u32> {
    (0..pixmap.width())
        .filter(|&x| rows.iter().any(|&y| is_ink(pixmap, x, y)))
        .collect()
}

#[cfg(feature = "skip-ink")]
fn line_columns(pixmap: &Pixmap, rows: &[u32]) -> Vec<u32> {
    (0..pixmap.width())
        .filter(|&x| rows.iter().any(|&y| is_line(pixmap, x, y)))
        .collect()
}

#[cfg(feature = "skip-ink")]
const DESCENDERS: &str = "jumpy gypsy quag, a long run on";

#[cfg(feature = "skip-ink")]
#[test]
fn an_underline_that_skips_ink_breaks_where_a_descender_crosses_it_and_nowhere_else() {
    let underline = Mark::flag(builtin::UNDERLINE);
    let alone = surface(DESCENDERS, Some(&underline), true, Color::rgb(0xffffff)).render();
    let rows = line_rows(&alone);
    assert!(!rows.is_empty(), "the underline is drawn");
    let lined = line_columns(&alone, &rows);
    let (first, last) = (lined[0], *lined.last().unwrap());

    let text = surface(DESCENDERS, None, false, Color::rgb(0x000000)).render();
    let inked = ink_columns(&text, &rows);
    assert!(
        !inked.is_empty(),
        "the descenders cross the underline's band"
    );

    let scale = alone.height() as f32 / SIZE.1;
    let clear = (2.0 * 1.5 * 2.0 * scale).ceil() as u32 + 2;
    for x in first..=last {
        let under_ink = inked.contains(&x);
        let near_ink = inked.iter().any(|&i| i.abs_diff(x) <= clear);
        let drawn = lined.contains(&x);
        assert!(
            !(under_ink && drawn),
            "column {x}: the underline runs through a descender"
        );
        assert!(
            near_ink || drawn,
            "column {x}: the underline breaks where no descender is"
        );
    }

    let whole = surface(DESCENDERS, Some(&underline), false, Color::rgb(0xffffff)).render();
    let unbroken = line_columns(&whole, &rows);
    assert!(
        inked.iter().any(|x| unbroken.contains(x)),
        "without skip-ink the line crosses the descenders"
    );
    assert_eq!(
        unbroken.len() as u32,
        unbroken[unbroken.len() - 1] - unbroken[0] + 1
    );
}

#[test]
fn an_underline_with_no_descender_to_skip_is_drawn_whole() {
    let underline = Mark::flag(builtin::UNDERLINE);
    let skipping = surface(
        "ocean wave and moon",
        Some(&underline),
        true,
        Color::rgb(0xffffff),
    )
    .render();
    let whole = surface(
        "ocean wave and moon",
        Some(&underline),
        false,
        Color::rgb(0xffffff),
    )
    .render();
    assert!(skipping.data() == whole.data());
}

#[test]
fn the_page_wide_underline_and_strikethrough_take_their_styles() {
    let mut doc = testing::fresh();
    doc.insert(1, "under\nstruck").unwrap();
    doc.set_mark(1..6, &Mark::flag(builtin::UNDERLINE), true)
        .unwrap();
    doc.set_mark(7..13, &Mark::flag(builtin::STRIKETHROUGH), true)
        .unwrap();
    doc.take_changes();
    let mut shaper = shaper();
    shaper.typography.decoration.underline_style = LineStyle::Wavy;
    shaper.typography.decoration.strikethrough_style = LineStyle::Double;
    let mut surface = Surface::new(doc, shaper, Theme::light(), SIZE);
    let prepared = surface.prepare();
    let block = surface.layout.block_layout(0).unwrap();
    let rules: Vec<_> = block.decorations.iter().collect();
    let struck: Vec<_> = rules.iter().filter(|d| d.row == 1).collect();
    assert_eq!(struck.len(), 2, "a double strikethrough is two lines");
    let waves = prepared
        .steps
        .iter()
        .filter(
            |s| matches!(s, Step::Polyline { color, .. } if *color == Theme::light().decoration),
        )
        .count();
    assert_eq!(waves, 1, "the underline is one wave");
}

#[test]
fn a_shadow_is_painted_in_its_ink_beside_its_run_at_its_offset() {
    let shade = Color::rgb(0x00c000);
    let look = Look::drawn().with_shadow(Shadow::new(Ink::color(shade)).offset(0.0, 12.0));
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("shade")).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "plain words, shaded words").unwrap();
    doc.set_mark(14..26, &Mark::flag("shade"), true).unwrap();
    doc.take_changes();
    let mut surface = Surface::new(doc, shaper(), Theme::light(), SIZE);
    surface.add_feature(Feature::new("shade").mark(MarkSpec::flag("shade"), look));
    let pixmap = surface.render();
    let green = |x: u32, y: u32| {
        pixmap
            .pixel(x, y)
            .is_some_and(|p| p.green() > 120 && p.red() < 90 && p.blue() < 90)
    };
    let black = |x: u32, y: u32| {
        pixmap
            .pixel(x, y)
            .is_some_and(|p| p.green() < 60 && p.red() < 60)
    };
    let columns = |hit: &dyn Fn(u32, u32) -> bool| {
        let xs: Vec<u32> = (0..pixmap.width())
            .filter(|&x| (0..pixmap.height()).any(|y| hit(x, y)))
            .collect();
        (xs[0], *xs.last().unwrap())
    };
    let rows = |hit: &dyn Fn(u32, u32) -> bool| {
        let ys: Vec<u32> = (0..pixmap.height())
            .filter(|&y| (0..pixmap.width()).any(|x| hit(x, y)))
            .collect();
        (ys[0], *ys.last().unwrap())
    };
    let (text_left, text_right) = columns(&black);
    let (shadow_left, shadow_right) = columns(&green);
    let scale = pixmap.height() as f32 / SIZE.1;
    assert!(
        shadow_left > text_left + ((text_right - text_left) / 3),
        "only the marked run casts it"
    );
    assert!(shadow_right.abs_diff(text_right) <= 1);
    let (text_top, _) = rows(&black);
    let (shadow_top, _) = rows(&green);
    let drop = (shadow_top as f32 - text_top as f32) / scale;
    assert!((drop - 12.0).abs() <= 1.5, "dropped {drop}");
}

#[test]
fn a_shadow_falls_under_its_own_glyphs_after_letters_drawn_in_capitals_of_another_length() {
    let shaded = |typed: &str, case: TextCase| -> Vec<u32> {
        let look = Look::drawn().with_shadow(Shadow::new(Ink::color(Color::rgb(0x00c000))));
        let mut schema = Schema::builtin();
        schema.add_mark(MarkSpec::flag("shade")).unwrap();
        let mut doc = testing::fresh_with_schema(schema);
        doc.insert(1, typed).unwrap();
        let from = 1 + typed.chars().position(|c| c == 's' || c == 'S').unwrap();
        doc.set_mark(from..1 + typed.chars().count(), &Mark::flag("shade"), true)
            .unwrap();
        doc.take_changes();
        let mut shaper = shaper();
        shaper.typography.body_case = case;
        let mut surface = Surface::new(doc, shaper, Theme::light(), SIZE);
        surface.add_feature(Feature::new("shade").mark(MarkSpec::flag("shade"), look));
        let pixmap = surface.render();
        (0..pixmap.width())
            .filter(|&x| {
                (0..pixmap.height()).any(|y| {
                    pixmap
                        .pixel(x, y)
                        .is_some_and(|p| p.green() > 120 && p.red() < 90 && p.blue() < 90)
                })
            })
            .collect()
    };
    let capitals = shaded("ﬁﬁ ŉ plain, shaded words", TextCase::Upper);
    assert!(!capitals.is_empty());
    assert_eq!(
        capitals,
        shaded("FIFI ʼN PLAIN, SHADED WORDS", TextCase::None)
    );
}
