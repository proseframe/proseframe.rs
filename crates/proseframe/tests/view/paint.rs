use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::{document_of, paragraphs};
use crate::view::view_rig::{BORDER, typography};
use std::cell::RefCell;
use std::rc::Rc;

use proseframe::adapter::front_end::paint;
use proseframe::adapter::front_end::paint::{
    Decorations, ExposedBlock, PaintParts, Quad, Scene, Step, TextShadow,
};
use proseframe::adapter::front_end::shaper::{ShapeRequest, ShapedMarker, ShapedText};
use proseframe::adapter::front_end::{Glyphs, PartKey, Surface};
use proseframe::extension::frame::MeasuredAnnotation;
use proseframe::extension::layout::{BlockLayout, DocumentLayout, RangeRow, RowRef};
use proseframe::extension::shaper::{GlyphDetail, Shaper};
use proseframe::extension::{
    AtomInfo, BlockInfo, BlockRenderer, Canvas, Extension, Frame, InlineRenderer, Layer, Painter,
    Slot,
};
use proseframe::model::{
    BlockType, Document, InstanceId, Mark, MarkSpec, Payload, Range, Schema, builtin, testing,
};
use proseframe::view::look::{Ink, Line, Look, Shadow, Stroke, StrokePart};
use proseframe::view::theme::{Color, Theme};
use proseframe::view::{MonoShaper, Rect};

type Placed = (usize, (f32, f32), Rc<BlockLayout>);

fn lay_out(
    doc: &Document,
    shaper: &dyn Shaper,
    setup: impl FnOnce(&mut DocumentLayout),
) -> Vec<Placed> {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    setup(&mut layout);
    layout.sync(doc);
    layout.layout_all(doc, shaper);
    layout
        .laid_out_places_in(-1000.0..10_000.0)
        .into_iter()
        .map(|(i, place, l)| (i, (place.x, place.y), l))
        .collect()
}

fn laid_out(doc: &Document) -> Vec<Placed> {
    lay_out(doc, &SHAPER, |_| {})
}

fn steps_of(blocks: &[Placed], decorations: &Decorations) -> Vec<Step> {
    let exposed: Vec<ExposedBlock<'_>> = blocks
        .iter()
        .map(|(index, origin, layout)| ExposedBlock {
            index: *index,
            origin: *origin,
            layout: layout.as_ref(),
        })
        .collect();
    paint::steps(&exposed, decorations, &Theme::light(), &typography())
}

fn plain_steps(doc: &Document) -> (Vec<Step>, Vec<Placed>) {
    let blocks = laid_out(doc);
    (steps_of(&blocks, &Decorations::default()), blocks)
}

fn single(text: &str, block: BlockType) -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, text).unwrap();
    doc.set_block_type(0, block).unwrap();
    doc.take_changes();
    doc
}

fn with_atom(marks: &[MarkSpec], claimed_after: bool) -> Document {
    let mut schema = Schema::builtin();
    for mark in marks {
        schema.add_mark(mark.clone()).unwrap();
    }
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "ab").unwrap();
    doc.insert_atom(
        doc.block(0).unwrap().range.start + 2,
        "date",
        &Payload::new().with("text", "4 April"),
    )
    .unwrap();
    if claimed_after {
        doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        doc.insert(doc.len(), "claimed").unwrap();
    }
    doc.take_changes();
    doc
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

fn step_quads(steps: &[Step]) -> Vec<Quad> {
    steps
        .iter()
        .filter_map(|s| match s {
            Step::Quad(q) | Step::Caret(q) => Some(*q),
            _ => None,
        })
        .collect()
}

fn marker_origin(steps: &[Step]) -> (f32, f32) {
    steps
        .iter()
        .find_map(|s| match s {
            Step::Marker { exposed, origin } => {
                assert_eq!(*exposed, 0);
                Some(*origin)
            }
            _ => None,
        })
        .expect("a marker")
}

struct Silent;

