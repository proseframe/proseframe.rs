use std::rc::Rc;

use proseframe::engine::Selection;
use proseframe::engine::drawn::{DrawnPreview, DrawnRun, DrawnText, TextEnd};
use proseframe::model::{Contents, Document, Mark};
use proseframe::view::theme::Color;

use super::{Case, Driver, DriverExt, SIZE, ink};
use crate::drawn_common::{Brackets, DRAWN, EmptySlots, GROUP, LEN, P, document, document_with};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "the_caret_crosses_a_drawn_run_in_one_press",
        the_caret_crosses_a_drawn_run_in_one_press,
    ),
    (
        "a_click_in_a_drawn_run_lands_at_its_nearer_edge",
        a_click_in_a_drawn_run_lands_at_its_nearer_edge,
    ),
    (
        "a_drawn_run_wraps_at_its_own_spaces_like_stored_text",
        a_drawn_run_wraps_at_its_own_spaces_like_stored_text,
    ),
    (
        "a_drawn_run_is_drawn_in_its_marks_and_color",
        a_drawn_run_is_drawn_in_its_marks_and_color,
    ),
    (
        "the_caret_walks_a_text_run_a_character_at_a_time",
        the_caret_walks_a_text_run_a_character_at_a_time,
    ),
    (
        "a_click_lands_at_the_character_and_a_drag_selects_through_a_run",
        a_click_lands_at_the_character_and_a_drag_selects_through_a_run,
    ),
    (
        "the_candidate_window_is_where_the_caret_is_drawn_beside_or_among_drawn_text",
        the_candidate_window_is_where_the_caret_is_drawn_beside_or_among_drawn_text,
    ),
    (
        "a_preview_is_laid_out_at_its_place_in_its_color_and_replaced",
        a_preview_is_laid_out_at_its_place_in_its_color_and_replaced,
    ),
];

fn open_drawn(d: &mut dyn Driver, doc: Document, slots: &EmptySlots) {
    d.open(doc, SIZE);
    d.with_editor(|e| e.set_drawn_text("slots", slots.rc()));
    d.frame();
}

fn x(d: &mut dyn Driver, end: TextEnd) -> f32 {
    d.caret_point(end).0
}

pub fn the_caret_crosses_a_drawn_run_in_one_press(d: &mut dyn Driver) {
    d.open(document(), SIZE);
    d.caret_at(10);
    let plain: Vec<usize> = d.walk("right").iter().map(|e| e.pos).collect();
    assert_eq!(plain, vec![10, 11, 13, 14, 16, 17]);

    open_drawn(d, document(), &EmptySlots::new());
    d.caret_at(10);
    let want = vec![
        TextEnd::at(10),
        TextEnd::at(11),
        TextEnd::at(P),
        TextEnd::new(P, LEN),
        TextEnd::at(14),
        TextEnd::at(16),
        TextEnd::at(17),
    ];
    assert_eq!(
        d.walk("right"),
        want,
        "the run's two edges are the slot's two stops"
    );
    let mut back = want.clone();
    back.reverse();
    assert_eq!(
        d.walk("left")[..back.len()],
        back[..],
        "and back the same way"
    );

    d.caret_at(P);
    d.key("shift-right");
    assert_eq!(d.ends(), (TextEnd::at(P), TextEnd::new(P, LEN)));
    d.key("left");
    assert_eq!(d.ends(), (TextEnd::at(P), TextEnd::at(P)));
    d.key("shift-right");
    d.key("right");
    assert_eq!(d.ends(), (TextEnd::new(P, LEN), TextEnd::new(P, LEN)));
}

pub fn a_click_in_a_drawn_run_lands_at_its_nearer_edge(d: &mut dyn Driver) {
    open_drawn(d, document(), &EmptySlots::new());
    let (start, y) = d.caret_point(TextEnd::at(P));
    let end = x(d, TextEnd::new(P, LEN));
    assert!(end > start, "the run takes its width: {start}..{end}");
    let at = |share: f32| (start + (end - start) * share, y);
    for share in [0.2, 0.45] {
        d.click(at(share), 1, false);
        assert_eq!(d.ends(), (TextEnd::at(P), TextEnd::at(P)), "{share}");
    }
    for share in [0.55, 0.95] {
        d.click(at(share), 1, false);
        assert_eq!(
            d.ends(),
            (TextEnd::new(P, LEN), TextEnd::new(P, LEN)),
            "{share}"
        );
    }
    let full_stop = (x(d, TextEnd::at(16)) + 3.0 * x(d, TextEnd::at(17))) / 4.0;
    d.click((full_stop, y), 1, false);
    assert_eq!(d.ends().1, TextEnd::at(17));
    let space = x(d, TextEnd::at(3)) + 1.0;
    d.click((space, y), 1, false);
    assert_eq!(d.ends().1, TextEnd::at(3));
    d.click(at(0.75), 1, true);
    assert_eq!(d.ends(), (TextEnd::at(3), TextEnd::new(P, LEN)));
    d.click(at(0.9), 1, false);
    d.click((full_stop, y), 1, true);
    assert_eq!(d.ends(), (TextEnd::new(P, LEN), TextEnd::at(17)));
}

