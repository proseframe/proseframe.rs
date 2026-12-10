use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::paragraphs;
use crate::view::view_rig::{BORDER, typography};
use std::rc::Rc;

use proseframe::adapter::front_end::paint;
use proseframe::adapter::front_end::paint::{Decorations, ExposedBlock, Step};
use proseframe::extension::layout::{BlockLayout, DocumentLayout};
use proseframe::model::{BlockType, Document, Mark, builtin, testing};
use proseframe::view::theme::Theme;
use proseframe::view::typography::Typography;
use proseframe::view::{MonoShaper, Rect};

type Placed = (usize, (f32, f32), Rc<BlockLayout>);

fn laid_out(doc: &Document) -> (DocumentLayout, Vec<Placed>) {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.sync(doc);
    layout.layout_all(doc, &SHAPER);
    let blocks = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    (layout, blocks)
}

fn exposed(blocks: &[Placed]) -> Vec<ExposedBlock<'_>> {
    blocks
        .iter()
        .map(|(index, origin, layout)| ExposedBlock {
            index: *index,
            origin: *origin,
            layout: layout.as_ref(),
        })
        .collect()
}

fn names(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|s| match s {
            Step::BeginLayer => "begin-layer".to_owned(),
            Step::EndLayer => "end-layer".to_owned(),
            Step::Quad(_) => "quad".to_owned(),
            Step::Polyline { .. } => "polyline".to_owned(),
            Step::Shadow { .. } => "shadow".to_owned(),
            Step::Caret(_) => "caret".to_owned(),
            Step::BlockRenderer { .. } => "block-renderer".to_owned(),
            Step::Marker { .. } => "marker".to_owned(),
            Step::Text { .. } => "text".to_owned(),
            Step::Atom { .. } => "atom".to_owned(),
            Step::Layer(layer) => format!("layer-{layer:?}"),
            Step::Node { over: false, .. } => "node".to_owned(),
            Step::Node { over: true, .. } => "node-over".to_owned(),
            Step::Inline { over: false, .. } => "inline".to_owned(),
            Step::Inline { over: true, .. } => "inline-over".to_owned(),
            Step::Fade { steps, .. } => format!("fade{:?}", names(steps)),
            Step::Clip { steps, .. } => format!("clip{:?}", names(steps)),
            Step::Ellipsis(_) => "ellipsis".to_owned(),
        })
        .collect()
}

#[test]
fn a_plain_frame_is_the_hooks_in_order_with_one_text_step_per_block() {
    let doc = paragraphs(&["one", "two"]);
    let (_, blocks) = laid_out(&doc);
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );
    assert_eq!(
        names(&steps),
        vec![
            "begin-layer",
            "end-layer",
            "layer-BelowSelection",
            "layer-BelowText",
            "text",
            "text",
            "layer-AboveText",
            "layer-AboveCaret",
        ]
    );
}

#[test]
fn the_selection_goes_under_the_text_and_the_caret_over_everything() {
    let doc = paragraphs(&["one"]);
    let (_, blocks) = laid_out(&doc);
    let theme = Theme::light();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations {
            selection: vec![Rect::new(0.0, 0.0, 30.0, 20.0)],
            caret: Some(Rect::new(29.0, 0.0, 2.0, 20.0)),
            ..Decorations::default()
        },
        &theme,
        &typography(),
    );
    assert_eq!(
        names(&steps),
        vec![
            "begin-layer",
            "end-layer",
            "layer-BelowSelection",
            "quad",
            "layer-BelowText",
            "text",
            "layer-AboveText",
            "caret",
            "layer-AboveCaret",
        ]
    );
    let Step::Quad(selection) = &steps[3] else {
        panic!("a selection quad");
    };
    assert_eq!(selection.fill, theme.selection);
    assert_eq!(selection.radius, 0.0);
    let Step::Caret(caret) = &steps[7] else {
        panic!("a caret step");
    };
    assert_eq!(caret.fill, theme.caret);
    assert_eq!(caret.rect, Rect::new(29.0, 0.0, 2.0, 20.0));
}

#[test]
fn a_code_block_is_a_rounded_panel_below_everything() {
    let mut doc = testing::fresh();
    doc.insert(1, "let x = 1").unwrap();
    doc.set_block_type(0, BlockType::CodeBlock).unwrap();
    doc.take_changes();
    let (_, blocks) = laid_out(&doc);
    let theme = Theme::light();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &theme,
        &typography(),
    );
    assert_eq!(names(&steps)[..3], ["begin-layer", "quad", "end-layer"]);
    let Step::Quad(panel) = &steps[1] else {
        panic!("a panel");
    };
    assert_eq!(panel.radius, typography().code_block_radius);
    assert_eq!(panel.fill, theme.code_block_background);
    assert_eq!(panel.border_width, 0.0);
}

#[test]
fn a_quotation_gets_a_bar_at_its_left_edge_as_tall_as_its_rows() {
    let mut doc = testing::fresh();
    doc.insert(1, "quoted").unwrap();
    doc.set_block_type(0, BlockType::Blockquote).unwrap();
    doc.take_changes();
    let (_, blocks) = laid_out(&doc);
    let theme = Theme::light();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &theme,
        &typography(),
    );
    let names = names(&steps);
    let bar = names.iter().position(|n| n == "quad").expect("a bar");
    assert_eq!(names[bar - 1], "layer-BelowText");
    assert_eq!(names[bar + 1], "text");
    let Step::Quad(bar) = &steps[bar] else {
        unreachable!()
    };
    let layout = blocks[0].2.as_ref();
    assert_eq!(bar.fill, theme.quote_bar);
    assert_eq!(bar.rect, paint::quote_bar(layout, 0.0, 0.0, &typography()));
    assert_eq!(
        bar.rect.x, 0.0,
        "at the block's left edge, inside the inset"
    );
    assert_eq!(bar.rect.width, (layout.text_x * 0.15).clamp(2.0, 4.0));
    assert_eq!(bar.rect.height, layout.style.line_height);
}