impl BlockRenderer for Silent {
    fn paint(&self, _: &BlockInfo<'_>, _: Rect, _: &mut dyn Painter) {}
}

#[test]
fn the_frame_puts_each_decoration_in_its_place_among_the_hooks() {
    const HOOKS_AND_TWO_TEXTS: &[&str] = &[
        "begin-layer",
        "end-layer",
        "layer-BelowSelection",
        "layer-BelowText",
        "text",
        "text",
        "layer-AboveText",
        "layer-AboveCaret",
    ];
    const SELECTED_AND_CARET: &[&str] = &[
        "begin-layer",
        "end-layer",
        "layer-BelowSelection",
        "quad",
        "layer-BelowText",
        "text",
        "layer-AboveText",
        "caret",
        "layer-AboveCaret",
    ];
    const CLAIMED: &[&str] = &[
        "begin-layer",
        "block-renderer",
        "end-layer",
        "layer-BelowSelection",
        "layer-BelowText",
        "text",
        "layer-AboveText",
        "layer-AboveCaret",
    ];
    let selected = Decorations {
        selection: vec![Rect::new(0.0, 0.0, 30.0, 20.0)],
        caret: Some(Rect::new(29.0, 0.0, 2.0, 20.0)),
        ..Decorations::default()
    };
    let quote = single("quoted", BlockType::Blockquote);
    let cases: [(&str, Vec<Placed>, &Decorations, &[&str]); 3] = [
        (
            "plain",
            laid_out(&paragraphs(&["one", "two"])),
            &Decorations::default(),
            HOOKS_AND_TWO_TEXTS,
        ),
        (
            "selection and caret",
            laid_out(&paragraphs(&["one"])),
            &selected,
            SELECTED_AND_CARET,
        ),
        (
            "claimed quotation",
            lay_out(&quote, &SHAPER, |l| {
                l.set_block_renderer(builtin::PARAGRAPH, Rc::new(Silent));
            }),
            &Decorations::default(),
            CLAIMED,
        ),
    ];
    for (name, blocks, decorations, want) in cases {
        assert_eq!(names(&steps_of(&blocks, decorations)), want, "{name}");
    }

    let theme = Theme::light();
    let steps = steps_of(&laid_out(&paragraphs(&["one"])), &selected);
    let (Step::Quad(selection), Step::Caret(caret)) = (&steps[3], &steps[7]) else {
        panic!("a selection quad and a caret step");
    };
    assert_eq!((selection.fill, selection.radius), (theme.selection, 0.0));
    assert_eq!(
        (caret.fill, caret.rect),
        (theme.caret, Rect::new(29.0, 0.0, 2.0, 20.0))
    );
}

#[test]
fn a_code_block_is_a_rounded_panel_below_everything() {
    let (steps, _) = plain_steps(&single("let x = 1", BlockType::CodeBlock));
    assert_eq!(names(&steps)[..3], ["begin-layer", "quad", "end-layer"]);
    let Step::Quad(panel) = &steps[1] else {
        panic!("a panel");
    };
    let theme = Theme::light();
    assert_eq!(panel.radius, typography().code_block_radius);
    assert_eq!(panel.fill, theme.code_block_background);
    assert_eq!(panel.border_width, 0.0);
}

#[test]
fn a_quotation_gets_a_bar_at_its_left_edge_as_tall_as_its_rows() {
    let (steps, blocks) = plain_steps(&single("quoted", BlockType::Blockquote));
    let names = names(&steps);
    let bar = names.iter().position(|n| n == "quad").expect("a bar");
    assert_eq!(names[bar - 1], "layer-BelowText");
    assert_eq!(names[bar + 1], "text");
    let Step::Quad(bar) = &steps[bar] else {
        unreachable!()
    };
    let layout = blocks[0].2.as_ref();
    assert_eq!(bar.fill, Theme::light().quote_bar);
    assert_eq!(bar.rect, paint::quote_bar(layout, 0.0, 0.0, &typography()));
    assert_eq!(
        bar.rect.x, 0.0,
        "at the block's left edge, inside the inset"
    );
    assert_eq!(bar.rect.width, (layout.text_x * 0.15).clamp(2.0, 4.0));
    assert_eq!(bar.rect.height, layout.style.line_height);
}

#[test]
fn a_list_items_marker_sits_in_its_indent_a_gap_from_the_text_column() {
    let (steps, blocks) = plain_steps(&single("item", BlockType::bullet(0)));
    let layout = blocks[0].2.as_ref();
    let width = layout.marker.as_ref().unwrap().shaped.width;
    assert_eq!(
        marker_origin(&steps),
        (
            layout.text_x - paint::marker_gap(layout, &typography()) - width,
            layout.text_y
        ),
        "right-aligned in the indent, a gap short of the text column"
    );
    let order = names(&steps);
    let m = order.iter().position(|n| n == "marker").unwrap();
    assert_eq!(order[m + 1], "text");

    let hebrew = single("\u{05E9}\u{05DC}\u{05D5}\u{05DD}", BlockType::bullet(1));
    let (steps, blocks) = plain_steps(&hebrew);
    let layout = blocks[0].2.as_ref();
    assert_eq!(layout.text_x, 0.0, "no indent on the left");
    assert_eq!(
        layout.width - layout.text_x - layout.text_width,
        typography().list_indent * 2.0
    );
    assert_eq!(
        marker_origin(&steps),
        (
            layout.text_x + layout.text_width + paint::marker_gap(layout, &typography()),
            layout.text_y
        ),
        "right to left: in the indent on the right, a gap past the text column"
    );
}

#[test]
fn a_tables_wash_goes_under_its_hairlines_and_both_under_its_frame() {
    let theme = Theme::light();
    let table = paint::Table {
        frame: Rect::new(0.0, 0.0, 200.0, 60.0),
        headers: vec![Rect::new(0.0, 0.0, 100.0, 30.0)],
        rules: vec![Rect::new(0.0, 30.0, 200.0, BORDER)],
        resize_handle: Some(Rect::new(99.0, 0.0, BORDER, 60.0)),
    };
    let steps = steps_of(
        &laid_out(&paragraphs(&["one"])),
        &Decorations {
            tables: vec![table],
            ..Decorations::default()
        },
    );
    let quads = step_quads(&steps);
    assert_eq!(quads.len(), 4, "wash, hairline, frame, resize preview");
    assert_eq!(quads[0].fill, theme.table_header_background);
    assert_eq!(quads[1].fill, theme.table_border);
    assert_eq!(
        (quads[2].border, quads[2].border_width, quads[2].fill),
        (theme.table_border, BORDER, Color::TRANSPARENT)
    );
    assert_eq!(quads[3].fill, theme.table_resize_handle);
    let order = names(&steps);
    let last = order.iter().rposition(|n| n == "quad").unwrap();
    assert_eq!(order[last - 1], "layer-AboveText");
    assert_eq!(order[last + 1], "layer-AboveCaret");
}

#[test]
fn tinted_selection_rectangles_take_their_tint() {
    let theme = Theme::light();
    let tint = Color::rgb(0x00aa55);
    let other = Color::rgb(0x5500aa);
    let steps = steps_of(
        &laid_out(&paragraphs(&["one", "two", "three"])),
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
    );
    let fills: Vec<_> = step_quads(&steps).iter().map(|q| q.fill).collect();
    assert_eq!(fills, vec![theme.selection, tint, theme.selection, other]);
}

#[derive(Clone, Debug, PartialEq)]
enum Draw {
    Layer(Vec<Draw>),
    Quad(Quad),
    Polyline(Vec<(f32, f32)>, f32, Color),
    BlockRenderer(usize, Rect),
    Marker(usize),
    Text(usize),
    Label(String),
    Atom(usize, usize, Rect, bool),
    Paint(Layer),
}

#[derive(Default)]
struct Log {
    open: RefCell<Vec<Vec<Draw>>>,
}

impl Log {
    fn new() -> Rc<Log> {
        Rc::new(Log {
            open: RefCell::new(vec![Vec::new()]),
        })
    }

