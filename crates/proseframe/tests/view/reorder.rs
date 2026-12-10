use std::cell::RefCell;
use std::rc::Rc;

use proseframe::document::Feature;
use proseframe::engine::{Boundary, Command, NodeRef};
use proseframe::extension::{
    Autoscroll, Canvas, CursorIcon, Extension, Gesture, GestureEvent, Handled, Host, Layer,
    Painter, PointerEvent, PointerInput, Slot,
};
use proseframe::model::{Block, BlockSpec, Document, Schema, builtin, testing};
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::presentation::{Gap, GapHeight, NodeLook, Presentation};
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Collapse,
    Dim,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    node: NodeRef,
    from: (f32, f32),
    lifted: bool,
    target: Option<Boundary>,
}

#[derive(Debug, Default)]
struct Log {
    targets: Vec<Boundary>,
    moved: Vec<(NodeRef, Boundary)>,
    canceled: usize,
}

struct Reorder {
    look: Look,
    drag: Option<Drag>,
    gap: Option<Rect>,
    log: Rc<RefCell<Log>>,
}

const THRESHOLD: f32 = 4.0;
const GRIP: std::ops::Range<f32> = -24.0..-8.0;
const LINE: Color = Color {
    r: 0.1,
    g: 0.4,
    b: 1.0,
    a: 1.0,
};

impl Reorder {
    fn new(look: Look) -> (Reorder, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        (
            Reorder {
                look,
                drag: None,
                gap: None,
                log: log.clone(),
            },
            log,
        )
    }

    fn node_at(host: &Host<'_>, pos: usize) -> NodeRef {
        let doc = host.document();
        let block = doc.block_at(pos);
        match doc.container_at(block.range.start, 0) {
            Some(container) => NodeRef::container(&container),
            None => NodeRef::block(block.range.start),
        }
    }

    fn presentation(&self, drag: &Drag) -> Presentation {
        let look = match self.look {
            Look::Collapse => NodeLook::collapsed(),
            Look::Dim => NodeLook::faded(0.3),
        };
        let mut presentation = Presentation::new().with_node(drag.node, look);
        if let Some(target) = drag.target {
            presentation = presentation.with_gap(Gap::new(target, GapHeight::Node(drag.node)));
        }
        presentation
    }

    fn cancel(&mut self, host: &mut Host<'_>) {
        self.drag = None;
        self.gap = None;
        host.set_presentation(Presentation::new());
        self.log.borrow_mut().canceled += 1;
    }
}

impl Extension for Reorder {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::AboveText.into()]
    }

    fn prepaint(&mut self, _frame: &proseframe::extension::Frame, host: &mut Host<'_>) {
        self.gap = host.gap_frames().first().map(|(_, frame)| *frame);
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        if let Some(gap) = self.gap {
            let y = gap.y + gap.height / 2.0;
            canvas.fill_rect(Rect::new(gap.x, y - 1.0, gap.width, 2.0), 1.0, LINE);
        }
    }

    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        if !GRIP.contains(&event.point.0) {
            return Handled::Pass;
        }
        let node = Self::node_at(host, event.pos);
        let _ = host.execute(Command::SelectNode {
            pos: node.pos,
            level: node.level,
        });
        host.begin_gesture(Gesture::new(
            Autoscroll::NearEdge(48.0),
            Some(CursorIcon::Grabbing),
        ));
        self.drag = Some(Drag {
            node,
            from: event.point,
            lifted: false,
            target: None,
        });
        Handled::Consumed
    }

    fn gesture(&mut self, event: GestureEvent, host: &mut Host<'_>) {
        let Some(mut drag) = self.drag else {
            return;
        };
        match event {
            GestureEvent::Move(event) => {
                let (dx, dy) = (event.point.0 - drag.from.0, event.point.1 - drag.from.1);
                if !drag.lifted && dx.hypot(dy) >= THRESHOLD {
                    drag.lifted = true;
                }
                if drag.lifted {
                    let target = host
                        .boundary_at(event.point.0, event.point.1)
                        .map(|line| line.boundary);
                    if target != drag.target {
                        drag.target = target;
                        if let Some(target) = target {
                            self.log.borrow_mut().targets.push(target);
                        }
                    }
                    host.set_presentation(self.presentation(&drag));
                }
                self.drag = Some(drag);
            }
            GestureEvent::End(event) => {
                if !event.inside || !drag.lifted {
                    self.cancel(host);
                    return;
                }
                if let Some(to) = drag.target {
                    let moved = host.execute(Command::MoveNode {
                        node: drag.node,
                        to,
                    });
                    if moved.is_ok_and(|outcome| outcome.document_changed()) {
                        self.log.borrow_mut().moved.push((drag.node, to));
                    }
                }
                self.drag = None;
                self.gap = None;
                host.set_presentation(Presentation::new());
            }
            GestureEvent::Cancel => self.cancel(host),
        }
    }
}

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("callout").instanced())
        .unwrap();
    schema
}

