use std::rc::Rc;

use proseframe::engine::drawn::{DrawnKind, DrawnRun, DrawnText, TextEnd};
use proseframe::engine::{Collapse, Command, Direction, MoveUnit, Selection};
use proseframe::extension::PointerInput;
use proseframe::extension::layout::Affinity;
use proseframe::model::{BlockType, Contents, Document, testing};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

use crate::view::drawn_common::{EmptySlots, LEN, P, document, document_with, head};

const MONO: MonoShaper = MonoShaper { advance: 10.0 };

fn host_over(doc: Document, column: f32, slots: &EmptySlots) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (column + 2.0 * TestHost::typography().padding, 600.0);
    host.editor.set_drawn_text("slots", slots.rc());
    host.prepare();
    host
}

fn host(column: f32) -> TestHost {
    host_over(document(), column, &EmptySlots::text())
}

fn ends(host: &TestHost) -> (TextEnd, TextEnd) {
    host.editor.selection_ends()
}

fn caret_at(host: &mut TestHost, end: TextEnd) {
    host.editor.set_selection(Selection::caret_at(end)).unwrap();
    host.prepare();
}

fn point(host: &mut TestHost, end: TextEnd) -> (f32, f32) {
    let row = host
        .layout
        .caret_row_at(host.editor.document(), end, Affinity::Downstream, &MONO);
    (row.x, row.y + row.line_height / 2.0)
}

fn click(host: &mut TestHost, at: (f32, f32), count: usize, shift: bool) {
    let mut down = PointerInput::down(at);
    down.click_count = count;
    down.modifiers.shift = shift;
    host.pointer(down);
    let mut up = PointerInput::up(at);
    up.modifiers.shift = shift;
    host.pointer(up);
}

fn painted_caret_x(host: &mut TestHost) -> f32 {
    let caret = host.prepare().decorations.caret.expect("a caret");
    caret.x + caret.width / 2.0
}

fn by(host: &mut TestHost, unit: MoveUnit, direction: Direction, extend: bool) {
    host.editor
        .execute(Command::MoveBy {
            unit,
            direction,
            extend,
        })
        .unwrap();
    host.prepare();
}

#[test]
fn the_painted_caret_moves_a_character_a_press_inside_a_text_run() {
    let mut host = host(400.0);
    caret_at(&mut host, TextEnd::at(P));
    let x0 = painted_caret_x(&mut host);
    for k in 1..=LEN {
        host.key("right");
        assert_eq!(head(&host), TextEnd::new(P, k));
        assert_eq!(painted_caret_x(&mut host) - x0, 10.0 * k as f32);
    }
}

