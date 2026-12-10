use crate::support::paragraphs;
use proseframe::engine::{Boundary, Command, NodeRef};
use proseframe::model::Contents;
use proseframe::view::clock::ManualClock;
use proseframe::view::presentation::{Gap, GapHeight, NodeLook, Presentation};
use proseframe::view::reflow::BlockRole;
use proseframe::view::test_host::TestHost;

struct Rig {
    host: TestHost,
    clock: ManualClock,
}

impl Rig {
    fn new(texts: &[&str]) -> Rig {
        let mut host = TestHost::new(paragraphs(texts));
        host.size = (500.0, 2000.0);
        let clock = ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        host.set_reflow(true);
        host.prepare();
        Rig { host, clock }
    }

    fn block(&self, index: usize) -> NodeRef {
        NodeRef::block(
            self.host
                .editor
                .document()
                .block(index)
                .unwrap()
                .range
                .start,
        )
    }

    fn length(&self) -> u64 {
        self.host.reflow().length().unwrap().as_millis() as u64 + 1
    }

    fn drawn(&self, index: usize) -> Option<((f32, f32), f32)> {
        let moment = self.host.reflow().moment()?;
        let block = moment.block(index)?;
        Some((block.origin, block.alpha))
    }
}

#[test]
fn a_collapse_fades_the_node_out_while_what_is_below_slides_up() {
    let mut rig = Rig::new(&["one", "two", "three"]);
    let from = rig.host.layout.block_top(2);
    let node = rig.block(1);
    rig.host
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    let frame = rig.host.prepare();
    assert!(frame.reflow.is_some(), "the frame carries a motion");
    let motion = rig.host.reflow().current().unwrap().clone();
    let role = |index: usize| {
        motion
            .blocks
            .iter()
            .find(|b| b.index == index)
            .map(|b| b.role)
    };
    assert_eq!(role(1), Some(BlockRole::FadesOut));
    assert_eq!(role(2), Some(BlockRole::Moves));
    let to = rig.host.layout.block_top(2);
    assert_eq!(to, from - 30.0);
    let length = rig.length();
    let (mut alphas, mut ys) = (Vec::new(), Vec::new());
    for _ in 0..20 {
        rig.clock.advance(length / 20);
        rig.host.prepare();
        if let Some((_, alpha)) = rig.drawn(1) {
            alphas.push(alpha);
        }
        if let Some(((_, y), _)) = rig.drawn(2) {
            ys.push(y);
        }
    }
    assert!(alphas.windows(2).all(|w| w[1] <= w[0]), "{alphas:?}");
    assert!(alphas.iter().any(|a| *a > 0.0 && *a < 1.0), "{alphas:?}");
    assert!(ys.windows(2).all(|w| w[1] <= w[0]), "{ys:?}");
    assert!(ys.iter().any(|y| *y < from && *y > to), "{ys:?}");
    rig.clock.advance(length);
    assert!(rig.host.prepare().reflow.is_none());
    assert!(!rig.host.reflow().is_moving());
}

#[test]
fn an_expand_plays_the_collapse_back() {
    let mut rig = Rig::new(&["one", "two", "three"]);
    let node = rig.block(1);
    rig.host.set_reflow(false);
    rig.host
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    rig.host.prepare();
    rig.host.set_reflow(true);
    let from = rig.host.layout.block_top(2);
    rig.host.set_presentation(Presentation::new());
    rig.host.prepare();
    let motion = rig.host.reflow().current().unwrap().clone();
    let shown = motion.blocks.iter().find(|b| b.index == 1).unwrap();
    assert_eq!(shown.role, BlockRole::FadesIn);
    let below = motion.blocks.iter().find(|b| b.index == 2).unwrap();
    assert_eq!(below.from.1, from);
    assert_eq!(below.to.1, from + 30.0);
}

#[test]
fn a_collapse_taken_over_by_an_expand_starts_from_where_it_was_drawn() {
    let mut rig = Rig::new(&["one", "two", "three"]);
    let node = rig.block(1);
    rig.host
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    rig.host.prepare();
    rig.clock.advance(rig.length() / 3);
    rig.host.prepare();
    let (drawn, _) = rig.drawn(2).unwrap();
    rig.host.set_presentation(Presentation::new());
    rig.host.prepare();
    let (now, _) = rig.drawn(2).unwrap();
    assert!(
        (now.1 - drawn.1).abs() < 0.01,
        "the take-over starts where it was drawn: {now:?} from {drawn:?}"
    );
    rig.clock.advance(rig.length() * 3);
    rig.host.prepare();
    assert!(!rig.host.reflow().is_moving());
    assert_eq!(rig.host.layout.block_top(2), 60.0);
}

