use proseframe::document::Feature;
use proseframe::model::{Mark, builtin, testing};
use proseframe::view::theme::Color;

use super::{Case, Driver, DriverExt, SIZE, ink};
use crate::view_common::pattern_colors::{MATCH, PatternColors};

pub(super) const CASES: &[(&str, Case)] = &[(
    "matches_take_the_extension_s_color_over_every_other_ink",
    matches_take_the_extension_s_color_over_every_other_ink,
)];

const CODE: Color = Color::rgb(0x00_80_00);

pub fn matches_take_the_extension_s_color_over_every_other_ink(d: &mut dyn Driver) {
    let mut doc = testing::fresh();
    doc.insert(1, "one two, one link, one code, two").unwrap();
    let link = Mark::with_attr(builtin::LINK, "href", "https://example.com");
    doc.set_mark(10..18, &link, true).unwrap();
    doc.set_mark(20..28, &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.take_changes();
    d.open(doc, SIZE);
    let mut theme = d.with_core(|core| core.theme());
    theme.code = CODE;
    d.set_theme(theme);
    d.add_feature(Feature::new("search").text_colors("search", PatternColors::new("one")));
    let inks = d.inks(0);
    let theme = d.with_layout(|layout, _, _| *layout.theme());
    let (text, link, code) = (theme.text, theme.marks().link, theme.marks().code);
    assert_eq!(code, CODE);
    let expected = [
        ("one", MATCH),
        (" two, ", text),
        ("one", MATCH),
        (" link", link),
        (", ", text),
        ("one", MATCH),
        (" code", code),
        (", two", text),
    ];
    assert_eq!(
        inks,
        expected
            .iter()
            .map(|(t, c)| ((*t).to_owned(), ink(*c)))
            .collect::<Vec<_>>()
    );
}
