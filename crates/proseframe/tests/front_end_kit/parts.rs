use std::rc::Rc;

use proseframe::engine::drawn::TextEnd;
use proseframe::extension::{BlockParts, Part, PartsBlock};

use super::typing::paragraph;
use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[(
    "a_paragraph_drawn_as_parts_is_walked_and_hit_as_one",
    a_paragraph_drawn_as_parts_is_walked_and_hit_as_one,
)];

const FIRST: &str = "the ferry left the pier before the tide turned ";
const SECOND: &str = "it waited for the cars";
const HEADER: f32 = 30.0;

struct Fixed(Vec<Part>);

impl BlockParts for Fixed {
    fn parts(&self, _: &PartsBlock<'_>) -> Vec<Part> {
        self.0.clone()
    }
}

pub fn a_paragraph_drawn_as_parts_is_walked_and_hit_as_one(d: &mut dyn Driver) {
    d.open(paragraph(&format!("{FIRST}{SECOND}")), SIZE);
    let cut = FIRST.chars().count();
    let at = 1 + cut;
    d.with_layout(|layout, _, _| {
        layout.set_block_parts(
            "turns",
            Rc::new(Fixed(vec![
                Part::at(0, HEADER),
                Part::at(cut, HEADER).with_key(7),
            ])),
        );
    });
    d.frame();
    let (starts, headers) = d.with_layout(|layout, _, _| {
        let laid = layout.block_layout(0).expect("laid out").clone();
        let starts: Vec<usize> = laid.fragments.iter().map(|f| f.char_range.start).collect();
        (starts, layout.headers_in(0.0..f32::MAX))
    });
    assert!(
        starts.contains(&cut),
        "the second part starts a row: {starts:?}"
    );
    let [_, second] = headers.as_slice() else {
        panic!("two header rooms: {headers:?}");
    };
    assert_eq!((second.key, second.position), (7, at));

    let (x, y) = d.caret_point(TextEnd::at(at));
    let line = 2.0 * (y - second.rect.bottom());
    assert!(line > 0.0, "the part's first row is just below its header");
    d.click((x + 1.0, second.rect.y + HEADER / 2.0), 1, false);
    assert_eq!(d.ends().1, TextEnd::at(at));

    d.caret_at(at - 1);
    assert_eq!(
        d.walk("right")[..3],
        [TextEnd::at(at - 1), TextEnd::at(at), TextEnd::at(at + 1)]
    );
    d.caret_at(at + 2);
    d.key("up");
    let head = d.ends().1;
    let (_, up) = d.caret_point(head);
    assert!(up < second.rect.y, "up is the row above the header: {up}");
}