    fn push(&self, draw: Draw) {
        self.open.borrow_mut().last_mut().unwrap().push(draw);
    }

    fn finish(&self) -> Vec<Draw> {
        let mut open = self.open.borrow_mut();
        assert_eq!(open.len(), 1, "every layer closed");
        std::mem::take(&mut open[0])
    }
}

struct RecordingSurface(Rc<Log>);

impl Surface for RecordingSurface {
    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.fill_bordered_rect(rect, radius, color, 0.0, Color::TRANSPARENT);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        self.0.push(Draw::Quad(Quad {
            rect,
            radius,
            fill,
            border_width,
            border,
        }));
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        self.0.push(Draw::Polyline(points.to_vec(), width, color));
    }

    fn draw_glyphs(&mut self, glyphs: Glyphs<'_>) {
        match glyphs {
            Glyphs::Text(text) => self.0.push(Draw::Text(text.block)),
            Glyphs::Marker { block, .. } => self.0.push(Draw::Marker(block)),
            Glyphs::Label(label) => self.0.push(Draw::Label(label.text.to_owned())),
            _ => {}
        }
    }

    fn clip(&mut self, _: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
        paint(self);
    }

    fn part(&mut self, part: PartKey, paint: &mut dyn FnMut(&mut dyn Surface)) {
        if part.layer {
            self.0.open.borrow_mut().push(Vec::new());
        }
        paint(self);
        if part.layer {
            let inner = self.0.open.borrow_mut().pop().unwrap();
            self.0.push(Draw::Layer(inner));
        }
    }

