use crate::view::view_rig::docs::document;
use proseframe::document::Feature;
use proseframe::engine::{Boundary, Command, Keystroke, NodeRef, Platform};
use proseframe::extension::PointerInput;
use proseframe::model::{Block, builtin};
use proseframe::view::block_drag::{
    BlockDrag, BlockDragEvent, BlockDragState, Phase, SharedBlockDrag, Travel, presentation,
};
use proseframe::view::presentation::Presentation;
use proseframe::view::test_host::TestHost;

fn p() -> Block {
    Block::new(builtin::PARAGRAPH)
}

fn host(blocks: &[(Block, &str)]) -> (TestHost, SharedBlockDrag) {
    let mut host = TestHost::new(document(blocks));
    let state = BlockDragState::new().shared();
    let shared = state.clone();
    host.add_feature(Feature::new("block-drag").extension(move || BlockDrag::new(shared.clone())))
        .unwrap();
    host.prepare();
    (host, state)
}

fn step(direction: &str) -> String {
    Keystroke::parse_for(&format!("mod-shift-{direction}"), Platform::current())
        .unwrap()
        .to_string()
}

fn texts(host: &TestHost) -> Vec<String> {
    let doc = host.editor.document();
    (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap())
        .collect()
}

fn over(host: &mut TestHost, index: usize) -> (f32, f32) {
    let bounds = host.layout.block_bounds(index);
    (20.0, bounds.y + 10.0)
}

fn handle_center(state: &SharedBlockDrag) -> (f32, f32) {
    let hover = state.borrow().hover.clone().expect("a handle shows");
    (
        hover.handle.x + hover.handle.width / 2.0,
        hover.handle.y + hover.handle.height / 2.0,
    )
}

fn lift(host: &mut TestHost, state: &SharedBlockDrag, index: usize) {
    let at = over(host, index);
    host.pointer(PointerInput::moved(at, false));
    let handle = handle_center(state);
    host.pointer(PointerInput::down(handle));
    assert!(matches!(state.borrow().phase, Phase::Pressed(_)));
    host.pointer(PointerInput::moved((handle.0 + 2.0, handle.1 + 8.0), true));
    assert!(matches!(state.borrow().phase, Phase::Held(_)));
    host.prepare();
}

const FIVE: [&str; 5] = [
    "One paragraph.",
    "Two paragraphs.",
    "Three paragraphs.",
    "Four paragraphs.",
    "Five paragraphs.",
];

fn five() -> Vec<(Block, &'static str)> {
    FIVE.iter().map(|t| (p(), *t)).collect()
}

#[test]
fn a_handle_shows_in_the_gutter_beside_the_block_under_the_pointer() {
    let (mut host, state) = host(&five());
    let at = over(&mut host, 2);
    host.pointer(PointerInput::moved(at, false));
    let hover = state.borrow().hover.clone().expect("a handle");
    assert_eq!(hover.node, NodeRef::block(host.block_start(2).unwrap() - 1));
    assert_eq!(hover.nodes, vec![hover.node]);
    let tuning = state.borrow().tuning;
    assert!((hover.handle.x + hover.handle.width + tuning.handle_gap_px).abs() < 0.01);
    let line = host.layout.block_bounds(2).y + 10.0;
    assert!((hover.handle.y + hover.handle.height / 2.0 - line).abs() < 0.01);
    assert!(!hover.over_handle);
    let handle = handle_center(&state);
    host.pointer(PointerInput::moved(handle, false));
    assert!(state.borrow().hover.as_ref().unwrap().over_handle);
    let mut leave = PointerInput::moved((600.0, 600.0), false);
    leave.inside = false;
    host.pointer(leave);
    assert!(state.borrow().hover.is_none());
    state.borrow_mut().enabled = false;
    host.pointer(PointerInput::moved(at, false));
    assert!(state.borrow().hover.is_none());
}