#[test]
fn a_gap_opens_as_the_blocks_after_it_slide_down_and_rides_with_them() {
    let mut rig = Rig::new(&["one", "two", "three"]);
    let from = rig.host.layout.block_top(1);
    rig.host.set_presentation(
        Presentation::new().with_gap(Gap::new(Boundary::new(1, 0), GapHeight::Px(40.0))),
    );
    rig.host.prepare();
    let motion = rig.host.reflow().current().unwrap().clone();
    let moving = motion.blocks.iter().find(|b| b.index == 1).unwrap();
    assert_eq!(moving.role, BlockRole::Moves);
    assert_eq!((moving.from.1, moving.to.1), (from, from + 40.0));
    rig.clock.advance(rig.length() / 2);
    let frame = rig.host.prepare();
    let gaps = frame.reflow.unwrap().gaps;
    assert_eq!(gaps.len(), 1);
    let (_, gap) = gaps[0];
    assert_eq!(gap.y, 30.0, "its top stays under the block above");
    assert!(gap.height > 0.0 && gap.height < 40.0, "{}", gap.height);
    let ((_, y), _) = rig.drawn(1).unwrap();
    assert_eq!(gap.bottom(), y, "its bottom rides with the block below");
}

#[test]
fn a_presentation_change_taken_in_with_a_document_change_snaps() {
    let mut rig = Rig::new(&["one", "two", "three", "four"]);
    let node = rig.block(1);
    rig.host.set_reflow(false);
    rig.host.set_presentation(
        Presentation::new()
            .with_node(node, NodeLook::collapsed())
            .with_gap(Gap::new(Boundary::new(3, 0), GapHeight::Node(node))),
    );
    rig.host.prepare();
    rig.host.set_reflow(true);
    rig.host
        .editor
        .execute(Command::MoveNode {
            node,
            to: Boundary::new(3, 0),
        })
        .unwrap();
    rig.host.set_presentation(Presentation::new());
    let frame = rig.host.prepare();
    assert!(frame.reflow.is_none(), "nothing animates");
    assert!(!rig.host.reflow().is_moving());

    let node = rig.block(0);
    rig.host.editor.document_mut().insert(1, "x").unwrap();
    rig.host
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    assert!(rig.host.prepare().reflow.is_none());
}

#[test]
fn a_scroll_takes_a_presentation_motion_over_and_finishes_a_hiding_one() {
    let texts: Vec<String> = (0..60).map(|i| format!("paragraph {i}")).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let mut rig = Rig::new(&texts);
    rig.host.size = (500.0, 400.0);
    rig.host.prepare();
    let node = rig.block(2);
    rig.host
        .set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    rig.host.prepare();
    rig.clock.advance(rig.length() / 4);
    rig.host.prepare();
    let (drawn, _) = rig.drawn(5).unwrap();
    assert!(rig.host.wheel(100.0), "the page scrolled");
    assert!(rig.host.reflow().is_moving(), "not finished");
    rig.host.prepare();
    assert!(rig.host.reflow().is_moving(), "taken over");
    let (now, _) = rig.drawn(5).unwrap();
    assert!(
        (now.1 - drawn.1).abs() < 0.01,
        "from where it was drawn: {now:?} from {drawn:?}"
    );
    let band_bottom = rig.host.frame_state().scroll_y() + 400.0 - 40.0;
    let motion = rig.host.reflow().current().unwrap().clone();
    assert!(
        motion.blocks.iter().any(|b| b.to.1 > band_bottom - 60.0),
        "blocks scrolled into view move too"
    );
    rig.clock.advance(rig.length() * 3);
    rig.host.prepare();
    assert!(!rig.host.reflow().is_moving());

    use proseframe::engine::hidden::{HiddenRange, HiddenText};
    struct Hide;
    impl HiddenText for Hide {
        fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
            vec![HiddenRange::omitted(1..4)]
        }
    }
    rig.host
        .editor
        .set_hidden_text("hide", std::rc::Rc::new(Hide));
    rig.host.prepare();
    rig.host.wheel(-50.0);
    assert!(!rig.host.reflow().is_moving());
}
