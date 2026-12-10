use crate::view::view_rig::docs::{numbered, paragraphs};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use proseframe::document::{Feature, Plugin, PluginKey, Read, Request};
use proseframe::engine::drawn::{DrawnRun, DrawnText};
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::engine::{Access, Keystroke, Outcome};
use proseframe::extension::glyphs::locate_paint_row;
use proseframe::extension::layout::GlyphRect;
use proseframe::extension::{
    BlockInfo, BlockRenderer, Extension, Frame, Handled, Host, InputOwner, Layer, Painter,
    PointerEvent, PointerInput, PointerKind, Slot, slot_groups,
};
use proseframe::model::{ChangeMark, Contents, Range, testing};
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::test_host::TestHost;

#[test]
fn row_glyph_lookup_maps_rows_to_wrapped_paint_lines() {
    let lines = [(0, 2), (2, 1), (3, 3)];
    assert_eq!(locate_paint_row(lines, 0), Some((0, 0)));
    assert_eq!(locate_paint_row(lines, 1), Some((0, 1)));
    assert_eq!(locate_paint_row(lines, 2), Some((1, 0)));
    assert_eq!(locate_paint_row(lines, 4), Some((2, 1)));
    assert_eq!(locate_paint_row(lines, 6), None);
}

#[test]
fn a_polyline_is_drawn_only_when_it_is_a_line_with_ink_in_it() {
    use proseframe::extension::polyline_is_drawable;
    use proseframe::view::theme::Color;

    let ink = Color::rgb(0x102030);
    let two = [(0.0, 0.0), (10.0, 4.0)];

    assert!(polyline_is_drawable(&two, 1.5, ink));
    assert!(polyline_is_drawable(&[(3.0, 3.0), (3.0, 3.0)], 1.0, ink));

    assert!(!polyline_is_drawable(&[], 1.5, ink), "no points");
    assert!(!polyline_is_drawable(&two[..1], 1.5, ink), "one point");
    assert!(!polyline_is_drawable(&two, 0.0, ink), "no width");
    assert!(!polyline_is_drawable(&two, -1.0, ink), "negative width");
    assert!(!polyline_is_drawable(&two, f32::NAN, ink), "width is NaN");
    assert!(
        !polyline_is_drawable(&two, 1.5, Color::TRANSPARENT),
        "no ink"
    );
    assert!(
        !polyline_is_drawable(&[(0.0, 0.0), (f32::INFINITY, 1.0)], 1.5, ink),
        "a point that is not finite takes the whole line with it"
    );
    assert!(!polyline_is_drawable(
        &[(0.0, f32::NAN), (1.0, 1.0)],
        1.5,
        ink
    ));
}

struct At(Vec<Slot>);

impl Extension for At {
    fn slots(&self) -> Vec<Slot> {
        self.0.clone()
    }
}

#[test]
fn a_layers_slots_paint_in_order_and_each_slots_extensions_in_installation_order() {
    let extensions: Vec<Box<dyn Extension>> = vec![
        Box::new(At(vec![
            Slot::new(Layer::BelowText, 5),
            Layer::AboveText.into(),
            Layer::AboveText.into(),
        ])),
        Box::new(At(vec![
            Layer::AboveText.into(),
            Slot::new(Layer::BelowText, -1),
        ])),
        Box::new(At(Vec::new())),
    ];
    assert_eq!(
        slot_groups(Layer::BelowText, &extensions),
        vec![
            (Slot::new(Layer::BelowText, -1), vec![1]),
            (Slot::new(Layer::BelowText, 5), vec![0]),
        ]
    );
    assert_eq!(
        slot_groups(Layer::AboveText, &extensions),
        vec![(Layer::AboveText.into(), vec![0, 1])]
    );
    assert!(slot_groups(Layer::BelowSelection, &extensions).is_empty());
}

#[test]
fn an_extension_with_several_slots_in_a_layer_paints_them_as_groups_in_order() {
    let three = || -> Box<dyn Extension> {
        Box::new(At((0..3)
            .map(|order| Slot::new(Layer::BelowText, order))
            .collect()))
    };
    let extensions: Vec<Box<dyn Extension>> = vec![
        three(),
        Box::new(At(vec![Layer::BelowText.into()])),
        three(),
    ];
    let below: Vec<(i32, Vec<usize>)> = slot_groups(Layer::BelowText, &extensions)
        .into_iter()
        .map(|(slot, members)| (slot.order, members))
        .collect();
    assert_eq!(
        below,
        vec![(0, vec![0, 1, 2]), (1, vec![0, 2]), (2, vec![0, 2])]
    );
    assert!(slot_groups(Layer::AboveCaret, &extensions).is_empty());
    assert!(slot_groups(Layer::AboveText, &extensions).is_empty());
}

struct JumpToEnd;