    fn set_opacity(&mut self, _: f32) {}
}

struct LayerMarks(Rc<Log>);

impl Extension for LayerMarks {
    fn slots(&self) -> Vec<Slot> {
        [
            Layer::BelowSelection,
            Layer::BelowText,
            Layer::AboveText,
            Layer::AboveCaret,
        ]
        .map(Slot::from)
        .to_vec()
    }

    fn paint(&mut self, slot: Slot, _canvas: &mut Canvas<'_>) {
        self.0.push(Draw::Paint(slot.layer));
    }
}

fn scene() -> Scene<'static> {
    let mut frame = Frame::new(Rect::new(0.0, 0.0, 400.0, 600.0));
    frame.frame = 1;
    Scene {
        frame,
        origin: (0.0, 0.0),
        shaper: &SHAPER,
    }
}

fn draw(
    steps: &[Step],
    blocks: &[Placed],
    extensions: &mut [Box<dyn Extension>],
    (annotations, caret_visible): (&[MeasuredAnnotation], bool),
    log: &Rc<Log>,
) -> Vec<Draw> {
    let typography = typography();
    let parts = PaintParts {
        extensions,
        annotations,
        typography: &typography,
        caret_visible,
        nodes: &[],
    };
    paint::draw(
        steps,
        blocks,
        scene(),
        parts,
        &mut RecordingSurface(log.clone()),
    );
    log.finish()
}

fn drive(steps: &[Step], blocks: &[Placed], caret_visible: bool, log: &Rc<Log>) -> Vec<Draw> {
    let mut extensions: Vec<Box<dyn Extension>> = vec![Box::new(LayerMarks(log.clone()))];
    draw(steps, blocks, &mut extensions, (&[], caret_visible), log)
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
            Draw::Label(..) => "label".to_owned(),
            Draw::Atom(..) => "atom".to_owned(),
            Draw::Paint(layer) => format!("paint-{layer:?}").to_lowercase(),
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

struct Claim(Rc<Log>);

impl BlockRenderer for Claim {
    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, _painter: &mut dyn Painter) {
        self.0.push(Draw::BlockRenderer(block.index, bounds));
    }
}

struct Cited(Rc<Log>);

impl InlineRenderer for Cited {
    fn paint(&self, atom: &AtomInfo<'_>, bounds: Rect, _painter: &mut dyn Painter) {
        self.0
            .push(Draw::Atom(atom.block, atom.offset, bounds, atom.selected));
    }
}