#[test]
fn a_text_run_is_walked_by_grapheme() {
    let slots = EmptySlots::text();
    *slots.text.borrow_mut() = "Zoe\u{308} \u{1F44D}\u{1F3FD}".to_owned();
    let mut host = host_over(document(), 400.0, &slots);
    caret_at(&mut host, TextEnd::at(P));
    let mut seen = Vec::new();
    for _ in 0..6 {
        host.key("right");
        seen.push(head(&host));
    }
    let inner: Vec<usize> = seen.iter().map(|end| end.inner).collect();
    assert_eq!(&inner[..5], &[1, 2, 4, 5, 7], "{seen:?}");
    assert_eq!(seen[5], TextEnd::at(14), "past the run");
    host.editor
        .set_selection(Selection::caret_at(TextEnd::new(P, 3)))
        .unwrap();
    assert!(
        head(&host).inner == 2 || head(&host).inner == 4,
        "{:?}",
        head(&host)
    );

    let slots = EmptySlots::text();
    *slots.text.borrow_mut() = "\u{5E9}\u{5DC}\u{5D5}\u{5DD} 2016".to_owned();
    let mut host = host_over(document(), 400.0, &slots);
    caret_at(&mut host, TextEnd::at(P));
    let mut xs = Vec::new();
    for k in 1..=9 {
        host.key("right");
        assert_eq!(head(&host), TextEnd::new(P, k));
        xs.push(painted_caret_x(&mut host));
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    assert_eq!(xs.len(), 9, "every stop has a place of its own: {xs:?}");
    host.key("right");
    assert_eq!(head(&host), TextEnd::at(14));
}

#[test]
fn words_are_read_over_drawn_text() {
    let mut host = host(400.0);
    caret_at(&mut host, TextEnd::at(10));
    by(&mut host, MoveUnit::Word, Direction::Forward, false);
    assert_eq!(head(&host), TextEnd::new(P, 7), "after Desmond");
    by(&mut host, MoveUnit::Word, Direction::Forward, false);
    assert_eq!(head(&host), TextEnd::new(P, LEN), "after 2016");
    by(&mut host, MoveUnit::Word, Direction::Backward, false);
    assert_eq!(head(&host), TextEnd::new(P, 8), "before 2016");
    by(&mut host, MoveUnit::Word, Direction::Backward, true);
    assert_eq!(ends(&host), (TextEnd::new(P, 8), TextEnd::at(P)));

    let at = point(&mut host, TextEnd::new(P, 3));
    click(&mut host, (at.0 + 5.0, at.1), 2, false);
    assert_eq!(ends(&host), (TextEnd::at(P), TextEnd::new(P, 7)));
    let at = point(&mut host, TextEnd::new(P, 10));
    click(&mut host, (at.0 + 5.0, at.1), 2, false);
    assert_eq!(ends(&host), (TextEnd::new(P, 8), TextEnd::new(P, LEN)));

    #[derive(Debug)]
    struct Prefix;
    impl DrawnText for Prefix {
        fn runs(&self, _: &Contents) -> Vec<DrawnRun> {
            vec![DrawnRun::new(4, "Des")]
        }
    }
    let mut doc = testing::fresh();
    doc.insert(1, "As mond went").unwrap();
    let mut plain = TestHost::new(testing::without_history(&mut doc));
    plain.editor.set_drawn_text("prefix", Rc::new(Prefix));
    plain.prepare();
    let at = point(&mut plain, TextEnd::new(4, 1));
    click(&mut plain, (at.0 + 5.0, at.1), 2, false);
    assert_eq!(ends(&plain), (TextEnd::at(4), TextEnd::at(8)), "Desmond");
    caret_at(&mut plain, TextEnd::at(1));
    by(&mut plain, MoveUnit::Word, Direction::Forward, false);
    by(&mut plain, MoveUnit::Word, Direction::Forward, false);
    assert_eq!(head(&plain), TextEnd::at(8));
    click(&mut plain, (at.0 + 5.0, at.1), 3, false);
    assert_eq!(ends(&plain), (TextEnd::at(1), TextEnd::at(13)));
}

#[test]
fn rows_inside_a_run_are_rows() {
    let mut host = host(175.0);
    let start = point(&mut host, TextEnd::at(1));
    let second = point(&mut host, TextEnd::new(P, 9));
    assert!(second.1 > start.1, "the run wraps: {second:?}");
    caret_at(&mut host, TextEnd::new(P, 10));
    host.key("home");
    assert_eq!(head(&host), TextEnd::new(P, 8));
    caret_at(&mut host, TextEnd::new(P, 2));
    host.key("end");
    assert_eq!(head(&host), TextEnd::new(P, 7));
    caret_at(&mut host, TextEnd::new(P, 10));
    host.key("up");
    assert_eq!(head(&host), TextEnd::at(3));
    host.key("down");
    assert_eq!(head(&host), TextEnd::new(P, 10));
    let at = point(&mut host, TextEnd::new(P, 2));
    click(&mut host, (at.0 + 1.0, at.1), 1, false);
    assert_eq!(head(&host), TextEnd::new(P, 2), "a new column");
    host.key("down");
    assert_eq!(head(&host), TextEnd::at(17), "the end of the short row");
    host.key("up");
    assert_eq!(head(&host), TextEnd::new(P, 2));

    let mut doc = document_with("", "", "");
    let len = doc.len();
    doc.split_block(len, BlockType::Paragraph).unwrap();
    doc.insert(len + 1, "abcdefghijklmnopqrstuvwxyz").unwrap();
    let doc = testing::without_history(&mut doc);
    let mut host = host_over(doc, 400.0, &EmptySlots::text());
    let p = 4;
    assert_eq!(host.editor.drawn().runs()[0].pos, p);
    let target = TextEnd::new(p, 5);
    let below = host.editor.document().len() - 26 + 5;
    let tx = point(&mut host, target).0;
    let bx = point(&mut host, TextEnd::at(below)).0;
    assert_eq!(tx, bx, "the fixture lines them up");
    caret_at(&mut host, TextEnd::at(below));
    host.key("up");
    assert_eq!(head(&host), target, "up into the run");
    host.key("down");
    assert_eq!(head(&host), TextEnd::at(below), "and back");
}

#[test]
fn a_selection_inside_a_run_is_painted_there() {
    let mut host = host(400.0);
    host.editor
        .set_selection(Selection::ends(TextEnd::new(P, 2), TextEnd::new(P, 9)))
        .unwrap();
    let x = point(&mut host, TextEnd::at(1)).0;
    let rects: Vec<(f32, f32)> = host
        .prepare()
        .decorations
        .selection
        .iter()
        .filter(|r| r.width > 0.0)
        .map(|r| (r.x - x, r.right() - x))
        .collect();
    assert_eq!(rects, vec![(110.0, 180.0)]);
    assert!(
        host.prepare().decorations.caret.is_none(),
        "a range, no caret"
    );
}

#[test]
fn shift_selects_among_drawn_characters() {
    let mut host = host(400.0);
    caret_at(&mut host, TextEnd::new(P, 2));
    for _ in 0..3 {
        host.key("shift-right");
    }
    assert_eq!(ends(&host), (TextEnd::new(P, 2), TextEnd::new(P, 5)));
    assert!(!host.editor.is_collapsed());
    assert!(!host.editor.selection().is_backward());
    host.key("left");
    assert_eq!(ends(&host), (TextEnd::new(P, 2), TextEnd::new(P, 2)));
    for _ in 0..3 {
        host.key("shift-left");
    }
    assert_eq!(ends(&host), (TextEnd::new(P, 2), TextEnd::at(11)));
    assert!(host.editor.selection().is_backward());
    host.key("right");
    assert_eq!(head(&host), TextEnd::new(P, 2));
    let caret = Selection::caret_at(TextEnd::new(P, 2));
    let range = Selection::ends(TextEnd::new(P, 2), TextEnd::new(P, 4));
    assert!(caret.is_collapsed() && !range.is_collapsed());
    assert_ne!(caret, Selection::caret(P));
    assert_eq!(range.anchor(), range.head(), "one position");
    assert_eq!(
        range.collapsed(Collapse::ToEnd),
        Selection::caret_at(TextEnd::new(P, 4))
    );
}

#[test]
fn a_chrome_run_keeps_its_two_stops() {
    let slots = EmptySlots::new();
    assert_eq!(slots.kind.get(), DrawnKind::Chrome);
    let mut host = host_over(document(), 400.0, &slots);
    host.editor
        .execute(Command::MoveToEnd {
            end: TextEnd::new(P, 4),
            extend: false,
        })
        .unwrap();
    assert_eq!(head(&host), TextEnd::at(P));
    host.editor
        .execute(Command::MoveToEnd {
            end: TextEnd::new(P, 8),
            extend: false,
        })
        .unwrap();
    assert_eq!(head(&host), TextEnd::new(P, LEN));
    assert!(!host.editor.is_caret_stop_at(TextEnd::new(P, 4)));
    let text = host_over(document(), 400.0, &EmptySlots::text());
    assert!(text.editor.is_caret_stop_at(TextEnd::new(P, 4)));
}

#[test]
fn an_offset_is_kept_while_its_run_is_drawn() {
    let slots = EmptySlots::text();
    let mut host = host_over(document(), 400.0, &slots);
    caret_at(&mut host, TextEnd::new(P, 9));
    *slots.text.borrow_mut() = "Desmond".to_owned();
    host.editor.redraw();
    assert_eq!(head(&host), TextEnd::new(P, 7), "shorter: its end");
    host.editor.remove_drawn_text("slots");
    assert_eq!(head(&host), TextEnd::at(P), "gone: the position");
}