#[test]
fn a_drag_lifts_the_block_opens_its_room_where_it_would_land_and_drops_it_there() {
    let (mut host, state) = host(&five());
    lift(&mut host, &state, 0);
    assert!(host.layout.is_collapsed(0));
    assert_eq!(host.layout.presentation().gaps[0].at, Boundary::new(0, 0));
    let fourth = host.layout.block_bounds(3);
    let point = (20.0, fourth.y + fourth.height * 0.75);
    host.pointer(PointerInput::moved(point, true));
    host.prepare();
    assert_eq!(host.layout.presentation().gaps[0].at, Boundary::new(4, 0));
    let order: Vec<usize> = host.a11y_snapshot().runs.iter().map(|r| r.block).collect();
    assert_eq!(order.first(), Some(&0));
    host.pointer(PointerInput::up(point));
    host.prepare();
    assert_eq!(texts(&host), [FIVE[1], FIVE[2], FIVE[3], FIVE[0], FIVE[4]]);
    assert!(host.layout.presentation().is_empty());
    assert!(matches!(state.borrow().phase, Phase::Idle));
    assert!(matches!(
        state.borrow().events.last(),
        Some(BlockDragEvent::Moved {
            travel: Travel::Dropped,
            ..
        })
    ));
    host.editor.execute(Command::Undo).unwrap();
    assert_eq!(texts(&host), FIVE);
}

#[test]
fn escape_and_a_release_off_the_page_put_it_back() {
    let (mut host, state) = host(&five());
    lift(&mut host, &state, 1);
    let far = host.layout.block_bounds(4);
    host.pointer(PointerInput::moved((20.0, far.y + far.height - 2.0), true));
    host.prepare();
    host.key("escape");
    host.prepare();
    assert_eq!(texts(&host), FIVE);
    assert!(host.layout.presentation().is_empty());
    assert!(matches!(
        state.borrow().events.last(),
        Some(BlockDragEvent::Canceled { .. })
    ));
    lift(&mut host, &state, 1);
    let mut off = PointerInput::up((900.0, 900.0));
    off.inside = false;
    host.pointer(off);
    host.prepare();
    assert_eq!(texts(&host), FIVE);
}

#[test]
fn a_press_on_the_handle_with_no_drag_selects_the_block() {
    let (mut host, state) = host(&five());
    let at = over(&mut host, 3);
    host.pointer(PointerInput::moved(at, false));
    let handle = handle_center(&state);
    host.pointer(PointerInput::down(handle));
    host.pointer(PointerInput::up(handle));
    let block = host.editor.document().block(3).unwrap();
    assert_eq!(
        host.selection(),
        (block.text_range().start, block.text_range().end)
    );
    assert!(matches!(
        state.borrow().events.last(),
        Some(BlockDragEvent::Selected { .. })
    ));
}

#[test]
fn over_a_multi_block_selection_the_handle_carries_all_of_it() {
    let (mut host, state) = host(&five());
    let doc = host.editor.document();
    let (from, to) = (
        doc.block(1).unwrap().text_range().start + 2,
        doc.block(2).unwrap().text_range().start + 3,
    );
    host.select(from, to);
    let at = over(&mut host, 2);
    host.pointer(PointerInput::moved(at, false));
    assert_eq!(state.borrow().hover.as_ref().unwrap().nodes.len(), 2);
    lift(&mut host, &state, 2);
    assert!(host.layout.is_collapsed(1) && host.layout.is_collapsed(2));
    assert_eq!(host.layout.presentation().gaps.len(), 2);
    let last = host.layout.block_bounds(4);
    let point = (20.0, last.y + last.height * 0.75);
    host.pointer(PointerInput::moved(point, true));
    host.prepare();
    host.pointer(PointerInput::up(point));
    host.prepare();
    assert_eq!(texts(&host), [FIVE[0], FIVE[3], FIVE[4], FIVE[1], FIVE[2]]);
}

#[test]
fn a_list_items_handle_stands_left_of_its_marker_and_carries_its_nested_blocks() {
    let item = || Block::new(builtin::BULLET_ITEM);
    let nested = || Block::new(builtin::PARAGRAPH).with_parents([builtin::BULLET_ITEM]);
    let (mut host, state) = host(&[
        (p(), "Before."),
        (item(), "First item."),
        (nested(), "Under the first."),
        (item(), "Second item."),
    ]);
    let at = over(&mut host, 2);
    host.pointer(PointerInput::moved((60.0, at.1), false));
    let hover = state.borrow().hover.clone().unwrap();
    assert_eq!(hover.node, NodeRef::block(host.block_start(1).unwrap() - 1));
    let at = over(&mut host, 0);
    host.pointer(PointerInput::moved(at, false));
    let paragraph = state.borrow().hover.clone().unwrap();
    assert!((hover.handle.x - paragraph.handle.x).abs() < 0.01);
    lift(&mut host, &state, 1);
    host.pointer(PointerInput::moved((10.0, 1.0), true));
    host.prepare();
    host.pointer(PointerInput::up((10.0, 1.0)));
    host.prepare();
    assert_eq!(
        texts(&host),
        ["First item.", "Under the first.", "Before.", "Second item."]
    );
}