impl Extension for JumpToEnd {
    fn key_down(
        &mut self,
        key: &proseframe::engine::Keystroke,
        host: &mut proseframe::extension::Host<'_>,
    ) -> proseframe::extension::Handled {
        if key.key != "9" {
            return proseframe::extension::Handled::Pass;
        }
        let end = host.document().len();
        host.execute(proseframe::engine::Command::MoveTo {
            pos: end,
            extend: false,
        })
        .unwrap();
        proseframe::extension::Handled::Consumed
    }
}

#[test]
fn a_command_an_extension_runs_reveals_the_caret_it_moved() {
    let texts: Vec<String> = (0..200).map(|i| format!("paragraph {i}")).collect();
    let mut doc = proseframe::model::testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), proseframe::model::BlockType::Paragraph)
                .unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    doc.take_changes();
    let mut host = proseframe::view::test_host::TestHost::new(doc);
    host.add_feature(Feature::new("probe").extension(move || JumpToEnd))
        .unwrap();
    host.select(1, 1);
    host.prepare();
    assert_eq!(host.frame_state().scroll_y(), 0.0);
    host.key("cmd-9");
    host.prepare();
    assert!(
        host.frame_state().scroll_y() > 0.0,
        "the caret at the end was revealed"
    );
}

#[derive(Default)]
struct TallerThanItsText {
    seen: std::cell::RefCell<Vec<(&'static str, f32)>>,
}

impl BlockRenderer for TallerThanItsText {
    fn measure(
        &self,
        block: &BlockInfo<'_>,
        _text: &dyn proseframe::extension::MeasureText,
    ) -> f32 {
        self.seen
            .borrow_mut()
            .push(("measure", block.default_height));
        block.default_height + 100.0
    }

    fn paint(&self, block: &BlockInfo<'_>, _bounds: Rect, _painter: &mut dyn Painter) {
        self.seen.borrow_mut().push(("paint", block.default_height));
    }
}

#[test]
fn a_block_renderer_is_told_one_default_height_to_measure_and_to_paint() {
    let mut doc = testing::fresh();
    doc.insert(1, "claimed").unwrap();
    doc.take_changes();
    let mut host = proseframe::view::test_host::TestHost::new(doc);
    let tall = std::rc::Rc::new(TallerThanItsText::default());
    host.layout
        .set_block_renderer(proseframe::model::builtin::PARAGRAPH, tall.clone());
    host.draw();
    let seen = tall.seen.borrow().clone();
    assert_eq!(seen.first().map(|s| s.0), Some("measure"));
    assert!(seen.iter().any(|s| s.0 == "paint"), "{seen:?}");
    assert!(seen.iter().all(|s| s.1 == seen[0].1), "{seen:?}");
    let layout = host.layout.block_layout(0).unwrap();
    assert_eq!(layout.height, layout.default_height() + 100.0);
}

struct Trailing {
    name: &'static str,
    trail: Rc<RefCell<Vec<String>>>,
    consume: bool,
}

impl Trailing {
    fn note(&self, what: &str) -> Handled {
        self.trail
            .borrow_mut()
            .push(format!("{}:{what}", self.name));
        if self.consume {
            Handled::Consumed
        } else {
            Handled::Pass
        }
    }
}

impl Extension for Trailing {
    fn input_owner_changed(&mut self, _input: InputOwner) {
        self.note("owner");
    }

    fn mouse_down(&mut self, _event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.note("down")
    }

    fn key_down(&mut self, _key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if self.name == "first" {
            host.request_focus();
        } else {
            host.notify();
        }
        self.note("key")
    }

    fn focus_changed(&mut self, _focused: bool, _host: &mut Host<'_>) {
        self.note("focus");
    }