#[test]
fn a_list_item_gets_a_marker_left_of_its_text_column() {
    let mut doc = testing::fresh();
    doc.insert(1, "item").unwrap();
    doc.set_block_type(0, BlockType::bullet(0)).unwrap();
    doc.take_changes();
    let (_, blocks) = laid_out(&doc);
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );
    let marker = steps
        .iter()
        .find_map(|s| match s {
            Step::Marker { exposed, origin } => Some((*exposed, *origin)),
            _ => None,
        })
        .expect("a marker");
    let layout = blocks[0].2.as_ref();
    let width = layout.marker.as_ref().unwrap().shaped.width;
    assert_eq!(marker.0, 0);
    assert_eq!(
        marker.1,
        (
            layout.text_x - paint::marker_gap(layout, &typography()) - width,
            layout.text_y
        ),
        "right-aligned in the indent, a gap short of the text column"
    );
    let order = names(&steps);
    let m = order.iter().position(|n| n == "marker").unwrap();
    assert_eq!(order[m + 1], "text");
}

#[test]
fn a_right_to_left_list_item_sets_its_indent_and_its_marker_on_the_right() {
    let mut doc = testing::fresh();
    doc.insert(1, "\u{05E9}\u{05DC}\u{05D5}\u{05DD}").unwrap();
    doc.set_block_type(0, BlockType::bullet(1)).unwrap();
    doc.take_changes();
    let (_, blocks) = laid_out(&doc);
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );
    let marker = steps
        .iter()
        .find_map(|s| match s {
            Step::Marker { origin, .. } => Some(*origin),
            _ => None,
        })
        .expect("a marker");
    let layout = blocks[0].2.as_ref();
    let indent = typography().list_indent * 2.0;
    assert_eq!(layout.text_x, 0.0, "no indent on the left");
    assert_eq!(layout.width - layout.text_x - layout.text_width, indent);
    assert_eq!(
        marker,
        (
            layout.text_x + layout.text_width + paint::marker_gap(layout, &typography()),
            layout.text_y
        ),
        "in the indent on the right, a gap past the text column"
    );
}

#[test]
fn a_tables_wash_goes_under_its_hairlines_and_both_under_its_frame() {
    let theme = Theme::light();
    let doc = paragraphs(&["one"]);
    let (_, blocks) = laid_out(&doc);
    let table = paint::Table {
        frame: Rect::new(0.0, 0.0, 200.0, 60.0),
        headers: vec![Rect::new(0.0, 0.0, 100.0, 30.0)],
        rules: vec![Rect::new(0.0, 30.0, 200.0, BORDER)],
        resize_handle: Some(Rect::new(99.0, 0.0, BORDER, 60.0)),
    };
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations {
            tables: vec![table],
            ..Decorations::default()
        },
        &theme,
        &typography(),
    );
    let quads: Vec<&paint::Quad> = steps
        .iter()
        .filter_map(|s| match s {
            Step::Quad(q) => Some(q),
            _ => None,
        })
        .collect();
    assert_eq!(quads.len(), 4, "wash, hairline, frame, resize preview");
    assert_eq!(quads[0].fill, theme.table_header_background);
    assert_eq!(quads[1].fill, theme.table_border);
    assert_eq!(quads[2].border, theme.table_border);
    assert_eq!(quads[2].border_width, BORDER);
    assert_eq!(quads[2].fill, proseframe::view::theme::Color::TRANSPARENT);
    assert_eq!(quads[3].fill, theme.table_resize_handle);
    let order = names(&steps);
    let last = order.iter().rposition(|n| n == "quad").unwrap();
    assert_eq!(order[last - 1], "layer-AboveText");
    assert_eq!(order[last + 1], "layer-AboveCaret");
}

#[test]
fn a_claimed_block_gets_its_renderer_and_no_decoration_of_the_views_own() {
    struct Claim;
    impl proseframe::extension::BlockRenderer for Claim {
        fn paint(
            &self,
            _block: &proseframe::extension::BlockInfo<'_>,
            _bounds: Rect,
            _painter: &mut dyn proseframe::extension::Painter,
        ) {
        }
    }

    let mut doc = testing::fresh();
    doc.insert(1, "quoted").unwrap();
    doc.set_block_type(0, BlockType::Blockquote).unwrap();
    doc.take_changes();
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.set_block_renderer(proseframe::model::builtin::PARAGRAPH, Rc::new(Claim));
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let blocks: Vec<Placed> = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );
    assert_eq!(
        names(&steps),
        vec![
            "begin-layer",
            "block-renderer",
            "end-layer",
            "layer-BelowSelection",
            "layer-BelowText",
            "text",
            "layer-AboveText",
            "layer-AboveCaret",
        ]
    );
}

use std::cell::RefCell;

use proseframe::adapter::front_end::paint::{Hooks, PaintParts, Quad};
use proseframe::extension::{Frame, Layer, Painter, Slot};

#[derive(Clone, Debug, PartialEq)]
enum Draw {
    Layer(Vec<Draw>),
    Quad(Quad),
    Polyline(Vec<(f32, f32)>, f32, proseframe::view::theme::Color),
    BlockRenderer(usize, Rect),
    Marker(usize, (f32, f32)),
    Text(usize, (f32, f32)),
    Atom(usize, usize, Rect, bool),
    Paint(Layer),
}

