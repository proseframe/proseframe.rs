use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proseframe::document::Feature;
use proseframe::engine::drawn::TextEnd;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::extension::{Canvas, Extension, Layer, Slot};
use proseframe::model::{BlockType, Contents, Document, testing};

use super::{Case, Driver, DriverExt};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "a_change_of_what_is_hidden_moves_the_text_until_the_clock_ends_the_motion",
        a_change_of_what_is_hidden_moves_the_text_until_the_clock_ends_the_motion,
    ),
    (
        "a_key_or_the_wheel_finishes_the_motion_and_a_pointer_move_does_not",
        a_key_or_the_wheel_finishes_the_motion_and_a_pointer_move_does_not,
    ),
    (
        "reduced_motion_snaps_to_the_new_page",
        reduced_motion_snaps_to_the_new_page,
    ),
    (
        "a_host_s_edit_moves_the_text_when_asked_and_snaps_when_not",
        a_host_s_edit_moves_the_text_when_asked_and_snaps_when_not,
    ),
    (
        "an_extension_painting_over_the_text_reads_the_moment_while_it_moves",
        an_extension_painting_over_the_text_reads_the_moment_while_it_moves,
    ),
];

const SIZE: (f32, f32) = (420.0, 600.0);
const FILLERS: [&str; 2] = ["um ", "uh "];

struct Switch {
    on: Rc<Cell<bool>>,
    ranges: Vec<HiddenRange>,
}

impl HiddenText for Switch {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            self.ranges.clone()
        } else {
            Vec::new()
        }
    }
}

fn spoken() -> Document {
    let mut doc = testing::fresh();
    for (i, text) in [
        "so um we went down to the river on uh saturday early and it was cold",
        "a paragraph that folds away",
        "the mist sat on the water until almost ten",
    ]
    .iter()
    .enumerate()
    {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    testing::without_history(&mut doc)
}

fn open(d: &mut dyn Driver, reduced_motion: bool) -> Rc<Cell<bool>> {
    let doc = spoken();
    let text = doc.block_text(0).unwrap();
    let mut ranges: Vec<HiddenRange> = FILLERS
        .iter()
        .map(|word| {
            let at = 1 + text.find(word).unwrap();
            HiddenRange::omitted(at..at + word.len())
        })
        .collect();
    let blocks: Vec<_> = doc.blocks().collect();
    ranges.push(HiddenRange::folded(
        blocks[0].range.end..blocks[1].range.end,
    ));
    d.open(doc, SIZE);
    d.animate(reduced_motion);
    let on = Rc::new(Cell::new(false));
    let switch = Rc::new(Switch {
        on: on.clone(),
        ranges,
    });
    d.with_editor(|e| e.set_hidden_text("switch", switch));
    d.frame();
    on
}

fn switch(d: &mut dyn Driver, on: &Cell<bool>, hide: bool) {
    on.set(hide);
    d.with_editor(|e| e.rehide());
    d.frame();
}

fn moving(d: &mut dyn Driver) -> bool {
    d.with_core(|core| core.reflow().is_moving())
}

fn run_to_the_end(d: &mut dyn Driver) {
    let total = d.with_core(|core| {
        let length = core.reflow().length().expect("a motion runs");
        u64::try_from(length.as_millis()).unwrap() + 1
    });
    for _ in 0..4 {
        d.advance_clock(total / 5);
        d.frame();
        assert!(moving(d), "still on its way");
    }
    d.advance_clock(total);
    d.frame();
    assert!(!moving(d), "the clock ended the motion");
    assert!(d.with_core(|core| core.reflow().moment().is_none()));
}

fn shows_the_fillers(d: &mut dyn Driver) -> bool {
    d.frame();
    let um = 1 + spoken().block_text(0).unwrap().find(FILLERS[0]).unwrap();
    let x = |d: &mut dyn Driver, pos: usize| d.caret_point(TextEnd::at(pos)).0;
    x(d, um) < x(d, um + FILLERS[0].len())
}

pub fn a_change_of_what_is_hidden_moves_the_text_until_the_clock_ends_the_motion(
    d: &mut dyn Driver,
) {
    let on = open(d, false);
    assert!(!moving(d), "nothing moves at rest");
    for hide in [true, false] {
        switch(d, &on, hide);
        assert!(moving(d), "the change started a motion");
        run_to_the_end(d);
        assert_eq!(shows_the_fillers(d), !hide);
    }
}

pub fn a_key_or_the_wheel_finishes_the_motion_and_a_pointer_move_does_not(d: &mut dyn Driver) {
    let on = open(d, false);
    switch(d, &on, true);
    assert!(moving(d), "the change started a motion");
    d.key("right");
    assert!(!moving(d), "the key finished it");

    d.advance_clock(10_000);
    switch(d, &on, false);
    assert!(moving(d));
    d.hover((40.0, 40.0));
    assert!(moving(d), "a move is not input that finishes it");
    d.wheel((40.0, 40.0), 5.0);
    assert!(!moving(d), "the wheel finished it");
}

pub fn reduced_motion_snaps_to_the_new_page(d: &mut dyn Driver) {
    let on = open(d, true);
    switch(d, &on, true);
    assert!(!moving(d));
    assert!(!shows_the_fillers(d), "the new page at once");
}

fn split_the_first_paragraph(doc: &mut Document) {
    let at = 1 + doc.block_text(0).unwrap().find("saturday").unwrap();
    doc.split_block(at, BlockType::Paragraph).unwrap();
}

fn add_a_paragraph(doc: &mut Document) {
    doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
    doc.insert(doc.len(), "more").unwrap();
}

pub fn a_host_s_edit_moves_the_text_when_asked_and_snaps_when_not(d: &mut dyn Driver) {
    open(d, false);
    d.animate_next_edit();
    d.with_editor(|e| split_the_first_paragraph(e.document_mut()));
    d.frame();
    assert!(moving(d), "the edit started a motion");
    run_to_the_end(d);
    assert_eq!(d.laid_out(1), "saturday early and it was cold");

    d.with_editor(|e| add_a_paragraph(e.document_mut()));
    d.frame();
    assert!(!moving(d), "an edit nobody asked to animate snaps");
    assert_eq!(d.laid_out(4), "more");
}

struct Moment(Rc<RefCell<Vec<bool>>>);

impl Extension for Moment {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::AboveText.into()]
    }

    fn paint(&mut self, _: Slot, canvas: &mut Canvas<'_>) {
        self.0.borrow_mut().push(canvas.reflow().is_some());
    }
}

pub fn an_extension_painting_over_the_text_reads_the_moment_while_it_moves(d: &mut dyn Driver) {
    let on = open(d, false);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let probe = seen.clone();
    d.add_feature(Feature::new("moment").extension(move || Moment(probe.clone())));
    d.frame();
    assert_eq!(seen.borrow().last(), Some(&false), "no moment at rest");

    switch(d, &on, true);
    seen.borrow_mut().clear();
    d.frame();
    assert!(moving(d));
    assert_eq!(
        seen.borrow().last(),
        Some(&true),
        "the moment, while moving"
    );

    run_to_the_end(d);
    assert_eq!(seen.borrow().last(), Some(&false), "and none once it ended");
}