pub fn a_drawn_run_wraps_at_its_own_spaces_like_stored_text(d: &mut dyn Driver) {
    let text = "Desmond and Matthews and Ortiz 2016";
    let mut laid_out = |slot: &str, drawn: bool| {
        let slots = EmptySlots::new();
        *slots.text.borrow_mut() = text.to_owned();
        d.open(
            document_with("As shown in the study ", slot, "."),
            (240.0, 400.0),
        );
        d.with_layout(|layout, _, _| layout.set_inline_view(GROUP, Rc::new(Brackets(10.0))));
        if drawn {
            d.with_editor(|e| e.set_drawn_text("slots", slots.rc()));
        }
        d.frame();
        d.with_layout(|layout, _, _| layout.block_layout(0).unwrap().clone())
    };
    let drawn = laid_out("", true);
    let stored = laid_out(text, false);
    assert_eq!(
        drawn.text, stored.text,
        "the laid-out text is the stored text"
    );
    assert_eq!(drawn.fragments, stored.fragments, "row for row, x for x");
    let inside: Vec<usize> = drawn
        .fragments
        .iter()
        .map(|f| drawn.block_offset(f.char_range.start).1)
        .filter(|&inner| inner > 0 && inner < text.len())
        .collect();
    assert!(
        !inside.is_empty(),
        "a row starts inside the run: {:?}",
        drawn.fragments
    );
    for inner in inside {
        assert_eq!(
            text.as_bytes()[inner - 1],
            b' ',
            "a row starts after a space"
        );
    }
}

pub fn a_drawn_run_is_drawn_in_its_marks_and_color(d: &mut dyn Driver) {
    let slots = EmptySlots::new();
    let amber = Color::rgb(0xCC801A);
    slots.color.set(Some(amber.to_rgba()));
    open_drawn(d, document(), &slots);
    let text = d.with_layout(|layout, _, _| ink(layout.theme().text));
    assert_eq!(
        d.inks(0),
        vec![
            ("As shown ".to_owned(), text),
            (DRAWN.to_owned(), ink(amber)),
            (".".to_owned(), text),
        ],
        "the run's characters in its color, the text around it in the theme's"
    );

    #[derive(Debug)]
    struct Bold;
    impl DrawnText for Bold {
        fn runs(&self, _: &Contents) -> Vec<DrawnRun> {
            vec![DrawnRun::new(P, "bold").with_marks([Mark::flag("bold")])]
        }
    }
    d.open(document(), SIZE);
    d.with_editor(|e| e.set_drawn_text("bold", Rc::new(Bold)));
    d.frame();
    let bold = d.with_layout(|layout, _, _| {
        let block = layout.block_layout(0).unwrap();
        let mut byte = 0;
        let mut bold = Vec::new();
        for run in &block.runs {
            if run.bold {
                bold.push(block.text[byte..byte + run.len].to_owned());
            }
            byte += run.len;
        }
        bold
    });
    assert_eq!(bold, vec!["bold".to_owned()]);
}

pub fn the_caret_walks_a_text_run_a_character_at_a_time(d: &mut dyn Driver) {
    open_drawn(d, document(), &EmptySlots::text());
    d.caret_at(10);
    let mut want = vec![TextEnd::at(10), TextEnd::at(11)];
    want.extend((0..=LEN).map(|inner| TextEnd::new(P, inner)));
    want.extend([TextEnd::at(14), TextEnd::at(16), TextEnd::at(17)]);
    assert_eq!(
        d.walk("right"),
        want,
        "every character of the run is a stop"
    );
    let mut back = want.clone();
    back.reverse();
    assert_eq!(
        d.walk("left")[..back.len()],
        back[..],
        "and back the same way"
    );
    d.with_editor(|e| {
        e.set_selection(Selection::ends(TextEnd::new(P, 3), TextEnd::new(P, 3)))
            .unwrap()
    });
    d.key("shift-right");
    assert_eq!(d.ends(), (TextEnd::new(P, 3), TextEnd::new(P, 4)));
}