    fn prepaint(&mut self, _frame: &Frame, _host: &mut Host<'_>) {
        self.note("prepaint");
    }
}

fn two(consume_first: bool) -> (TestHost, Rc<RefCell<Vec<String>>>) {
    let mut host = TestHost::new(paragraphs(&["Hello world foo bar"]));
    let trail = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (
        Trailing {
            name: "first",
            trail: trail.clone(),
            consume: consume_first,
        },
        Trailing {
            name: "second",
            trail: trail.clone(),
            consume: false,
        },
    );
    let first = std::cell::Cell::new(Some(first));
    let second = std::cell::Cell::new(Some(second));
    host.add_feature(Feature::new("first").extension(move || first.take().expect("one view")))
        .unwrap();
    host.add_feature(Feature::new("second").extension(move || second.take().expect("one view")))
        .unwrap();
    (host, trail)
}

fn drain(trail: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
    trail.borrow_mut().drain(..).collect()
}

#[test]
fn input_reaches_the_extensions_in_order_until_one_consumes_it() {
    let (mut host, trail) = two(false);
    host.prepare();
    drain(&trail);
    let delivered = host.key("a");
    assert_eq!(drain(&trail), vec!["first:key", "second:key"]);
    assert!(delivered.response.focus && delivered.response.redraw);
    host.pointer(PointerInput::down((10.0, 5.0)));
    assert_eq!(drain(&trail), vec!["first:down", "second:down"]);

    let (mut host, trail) = two(true);
    host.prepare();
    drain(&trail);
    assert!(host.key("a").response.consumed);
    assert_eq!(drain(&trail), vec!["first:key"]);
    let before = host.selection();
    host.pointer(PointerInput::down((10.0, 5.0)));
    assert_eq!(drain(&trail), vec!["first:down"]);
    host.pointer(PointerInput::moved((100.0, 5.0), true));
    assert_eq!(host.selection(), before, "a consumed press selects nothing");
}

#[test]
fn a_key_reaches_the_extensions_that_own_input_and_the_view_handles_none() {
    let (mut host, trail) = two(false);
    host.prepare();
    host.set_input_owner(InputOwner::Extensions);
    drain(&trail);
    let before = host.selection();
    assert!(!host.key("right").response.consumed);
    assert_eq!(drain(&trail), vec!["first:key", "second:key"]);
    assert_eq!(host.selection(), before);
}

#[derive(Default)]
struct Shown(Vec<(PointerKind, usize, bool, bool)>);

impl Shown {
    fn note(&mut self, event: &PointerEvent) -> Handled {
        self.0
            .push((event.kind, event.pos, event.inside, event.dragging));
        Handled::Pass
    }
}

impl Extension for Shown {
    fn mouse_down(&mut self, event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.note(event)
    }

    fn mouse_move(&mut self, event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.note(event)
    }

    fn mouse_up(&mut self, event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.note(event)
    }
}

#[test]
fn a_pointer_event_reaches_the_extension_at_the_position_under_it_read_only_or_not() {
    for access in [Access::Writable, Access::ReadOnly] {
        let mut host = TestHost::new(paragraphs(&["Hello world foo bar", "second block here"]));
        host.editor.set_access(access).unwrap();
        host.add_feature(Feature::new("probe").extension(Shown::default))
            .unwrap();
        let shown = |host: &TestHost| host.extension::<Shown>().map(|s| s.0.clone());

        host.controller_mut().set_origin(None);
        host.pointer(PointerInput::down((65.0, 5.0)));
        assert_eq!(shown(&host), Some(vec![]), "no column, no position");

        host.controller_mut().set_origin(Some((0.0, 0.0)));
        host.pointer(PointerInput::down((65.0, 5.0)));
        let mut outside = PointerInput::moved((15.0, 35.0), true);
        outside.inside = false;
        host.pointer(outside);
        host.pointer(PointerInput::up((15.0, 35.0)));
        assert_eq!(
            shown(&host),
            Some(vec![
                (PointerKind::Down, 7, true, false),
                (PointerKind::Move, 22, false, true),
                (PointerKind::Up, 22, true, false),
            ]),
            "{access:?}"
        );
    }
}

#[test]
fn every_other_callback_reaches_every_extension_in_order() {
    let (mut host, trail) = two(true);
    host.prepare();
    assert_eq!(
        drain(&trail),
        vec![
            "first:focus",
            "second:focus",
            "first:prepaint",
            "second:prepaint"
        ]
    );
    host.prepare();
    assert_eq!(drain(&trail), vec!["first:prepaint", "second:prepaint"]);
    host.set_input_owner(InputOwner::Extensions);
    assert_eq!(drain(&trail), vec!["first:owner", "second:owner"]);
}

#[derive(Default)]
struct Frames(Vec<Frame>, Vec<GlyphRect>);

impl Extension for Frames {
    fn prepaint(&mut self, frame: &Frame, host: &mut Host<'_>) {
        self.0.push(*frame);
        self.1 = host.glyph_rects(Range::new(1, 6));
    }
}

#[test]
fn an_extensions_frame_is_numbered_and_timed_on_the_views_clock() {
    let mut host = TestHost::new(paragraphs(&["Hello world"]));
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    host.add_feature(Feature::new("probe").extension(Frames::default))
        .unwrap();
    host.prepare();
    let first = host.extension::<Frames>().unwrap().0[0].viewport;
    let padding = host.layout.typography().padding;
    assert_eq!((first.y, first.height), (-padding, host.size.1));
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    let measured =
        host.layout
            .glyph_rects_for_range(host.editor.document(), Range::new(1, 6), &shaper);
    assert_eq!(host.extension::<Frames>().unwrap().1, measured);
    clock.advance(40);
    host.set_input_owner(InputOwner::Extensions);
    host.prepare();
    host.set_reduced_motion(false);
    host.prepare();
    let seen: Vec<_> = host
        .extension::<Frames>()
        .unwrap()
        .0
        .iter()
        .map(|f| (f.frame, f.dt, f.input, f.reduced_motion))
        .collect();
    assert_eq!(
        seen,
        vec![
            (1, Duration::ZERO, InputOwner::View, true),
            (2, Duration::from_millis(40), InputOwner::Extensions, true),
            (3, Duration::ZERO, InputOwner::Extensions, false),
        ]
    );
}

struct Revealer(Range);

impl Extension for Revealer {
    fn key_down(&mut self, _key: &Keystroke, host: &mut Host<'_>) -> Handled {
        host.reveal_range(self.0);
        Handled::Consumed
    }
}

#[test]
fn a_range_an_extension_asks_for_is_revealed_by_the_next_frame() {
    let mut host = TestHost::new(numbered(60));
    host.prepare();
    let far = host.editor.document().block(50).unwrap().range;
    let far = Range::new(far.start + 1, far.end);
    host.add_feature(Feature::new("probe").extension(move || Revealer(far)))
        .unwrap();
    host.key("right");
    assert_eq!(host.frame_state().scroll_y(), 0.0, "not before the frame");

    host.prepare();
    let scroll = host.frame_state().scroll_y();
    let shaper = proseframe::view::MonoShaper { advance: 10.0 };
    let rects = host
        .layout
        .glyph_rects_for_range(host.editor.document(), far, &shaper);
    let bottom = rects
        .iter()
        .map(|r| r.rect.bottom())
        .fold(f32::MIN, f32::max);
    let typography = host.layout.typography();
    let viewport_bottom = scroll - typography.padding + host.size.1;
    let margin = typography.caret.reveal_margin;
    assert!(
        (bottom + margin - viewport_bottom).abs() < 0.5,
        "{bottom} + {margin} at the bottom edge, {viewport_bottom}"
    );

    host.prepare();
    assert_eq!(host.frame_state().scroll_y(), scroll, "one ask, one move");
}

struct Applied(usize);

impl Plugin for Applied {
    fn finished(&mut self, _request: &Request<'_>, outcome: &Outcome, _doc: &Read<'_>) {
        if outcome.is_applied() {
            self.0 += 1;
        }
    }
}

static APPLIED: PluginKey<Applied> = PluginKey::new("test.applied");

struct HideFirstLetter;

impl HiddenText for HideFirstLetter {
    fn hidden(&self, _doc: &Contents) -> Vec<HiddenRange> {
        vec![HiddenRange::folded(Range::new(1, 2))]
    }
}

struct MarkTheEnd;

impl DrawnText for MarkTheEnd {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        vec![DrawnRun::new(doc.len(), "¶")]
    }
}