fn every_kind(log: &Rc<Log>) -> (Vec<Step>, Vec<Placed>) {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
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
    doc.set_mark(start + 4..start + 8, &Mark::flag(builtin::CODE), true)
        .unwrap();
    let at = doc.block(4).unwrap().range.start + 2;
    doc.insert_atom(at, "citation", &Payload::new().with("text", "(Ford 2021)"))
        .unwrap();
    doc.take_changes();

    let blocks = lay_out(&doc, &SHAPER, |layout| {
        layout.set_block_renderer(builtin::HEADING, Rc::new(Claim(log.clone())));
        layout.set_inline_renderer("citation", Rc::new(Cited(log.clone())));
    });
    let decorations = Decorations {
        selection: vec![Rect::new(0.0, 0.0, 30.0, 20.0)],
        cell_selection: Some(Rect::new(0.0, 100.0, 100.0, 40.0)),
        tables: vec![paint::Table {
            frame: Rect::new(0.0, 100.0, 200.0, 60.0),
            headers: vec![Rect::new(0.0, 100.0, 100.0, 30.0)],
            rules: vec![Rect::new(0.0, 130.0, 200.0, BORDER)],
            resize_handle: Some(Rect::new(99.0, 100.0, BORDER, 60.0)),
        }],
        composition: vec![Rect::new(0.0, 40.0, 20.0, 1.0)],
        caret: Some(Rect::new(29.0, 0.0, 2.0, 20.0)),
        selected_atoms: vec![(4, 1)],
        ..Decorations::default()
    };
    (steps_of(&blocks, &decorations), blocks)
}

#[test]
fn the_paint_draws_every_kind_of_step_in_the_list_s_order() {
    let log = Log::new();
    let (steps, blocks) = every_kind(&log);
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

    let draws = drive(&steps, &blocks, true, &log);
    assert_eq!(
        drawn(&draws),
        vec![
            "layer[quad, quad, block-renderer]",
            "quad",
            "quad",
            "quad",
            "layer[paint-belowselection]",
            "quad",
            "quad",
            "layer[paint-belowtext]",
            "text",
            "text",
            "quad",
            "text",
            "marker",
            "text",
            "text",
            "text",
            "atom",
            "layer[paint-abovetext]",
            "quad",
            "quad",
            "quad",
            "layer[paint-abovecaret]",
        ]
    );
    assert_eq!(drawn_quads(&draws), step_quads(&steps));

    let without = drive(&steps, &blocks, false, &log);
    let caret = step_quads(&steps).len() - 1;
    assert_eq!(
        drawn_quads(&without),
        drawn_quads(&draws)[..caret],
        "a hidden caret is one quad fewer, the last one, and nothing else moves"
    );
    let unquad = |draws: &[Draw]| -> Vec<String> {
        drawn(draws).into_iter().filter(|n| n != "quad").collect()
    };
    assert_eq!(unquad(&without), unquad(&draws));
}

#[test]
fn the_renderers_are_told_which_block_and_which_atom_each_step_is_for() {
    let log = Log::new();
    let (steps, blocks) = every_kind(&log);
    let draws: Vec<Draw> = drive(&steps, &blocks, true, &log)
        .into_iter()
        .flat_map(|d| match d {
            Draw::Layer(inner) => inner,
            other => vec![other],
        })
        .collect();
    let renderer = draws
        .iter()
        .find_map(|d| match d {
            Draw::BlockRenderer(block, bounds) => Some((*block, *bounds)),
            _ => None,
        })
        .expect("the claimed block's renderer");
    let (_, (bx, by), layout) = &blocks[5];
    assert_eq!(
        renderer,
        (5, Rect::new(*bx, *by, layout.width, layout.height))
    );
    assert!(draws.contains(&Draw::Marker(3)), "the list item's marker");
    let atom = draws
        .iter()
        .find_map(|d| match d {
            Draw::Atom(block, offset, bounds, selected) => {
                Some((*block, *offset, *bounds, *selected))
            }
            _ => None,
        })
        .expect("the atom");
    assert_eq!((atom.0, atom.1, atom.3), (4, 1, true));
    let (_, (bx, by), layout) = &blocks[4];
    assert_eq!(Some(atom.2), paint::atom_cell(layout, 1, *bx, *by));
}

struct DrawsNoRules(MonoShaper);

