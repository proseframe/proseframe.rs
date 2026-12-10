use std::rc::Rc;

use proseframe::engine::drawn::TextEnd;
use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder};
use proseframe::model::Contents;

use super::typing::paragraph;
use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[(
    "hidden_text_takes_no_room_and_a_placeholder_holds_its_own",
    hidden_text_takes_no_room_and_a_placeholder_holds_its_own,
)];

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