#[derive(Default)]
struct Log {
    open: RefCell<Vec<Vec<Draw>>>,
}

impl Log {
    fn new() -> Log {
        Log {
            open: RefCell::new(vec![Vec::new()]),
        }
    }

    fn push(&self, draw: Draw) {
        self.open.borrow_mut().last_mut().unwrap().push(draw);
    }

    fn open_layer(&self) {
        self.open.borrow_mut().push(Vec::new());
    }

    fn close_layer(&self) {
        let inner = self.open.borrow_mut().pop().unwrap();
        self.push(Draw::Layer(inner));
    }

    fn finish(&self) -> Vec<Draw> {
        let mut open = self.open.borrow_mut();
        assert_eq!(open.len(), 1, "every layer closed");
        std::mem::take(&mut open[0])
    }
}

struct RecordingPainter<'a> {
    log: &'a Log,
    frame: Frame,
    blocks: Vec<Placed>,
}

impl Painter for RecordingPainter<'_> {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn origin(&self) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn exposed_blocks(&self) -> &[Placed] {
        &self.blocks
    }

    fn request_animation_frame(&mut self) {}

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: proseframe::view::theme::Color) {
        self.fill_bordered_rect(
            rect,
            radius,
            color,
            0.0,
            proseframe::view::theme::Color::TRANSPARENT,
        );
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: proseframe::view::theme::Color,
        border_width: f32,
        border: proseframe::view::theme::Color,
    ) {
        let quad = Quad {
            rect,
            radius,
            fill,
            border_width,
            border,
        };
        self.log.push(Draw::Quad(quad));
    }

    fn draw_label(
        &mut self,
        _rect: Rect,
        _text: &str,
        _family: &str,
        _size: f32,
        _color: proseframe::view::theme::Color,
    ) {
    }

    fn measure_label(&self, text: &str, _family: &str, _size: f32) -> f32 {
        text.chars().count() as f32 * SHAPER.advance
    }

    fn stroke_polyline(
        &mut self,
        points: &[(f32, f32)],
        width: f32,
        color: proseframe::view::theme::Color,
    ) {
        if !proseframe::extension::polyline_is_drawable(points, width, color) {
            return;
        }
        self.log.push(Draw::Polyline(points.to_vec(), width, color));
    }

    fn backend(&mut self) -> &mut dyn std::any::Any {
        unimplemented!("the recording painter has no backend")
    }
}

struct RecordingHooks<'a> {
    log: &'a Log,
    typography: Typography,
    caret_visible: bool,
}

impl Hooks for RecordingHooks<'_> {
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) {
        self.log.open_layer();
        body(painter, self);
        self.log.close_layer();
    }

    fn parts(&mut self) -> PaintParts<'_> {
        PaintParts {
            extensions: &mut [],
            annotations: &[],
            typography: &self.typography,
            caret_visible: self.caret_visible,
            nodes: &[],
        }
    }

    fn block_renderer(&mut self, exposed: usize, bounds: Rect, _painter: &mut dyn Painter) {
        self.log.push(Draw::BlockRenderer(exposed, bounds));
    }

    fn marker(&mut self, exposed: usize, origin: (f32, f32), _painter: &mut dyn Painter) {
        self.log.push(Draw::Marker(exposed, origin));
    }

    fn text(&mut self, exposed: usize, origin: (f32, f32), _painter: &mut dyn Painter) {
        self.log.push(Draw::Text(exposed, origin));
    }

    fn atom(
        &mut self,
        exposed: usize,
        offset: usize,
        bounds: Rect,
        selected: bool,
        _painter: &mut dyn Painter,
    ) {
        self.log.push(Draw::Atom(exposed, offset, bounds, selected));
    }

    fn paint_layer(&mut self, layer: Layer, _painter: &mut dyn Painter) {
        self.log.push(Draw::Paint(layer));
    }
}

fn frame() -> Frame {
    let mut frame = Frame::new(Rect::new(0.0, 0.0, 400.0, 600.0));
    frame.frame = 1;
    frame
}

fn drive(steps: &[Step], blocks: &[Placed], caret_visible: bool) -> Vec<Draw> {
    let log = Log::new();
    let mut painter = RecordingPainter {
        log: &log,
        frame: frame(),
        blocks: blocks.to_vec(),
    };
    let mut hooks = RecordingHooks {
        log: &log,
        typography: Typography::default(),
        caret_visible,
    };
    paint::run(steps, &mut painter, &mut hooks);
    log.finish()
}

fn drawn(draws: &[Draw]) -> Vec<String> {
    draws
        .iter()
        .map(|d| match d {
            Draw::Layer(inner) => format!("layer[{}]", drawn(inner).join(", ")),
            Draw::Quad(_) => "quad".to_owned(),
            Draw::Polyline(points, ..) => format!("polyline-{}", points.len()),
            Draw::BlockRenderer(..) => "block-renderer".to_owned(),
            Draw::Marker(..) => "marker".to_owned(),
            Draw::Text(..) => "text".to_owned(),
            Draw::Atom(..) => "atom".to_owned(),
            Draw::Paint(layer) => format!("paint-{layer:?}").to_lowercase(),
        })
        .collect()
}

struct Claim;

impl proseframe::extension::BlockRenderer for Claim {
    fn paint(
        &self,
        _block: &proseframe::extension::BlockInfo<'_>,
        _bounds: Rect,
        _painter: &mut dyn Painter,
    ) {
    }
}