impl Shaper for DrawsNoRules {
    fn glyph_detail(&self) -> GlyphDetail {
        self.0.glyph_detail()
    }

    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        self.0.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker {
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

    let blocks = lay_out(&doc, &DrawsNoRules(SHAPER), |_| {});
    let theme = Theme::light();
    let steps = steps_of(&blocks, &Decorations::default());
    let order = names(&steps);
    let text_at = order.iter().position(|s| s == "text").expect("a text step");
    assert!(
        order[..text_at].iter().all(|s| s != "quad"),
        "no rule below the text: {order:?}"
    );
    assert_eq!(order[text_at + 1..text_at + 3], ["quad", "quad"]);

    let quads = step_quads(&steps[text_at + 1..text_at + 3]);
    let (strike, link) = (quads[0], quads[1]);
    assert_eq!((strike.fill, link.fill), (theme.decoration, theme.link));
    assert_eq!((strike.rect.width, link.rect.width), (60.0, 60.0));
    assert_eq!((strike.rect.height, link.rect.height), (1.0, 1.0));
    let baseline = blocks[0].2.baseline_y(blocks[0].1.1, 0);
    assert!(
        strike.rect.y < baseline,
        "the strikethrough crosses the ink"
    );
    assert!(
        link.rect.y > baseline,
        "the underline is below the baseline"
    );

    let (baked, _) = plain_steps(&doc);
    assert!(
        names(&baked).iter().all(|s| s != "quad"),
        "the shaper draws them: {:?}",
        names(&baked)
    );
}

#[derive(Default)]
struct Calls(RefCell<Vec<&'static str>>);

impl Calls {
    fn push(&self, call: &'static str) {
        self.0.borrow_mut().push(call);
    }
}

struct MarkingBlockRenderer(Rc<Calls>);
impl BlockRenderer for MarkingBlockRenderer {
    fn paint(&self, _: &BlockInfo<'_>, _: Rect, _: &mut dyn Painter) {
        self.0.push("block-renderer");
    }
}

struct MarkingInlineRenderer(Rc<Calls>);
impl InlineRenderer for MarkingInlineRenderer {
    fn paint(&self, _: &AtomInfo<'_>, _: Rect, _: &mut dyn Painter) {
        self.0.push("inline-renderer");
    }
}

struct MarkingExtension(Rc<Calls>);
impl Extension for MarkingExtension {
    fn slots(&self) -> Vec<Slot> {
        vec![
            Layer::BelowSelection.into(),
            Layer::BelowText.into(),
            Layer::AboveCaret.into(),
        ]
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        if slot.layer == Layer::BelowSelection {
            for _ in canvas.annotations_of("comment") {
                self.0.push("annotation");
            }
            return;
        }
        self.0.push("extension");
    }
}

struct MarkingSlots(Rc<Calls>);
impl Extension for MarkingSlots {
    fn slots(&self) -> Vec<Slot> {
        let mut slots: Vec<Slot> = (0..3)
            .map(|order| Slot::new(Layer::BelowText, order))
            .collect();
        slots.push(Layer::AboveCaret.into());
        slots
    }

    fn paint(&mut self, _slot: Slot, _canvas: &mut Canvas<'_>) {
        self.0.push("slots");
    }
}

fn marking(calls: &Rc<Calls>) -> Vec<Box<dyn Extension>> {
    vec![
        Box::new(MarkingExtension(calls.clone())),
        Box::new(MarkingSlots(calls.clone())),
    ]
}

#[test]
fn the_paint_dispatches_the_renderers_and_the_extensions_by_itself() {
    let calls = Rc::new(Calls::default());
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("date").atomic()).unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "ab").unwrap();
    doc.split_block(doc.len(), BlockType::Blockquote).unwrap();
    doc.insert(doc.len(), "claimed").unwrap();
    doc.insert_atom(
        doc.block(0).unwrap().range.start + 2,
        "date",
        &Payload::new().with("text", "4 April"),
    )
    .unwrap();
    doc.take_changes();