#[derive(Debug, PartialEq)]
struct Seen {
    composing: bool,
    hidden: Vec<Range>,
    drawn: Option<(ChangeMark, u64, u64)>,
    applied: Option<usize>,
}

struct Reads(Rc<RefCell<Vec<Seen>>>);

impl Extension for Reads {
    fn prepaint(&mut self, _frame: &Frame, host: &mut Host<'_>) {
        let read = host.read();
        let seen = Seen {
            composing: read.is_composing(),
            hidden: read.hidden().spans().to_vec(),
            drawn: read.drawn().stamp(),
            applied: host.plugin(&APPLIED).map(|applied| applied.0),
        };
        self.0.borrow_mut().push(seen);
    }
}

#[test]
fn an_extension_reads_the_composition_what_is_hidden_and_drawn_and_its_plugins_state() {
    let mut host = TestHost::new(paragraphs(&["abc"]));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let kept = seen.clone();
    host.add_feature(
        Feature::new("reads")
            .plugin(&APPLIED, || Applied(0))
            .hide(HideFirstLetter)
            .drawn(MarkTheEnd)
            .extension(move || Reads(kept.clone())),
    )
    .unwrap();
    let frame = |host: &mut TestHost| {
        host.prepare();
        seen.borrow_mut()
            .pop()
            .expect("the extension's prepaint ran")
    };
    let first = frame(&mut host);
    host.select(4, 4);
    assert!(host.type_text("d"));
    let typed = frame(&mut host);
    host.editor.begin_composition().unwrap();
    host.editor.update_composition("n", 1).unwrap();
    let composing = frame(&mut host);
    assert_eq!(
        (first.composing, typed.composing, composing.composing),
        (false, false, true)
    );
    assert_eq!(first.hidden, [Range::new(1, 2)]);
    assert!(first.drawn.is_some());
    assert_ne!(
        first.drawn, typed.drawn,
        "typing moves the drawn text's stamp"
    );
    assert_eq!(first.applied, Some(0));
    assert!(typed.applied > first.applied, "{:?}", typed.applied);
}