fn every_kind() -> (DocumentLayout, Vec<Placed>) {
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("citation").atomic())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "let x = 1").unwrap();
    doc.set_block_type(0, BlockType::CodeBlock).unwrap();
    for text in ["run code here", "quoted", "item", "ab", "claimed"] {
        doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        doc.insert(doc.len(), text).unwrap();
    }
    doc.set_block_type(2, BlockType::Blockquote).unwrap();
    doc.set_block_type(3, BlockType::bullet(0)).unwrap();
    doc.set_block_type(5, BlockType::heading(1).unwrap())
        .unwrap();
    let start = doc.block(1).unwrap().range.start;
    doc.set_mark(
        start + 4..start + 8,
        &proseframe::model::Mark::flag(proseframe::model::builtin::CODE),
        true,
    )
    .unwrap();
    let at = doc.block(4).unwrap().range.start + 2;
    doc.insert_atom(
        at,
        "citation",
        &proseframe::model::Payload::new().with("text", "(Ford 2021)"),
    )
    .unwrap();
    doc.take_changes();

    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.set_block_renderer(proseframe::model::builtin::HEADING, Rc::new(Claim));
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let blocks = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    (layout, blocks)
}

#[test]
fn tinted_selection_rectangles_take_their_tint() {
    let doc = paragraphs(&["one", "two", "three"]);
    let (_, blocks) = laid_out(&doc);
    let theme = Theme::light();
    let tint = proseframe::view::theme::Color::rgb(0x00aa55);
    let other = proseframe::view::theme::Color::rgb(0x5500aa);
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations {
            selection: vec![
                Rect::new(0.0, 0.0, 30.0, 20.0),
                Rect::new(0.0, 30.0, 30.0, 20.0),
                Rect::new(0.0, 60.0, 50.0, 20.0),
            ],
            selection_tints: vec![(1, tint)],
            node_selection: Some(Rect::new(0.0, 0.0, 100.0, 80.0)),
            node_selection_tint: Some(other),
            ..Decorations::default()
        },
        &theme,
        &typography(),
    );
    let fills: Vec<_> = steps
        .iter()
        .filter_map(|s| match s {
            Step::Quad(q) => Some(q.fill),
            _ => None,
        })
        .collect();
    assert_eq!(fills, vec![theme.selection, tint, theme.selection, other]);
}

fn every_decoration() -> Decorations {
    Decorations {
        selection: vec![Rect::new(0.0, 0.0, 30.0, 20.0)],
        selection_tints: Vec::new(),
        cell_selection: Some(Rect::new(0.0, 100.0, 100.0, 40.0)),
        tables: vec![paint::Table {
            frame: Rect::new(0.0, 100.0, 200.0, 60.0),
            headers: vec![Rect::new(0.0, 100.0, 100.0, 30.0)],
            rules: vec![Rect::new(0.0, 130.0, 200.0, BORDER)],
            resize_handle: Some(Rect::new(99.0, 100.0, BORDER, 60.0)),
        }],
        composition: vec![Rect::new(0.0, 40.0, 20.0, 1.0)],
        caret: Some(Rect::new(29.0, 0.0, 2.0, 20.0)),
        gap_cursor: None,
        selected_atoms: vec![(4, 1)],
        node_selection: None,
        node_selection_tint: None,
        nodes: Vec::new(),
        faded: Vec::new(),
        faded_nodes: Vec::new(),
        faded_tables: Vec::new(),
        clamp: None,
        strokes: Vec::new(),
        shadows: Vec::new(),
    }
}

fn step_quads(steps: &[Step]) -> Vec<Quad> {
    steps
        .iter()
        .filter_map(|s| match s {
            Step::Quad(q) | Step::Caret(q) => Some(*q),
            _ => None,
        })
        .collect()
}