    let blocks = lay_out(&doc, &SHAPER, |layout| {
        layout.set_block_renderer(
            builtin::PARAGRAPH,
            Rc::new(MarkingBlockRenderer(calls.clone())),
        );
        layout.set_inline_renderer("date", Rc::new(MarkingInlineRenderer(calls.clone())));
    });
    let steps = steps_of(&blocks, &Decorations::default());
    let annotations = vec![MeasuredAnnotation {
        id: InstanceId::new("comment"),
        kind: "comment".to_owned(),
        payload: Payload::new(),
        range: Range::new(1, 3),
        rows: vec![RangeRow {
            row: RowRef { block: 0, row: 0 },
            line: Rect::new(0.0, 0.0, 20.0, 20.0),
            ink: Rect::new(0.0, 5.0, 20.0, 10.0),
            baseline: 13.0,
            ascent: 8.0,
            descent: 2.0,
            font_size: 10.0,
        }],
    }];
    draw(
        &steps,
        &blocks,
        &mut marking(&calls),
        (&annotations, false),
        &Log::new(),
    );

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
fn an_atom_with_no_renderer_gets_a_chip_and_its_label_drawn_on_the_surface() {
    let doc = with_atom(&[MarkSpec::flag("date").atomic()], false);
    let (steps, blocks) = plain_steps(&doc);
    let draws = draw(&steps, &blocks, &mut [], (&[], false), &Log::new());
    let quads = drawn_quads(&draws);
    let chip = quads.last().expect("the chip's box");
    assert_eq!(chip.radius, typography().chip.radius);
    assert_eq!(chip.fill, Theme::light().code_background);
    assert_eq!(draws.last(), Some(&Draw::Label("4 April".to_owned())));
}

fn parts_frame() -> (Vec<Step>, Vec<Placed>) {
    let blocks = laid_out(&paragraphs(&["one two", "three"]));
    let decorations = Decorations {
        selection: vec![Rect::new(0.0, 0.0, 30.0, 20.0)],
        ..Decorations::default()
    };
    (steps_of(&blocks, &decorations), blocks)
}

#[test]
fn the_parts_in_order_draw_what_the_whole_list_draws() {
    let (steps, blocks) = parts_frame();
    let whole = {
        let calls = Rc::new(Calls::default());
        let draws = draw(
            &steps,
            &blocks,
            &mut marking(&calls),
            (&[], false),
            &Log::new(),
        );
        (draws, calls.0.borrow().clone())
    };
    let calls = Rc::new(Calls::default());
    let log = Log::new();
    let mut extensions = marking(&calls);
    let typography = typography();
    for part in paint::parts(&steps, &extensions) {
        let parts = PaintParts {
            extensions: &mut extensions,
            annotations: &[],
            typography: &typography,
            caret_visible: false,
            nodes: &[],
        };
        let mut surface = RecordingSurface(log.clone());
        paint::draw_part(&steps, &part, &blocks, scene(), parts, &mut surface);
    }
    assert_eq!((log.finish(), calls.0.borrow().clone()), whole);
    assert!(!whole.0.is_empty() && !whole.1.is_empty());
}

#[test]
fn a_layer_becomes_its_slot_groups_and_the_steps_between_are_the_views() {
    let (steps, _) = parts_frame();
    let calls = Rc::new(Calls::default());
    let parts = paint::parts(&steps, &marking(&calls));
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
    let doc = with_atom(&[MarkSpec::flag("date").atomic()], true);
    let blocks = lay_out(&doc, &SHAPER, |layout| {
        layout.set_block_renderer(builtin::PARAGRAPH, Rc::new(Silent));
    });
    let steps = steps_of(&blocks, &Decorations::default());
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

const TEAL: Color = Color::rgb(0x00796b);
const STYLED: &str = "ferry crossing";

fn styled(look: Look) -> (Vec<Step>, Rc<BlockLayout>) {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("styled")).unwrap();
    let text = format!("the {STYLED} to the pier");
    let mut doc = document_of(schema, &[(BlockType::Paragraph, text.as_str())]);
    doc.set_mark(Range::new(5, 5 + STYLED.len()), &Mark::flag("styled"), true)
        .unwrap();
    doc.take_changes();
    let blocks = lay_out(&doc, &SHAPER, |layout| layout.set_mark_look("styled", look));
    (
        steps_of(&blocks, &Decorations::default()),
        blocks[0].2.clone(),
    )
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
