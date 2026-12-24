use crate::egui::common;
use crate::egui::view_common::right_to_left;
use crate::support::paragraphs;

use egui::epaint::text::FontPriority;
use proseframe::egui::shaper::{EguiLine, EguiShaper};

use common::Driver;

use right_to_left::{HEBREW, MIXED, long_hebrew};

#[test]
fn the_widget_takes_right_to_left_text_with_accessibility_on() {
    let long = long_hebrew(30);
    let mut driver = Driver::with_accesskit(paragraphs(&[HEBREW, &long, MIXED]));
    driver.pass(vec![egui::Event::Text("שלום".to_owned())]);
    driver.pass(vec![egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    driver.pass(Vec::new());
    let tree = driver.tree.clone().expect("accesskit is on");
    let runs: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::TextRun)
        .collect();
    assert!(!runs.is_empty());
    for (_, run) in &runs {
        let value = run.value().unwrap_or_default();
        let positions = run.character_positions().unwrap_or_default();
        assert_eq!(positions.len(), value.chars().count(), "{value:?}");
        let hebrew = value.chars().any(|c| ('\u{5d0}'..='\u{5ea}').contains(&c));
        let latin = value.chars().any(|c| c.is_ascii_alphabetic());
        let direction = run.text_direction();
        assert!(!(hebrew && latin), "one direction per run: {value:?}");
        if hebrew {
            assert_eq!(
                direction,
                Some(egui::accesskit::TextDirection::RightToLeft),
                "{value:?}"
            );
        }
        if latin {
            assert_eq!(
                direction,
                Some(egui::accesskit::TextDirection::LeftToRight),
                "{value:?}"
            );
        }
    }
}

#[test]
fn a_long_hebrew_line_wraps_in_order_with_each_letter_its_own_width() {
    let faces = [FontPriority::Lowest, FontPriority::Highest].map(with_hebrew_and_arabic_faces);
    for shaper in [common::shaper(), shaper_of(&faces[0]), shaper_of(&faces[1])] {
        long_hebrew_wraps(&shaper);
    }
}

fn long_hebrew_wraps(shaper: &EguiShaper) {
    use proseframe::adapter::front_end::shaper::ShapeRequest;
    use proseframe::extension::shaper::{Shaper, StyledRun};

    let text = long_hebrew(12);
    let runs = [StyledRun::plain(text.len())];
    let wrap_width = 120.0;
    let shaped = shaper.shape(&ShapeRequest {
        text: &text,
        runs: &runs,
        font_size: 18.0,
        line_height: 31.5,
        bold: false,
        mono: false,
        ink: proseframe::view::theme::Color::rgb(0x11_11_11),
        marks: proseframe::view::theme::MarkColors::default(),
        wrap_width,
        scale: common::PIXELS_PER_POINT,
        direction: proseframe::model::TextDirection::Auto,
        no_break: &[],
    });
    let rows = &shaped.fragments;
    assert!(rows.len() > 2, "{rows:?}");
    assert_eq!(rows[0].byte_range.start, 0);
    assert_eq!(rows.last().map(|row| row.byte_range.end), Some(text.len()));
    for pair in rows.windows(2) {
        assert_eq!(pair[0].byte_range.end, pair[1].byte_range.start, "{rows:?}");
    }
    for row in rows {
        let row_text = &text[row.byte_range.clone()];
        let advances: Vec<(char, f32)> = row_text
            .chars()
            .zip(row.xs.windows(2))
            .map(|(c, pair)| (c, pair[1] - pair[0]))
            .collect();
        let inked: f32 = advances
            .iter()
            .filter(|(c, _)| *c != ' ')
            .map(|(_, advance)| advance)
            .sum();
        assert!(inked <= wrap_width, "{row_text:?} is {inked} wide");
        let narrowest_letter = advances
            .iter()
            .filter(|(c, _)| *c != ' ')
            .map(|(_, advance)| *advance)
            .fold(f32::INFINITY, f32::min);
        for (c, advance) in &advances {
            if *c == ' ' {
                assert!(
                    *advance < narrowest_letter,
                    "{row_text:?}: a space as wide as a letter, {advances:?}"
                );
            }
        }
    }
}

fn shaper_of(ctx: &egui::Context) -> EguiShaper {
    EguiShaper::new(ctx.clone(), common::typography())
}

fn with_hebrew_and_arabic_faces(priority: FontPriority) -> egui::Context {
    use egui::epaint::text::{FontInsert, InsertFontFamily};
    let ctx = common::context();
    let fonts = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../fixtures/fonts");
    for file in ["NotoNaskhArabic-Regular.ttf", "NotoSerifHebrew-Regular.ttf"] {
        let bytes = std::fs::read(fonts.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        ctx.add_font(FontInsert::new(
            file,
            egui::FontData::from_owned(bytes),
            proseframe::egui::fonts::FACES
                .iter()
                .map(|(family, _)| InsertFontFamily {
                    family: egui::FontFamily::Name((*family).into()),
                    priority: priority.clone(),
                })
                .collect(),
        ));
    }
    let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
    output.textures_delta.clear();
    ctx
}

fn advances(shaper: &dyn proseframe::extension::shaper::Shaper, text: &str) -> Vec<f32> {
    use proseframe::adapter::front_end::shaper::ShapeRequest;
    use proseframe::extension::shaper::StyledRun;
    let runs = [StyledRun::plain(text.len())];
    let shaped = shaper.shape(&ShapeRequest {
        text,
        runs: &runs,
        font_size: 18.0,
        line_height: 31.5,
        bold: false,
        mono: false,
        ink: proseframe::view::theme::Color::rgb(0x11_11_11),
        marks: proseframe::view::theme::MarkColors::default(),
        wrap_width: f32::MAX,
        scale: common::PIXELS_PER_POINT,
        direction: proseframe::model::TextDirection::Auto,
        no_break: &[],
    });
    assert_eq!(shaped.fragments.len(), 1, "{text:?}");
    shaped.fragments[0]
        .xs
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect()
}

#[test]
fn a_word_measures_the_same_after_pointed_or_dotted_letters_as_alone() {
    let ctx = with_hebrew_and_arabic_faces(FontPriority::Lowest);
    let shaper = shaper_of(&ctx);
    for (before, word) in [
        (
            "\u{5e9}\u{5b8}\u{5c1}\u{5dc}\u{5d5}\u{5b9}\u{5dd} ",
            "\u{5e2}\u{5d5}\u{5dc}\u{5dd}",
        ),
        (
            "\u{634}\u{643}\u{631}\u{627} \u{644}\u{627} ",
            "\u{628}\u{623}\u{633}",
        ),
        (
            "\u{645}\u{631}\u{62d}\u{628}\u{627} ",
            "\u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}",
        ),
        ("abc (", "\u{5e9}\u{5dc}\u{5d5}\u{5dd}"),
    ] {
        let alone = advances(&shaper, word);
        let line = advances(&shaper, &format!("{before}{word}"));
        let after = &line[before.chars().count()..];
        assert_eq!(after.len(), alone.len());
        for (k, (a, b)) in alone.iter().zip(after).enumerate() {
            assert!(
                (a - b).abs() <= 1.0 && *a > 0.0,
                "{word:?} after {before:?}: letter {k} is {b}, alone {a}: {after:?} vs {alone:?}"
            );
        }
    }
    let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
    output.textures_delta.clear();
}

fn drawn(shaper: &EguiShaper, text: &str) -> Vec<(char, char)> {
    use proseframe::adapter::front_end::shaper::{GlyphIndex, ShapeRequest, ShapedLineData};
    use proseframe::extension::shaper::{Shaper, StyledRun};

    let runs = [StyledRun::plain(text.len())];
    let shaped = shaper.shape(&ShapeRequest {
        text,
        runs: &runs,
        font_size: 18.0,
        line_height: 31.5,
        bold: false,
        mono: false,
        ink: proseframe::view::theme::Color::rgb(0x11_11_11),
        marks: proseframe::view::theme::MarkColors::default(),
        wrap_width: f32::MAX,
        scale: common::PIXELS_PER_POINT,
        direction: proseframe::model::TextDirection::Auto,
        no_break: &[],
    });
    let line = shaped.paint[0]
        .line
        .downcast::<EguiLine>()
        .expect("egui's own line");
    line.galley.rows[0]
        .row
        .glyphs
        .iter()
        .enumerate()
        .filter_map(|(glyph, drawn)| {
            let at = line.glyph(GlyphIndex { run: 0, glyph })?.byte_index;
            Some((text.get(at..)?.chars().next()?, drawn.chr))
        })
        .collect()
}

#[test]
fn a_bracket_between_right_to_left_words_is_drawn_facing_them() {
    for ctx in [FontPriority::Lowest, FontPriority::Highest].map(with_hebrew_and_arabic_faces) {
        let shaper = shaper_of(&ctx);
        for (text, turned) in [
            (
                "\u{5e9}\u{5dc}\u{5d5}\u{5dd} (\u{5e2}\u{5d5}\u{5dc}\u{5dd}) \u{5d8}\u{5d5}\u{5d1}",
                true,
            ),
            (
                "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{ab}\u{5e2}\u{5d5}\u{5dc}\u{5dd}\u{bb} \u{5d8}\u{5d5}\u{5d1}",
                true,
            ),
            ("one (two) \u{5e9}\u{5dc}\u{5d5}\u{5dd}", false),
        ] {
            let pairs = drawn(&shaper, text);
            assert_eq!(pairs.len(), text.chars().count(), "{text:?}: {pairs:?}");
            for (written, drawn) in pairs {
                let faces_back = match written {
                    '(' => ')',
                    ')' => '(',
                    '\u{ab}' => '\u{bb}',
                    '\u{bb}' => '\u{ab}',
                    other => other,
                };
                let expected = if turned { faces_back } else { written };
                assert_eq!(drawn, expected, "{text:?}");
            }
        }
    }
}