fn drawn_quads(draws: &[Draw]) -> Vec<Quad> {
    draws
        .iter()
        .flat_map(|d| match d {
            Draw::Layer(inner) => drawn_quads(inner),
            Draw::Quad(q) => vec![*q],
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn the_driver_draws_every_kind_of_step_in_the_list_s_order() {
    let (_layout, blocks) = every_kind();
    let steps = paint::steps(
        &exposed(&blocks),
        &every_decoration(),
        &Theme::light(),
        &typography(),
    );
    assert_eq!(
        names(&steps),
        vec![
            "begin-layer",
            "quad",
            "quad",
            "block-renderer",
            "end-layer",
            "quad",
            "quad",
            "quad",
            "layer-BelowSelection",
            "quad",
            "quad",
            "layer-BelowText",
            "text",
            "text",
            "quad",
            "text",
            "marker",
            "text",
            "text",
            "text",
            "atom",
            "layer-AboveText",
            "quad",
            "quad",
            "caret",
            "layer-AboveCaret",
        ]
    );

    let draws = drive(&steps, &blocks, true);
    assert_eq!(
        drawn(&draws),
        vec![
            "layer[quad, quad, block-renderer]".to_owned(),
            "quad".to_owned(),
            "quad".to_owned(),
            "quad".to_owned(),
            "paint-belowselection".to_owned(),
            "quad".to_owned(),
            "quad".to_owned(),
            "paint-belowtext".to_owned(),
            "text".to_owned(),
            "text".to_owned(),
            "quad".to_owned(),
            "text".to_owned(),
            "marker".to_owned(),
            "text".to_owned(),
            "text".to_owned(),
            "text".to_owned(),
            "atom".to_owned(),
            "paint-abovetext".to_owned(),
            "quad".to_owned(),
            "quad".to_owned(),
            "quad".to_owned(),
            "paint-abovecaret".to_owned(),
        ]
    );

    assert_eq!(drawn_quads(&draws), step_quads(&steps));
}

#[test]
fn the_hooks_decide_whether_the_caret_is_drawn_and_nothing_else_moves() {
    let (_layout, blocks) = every_kind();
    let steps = paint::steps(
        &exposed(&blocks),
        &every_decoration(),
        &Theme::light(),
        &typography(),
    );
    let with = drive(&steps, &blocks, true);
    let without = drive(&steps, &blocks, false);
    let caret = step_quads(&steps).len() - 1;
    assert_eq!(drawn_quads(&with).len(), caret + 1);
    assert_eq!(
        drawn_quads(&without),
        drawn_quads(&with)[..caret],
        "one quad fewer, and it is the last one: the caret"
    );
    let names = |draws: &[Draw]| -> Vec<String> {
        drawn(draws).into_iter().filter(|n| n != "quad").collect()
    };
    assert_eq!(names(&without), names(&with));
}

#[test]
fn the_hooks_are_told_which_block_and_which_atom_each_step_is_for() {
    let (_layout, blocks) = every_kind();
    let steps = paint::steps(
        &exposed(&blocks),
        &every_decoration(),
        &Theme::light(),
        &typography(),
    );
    let draws = drive(&steps, &blocks, true);
    let flat = |draws: &[Draw]| -> Vec<Draw> {
        draws
            .iter()
            .flat_map(|d| match d {
                Draw::Layer(inner) => inner.clone(),
                other => vec![other.clone()],
            })
            .collect()
    };
    let draws = flat(&draws);
    let renderer = draws
        .iter()
        .find_map(|d| match d {
            Draw::BlockRenderer(exposed, bounds) => Some((*exposed, *bounds)),
            _ => None,
        })
        .expect("the claimed block's renderer");
    assert_eq!(renderer.0, 5);
    let (_, (bx, by), layout) = &blocks[5];
    assert_eq!(renderer.1, Rect::new(*bx, *by, layout.width, layout.height));
    let marker = draws
        .iter()
        .find_map(|d| match d {
            Draw::Marker(exposed, at) => Some((*exposed, *at)),
            _ => None,
        })
        .expect("the list item's marker");
    assert_eq!(marker.0, 3);
    let atom = draws
        .iter()
        .find_map(|d| match d {
            Draw::Atom(exposed, offset, bounds, selected) => {
                Some((*exposed, *offset, *bounds, *selected))
            }
            _ => None,
        })
        .expect("the atom");
    assert_eq!((atom.0, atom.1, atom.3), (4, 1, true));
    let (_, (bx, by), layout) = &blocks[4];
    assert_eq!(Some(atom.2), paint::atom_cell(layout, 1, *bx, *by));
}

struct DrawsNoRules(MonoShaper);

impl proseframe::extension::shaper::Shaper for DrawsNoRules {
    fn glyph_detail(&self) -> proseframe::extension::shaper::GlyphDetail {
        self.0.glyph_detail()
    }

    fn shape(
        &self,
        request: &proseframe::adapter::front_end::shaper::ShapeRequest<'_>,
    ) -> proseframe::adapter::front_end::shaper::ShapedText {
        self.0.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: proseframe::view::theme::Color,
    ) -> proseframe::adapter::front_end::shaper::ShapedMarker {
        self.0.shape_label(text, family, font_size, color)
    }

    fn draws_decorations(&self) -> bool {
        false
    }
}

#[test]
fn the_view_draws_the_rules_for_a_shaper_that_does_not() {
    let mut doc = paragraphs(&["plain struck linked"]);
    doc.set_mark(7..13, &Mark::flag(builtin::STRIKETHROUGH), true)
        .unwrap();
    doc.set_mark(
        14..20,
        &Mark::with_attr(builtin::LINK, "href", "https://example.org"),
        true,
    )
    .unwrap();
    doc.take_changes();

    let shaper = DrawsNoRules(SHAPER);
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.sync(&doc);
    layout.layout_all(&doc, &shaper);
    let blocks: Vec<Placed> = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let theme = Theme::light();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &theme,
        &typography(),
    );

    let order = names(&steps);
    let text_at = order.iter().position(|s| s == "text").expect("a text step");
    assert!(
        order[..text_at].iter().all(|s| s != "quad"),
        "no rule below the text: {order:?}"
    );
    assert_eq!(order[text_at + 1..text_at + 3], ["quad", "quad"]);

    let quads = step_quads(&steps[text_at + 1..text_at + 3]);
    let (strike, link) = (quads[0], quads[1]);
    assert_eq!(strike.fill, theme.decoration);
    assert_eq!(link.fill, theme.link);
    assert_eq!(strike.rect.width, 60.0);
    assert_eq!(link.rect.width, 60.0);
    assert_eq!(strike.rect.height, 1.0);
    assert_eq!(link.rect.height, 1.0);
    let baseline = blocks[0].2.baseline_y(blocks[0].1.1, 0);
    assert!(
        strike.rect.y < baseline,
        "the strikethrough crosses the ink"
    );
    assert!(
        link.rect.y > baseline,
        "the underline is below the baseline"
    );

    let mut baked = DocumentLayout::new(typography());
    baked.set_width(400.0);
    baked.sync(&doc);
    baked.layout_all(&doc, &SHAPER);
    let baked_blocks: Vec<Placed> = baked
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let baked_steps = paint::steps(
        &exposed(&baked_blocks),
        &Decorations::default(),
        &theme,
        &typography(),
    );
    assert!(
        names(&baked_steps).iter().all(|s| s != "quad"),
        "the shaper draws them: {:?}",
        names(&baked_steps)
    );
}

struct BareHooks {
    typography: Typography,
    annotations: Vec<proseframe::extension::frame::MeasuredAnnotation>,
    extensions: Vec<Box<dyn proseframe::extension::Extension>>,
}

impl Hooks for BareHooks {
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) {
        body(painter, self);
    }

    fn marker(&mut self, _exposed: usize, _origin: (f32, f32), _painter: &mut dyn Painter) {}

    fn text(&mut self, _exposed: usize, _origin: (f32, f32), _painter: &mut dyn Painter) {}

    fn parts(&mut self) -> PaintParts<'_> {
        PaintParts {
            extensions: &mut self.extensions,
            annotations: &self.annotations,
            typography: &self.typography,
            caret_visible: false,
            nodes: &[],
        }
    }
}