pub fn a_click_lands_at_the_character_and_a_drag_selects_through_a_run(d: &mut dyn Driver) {
    open_drawn(d, document(), &EmptySlots::text());
    for k in [0, 1, 5, 7, 11, LEN] {
        let at = d.caret_point(TextEnd::new(P, k));
        if k < LEN {
            d.click((at.0 + 1.0, at.1), 1, false);
            assert_eq!(d.ends(), (TextEnd::new(P, k), TextEnd::new(P, k)), "{k}");
        }
        if k > 0 {
            d.click((at.0 - 1.0, at.1), 1, false);
            assert_eq!(d.ends().1, TextEnd::new(P, k), "{k}, from the left");
        }
    }

    let from = d.caret_point(TextEnd::new(P, 2));
    d.press(from);
    let mid = d.caret_point(TextEnd::new(P, 9));
    d.move_held(mid);
    assert_eq!(d.ends(), (TextEnd::new(P, 2), TextEnd::new(P, 9)));
    let past = d.caret_point(TextEnd::at(17));
    d.move_held(past);
    assert_eq!(d.ends(), (TextEnd::new(P, 2), TextEnd::at(17)));
    let before = d.caret_point(TextEnd::at(3));
    d.move_held(before);
    assert_eq!(d.ends(), (TextEnd::new(P, 2), TextEnd::at(3)));
    d.release(before);
    assert_eq!(d.ends(), (TextEnd::new(P, 2), TextEnd::at(3)));

    d.caret_at(3);
    let into = d.caret_point(TextEnd::new(P, 4));
    d.click(into, 1, true);
    assert_eq!(d.ends(), (TextEnd::at(3), TextEnd::new(P, 4)));
}

pub fn the_candidate_window_is_where_the_caret_is_drawn_beside_or_among_drawn_text(
    d: &mut dyn Driver,
) {
    open_drawn(d, document(), &EmptySlots::new());
    d.caret_at(P);
    d.key("right");
    assert_eq!(d.ends().1, TextEnd::new(P, LEN));
    let start = x(d, TextEnd::at(P));
    let end = x(d, TextEnd::new(P, LEN));
    let told = d
        .candidate_rect()
        .expect("a focused view reports a rectangle");
    assert!(
        (told.x - end).abs() <= 1.0 && end > start,
        "after the run, not at its start: {told:?}, start {start}, end {end}"
    );

    open_drawn(d, document(), &EmptySlots::text());
    let three = d.caret_point(TextEnd::new(P, 3));
    d.click((three.0 + 1.0, three.1), 1, false);
    assert_eq!(d.ends().1, TextEnd::new(P, 3));
    let told = d
        .candidate_rect()
        .expect("a focused view reports a rectangle");
    assert!(
        (told.x - three.0).abs() <= 1.0,
        "at the caret, three characters in: {told:?} against {three:?}"
    );
}

pub fn a_preview_is_laid_out_at_its_place_in_its_color_and_replaced(d: &mut dyn Driver) {
    let mut doc = proseframe::model::testing::fresh();
    doc.insert(1, "Hello world.").unwrap();
    let doc = proseframe::model::testing::without_history(&mut doc);
    d.open(doc, SIZE);
    let (before, after) = (x(d, TextEnd::at(7)), x(d, TextEnd::at(8)));
    let blue = Color::rgb(0x2060D0);
    d.with_editor(|e| {
        e.set_drawn_preview(Some(
            DrawnPreview::new(TextEnd::at(7), "(Desmond 2016) ").with_color(blue.to_rgba()),
        ));
    });
    assert_eq!(d.laid_out(0), "Hello (Desmond 2016) world.");
    assert_eq!(
        x(d, TextEnd::at(7)),
        before,
        "a caret at its place is before it"
    );
    let moved = x(d, TextEnd::at(8));
    assert!(
        moved > after,
        "the text after it moved on: {after} to {moved}"
    );
    let text = d.with_layout(|layout, _, _| ink(layout.theme().text));
    assert_eq!(
        d.inks(0),
        vec![
            ("Hello ".to_owned(), text),
            ("(Desmond 2016) ".to_owned(), ink(blue)),
            ("world.".to_owned(), text),
        ]
    );

    d.with_editor(|e| {
        e.set_drawn_preview(Some(DrawnPreview::new(
            TextEnd::at(7),
            "(Smith 2020; Perry 2021) ",
        )));
    });
    assert_eq!(d.laid_out(0), "Hello (Smith 2020; Perry 2021) world.");
    assert!(x(d, TextEnd::at(8)) > moved);
    d.with_editor(|e| e.set_drawn_preview(None));
    assert_eq!(d.laid_out(0), "Hello world.");
    assert_eq!(x(d, TextEnd::at(8)), after);
    assert!(d.with_editor(|e| e.drawn().is_empty()));
}