fn doc(blocks: &[(&[&str], &str)]) -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    for (i, (chain, text)) in blocks.iter().enumerate() {
        let block = Block::new(builtin::PARAGRAPH).with_parents(chain.iter().copied());
        if i == 0 {
            doc.set_block_type(0, block).unwrap();
        } else {
            doc.split_block(doc.len(), block).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    doc.take_changes();
    testing::without_history(&mut doc)
}

fn page(look: Look) -> (TestHost, Rc<RefCell<Log>>) {
    let mut host = TestHost::new(doc(&[
        (&[], "a"),
        (&[], "b"),
        (&["callout:c1"], "c one"),
        (&["callout:c1"], "c two"),
        (&[], "d"),
    ]));
    host.set_clock(ManualClock::new(0));
    let (reorder, log) = Reorder::new(look);
    let once = std::cell::Cell::new(Some(reorder));
    host.add_feature(Feature::new("reorder").extension(move || once.take().expect("one view")))
        .unwrap();
    host.prepare();
    (host, log)
}

fn texts(host: &TestHost) -> Vec<String> {
    let doc = host.editor.document();
    (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap_or_default())
        .collect()
}

fn press(host: &mut TestHost, at: (f32, f32)) {
    host.pointer(PointerInput::down(at));
    host.prepare();
}

fn drag(host: &mut TestHost, at: (f32, f32)) {
    host.pointer(PointerInput::moved(at, true));
    host.prepare();
}

fn release(host: &mut TestHost, at: (f32, f32), inside: bool) {
    let mut input = PointerInput::up(at);
    input.inside = inside;
    host.pointer(input);
    host.prepare();
}

#[test]
fn a_node_dragged_down_lands_where_the_gap_was() {
    let (mut host, log) = page(Look::Collapse);
    press(&mut host, (-16.0, 40.0));
    assert!(host.gesture().is_some());
    assert_eq!(host.cursor(), CursorIcon::Grabbing);
    drag(&mut host, (-15.0, 41.0));
    assert!(host.layout.presentation().is_empty(), "not lifted yet");
    drag(&mut host, (20.0, 15.0));
    assert!(host.layout.is_collapsed(1));
    assert_eq!(*log.borrow().targets.last().unwrap(), Boundary::new(1, 0));
    assert_eq!(host.layout.block_top(4), 120.0);
    drag(&mut host, (20.0, 135.0));
    let last = *log.borrow().targets.last().unwrap();
    assert_eq!(last, Boundary::new(5, 0));
    let drawn = host.draw();
    let gap = host.gap_frames()[0].1;
    let line = drawn.iter().find(|d| d.fill() == Some(LINE)).unwrap();
    assert!(gap.contains_rect(&line.rect().unwrap()));
    release(&mut host, (20.0, 135.0), true);
    assert_eq!(texts(&host), ["a", "c one", "c two", "d", "b"]);
    assert_eq!(log.borrow().moved.len(), 1);
    assert!(host.layout.presentation().is_empty());
    assert!(host.gesture().is_none());
    assert!(!host.draw().iter().any(|d| d.fill() == Some(LINE)));
}

#[test]
fn a_container_dragged_up_by_its_grip_lands_at_the_top() {
    let (mut host, log) = page(Look::Dim);
    press(&mut host, (-16.0, 65.0));
    drag(&mut host, (10.0, 55.0));
    assert!(!host.layout.is_collapsed(2));
    assert!((host.layout.block_opacity(2) - 0.3).abs() < 1e-6);
    drag(&mut host, (10.0, 2.0));
    assert_eq!(*log.borrow().targets.last().unwrap(), Boundary::new(0, 0));
    release(&mut host, (10.0, 2.0), true);
    assert_eq!(texts(&host), ["c one", "c two", "a", "b", "d"]);
    let selected = host.editor.selected_node().unwrap();
    assert_eq!(selected.pos, 0);
    assert_eq!(selected.level, Some(0));
}

#[test]
fn escape_cancels_the_drag_and_the_source_comes_back() {
    let (mut host, log) = page(Look::Collapse);
    let before = host.draw();
    press(&mut host, (-16.0, 40.0));
    drag(&mut host, (20.0, 60.0));
    drag(&mut host, (20.0, 105.0));
    assert!(host.layout.is_collapsed(1));
    host.key("escape");
    host.prepare();
    assert_eq!(log.borrow().canceled, 1);
    assert!(host.gesture().is_none());
    assert!(host.layout.presentation().is_empty());
    assert_eq!(texts(&host), ["a", "b", "c one", "c two", "d"]);
    let theme = host.theme();
    let page = |drawn: Vec<Drawn>| -> Vec<Drawn> {
        drawn
            .into_iter()
            .filter(|d| d.fill() != Some(theme.selection))
            .collect()
    };
    assert_eq!(page(host.draw()), page(before));
}

#[test]
fn a_release_off_the_page_moves_nothing() {
    let (mut host, log) = page(Look::Collapse);
    press(&mut host, (-16.0, 40.0));
    drag(&mut host, (20.0, 60.0));
    drag(&mut host, (900.0, 60.0));
    release(&mut host, (900.0, 60.0), false);
    assert_eq!(log.borrow().canceled, 1);
    assert!(log.borrow().moved.is_empty());
    assert_eq!(texts(&host), ["a", "b", "c one", "c two", "d"]);
    assert!(host.layout.presentation().is_empty());
}

#[test]
fn holding_the_node_near_the_bottom_scrolls_and_the_target_follows() {
    let blocks: Vec<String> = (0..60).map(|i| format!("p{i}")).collect();
    let chained: Vec<(&[&str], &str)> = blocks.iter().map(|t| (&[][..], t.as_str())).collect();
    let mut host = TestHost::new(doc(&chained));
    host.size = (500.0, 300.0);
    let (reorder, log) = Reorder::new(Look::Collapse);
    let once = std::cell::Cell::new(Some(reorder));
    host.add_feature(Feature::new("reorder").extension(move || once.take().expect("one view")))
        .unwrap();
    host.prepare();
    let place = |host: &mut TestHost| {
        let scroll = host.frame_state().scroll_y();
        host.controller_mut()
            .set_origin(Some((40.0, 40.0 - scroll)));
    };
    place(&mut host);
    host.pointer(PointerInput::down((24.0, 45.0)));
    host.pointer(PointerInput::moved((60.0, 100.0), true));
    host.pointer(PointerInput::moved((60.0, 280.0), true));
    let first = *log.borrow().targets.last().unwrap();
    for _ in 0..5 {
        assert!(host.autoscroll().is_some());
        host.prepare();
        place(&mut host);
    }
    assert!(host.frame_state().scroll_y() > 0.0, "the page scrolled");
    let last = *log.borrow().targets.last().unwrap();
    assert!(
        last.index > first.index,
        "the target followed: {first:?} to {last:?}"
    );
}

#[cfg(feature = "reflow")]
#[test]
fn with_the_motion_on_the_flow_moves_and_the_landing_does_not() {
    let (mut host, _) = page(Look::Collapse);
    host.set_reduced_motion(false);
    host.set_reflow(true);
    host.prepare();
    press(&mut host, (-16.0, 40.0));
    drag(&mut host, (20.0, 15.0));
    let motion = host.reflow().current().expect("a motion").clone();
    for block in &motion.blocks {
        match block.index {
            1 => assert_eq!(block.role, proseframe::view::reflow::BlockRole::FadesOut),
            _ => assert_eq!(block.from, block.to, "block {} stays", block.index),
        }
    }
    drag(&mut host, (20.0, 135.0));
    assert!(host.reflow().is_moving(), "the flow moves");
    release(&mut host, (20.0, 135.0), true);
    assert!(!host.reflow().is_moving(), "the landing does not animate");
    assert_eq!(texts(&host), ["a", "c one", "c two", "d", "b"]);
}