#[derive(Default)]
struct Calls(RefCell<Vec<&'static str>>);

struct MarkingBlockRenderer(Rc<Calls>);
impl proseframe::extension::BlockRenderer for MarkingBlockRenderer {
    fn paint(
        &self,
        _block: &proseframe::extension::BlockInfo<'_>,
        _bounds: Rect,
        _painter: &mut dyn Painter,
    ) {
        self.0.0.borrow_mut().push("block-renderer");
    }
}

struct MarkingInlineRenderer(Rc<Calls>);
impl proseframe::extension::InlineRenderer for MarkingInlineRenderer {
    fn paint(
        &self,
        _atom: &proseframe::extension::AtomInfo<'_>,
        _bounds: Rect,
        _painter: &mut dyn Painter,
    ) {
        self.0.0.borrow_mut().push("inline-renderer");
    }
}

struct MarkingExtension(Rc<Calls>);
impl proseframe::extension::Extension for MarkingExtension {
    fn slots(&self) -> Vec<Slot> {
        vec![
            Layer::BelowSelection.into(),
            Layer::BelowText.into(),
            Layer::AboveCaret.into(),
        ]
    }

    fn paint(&mut self, slot: Slot, canvas: &mut proseframe::extension::Canvas<'_>) {
        if slot.layer == Layer::BelowSelection {
            for _ in canvas.annotations_of("comment") {
                self.0.0.borrow_mut().push("annotation");
            }
            return;
        }
        self.0.0.borrow_mut().push("extension");
    }
}

struct MarkingSlots(Rc<Calls>);
impl proseframe::extension::Extension for MarkingSlots {
    fn slots(&self) -> Vec<Slot> {
        let mut slots: Vec<Slot> = (0..3)
            .map(|order| Slot::new(Layer::BelowText, order))
            .collect();
        slots.push(Layer::AboveCaret.into());
        slots
    }

    fn paint(&mut self, _slot: Slot, _canvas: &mut proseframe::extension::Canvas<'_>) {
        self.0.0.borrow_mut().push("slots");
    }
}

#[test]
fn the_hooks_dispatch_the_renderers_and_the_extensions_by_themselves() {
    let calls = Rc::new(Calls::default());
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("date").atomic())
        .unwrap();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "ab").unwrap();
    doc.split_block(doc.len(), BlockType::Blockquote).unwrap();
    doc.insert(doc.len(), "claimed").unwrap();
    let at = doc.block(0).unwrap().range.start + 2;
    doc.insert_atom(
        at,
        "date",
        &proseframe::model::Payload::new().with("text", "4 April"),
    )
    .unwrap();
    doc.take_changes();

    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.set_block_renderer(
        proseframe::model::builtin::PARAGRAPH,
        Rc::new(MarkingBlockRenderer(calls.clone())),
    );
    layout.set_inline_renderer("date", Rc::new(MarkingInlineRenderer(calls.clone())));
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let blocks: Vec<Placed> = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );

    let log = Log::new();
    let mut painter = RecordingPainter {
        log: &log,
        frame: frame(),
        blocks: blocks.clone(),
    };
    let mut hooks = BareHooks {
        typography: typography(),
        annotations: vec![proseframe::extension::frame::MeasuredAnnotation {
            id: proseframe::model::InstanceId::new("comment"),
            kind: "comment".to_owned(),
            payload: proseframe::model::Payload::new(),
            range: proseframe::model::Range::new(1, 3),
            rows: vec![proseframe::extension::layout::RangeRow {
                row: proseframe::extension::layout::RowRef { block: 0, row: 0 },
                line: Rect::new(0.0, 0.0, 20.0, 20.0),
                ink: Rect::new(0.0, 5.0, 20.0, 10.0),
                baseline: 13.0,
                ascent: 8.0,
                descent: 2.0,
                font_size: 10.0,
            }],
        }],
        extensions: vec![
            Box::new(MarkingExtension(calls.clone())),
            Box::new(MarkingSlots(calls.clone())),
        ],
    };
    paint::run(&steps, &mut painter, &mut hooks);

    assert_eq!(
        *calls.0.borrow(),
        vec![
            "block-renderer",
            "block-renderer",
            "annotation",
            "extension",
            "slots",
            "slots",
            "slots",
            "inline-renderer",
            "extension",
            "slots",
        ],
        "every registry was read and walked without a line of backend code"
    );
}

#[test]
fn an_atom_with_no_renderer_gets_a_chip_drawn_through_the_neutral_painter() {
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("date").atomic())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "ab").unwrap();
    let at = doc.block(0).unwrap().range.start + 2;
    doc.insert_atom(
        at,
        "date",
        &proseframe::model::Payload::new().with("text", "4 April"),
    )
    .unwrap();
    doc.take_changes();
    let (_, blocks) = laid_out(&doc);
    let theme = Theme::light();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &theme,
        &typography(),
    );

    let log = Log::new();
    let mut painter = RecordingPainter {
        log: &log,
        frame: frame(),
        blocks: blocks.clone(),
    };
    let mut hooks = BareHooks {
        typography: typography(),
        annotations: Vec::new(),
        extensions: Vec::new(),
    };
    paint::run(&steps, &mut painter, &mut hooks);
    let quads = drawn_quads(&log.finish());
    let chip = quads.last().expect("the chip's box");
    assert_eq!(chip.radius, typography().chip.radius);
    assert_eq!(chip.fill, theme.code_background);
}

