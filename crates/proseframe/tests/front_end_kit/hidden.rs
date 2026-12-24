use std::rc::Rc;

use proseframe::engine::drawn::TextEnd;
use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder, PlaceholderBreaks};
use proseframe::model::Contents;

use super::typing::paragraph;
use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "hidden_text_takes_no_room_and_a_placeholder_holds_its_own",
        hidden_text_takes_no_room_and_a_placeholder_holds_its_own,
    ),
    (
        "a_line_breaks_before_a_placeholders_room_that_says_so",
        a_line_breaks_before_a_placeholders_room_that_says_so,
    ),
];

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

pub fn hidden_text_takes_no_room_and_a_placeholder_holds_its_own(d: &mut dyn Driver) {
    d.open(paragraph("so um we went"), SIZE);
    let x = |d: &mut dyn Driver, pos: usize| d.caret_point(TextEnd::at(pos)).0;
    d.with_editor(|e| e.set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(4..7)]))));
    d.frame();
    assert_eq!(x(d, 4), x(d, 7), "the hidden characters take no width");
    assert!(x(d, 3) < x(d, 4) && x(d, 7) < x(d, 8));

    d.with_editor(|e| {
        e.set_hidden_text(
            "um",
            Rc::new(Fixed(vec![
                HiddenRange::omitted(4..7).with_placeholder(Placeholder::inline(30.0, "uh")),
            ])),
        );
    });
    d.frame();
    let placeholders = d.with_layout(|layout, _, _| layout.placeholders_in(0.0..f32::MAX));
    let [placeholder] = placeholders.as_slice() else {
        panic!("one placeholder: {placeholders:?}");
    };
    assert_eq!(placeholder.placeholder.label, "uh");
    assert!(
        placeholder.rect.width > 0.0,
        "its room: {:?}",
        placeholder.rect
    );
    assert!(
        (x(d, 7) - placeholder.rect.right()).abs() <= 0.5,
        "the text after it starts where its room ends: {} against {:?}",
        x(d, 7),
        placeholder.rect
    );
}

pub fn a_line_breaks_before_a_placeholders_room_that_says_so(d: &mut dyn Driver) {
    const ROOM: f32 = 30.0;
    d.open(paragraph("the hoses. Okay then"), SIZE);
    let (stop, okay, then) = (TextEnd::at(10), 12, 17);
    for breaks in [PlaceholderBreaks::Before, PlaceholderBreaks::Neither] {
        let room = Placeholder::inline(ROOM, "gap").with_breaks(breaks);
        d.with_editor(|e| {
            let hidden = HiddenRange::omitted(11..12).with_placeholder(room);
            e.set_hidden_text("gap", Rc::new(Fixed(vec![hidden])));
        });
        d.resize(SIZE);
        d.frame();
        let whole = d.caret_point(TextEnd::at(then)).0;
        let margins = SIZE.0 - d.with_layout(|layout, _, _| layout.width());
        d.resize((whole - 5.0 + margins, SIZE.1));
        d.frame();
        let (first, stop) = (d.caret_point(TextEnd::at(1)), d.caret_point(stop));
        let okay = d.caret_point(TextEnd::at(okay));
        let stays = breaks == PlaceholderBreaks::Before;
        assert_eq!(
            stop.1 == first.1,
            stays,
            "{breaks:?}: the word before the room"
        );
        assert!(okay.1 > first.1, "{breaks:?}: the word after it");
        assert_eq!(
            (okay.0 - ROOM).abs() <= 5.0,
            stays,
            "{breaks:?}: a room that starts a row keeps its width: {okay:?}"
        );
    }
}
