use crate::common;

use common::{layout_for, shaper, typography};
use proseframe::extension::{ColoredRange, TextBlock, TextColors};
use proseframe::model::{Mark, builtin, testing};
use proseframe::view::theme::Color;
use proseframe_cosmic::shaper::{CosmicLine, cosmic_color};

const MATCH: Color = Color::rgb(0xd0_20_40);

struct PatternColors(&'static str);

impl TextColors for PatternColors {
    fn colors(&self, block: &TextBlock<'_>) -> Vec<ColoredRange> {
        let text: Vec<char> = block.text.chars().collect();
        let word: Vec<char> = self.0.chars().collect();
        (0..text.len())
            .filter(|&i| text[i..].starts_with(&word))
            .map(|i| ColoredRange::new(i..i + word.len(), MATCH))
            .collect()
    }
}

#[test]
fn matches_are_rasterized_in_the_extension_s_color() {
    let mut doc = testing::fresh();
    doc.insert(1, "one two, one link, two").unwrap();
    let link = Mark::with_attr(builtin::LINK, "href", "https://example.com");
    doc.set_mark(10..18, &link, true).unwrap();
    doc.take_changes();
    let shaper = shaper();
    let mut layout = layout_for(&doc, 700.0, typography(&shaper));
    layout.set_text_colors("search", std::rc::Rc::new(PatternColors("one")));
    layout.layout_all(&doc, &shaper);
    let theme = *layout.theme();
    let block = layout.block_layout(0).expect("laid out");

    let mut inks: Vec<(char, cosmic_text::Color)> = Vec::new();
    for paint in &block.paint {
        let line = paint
            .line
            .downcast::<CosmicLine>()
            .expect("cosmic's own line");
        for row in &line.rows {
            for (glyph, color) in row.glyphs.iter().zip(&row.colors) {
                let byte = paint.start_byte + glyph.start;
                let ch = block.text[byte..].chars().next().unwrap();
                inks.push((ch, *color));
            }
        }
    }
    let expected_ink = |i: usize| match i {
        0..3 | 9..12 => MATCH,
        12..17 => theme.link,
        _ => theme.text,
    };
    assert_eq!(inks.len(), block.text.chars().count());
    for (i, ((ch, ink), want)) in inks.iter().zip((0..).map(expected_ink)).enumerate() {
        assert_eq!(*ink, cosmic_color(want), "character {i} {ch:?}");
    }
}