fn parts_frame() -> (Vec<Step>, Vec<Placed>) {
    let doc = paragraphs(&["one two", "three"]);
    let (_, blocks) = laid_out(&doc);
    let decorations = Decorations {
        selection: vec![Rect::new(0.0, 0.0, 30.0, 20.0)],
        ..Decorations::default()
    };
    let steps = paint::steps(
        &exposed(&blocks),
        &decorations,
        &Theme::light(),
        &typography(),
    );
    (steps, blocks)
}

fn marking_hooks(calls: &Rc<Calls>) -> BareHooks {
    BareHooks {
        typography: typography(),
        annotations: Vec::new(),
        extensions: vec![
            Box::new(MarkingExtension(calls.clone())),
            Box::new(MarkingSlots(calls.clone())),
        ],
    }
}

#[test]
fn the_parts_in_order_draw_what_the_whole_list_draws() {
    let (steps, blocks) = parts_frame();
    let whole = {
        let calls = Rc::new(Calls::default());
        let log = Log::new();
        let mut painter = RecordingPainter {
            log: &log,
            frame: frame(),
            blocks: blocks.clone(),
        };
        let mut hooks = marking_hooks(&calls);
        paint::run(&steps, &mut painter, &mut hooks);
        (log.finish(), calls.0.borrow().clone())
    };
    let calls = Rc::new(Calls::default());
    let log = Log::new();
    let mut painter = RecordingPainter {
        log: &log,
        frame: frame(),
        blocks: blocks.clone(),
    };
    let mut hooks = marking_hooks(&calls);
    let parts = paint::parts(&steps, &hooks.extensions);
    for part in &parts {
        paint::run_part(&steps, part, &mut painter, &mut hooks);
    }
    assert_eq!((log.finish(), calls.0.borrow().clone()), whole);
    assert!(!whole.0.is_empty() && !whole.1.is_empty());
}

#[test]
fn a_layer_becomes_its_slot_groups_and_the_steps_between_are_the_views() {
    let (steps, _) = parts_frame();
    let calls = Rc::new(Calls::default());
    let hooks = marking_hooks(&calls);
    let parts = paint::parts(&steps, &hooks.extensions);
    let shape: Vec<String> = parts
        .iter()
        .map(|part| match part {
            paint::Part::Steps(range) => {
                assert!(
                    !steps[range.clone()]
                        .iter()
                        .any(|s| matches!(s, Step::Layer(_))),
                    "a layer is never inside a run of steps"
                );
                assert!(part.is_view_own(&steps), "plain blocks are the view's own");
                "steps".to_owned()
            }
            paint::Part::Group { slot, members } => {
                assert!(!part.is_view_own(&steps), "a group is the extensions'");
                format!("{:?}{}{members:?}", slot.layer, slot.order)
            }
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            "steps",
            "BelowSelection0[0]",
            "steps",
            "BelowText0[0, 1]",
            "BelowText1[1]",
            "BelowText2[1]",
            "steps",
            "AboveCaret0[0, 1]",
        ]
    );
}

#[test]
fn a_claimed_block_or_an_atom_is_not_the_views_own_drawing() {
    let calls = Rc::new(Calls::default());
    let mut schema = proseframe::model::Schema::builtin();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("date").atomic())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "ab").unwrap();
    let at = doc.block(0).unwrap().range.start + 2;
    doc.insert_atom(
        at,
        "date",
        &proseframe::model::Payload::new().with("text", "4 April"),
    )
    .unwrap();
    doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
    doc.insert(doc.len(), "claimed").unwrap();
    doc.take_changes();
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.set_block_renderer(
        proseframe::model::builtin::PARAGRAPH,
        Rc::new(MarkingBlockRenderer(calls.clone())),
    );
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let blocks: Vec<Placed> = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );
    let parts = paint::parts(&steps, &[]);
    let own: Vec<bool> = parts.iter().map(|p| p.is_view_own(&steps)).collect();
    assert_eq!(own.first(), Some(&false), "a renderer draws the boxes");
    let with_atom = |p: &&paint::Part| match p {
        paint::Part::Steps(r) => steps[r.clone()]
            .iter()
            .any(|s| matches!(s, Step::Atom { .. })),
        paint::Part::Group { .. } => false,
    };
    let atoms = parts.iter().find(with_atom).expect("the atom's run");
    assert!(
        !atoms.is_view_own(&steps),
        "the atom's run is not the view's own: {own:?}"
    );
}

use proseframe::adapter::front_end::paint::TextShadow;
use proseframe::model::{MarkSpec, Range, Schema};
use proseframe::view::look::{Ink, Line, Look, Shadow, Stroke, StrokePart};
use proseframe::view::theme::Color;

const TEAL: Color = Color::rgb(0x00796b);
const STYLED: &str = "ferry crossing";