#[test]
fn the_keys_move_the_caret_block_one_step_and_keep_the_caret() {
    let (mut host, state) = host(&five());
    let at = host.editor.document().block(2).unwrap().text_range().start + 4;
    host.select(at, at);
    host.key(&step("up"));
    host.prepare();
    assert_eq!(texts(&host), [FIVE[0], FIVE[2], FIVE[1], FIVE[3], FIVE[4]]);
    let moved = host.editor.document().block(1).unwrap().text_range().start + 4;
    assert_eq!(host.selection(), (moved, moved));
    host.key(&step("down"));
    host.key(&step("down"));
    host.prepare();
    assert_eq!(texts(&host), [FIVE[0], FIVE[1], FIVE[3], FIVE[2], FIVE[4]]);
    let top = host.editor.document().block(0).unwrap().text_range().start;
    host.select(top, top);
    host.key(&step("up"));
    assert_eq!(texts(&host)[0], FIVE[0]);
    assert!(matches!(
        state.borrow().events.last(),
        Some(BlockDragEvent::AtEdge { up: true, .. })
    ));
    assert!(
        state
            .borrow()
            .announcements
            .last()
            .unwrap()
            .contains("at the top")
    );
}

#[test]
fn with_motion_a_keyboard_move_is_presented_first_and_committed_when_it_lands() {
    let (mut host, state) = host(&five());
    host.set_reduced_motion(false);
    host.prepare();
    let at = host.editor.document().block(3).unwrap().text_range().start;
    host.select(at, at);
    host.key(&step("up"));
    host.prepare();
    assert_eq!(texts(&host), FIVE);
    assert!(host.layout.is_collapsed(3));
    assert_eq!(host.layout.presentation().gaps[0].at, Boundary::new(2, 0));
    assert!(matches!(state.borrow().phase, Phase::Settling(_)));
    let finish = {
        let presented = host.layout.presentation().clone();
        state
            .borrow_mut()
            .finish(host.editor.document(), &presented)
            .unwrap()
    };
    let moved = host
        .editor
        .execute(finish.command.clone().unwrap())
        .unwrap()
        .document_changed();
    host.set_presentation(Presentation::new());
    state.borrow_mut().finished(&finish, moved);
    host.prepare();
    assert_eq!(texts(&host), [FIVE[0], FIVE[1], FIVE[3], FIVE[2], FIVE[4]]);
    let at = host.editor.document().block(2).unwrap().text_range().start;
    host.select(at, at);
    host.key(&step("up"));
    host.key(&step("up"));
    host.prepare();
    assert_eq!(texts(&host), [FIVE[0], FIVE[3], FIVE[1], FIVE[2], FIVE[4]]);
}

#[test]
fn a_place_that_refuses_the_run_shows_the_page_as_it_was() {
    let quoted = || Block::new(builtin::PARAGRAPH).with_parents([builtin::BLOCKQUOTE]);
    let (mut host, state) = host(&[
        (p(), "Before."),
        (quoted(), "Quoted one."),
        (quoted(), "Quoted two."),
        (p(), "After."),
    ]);
    state.borrow_mut().rules.allows = Some(std::rc::Rc::new(|_, _, to: Boundary| to.depth == 0));
    lift(&mut host, &state, 0);
    let quote = host.layout.block_bounds(1);
    host.pointer(PointerInput::moved(
        (200.0, quote.y + quote.height * 0.8),
        true,
    ));
    host.prepare();
    let gap = host.layout.presentation().gaps[0].at;
    assert_eq!(gap.depth, 0);
    let presented = presentation(&[NodeRef::block(0)], gap);
    assert_eq!(host.layout.presentation().gaps, presented.gaps);
}

#[test]
fn a_lifted_runs_selection_is_not_drawn_where_it_collapsed() {
    let (mut host, state) = host(&five());
    let doc = host.editor.document();
    let (from, to) = (
        doc.block(1).unwrap().text_range().start,
        doc.block(2).unwrap().text_range().end,
    );
    host.select(from, to);
    let at = over(&mut host, 1);
    host.pointer(PointerInput::moved(at, false));
    lift(&mut host, &state, 1);
    let range = proseframe::model::Range::new(from, to);
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    let doc = host.editor.document();
    assert!(
        host.layout
            .laid_out_rects_for_range(doc, range, &shaper)
            .is_empty()
    );
}