fn styled(look: Look) -> (Vec<Step>, Rc<BlockLayout>) {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("styled")).unwrap();
    let text = format!("the {STYLED} to the pier");
    let mut doc =
        crate::view::view_rig::docs::document_of(schema, &[(BlockType::Paragraph, text.as_str())]);
    doc.set_mark(Range::new(5, 5 + STYLED.len()), &Mark::flag("styled"), true)
        .unwrap();
    doc.take_changes();
    let mut layout = DocumentLayout::new(typography());
    layout.set_mark_look("styled", look);
    layout.set_width(400.0);
    layout.sync(&doc);
    layout.layout_all(&doc, &SHAPER);
    let blocks: Vec<Placed> = layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect();
    let steps = paint::steps(
        &exposed(&blocks),
        &Decorations::default(),
        &Theme::light(),
        &typography(),
    );
    (steps, blocks[0].2.clone())
}

fn strokes(block: &BlockLayout) -> Vec<Stroke> {
    block
        .marked
        .iter()
        .flat_map(|run| run.strokes.iter().copied())
        .collect()
}

fn underlined(line: Line) -> Vec<Stroke> {
    strokes(&styled(Look::drawn().with_underline(line)).1)
}

#[test]
fn a_wavy_line_waves_across_its_whole_run_inside_its_band() {
    let (steps, block) = styled(Look::drawn().with_underline(Line::wavy(Ink::color(TEAL))));
    let bands = strokes(&block);
    let waves: Vec<_> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Polyline {
                points,
                width,
                color,
            } => Some((points, *width, *color)),
            _ => None,
        })
        .collect();
    assert_eq!((bands.len(), waves.len()), (1, 1));
    let (band, (points, width, color)) = (bands[0].rect, &waves[0]);
    assert_eq!(*color, TEAL);
    let (low, high) = (band.y + width / 2.0, band.y + band.height - width / 2.0);
    for &(x, y) in points.iter() {
        assert!(
            (low - 0.01..=high + 0.01).contains(&y),
            "({x}, {y}) is outside {low}..{high}"
        );
        assert!((band.x - 0.01..=band.x + band.width + 0.01).contains(&x));
    }
    let ys = points.iter().map(|p| p.1);
    let (top, bottom) = (
        ys.clone().fold(f32::MAX, f32::min),
        ys.fold(f32::MIN, f32::max),
    );
    assert!(
        top - low < 0.2 && high - bottom < 0.2,
        "it reaches both edges of its band"
    );
    assert_eq!(points.first().unwrap().0, band.x);
    assert_eq!(points.last().unwrap().0, band.x + band.width);
}

#[test]
fn a_double_line_is_two_lines_of_its_thickness_a_thickness_apart() {
    let lines = underlined(Line::double(Ink::color(TEAL)).thickness(2.0));
    assert_eq!(lines.len(), 2);
    let (upper, lower) = (lines[0].rect, lines[1].rect);
    assert_eq!((upper.height, lower.height), (2.0, 2.0));
    assert_eq!((upper.x, upper.width), (lower.x, lower.width));
    assert!((lower.y - (upper.y + upper.height) - 2.0).abs() < 0.01);
}

#[test]
fn a_dashed_line_repeats_equal_dashes_and_gaps_across_its_run() {
    let dashes = underlined(Line::dashed(Ink::color(TEAL)));
    assert!(dashes.len() > 3);
    let dash = dashes[0].rect.width;
    let pitch = dashes[1].rect.x - dashes[0].rect.x;
    assert!(pitch > dash, "dashes have gaps between them");
    for pair in dashes.windows(2) {
        assert!((pair[1].rect.x - pair[0].rect.x - pitch).abs() < 0.01);
        assert_eq!(pair[0].rect.y, pair[1].rect.y);
    }
    for stroke in &dashes[..dashes.len() - 1] {
        assert!((stroke.rect.width - dash).abs() < 0.01);
    }
}

#[test]
fn an_underline_below_the_descenders_sits_under_the_glyph_box_and_a_strikethrough_ignores_it() {
    let at = |line: Line| {
        let (_, block) = styled(Look::drawn().with_underline(line.clone()).with_strike(line));
        let glyph_bottom = block.text_y + block.glyph_box_top() + block.glyph_box_height();
        let part = |part: StrokePart| {
            let all = strokes(&block);
            all.iter().find(|s| s.part == part).unwrap().rect
        };
        (
            part(StrokePart::Underline),
            part(StrokePart::Strike),
            glyph_bottom,
        )
    };
    let (plain, struck, bottom) = at(Line::solid(Ink::color(TEAL)));
    let (below, struck_below, _) = at(Line::solid(Ink::color(TEAL)).below_descenders());
    assert!(plain.y < bottom);
    assert!((below.y - bottom).abs() < 0.01);
    assert_eq!(struck, struck_below);
}

#[test]
fn a_shadow_is_drawn_under_its_runs_glyphs_with_its_offset_and_ink() {
    let shade = Color::rgba(0x0000_0080);
    let (steps, block) = styled(
        Look::drawn().with_shadow(Shadow::new(Ink::color(shade)).offset(2.0, 3.0).blur(1.5)),
    );
    let text_at = steps
        .iter()
        .position(|s| matches!(s, Step::Text { .. }))
        .unwrap();
    let shadows: Vec<(usize, &TextShadow)> = steps
        .iter()
        .enumerate()
        .filter_map(|(i, s)| match s {
            Step::Shadow { shadow, .. } => Some((i, shadow)),
            _ => None,
        })
        .collect();
    assert_eq!(shadows.len(), 1);
    let (at, shadow) = shadows[0];
    assert!(at < text_at, "the shadow is drawn under the text");
    assert_eq!(&block.text[shadow.bytes.clone()], STYLED);
    assert_eq!(
        (shadow.offset, shadow.blur, shadow.color),
        ((2.0, 3.0), 1.5, shade)
    );
}
