use std::ops::Range;
use std::rc::Rc;

use crate::view::extension::{
    AtomInfo, BlockInfo, Canvas, Extension, Layer, Painter, Slot, slot_groups,
};
use crate::view::frame::MeasuredAnnotation;
use crate::view::inline::{ExposedInline, InlineKind, InlineNodeInfo, InlineState, NO_ATTRS};
use crate::view::layout::{BlockLayout, DecorationKind, Rect};
use crate::view::look::Stroke;
use crate::view::node::ExposedNode;
use crate::view::theme::{Color, Theme};
use crate::view::typography::{BlockStyle, Typography};

/// A shadow some of a block's glyphs cast (`text-shadow`,
/// [`crate::view::look::Shadow`]): what [`Hooks::text_shadow`] draws.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextShadow {
    /// The bytes of the block's text ([`BlockLayout::text`]) whose glyphs
    /// cast it.
    pub bytes: Range<usize>,
    /// How far right of and below its glyph each shadow is drawn.
    pub offset: (f32, f32),
    /// How far it blurs, in pixels.
    pub blur: f32,
    /// Its color, for the theme in force.
    pub color: Color,
}

const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;

const BLUR_RING: [(f32, f32); 8] = [
    (1.0, 0.0),
    (DIAGONAL, DIAGONAL),
    (0.0, 1.0),
    (-DIAGONAL, DIAGONAL),
    (-1.0, 0.0),
    (-DIAGONAL, -DIAGONAL),
    (0.0, -1.0),
    (DIAGONAL, -DIAGONAL),
];

impl TextShadow {
    /// The copies of each glyph a front end that cannot blur draws in
    /// its place: each one's offset from the glyph and its color. One copy
    /// at [`Self::offset`] in [`Self::color`] for a shadow with no blur;
    /// for a blurred one, a copy there and two rings of fainter copies
    /// around it, half the blur out and the whole blur out, whose inks add
    /// up to about the shadow's own where they all overlap.
    pub fn copies(&self) -> Vec<((f32, f32), Color)> {
        let (x, y) = self.offset;
        if self.blur < 0.5 {
            return vec![((x, y), self.color)];
        }
        let weights = [1.0f32, 0.6, 0.25];
        let total = weights[0] + 8.0 * (weights[1] + weights[2]);
        let clear = 1.0 - self.color.a.clamp(0.0, 1.0);
        let faint = |weight: f32| Color {
            a: 1.0 - clear.powf(weight / total),
            ..self.color
        };
        let mut out = vec![((x, y), faint(weights[0]))];
        for (ring, weight) in [(0.5, weights[1]), (1.0, weights[2])] {
            for (dx, dy) in BLUR_RING {
                let reach = ring * self.blur;
                out.push(((x + dx * reach, y + dy * reach), faint(weight)));
            }
        }
        out
    }
}

/// A filled, optionally rounded, optionally bordered rectangle in
/// document space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// Where, in document space.
    pub rect: Rect,
    /// Corner radius; 0 for a plain rectangle.
    pub radius: f32,
    /// The fill; transparent for a border-only quad.
    pub fill: Color,
    /// Border width; 0 for no border.
    pub border_width: f32,
    /// The border's color.
    pub border: Color,
}

impl Quad {
    /// A plain filled rectangle.
    pub fn fill(rect: Rect, color: Color) -> Quad {
        Quad {
            rect,
            radius: 0.0,
            fill: color,
            border_width: 0.0,
            border: Color::TRANSPARENT,
        }
    }

    /// A filled rectangle with rounded corners and no border.
    pub fn rounded(rect: Rect, radius: f32, color: Color) -> Quad {
        Quad {
            rect,
            radius,
            fill: color,
            border_width: 0.0,
            border: Color::TRANSPARENT,
        }
    }

    /// An unfilled rectangle with a border (a table's outer frame).
    pub fn bordered(rect: Rect, width: f32, color: Color) -> Quad {
        Quad {
            rect,
            radius: 0.0,
            fill: Color::TRANSPARENT,
            border_width: width,
            border: color,
        }
    }
}

/// One thing a frame draws, in the order [`steps`] produces them.
///
/// `exposed` on the block steps is an index into the exposed-block list
/// the call was given, not a document block index: the same slice the
/// adapter is already holding.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Everything up to the matching [`Step::EndLayer`] belongs in one
    /// compositing layer, for a backend that batches by shape kind
    /// within a layer (GPUI does). A backend that draws in order can
    /// ignore both.
    BeginLayer,
    /// Closes a [`Step::BeginLayer`].
    EndLayer,
    /// Draw it.
    Quad(Quad),
    /// Stroke the open polyline through `points`, `width` thick, in
    /// `color` ([`Painter::stroke_polyline`]): a wavy underline or
    /// strikethrough.
    Polyline {
        /// The points, document space.
        points: Vec<(f32, f32)>,
        /// The stroke's full thickness.
        width: f32,
        /// Its color.
        color: Color,
    },
    /// The caret, drawn only while the adapter's focus and blink say so
    /// -- and the gap cursor's line ([`Decorations::gap_cursor`]), which
    /// prosemirror-gapcursor's stylesheet blinks with the caret's own
    /// animation (`ProseMirror-cursor-blink`) and colors as the caret.
    Caret(Quad),
    /// Call this block's registered
    /// [`crate::extension::BlockRenderer`] with `bounds`, the block's
    /// whole box.
    BlockRenderer {
        /// Index into the exposed-block list.
        exposed: usize,
        /// The block's whole box, in document space.
        bounds: Rect,
    },
    /// Draw the block's list marker, its baseline box's top-left corner
    /// at `origin`.
    Marker {
        /// Index into the exposed-block list.
        exposed: usize,
        /// Document-space top-left of the marker.
        origin: (f32, f32),
    },
    /// Draw the shadow some of the block's glyphs cast
    /// ([`Hooks::text_shadow`]), just before its [`Step::Text`]: under the
    /// glyphs and over the selection.
    Shadow {
        /// Index into the exposed-block list.
        exposed: usize,
        /// Document-space top-left of the block's first text row, as
        /// [`Step::Text`] has it.
        origin: (f32, f32),
        /// The shadow.
        shadow: TextShadow,
    },
    /// Draw the block's glyphs: each line of `layout.paint` at
    /// `origin.0 + layout.line_left(line)` and
    /// `origin.1 + layout.row_top(line.row)`.
    Text {
        /// Index into the exposed-block list.
        exposed: usize,
        /// Document-space top-left of the block's first text row.
        origin: (f32, f32),
    },
    /// One inline atom: its registered
    /// [`crate::extension::InlineRenderer`] if it has one, else the
    /// default chip ([`chip`]).
    Atom {
        /// Index into the exposed-block list.
        exposed: usize,
        /// Character offset of the atom's sentinel in its block.
        offset: usize,
        /// The cell the sentinel occupies, in document space.
        bounds: Rect,
        /// Whether the selection covers the atom.
        selected: bool,
    },
    /// Where the extensions paint one [`Layer`]
    /// ([`Hooks::paint_layer`]).
    Layer(Layer),
    /// Draw `steps` at `opacity` (above 0, below 1): through a painter that
    /// fades what goes through it ([`Faded`]), so every hook and renderer
    /// they reach reads the opacity ([`Painter::opacity`]). What a node the
    /// presentation dims draws ([`crate::view::presentation`]).
    Fade {
        /// The opacity, 0..1.
        opacity: f32,
        /// What is drawn at it.
        steps: Vec<Step>,
    },
    /// Draw `steps` clipped to `rect` (document space; [`Hooks::clip`]):
    /// a part of what a line clamp keeps, or fades.
    Clip {
        /// What may be drawn on, in document space.
        rect: Rect,
        /// What is drawn there.
        steps: Vec<Step>,
    },
    /// The ellipsis a line clamp ended its last line with
    /// ([`Hooks::ellipsis`]).
    Ellipsis(Ellipsis),
    /// Call an inline node's view ([`Hooks::inline`]): its
    /// [`crate::extension::inline::InlineNodeView::paint_below`] under the text,
    /// or with `over`, its
    /// [`crate::extension::inline::InlineNodeView::paint_over`] over it.
    Inline {
        /// The node, its state and its geometry this frame
        /// ([`crate::extension::frame::Prepared::inline`]).
        node: Rc<ExposedInline>,
        /// Over the text rather than under it.
        over: bool,
    },
    /// Call a node's view ([`Hooks::node`]): its
    /// [`crate::extension::node::NodeView::paint`] under its blocks, or with
    /// `over`, its [`crate::extension::node::NodeView::paint_over`] over their
    /// text.
    Node {
        /// Index into the frame's exposed nodes
        /// ([`crate::extension::frame::Prepared::nodes`], [`PaintParts::nodes`]).
        node: usize,
        /// The node's whole frame, insets included, in document space.
        frame: Rect,
        /// Over the text rather than under the blocks.
        over: bool,
    },
}

/// One exposed block: where it is in document space, and its layout.
#[derive(Debug, Clone, Copy)]
pub struct ExposedBlock<'a> {
    /// The document block index, which is what
    /// [`Decorations::selected_atoms`] names.
    pub index: usize,
    /// Document-space top-left of the block's box.
    pub origin: (f32, f32),
    /// Its layout.
    pub layout: &'a BlockLayout,
}

/// Everything a frame draws that is not a block's box or a hook, in
/// document space: what [`steps`] needs besides the blocks.
#[derive(Clone, Debug, Default)]
pub struct Decorations {
    /// Selection rectangles, merged per row, plus the box of every block
    /// atom a text range covers. Empty when the selection is collapsed,
    /// and while the view does not accept input.
    pub selection: Vec<Rect>,
    /// The rectangles of `selection` drawn in a node view's own fill
    /// rather than [`Theme::selection`]: each one's index in `selection`
    /// and its fill, in order. The ones over a node whose view answers
    /// [`crate::extension::node::NodeView::selection_color`].
    pub selection_tints: Vec<(usize, Color)>,
    /// The box of a selected **block atom** (a node selection of a rule
    /// or an image block: [`crate::engine::Selection::Node`]), when it is
    /// exposed. An atom block has no text, so `selection` has no row to
    /// give it; this is what makes it read as selected. For a selected
    /// container, the box around its blocks' boxes. `None` when the
    /// selected node's view draws its selected look itself
    /// ([`crate::extension::node::NodeView::draws_selection`]).
    pub node_selection: Option<Rect>,
    /// The fill of `node_selection` when a node's view answers one for the
    /// selected node's blocks
    /// ([`crate::extension::node::NodeView::selection_color`]); `None` for
    /// [`Theme::selection`].
    pub node_selection_tint: Option<Color>,
    /// The hull of a cell selection.
    pub cell_selection: Option<Rect>,
    /// One per exposed table: its header washes, hairlines, outer frame
    /// and the hairline a resize is previewing.
    pub tables: Vec<Table>,
    /// Underlines of marked text.
    pub composition: Vec<Rect>,
    /// The caret bar's rectangle, already widened to the caret's width
    /// ([`crate::view::typography::CaretStyle::width`]).
    pub caret: Option<Rect>,
    /// The gap cursor's line ([`crate::engine::Selection::Gap`]), as
    /// prosemirror-gapcursor's `style/gapcursor.css` draws its widget: a
    /// short line a little above the boundary between the two blocks, at
    /// the left edge of the gap's parent, sized by
    /// [`crate::view::typography::GapCursorStyle`]. Drawn as the caret is (same
    /// color, same blink, [`Step::Caret`]); never together with one.
    pub gap_cursor: Option<Rect>,
    /// The atoms the selection covers, as `(block index, character
    /// offset)`.
    pub selected_atoms: Vec<(usize, usize)>,
    /// The exposed nodes whose views paint ([`crate::extension::node`]), outer
    /// before inner: each one's index in the frame's exposed nodes
    /// ([`crate::extension::frame::Prepared::nodes`]) and its whole frame, in
    /// document space. What [`Step::Node`] is made from.
    pub nodes: Vec<(usize, Rect)>,
    /// The blocks the presentation paints below full opacity
    /// ([`crate::view::presentation`]): each one's document index and its
    /// opacity. Everything a block draws of its own is a [`Step::Fade`]
    /// then; one at 0 draws nothing.
    pub faded: Vec<(usize, f32)>,
    /// The exposed nodes painted below full opacity: each one's index in
    /// `nodes`' list of the frame's exposed nodes and its opacity.
    pub faded_nodes: Vec<(usize, f32)>,
    /// The tables painted below full opacity: each one's index in
    /// `tables` and its opacity.
    pub faded_tables: Vec<(usize, f32)>,
    /// What a line clamp cut off and how its parts are drawn
    /// ([`crate::view::fit::LineClamp`]); `None` for a view no clamp cut.
    pub clamp: Option<ClampCut>,
    /// What the looks of the range annotations on screen draw
    /// ([`crate::extension::layout::DocumentLayout::set_annotation_look`]), in document
    /// space: each one with the index of the block its row is in. A
    /// block's washes are drawn with its own box, under the selection; its
    /// lines over its text. A mark's look is its block's own
    /// ([`crate::view::look::MarkedRun::strokes`]).
    pub strokes: Vec<(usize, Stroke)>,
    /// The shadows those looks cast, each with the index of the block whose
    /// glyphs cast it. A mark's shadow is its block's own.
    pub shadows: Vec<(usize, TextShadow)>,
}

/// A line clamp's cut ([`crate::view::fit::LineClamp`]), in document
/// space: the last line shown, where it is cut, the ellipsis after the
/// cut, and the opacities the parts the clamp changes are drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClampCut {
    /// The last line shown: its top and its bottom.
    pub line: (f32, f32),
    /// Where that line is cut, when it is one row of text: what is left of
    /// it shows, what is right of it is its tail. `None` for a line shown
    /// whole.
    pub cut_x: Option<f32>,
    /// The ellipsis after the cut.
    pub ellipsis: Option<Ellipsis>,
    /// The ellipsis' opacity: 1 at rest.
    pub ellipsis_opacity: f32,
    /// The tail's opacity: 0 at rest.
    pub tail: f32,
    /// The opacity of everything below the line: 0 at rest.
    pub after: f32,
}

/// The ellipsis a line clamp ends a line with, in document space: its
/// row's top-left corner at `origin`, set at the row's size on its line, in
/// `color`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipsis {
    /// The top-left corner of the ellipsis' row box.
    pub origin: (f32, f32),
    /// The size of the text it ends.
    pub font_size: f32,
    /// The row's line height.
    pub line_height: f32,
    /// Its ink.
    pub color: Color,
}

const FAR: f32 = 1.0e7;

fn push_clamped(
    out: &mut Vec<Step>,
    opacity: Option<f32>,
    clamp: Option<&ClampCut>,
    (top, bottom): (f32, f32),
    own: Vec<Step>,
) {
    let Some(clamp) = clamp else {
        push_faded(out, opacity, own);
        return;
    };
    if own.is_empty() {
        return;
    }
    let (line_top, line_bottom) = clamp.line;
    if bottom <= line_top + 0.01 {
        push_faded(out, opacity, own);
        return;
    }
    let fade = |alpha: f32, steps: Vec<Step>| -> Vec<Step> {
        match alpha {
            a if a >= 1.0 => steps,
            a if a > 0.0 => vec![Step::Fade { opacity: a, steps }],
            _ => Vec::new(),
        }
    };
    if top >= line_bottom - 0.01 {
        push_faded(out, opacity, fade(clamp.after, own));
        return;
    }
    let clip = |rect: Rect| Step::Clip {
        rect,
        steps: own.clone(),
    };
    let mut parts = Vec::new();
    if top < line_top {
        parts.push(clip(Rect::new(-FAR, -FAR, 2.0 * FAR, line_top + FAR)));
    }
    let height = line_bottom - line_top;
    match clamp.cut_x {
        Some(x) => {
            parts.push(clip(Rect::new(-FAR, line_top, x + FAR, height)));
            parts.extend(fade(
                clamp.tail,
                vec![clip(Rect::new(x, line_top, FAR, height))],
            ));
        }
        None => parts.push(clip(Rect::new(-FAR, line_top, 2.0 * FAR, height))),
    }
    if bottom > line_bottom {
        parts.extend(fade(
            clamp.after,
            vec![clip(Rect::new(-FAR, line_bottom, 2.0 * FAR, FAR))],
        ));
    }
    push_faded(out, opacity, parts);
}

fn look_steps(
    own: &mut Vec<Step>,
    layout: &BlockLayout,
    index: usize,
    decorations: &Decorations,
    (bx, by): (f32, f32),
    over_text: bool,
) {
    let quad =
        |stroke: &Stroke, rect: Rect| rule_step(rect, stroke.radius, stroke.wave, stroke.color);
    for stroke in layout.marked.iter().flat_map(|run| &run.strokes) {
        if stroke.over_text() == over_text {
            own.push(quad(stroke, shift(&stroke.rect, bx, by)));
        }
    }
    for (_, stroke) in decorations
        .strokes
        .iter()
        .filter(|(block, stroke)| *block == index && stroke.over_text() == over_text)
    {
        own.push(quad(stroke, stroke.rect));
    }
}

pub(crate) fn rule_step(
    rect: Rect,
    radius: f32,
    wave: Option<crate::view::rules::Wave>,
    color: Color,
) -> Step {
    match wave {
        Some(wave) => Step::Polyline {
            points: crate::view::rules::wave_points(rect, wave),
            width: wave.thickness,
            color,
        },
        None if radius > 0.0 => Step::Quad(Quad::rounded(rect, radius, color)),
        None => Step::Quad(Quad::fill(rect, color)),
    }
}

fn push_faded(out: &mut Vec<Step>, opacity: Option<f32>, steps: Vec<Step>) {
    match opacity {
        Some(opacity) if opacity < 1.0 => {
            if opacity > 0.0 && !steps.is_empty() {
                out.push(Step::Fade { opacity, steps });
            }
        }
        _ => out.extend(steps),
    }
}

fn faded_in(list: &[(usize, f32)], key: usize) -> Option<f32> {
    list.iter()
        .find(|(k, _)| *k == key)
        .map(|(_, opacity)| *opacity)
}

/// One table's boxes, in document space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The table's outer frame.
    pub frame: Rect,
    /// One box per header cell.
    pub headers: Vec<Rect>,
    /// The hairlines between cells.
    pub rules: Vec<Rect>,
    /// The hairline a column-resize drag is previewing on this table.
    pub resize_handle: Option<Rect>,
}

/// The order of the whole frame, as one list.
///
/// `blocks` are the exposed blocks in paint order; `decorations` is
/// everything else the view draws; `theme` and `typography` are the
/// colors and the lengths it is drawn with.
pub fn steps(
    blocks: &[ExposedBlock<'_>],
    decorations: &Decorations,
    theme: &Theme,
    typography: &Typography,
) -> Vec<Step> {
    steps_with_inline(blocks, decorations, &[], theme, typography)
}

pub(crate) fn steps_with_inline(
    blocks: &[ExposedBlock<'_>],
    decorations: &Decorations,
    inline: &[Rc<ExposedInline>],
    theme: &Theme,
    typography: &Typography,
) -> Vec<Step> {
    let mut out = Vec::new();

    node_steps(&mut out, decorations, false);

    out.push(Step::BeginLayer);
    for (exposed, block) in blocks.iter().enumerate() {
        let (bx, by) = block.origin;
        let layout = block.layout;
        if layout.hiding.whole {
            continue;
        }
        let mut own = Vec::new();
        if layout.renderer.is_some() {
            own.push(Step::BlockRenderer {
                exposed,
                bounds: Rect::new(bx, by, layout.width, layout.height),
            });
        } else {
            if let Some(panel) = &layout.background {
                own.push(Step::Quad(Quad::rounded(
                    shift(panel, bx, by),
                    typography.code_block_radius,
                    theme.code_block_background,
                )));
            }
            for decoration in &layout.decorations {
                if decoration.kind != DecorationKind::Code {
                    continue;
                }
                own.push(Step::Quad(Quad::rounded(
                    shift(&decoration.rect, bx, by),
                    typography.code_radius,
                    theme.code_background,
                )));
            }
            look_steps(&mut own, layout, block.index, decorations, (bx, by), false);
        }
        push_clamped(
            &mut out,
            faded_in(&decorations.faded, block.index),
            decorations.clamp.as_ref(),
            (by, by + layout.height),
            own,
        );
    }
    out.push(Step::EndLayer);

    for (t, table) in decorations.tables.iter().enumerate() {
        let mut own = Vec::new();
        for header in &table.headers {
            own.push(Step::Quad(Quad::fill(
                *header,
                theme.table_header_background,
            )));
        }
        for rule in &table.rules {
            own.push(Step::Quad(Quad::fill(*rule, theme.table_border)));
        }
        own.push(Step::Quad(Quad::bordered(
            table.frame,
            typography.table.border,
            theme.table_border,
        )));
        push_clamped(
            &mut out,
            faded_in(&decorations.faded_tables, t),
            decorations.clamp.as_ref(),
            (table.frame.y, table.frame.y + table.frame.height),
            own,
        );
    }

    inline_steps(&mut out, blocks, decorations, inline, false);

    out.push(Step::Layer(Layer::BelowSelection));

    let mut tints = decorations.selection_tints.iter().peekable();
    for (i, rect) in decorations.selection.iter().enumerate() {
        let fill = match tints.next_if(|(at, _)| *at == i) {
            Some((_, tint)) => *tint,
            None => theme.selection,
        };
        out.push(Step::Quad(Quad::fill(*rect, fill)));
    }
    if let Some(rect) = decorations.node_selection {
        let fill = decorations.node_selection_tint.unwrap_or(theme.selection);
        out.push(Step::Quad(Quad::fill(rect, fill)));
    }
    if let Some(rect) = decorations.cell_selection {
        out.push(Step::Quad(Quad::fill(rect, theme.table_cell_selection)));
    }

    out.push(Step::Layer(Layer::BelowText));

    for (exposed, block) in blocks.iter().enumerate() {
        let (bx, by) = block.origin;
        let layout = block.layout;
        if layout.hiding.whole {
            continue;
        }
        let text_origin = (bx + layout.text_x, by + layout.text_y);
        let mut own = Vec::new();
        if let Some(renderer) = &layout.renderer {
            if renderer.paints_text() {
                own.push(Step::Text {
                    exposed,
                    origin: text_origin,
                });
            }
            push_clamped(
                &mut out,
                faded_in(&decorations.faded, block.index),
                decorations.clamp.as_ref(),
                (by, by + layout.height),
                own,
            );
            continue;
        }
        if layout.style.quote {
            own.push(Step::Quad(Quad::fill(
                quote_bar(layout, bx, by, typography),
                theme.quote_bar,
            )));
        }
        if let Some(marker) = &layout.marker {
            let gap = marker_gap(layout, typography);
            let x = if layout.visual.rtl {
                text_origin.0 + layout.text_width + gap
            } else {
                text_origin.0 - gap - marker.shaped.width
            };
            own.push(Step::Marker {
                exposed,
                origin: (x, text_origin.1),
            });
        }
        for (bytes, shadow) in layout.marked.iter().filter_map(|run| run.shadow.as_ref()) {
            own.push(Step::Shadow {
                exposed,
                origin: text_origin,
                shadow: TextShadow {
                    bytes: bytes.clone(),
                    offset: shadow.offset,
                    blur: shadow.blur,
                    color: shadow.color,
                },
            });
        }
        for (_, shadow) in decorations
            .shadows
            .iter()
            .filter(|(index, _)| *index == block.index)
        {
            own.push(Step::Shadow {
                exposed,
                origin: text_origin,
                shadow: shadow.clone(),
            });
        }
        own.push(Step::Text {
            exposed,
            origin: text_origin,
        });
        for decoration in &layout.decorations {
            let color = match decoration.kind {
                DecorationKind::Code => continue,
                DecorationKind::Underline | DecorationKind::Strikethrough => theme.decoration,
                DecorationKind::LinkUnderline => theme.link,
            };
            own.push(rule_step(
                shift(&decoration.rect, bx, by),
                decoration.radius,
                decoration.wave,
                color,
            ));
        }
        look_steps(&mut own, layout, block.index, decorations, (bx, by), true);
        push_clamped(
            &mut out,
            faded_in(&decorations.faded, block.index),
            decorations.clamp.as_ref(),
            (by, by + layout.height),
            own,
        );
    }

    for (exposed, block) in blocks.iter().enumerate() {
        let (bx, by) = block.origin;
        let layout = block.layout;
        let mut own = Vec::new();
        for atom in &layout.atoms {
            if inline.iter().any(|node| {
                node.block == block.index
                    && node
                        .atom
                        .as_ref()
                        .is_some_and(|a| a.offset == layout.block_offset(atom.offset).0)
            }) {
                continue;
            }
            let Some(bounds) = atom_cell(layout, atom.offset, bx, by) else {
                continue;
            };
            own.push(Step::Atom {
                exposed,
                offset: atom.offset,
                bounds,
                selected: decorations
                    .selected_atoms
                    .contains(&(block.index, atom.offset)),
            });
        }
        push_clamped(
            &mut out,
            faded_in(&decorations.faded, block.index),
            decorations.clamp.as_ref(),
            (by, by + layout.height),
            own,
        );
    }

    inline_steps(&mut out, blocks, decorations, inline, true);

    if let Some(clamp) = &decorations.clamp
        && let Some(ellipsis) = clamp.ellipsis
    {
        push_faded(
            &mut out,
            Some(clamp.ellipsis_opacity),
            vec![Step::Ellipsis(ellipsis)],
        );
    }

    node_steps(&mut out, decorations, true);

    out.push(Step::Layer(Layer::AboveText));

    for rect in &decorations.composition {
        out.push(Step::Quad(Quad::fill(*rect, theme.composition_underline)));
    }
    for table in &decorations.tables {
        if let Some(handle) = table.resize_handle {
            out.push(Step::Quad(Quad::fill(handle, theme.table_resize_handle)));
        }
    }
    if let Some(rect) = decorations.caret {
        out.push(Step::Caret(Quad::fill(rect, theme.caret)));
    }
    if let Some(rect) = decorations.gap_cursor {
        out.push(Step::Caret(Quad::fill(rect, theme.caret)));
    }
    out.push(Step::Layer(Layer::AboveCaret));

    out
}

fn inline_steps(
    out: &mut Vec<Step>,
    blocks: &[ExposedBlock<'_>],
    decorations: &Decorations,
    inline: &[Rc<ExposedInline>],
    over: bool,
) {
    if inline.is_empty() {
        return;
    }
    out.push(Step::BeginLayer);
    for block in blocks {
        let own: Vec<Step> = inline
            .iter()
            .filter(|node| node.block == block.index)
            .map(|node| Step::Inline {
                node: node.clone(),
                over,
            })
            .collect();
        if own.is_empty() {
            continue;
        }
        let by = block.origin.1;
        push_clamped(
            out,
            faded_in(&decorations.faded, block.index),
            decorations.clamp.as_ref(),
            (by, by + block.layout.height),
            own,
        );
    }
    out.push(Step::EndLayer);
}

fn node_steps(out: &mut Vec<Step>, decorations: &Decorations, over: bool) {
    if decorations.nodes.is_empty() {
        return;
    }
    out.push(Step::BeginLayer);
    for &(node, frame) in &decorations.nodes {
        push_faded(
            out,
            faded_in(&decorations.faded_nodes, node),
            vec![Step::Node { node, frame, over }],
        );
    }
    out.push(Step::EndLayer);
}

/// The part of a frame that only the backend can draw.
///
/// [`run`] walks the step list and paints every rectangle through the
/// [`Painter`]; what is left is text, and the application's own drawing,
/// which no neutral vocabulary can express. Each method is handed the
/// same `&mut dyn Painter` the quads went through, so an adapter reaches
/// its own painting context the way an extension does (on GPUI,
/// `GpuiPainter::from(painter)`), and every renderer, decorator and
/// extension is called with a painter rather than a window.
///
/// `exposed` on the block hooks is an index into the exposed-block list
/// the steps were built from — the same list
/// [`Painter::exposed_blocks`] hands out, in the same order.
///
/// # What an adapter has to write, and what it gets
///
/// Four of the methods below genuinely need a backend: a compositing
/// layer, a block's shaped rows, a list marker, and — if the adapter
/// wants a better one than the neutral vocabulary can draw — the
/// default chip for an inline atom.
///
/// The rest is **dispatch**, and dispatch is not a backend's business:
/// finding the renderer registered for a block, building the
/// [`BlockInfo`] it is handed, finding the atom at an offset, painting
/// each [`Layer`]'s slots in order through a [`Canvas`]. They are
/// provided methods, and what they need from the adapter is one
/// accessor, [`Hooks::parts`], answered from the [`PaintParts`] the
/// front end handed over. A
/// backend that batches by shape kind gets a compositing layer per slot
/// group from its own [`Hooks::layer`].
pub trait Hooks {
    /// Run `body` inside one compositing layer ([`Step::BeginLayer`]),
    /// and call it exactly once. A backend that draws in order and has
    /// no layers implements this as `body(painter, self)`; a backend
    /// that batches by shape kind (GPUI does) opens its layer around
    /// that call, which is what keeps a block's panel under the quads
    /// behind its inline code.
    ///
    /// `body` is handed a painter again because a layer may be a
    /// different drawing target: the painter it gets is the one its
    /// steps must go through.
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    );

    /// What every front end lends the paint: the extensions, this
    /// frame's annotations, the typography and whether the caret is drawn
    /// ([`PaintParts`]). An adapter keeps the [`PaintParts`]
    /// [`crate::adapter::front_end::FrontEnd::paint_parts`] handed it and
    /// answers [`PaintParts::reborrow`].
    fn parts(&mut self) -> PaintParts<'_>;

    /// Draw the block's list marker at `origin` ([`Step::Marker`]).
    fn marker(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter);

    /// Draw the block's glyphs, its first row's top-left at `origin`
    /// ([`Step::Text`]).
    fn text(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter);

    /// Draw the shadow the glyphs of `shadow.bytes` cast ([`Step::Shadow`]),
    /// the block's first row's top-left at `origin` as for [`Hooks::text`]:
    /// each of those glyphs again, moved by each of
    /// [`TextShadow::copies`] and inked in its color, or blurred by
    /// [`TextShadow::blur`] by a front end that can blur a glyph. Faded by
    /// [`Painter::opacity`] as the text is.
    ///
    /// The default draws nothing: a front end that has not implemented it
    /// shows the text without its shadow.
    fn text_shadow(
        &mut self,
        exposed: usize,
        origin: (f32, f32),
        shadow: &TextShadow,
        painter: &mut dyn Painter,
    ) {
        let _ = (exposed, origin, shadow, painter);
    }

    /// Paint glyphs one by one, each at its own place and opacity: the
    /// text of a block while it moves after a change of what is hidden
    /// ([`crate::view::reflow`]). Every one of `glyphs` was shaped in
    /// `line`, a line this front end's shaper made, and is found in it at
    /// [`GlyphDraw::at`](crate::view::reflow::GlyphDraw::at); draw it from
    /// the shaping the line holds (never shaped again), its origin at
    /// `(x, y)` in document space (add the painter's origin), in its
    /// `color`, which is its ink at its opacity. Each glyph carries its
    /// own opacity: do not apply [`Painter::opacity`] to it as well.
    ///
    /// The one ability a front end needs to animate hiding and showing,
    /// said to be there by [`crate::extension::shaper::Shaper::paints_glyphs`].
    /// The default paints nothing, and is never called by a front end
    /// whose shaper says it cannot: its hiding and showing snap.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    fn paint_glyphs(
        &mut self,
        line: &crate::view::shaper::PaintGlyphs,
        glyphs: &[crate::view::reflow::GlyphDraw],
        painter: &mut dyn Painter,
    ) {
        let _ = (line, glyphs, painter);
    }

    /// Run `body` with what it draws clipped to `rect`, in document space
    /// (add the painter's origin) and inside any clip already in effect:
    /// [`Step::Clip`], the parts a line clamp keeps and fades
    /// ([`ClampCut`]). Answer whether it clipped. `body` is handed a
    /// painter again, as [`Hooks::layer`]'s is: draw through the one it
    /// gets, at the opacity the painter it was called with had
    /// ([`Painter::opacity`]).
    ///
    /// The default clips nothing and answers `false`, and [`run`] then
    /// draws the steps unclipped: a front end without a clip shows a
    /// clamped line whole under its ellipsis. The GPUI and egui front ends
    /// clip.
    fn clip(
        &mut self,
        rect: Rect,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) -> bool {
        let _ = (rect, painter, body);
        false
    }

    /// Draw the ellipsis a line clamp ended its last line with
    /// ([`Step::Ellipsis`]): its row box's top-left corner at
    /// `ellipsis.origin` (document space; add the painter's origin), set
    /// as the reading family's regular face at the row's size, as a list
    /// marker is ([`crate::extension::shaper::Shaper::shape_label`] with no
    /// family, which is what measured it), faded by [`Painter::opacity`].
    ///
    /// The default draws [`crate::view::fit::ELLIPSIS`] through
    /// [`Painter::draw_label`], centered in a box as wide as the label on
    /// the row: a front end with a text path of its own overrides it, to
    /// set it on the row's baseline in the face that measured it.
    fn ellipsis(&mut self, ellipsis: &Ellipsis, painter: &mut dyn Painter) {
        let family = self.parts().typography.family.clone();
        let text = crate::view::fit::ELLIPSIS;
        let width = painter.measure_label(text, &family, ellipsis.font_size);
        let (x, y) = ellipsis.origin;
        let rect = Rect::new(x, y, width, ellipsis.line_height);
        painter.draw_label(rect, text, &family, ellipsis.font_size, ellipsis.color);
    }

    /// Call a node's view with `frame` ([`Step::Node`]): its
    /// [`crate::extension::node::NodeView::paint`], or with `over` its
    /// [`crate::extension::node::NodeView::paint_over`]. The node is
    /// [`PaintParts::nodes`]' `node`th.
    fn node(&mut self, node: usize, frame: Rect, over: bool, painter: &mut dyn Painter) {
        let parts = self.parts();
        let Some(exposed) = parts.nodes.get(node) else {
            return;
        };
        let info = exposed.info(parts.typography);
        if over {
            exposed.view.paint_over(&info, frame, painter);
        } else {
            exposed.view.paint(&info, frame, painter);
        }
    }

    /// Call an inline node's view ([`Step::Inline`]): its
    /// [`crate::extension::inline::InlineNodeView::paint_below`], or with `over`
    /// its [`crate::extension::inline::InlineNodeView::paint_over`], with the
    /// node, its state and its geometry.
    fn inline(&mut self, node: &ExposedInline, over: bool, painter: &mut dyn Painter) {
        let typography = self.parts().typography;
        node.paint(typography, over, painter);
    }

    /// Call the block's registered [`crate::extension::BlockRenderer`]
    /// with `bounds` ([`Step::BlockRenderer`]).
    fn block_renderer(&mut self, exposed: usize, bounds: Rect, painter: &mut dyn Painter) {
        let (index, _, layout) = painter.exposed_blocks()[exposed].clone();
        let Some(renderer) = layout.renderer.clone() else {
            return;
        };
        renderer.paint(
            &BlockInfo {
                index,
                type_name: &layout.block.type_name,
                block: &layout.block,
                text: &layout.text,
                runs: &layout.runs,
                width: layout.width,
                style: layout.style,
                rows: layout.rows(),
                default_height: layout.default_height(),
                typography: self.parts().typography,
            },
            bounds,
            painter,
        );
    }

    /// Draw one inline atom: through its family's view
    /// ([`crate::extension::layout::LaidOutAtom::view`], which for a registered
    /// [`crate::extension::InlineRenderer`] is the view that calls
    /// it) into `bounds`, else [`Hooks::chip`] — [`Step::Atom`].
    fn atom(
        &mut self,
        exposed: usize,
        offset: usize,
        bounds: Rect,
        selected: bool,
        painter: &mut dyn Painter,
    ) {
        let (index, _, layout) = painter.exposed_blocks()[exposed].clone();
        let Some(atom) = layout.atoms.iter().find(|a| a.offset == offset).cloned() else {
            return;
        };
        let typography = self.parts().typography.clone();
        let info = AtomInfo {
            block: index,
            offset: layout.block_offset(atom.offset).0,
            family: atom.id.family(),
            id: &atom.id,
            meta: &atom.meta,
            text: &atom.text,
            style: layout.style,
            default_width: atom.default_width,
            requested_width: atom.requested_width,
            selected,
            typography: &typography,
        };
        match &atom.view {
            Some(view) => {
                let node = InlineNodeInfo {
                    kind: InlineKind::Atom(info),
                    family: atom.id.family(),
                    id: &atom.id,
                    attrs: &NO_ATTRS,
                    children: &[],
                    siblings: &[],
                    index_in_parent: None,
                    style: layout.style,
                    typography: &typography,
                };
                let row = layout.atom_box(offset).map_or(0, |(row, _, _)| row);
                let geometry = crate::view::inline::atom_geometry(
                    &layout,
                    index,
                    (bounds, row),
                    (&atom.id, offset),
                    atom.requested_width,
                );
                let state = InlineState {
                    selected,
                    in_selection: selected,
                    focused: painter.frame().focused,
                    ..InlineState::default()
                };
                view.paint_over(&node, &state, &geometry, painter);
            }
            None => self.chip(&info, bounds, painter),
        }
    }

    /// The view's own drawing for an inline atom with no registered
    /// renderer: [`chip`]'s box with the fallback text centered in it.
    ///
    /// The default draws it through the neutral painter alone, so a new
    /// adapter has chips before it has a text path of its own. An
    /// adapter that wants the label clipped to the box, or blended in
    /// its own color space, overrides this — all three in this
    /// repository do.
    fn chip(&mut self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let theme = painter.frame().theme;
        let chip = chip(
            bounds,
            atom.style,
            atom.selected,
            &theme,
            self.parts().typography,
        );
        let fill = if chip.blend_with_selection {
            over(theme.selection, chip.fill)
        } else {
            chip.fill
        };
        let family = self.parts().typography.family.clone();
        painter.fill_rect(chip.rect, chip.radius, fill);
        if !atom.text.is_empty() {
            painter.draw_label(chip.rect, atom.text, &family, chip.font_size, chip.ink);
        }
    }

    /// Paint one [`Layer`]: every slot the extensions declared in it
    /// (`slot_groups`), each group in its own [`Hooks::layer`] and each
    /// extension in it through a [`Canvas`].
    fn paint_layer(&mut self, layer: Layer, painter: &mut dyn Painter) {
        let groups = slot_groups(layer, self.parts().extensions);
        for (slot, members) in groups {
            self.paint_group(slot, &members, painter);
        }
    }

    /// Paint one slot group of [`Hooks::paint_layer`]: its own
    /// [`Hooks::layer`], each of `members` (indices into
    /// [`PaintParts::extensions`]) painting `slot` through one [`Canvas`].
    fn paint_group(&mut self, slot: Slot, members: &[usize], painter: &mut dyn Painter) {
        self.layer(painter, &mut |painter, hooks| {
            let parts = hooks.parts();
            let mut canvas = Canvas::new(painter, parts.typography, parts.annotations);
            for &index in members {
                parts.extensions[index].paint(slot, &mut canvas);
            }
        });
    }
}

/// One part of a frame's paint that a front end may draw again from the
/// frame before instead of painting it ([`parts`]): a run of the view's
/// own steps, or one slot group of the extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// The top-level steps in this range: the view's own drawing between
    /// two layers ([`Step::Layer`] is never in it).
    Steps(std::ops::Range<usize>),
    /// One slot group (`slot_groups`): the extensions at `members`
    /// (indices into the installed list), each painting `slot`.
    Group {
        /// The slot.
        slot: Slot,
        /// The extensions painting it, in installation order.
        members: Vec<usize>,
    },
}

impl Part {
    /// Whether this part is the view's own drawing alone, so that it is
    /// the same whenever its steps and the frame it is drawn in are: no
    /// block renderer, inline view, node view or atom (an atom may be an
    /// extension's view), whose drawing the view cannot compare. A slot
    /// group is the extensions' to answer ([`Extension::repaints`]).
    pub fn is_view_own(&self, steps: &[Step]) -> bool {
        fn own(step: &Step) -> bool {
            match step {
                Step::BlockRenderer { .. }
                | Step::Atom { .. }
                | Step::Inline { .. }
                | Step::Node { .. }
                | Step::Layer(_) => false,
                Step::Fade { steps, .. } | Step::Clip { steps, .. } => steps.iter().all(own),
                Step::BeginLayer
                | Step::EndLayer
                | Step::Quad(_)
                | Step::Polyline { .. }
                | Step::Caret(_)
                | Step::Marker { .. }
                | Step::Text { .. }
                | Step::Shadow { .. }
                | Step::Ellipsis(_) => true,
            }
        }
        match self {
            Part::Steps(range) => steps[range.clone()].iter().all(own),
            Part::Group { .. } => false,
        }
    }
}

/// The frame's paint as [`Part`]s, in order: every run of top-level steps
/// between two [`Step::Layer`]s, and each layer's slot groups in their
/// place. Painting the parts in order with [`run_part`] draws exactly
/// what [`run`] draws from `steps`; a front end that keeps what each part
/// drew can draw an unchanged part again from it.
pub fn parts(steps: &[Step], extensions: &[Box<dyn Extension>]) -> Vec<Part> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, step) in steps.iter().enumerate() {
        let Step::Layer(layer) = step else {
            continue;
        };
        if start < i {
            out.push(Part::Steps(start..i));
        }
        start = i + 1;
        for (slot, members) in slot_groups(*layer, extensions) {
            out.push(Part::Group { slot, members });
        }
    }
    if start < steps.len() {
        out.push(Part::Steps(start..steps.len()));
    }
    out
}

/// Paint one of the frame's [`parts`].
pub fn run_part(steps: &[Step], part: &Part, painter: &mut dyn Painter, hooks: &mut dyn Hooks) {
    match part {
        Part::Steps(range) => run(&steps[range.clone()], painter, hooks),
        Part::Group { slot, members } => hooks.paint_group(*slot, members, painter),
    }
}

/// What a front end lends the paint for one frame ([`Hooks::parts`]):
/// the state every adapter's hooks need and none of them owns.
/// [`crate::adapter::front_end::FrontEnd::paint_parts`] hands one over.
pub struct PaintParts<'a> {
    /// The extensions, in the order they were installed.
    pub extensions: &'a mut [Box<dyn Extension>],
    /// This frame's annotations, measured.
    pub annotations: &'a [MeasuredAnnotation],
    /// The typography in force, which is the one fact a [`BlockInfo`]
    /// carries that the block's own layout does not.
    pub typography: &'a Typography,
    /// Whether [`Step::Caret`] is drawn at all
    /// ([`crate::adapter::front_end::FrontEnd::caret_visible`] with the
    /// window's focus).
    pub caret_visible: bool,
    /// The frame's exposed nodes ([`crate::extension::frame::Prepared::nodes`];
    /// while text moves, [`crate::view::reflow::ReflowFrame::nodes`]):
    /// what [`Step::Node`]'s indices name. Empty when no node view is on
    /// screen.
    pub nodes: &'a [ExposedNode],
}

impl std::fmt::Debug for PaintParts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintParts")
            .field("extensions", &self.extensions.len())
            .field("annotations", &self.annotations)
            .field("caret_visible", &self.caret_visible)
            .field("nodes", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

impl PaintParts<'_> {
    /// These parts lent again, for one [`Hooks::parts`] call.
    pub fn reborrow(&mut self) -> PaintParts<'_> {
        PaintParts {
            extensions: self.extensions,
            annotations: self.annotations,
            typography: self.typography,
            caret_visible: self.caret_visible,
            nodes: self.nodes,
        }
    }
}

/// Source-over `over` on top of `under`, straight alpha, in the
/// editor's own color space: what the default chip blends a selection
/// into. An adapter with a color space of its own overrides
/// [`Hooks::chip`] and blends there.
pub fn over(over: Color, under: Color) -> Color {
    let a = over.a + under.a * (1.0 - over.a);
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let mix = |o: f32, u: f32| (o * over.a + u * under.a * (1.0 - over.a)) / a;
    Color {
        r: mix(over.r, under.r),
        g: mix(over.g, under.g),
        b: mix(over.b, under.b),
        a,
    }
}

/// Draw one frame: every step in order, rectangles through `painter` and
/// everything else through `hooks`.
///
/// This is the whole of an adapter's built-in painting. A
/// [`Step::Quad`] is exactly [`Painter::fill_bordered_rect`] — the same
/// call a built-in decoration or an extension makes — and a
/// [`Step::Caret`] is that call guarded by [`PaintParts::caret_visible`].
///
/// A [`Step::BlockRenderer`] outside a layer is drawn like one inside
/// it; [`steps`] never emits one there, and a backend should not have to
/// know that.
pub fn run(steps: &[Step], painter: &mut dyn Painter, hooks: &mut dyn Hooks) {
    let mut i = 0;
    while i < steps.len() {
        match &steps[i] {
            Step::BeginLayer => {
                let end = steps[i + 1..]
                    .iter()
                    .position(|s| matches!(s, Step::EndLayer))
                    .map(|p| i + 1 + p)
                    .unwrap_or(steps.len());
                let inner = &steps[i + 1..end];
                hooks.layer(painter, &mut |painter, hooks| run(inner, painter, hooks));
                i = end + 1;
            }
            Step::EndLayer => i += 1,
            Step::Quad(q) => {
                fill(painter, q);
                i += 1;
            }
            Step::Polyline {
                points,
                width,
                color,
            } => {
                painter.stroke_polyline(points, *width, *color);
                i += 1;
            }
            Step::Caret(q) => {
                if hooks.parts().caret_visible {
                    fill(painter, q);
                }
                i += 1;
            }
            Step::BlockRenderer { exposed, bounds } => {
                hooks.block_renderer(*exposed, *bounds, painter);
                i += 1;
            }
            Step::Marker { exposed, origin } => {
                hooks.marker(*exposed, *origin, painter);
                i += 1;
            }
            Step::Text { exposed, origin } => {
                hooks.text(*exposed, *origin, painter);
                i += 1;
            }
            Step::Shadow {
                exposed,
                origin,
                shadow,
            } => {
                hooks.text_shadow(*exposed, *origin, shadow, painter);
                i += 1;
            }
            Step::Atom {
                exposed,
                offset,
                bounds,
                selected,
            } => {
                hooks.atom(*exposed, *offset, *bounds, *selected, painter);
                i += 1;
            }
            Step::Layer(layer) => {
                hooks.paint_layer(*layer, painter);
                i += 1;
            }
            Step::Node { node, frame, over } => {
                hooks.node(*node, *frame, *over, painter);
                i += 1;
            }
            Step::Inline { node, over } => {
                hooks.inline(node, *over, painter);
                i += 1;
            }
            Step::Clip { rect, steps } => {
                if !hooks.clip(*rect, painter, &mut |painter, hooks| {
                    run(steps, painter, hooks)
                }) {
                    run(steps, painter, hooks);
                }
                i += 1;
            }
            Step::Ellipsis(ellipsis) => {
                hooks.ellipsis(ellipsis, painter);
                i += 1;
            }
            Step::Fade { opacity, steps } => {
                if *opacity > 0.0 {
                    let mut faded = Faded {
                        inner: painter,
                        alpha: opacity.min(1.0),
                    };
                    run(steps, &mut faded, hooks);
                }
                i += 1;
            }
        }
    }
}

/// Paint a node's image ([`crate::extension::layout::NodeImage`]) at
/// `opacity`: its steps through `painter`, faded ([`Faded`]) below 1, not
/// at all at 0. `painter` puts node-local `(0, 0)` where the image goes
/// (its [`Painter::origin`]) and hands out the image's blocks as its
/// exposed blocks ([`crate::extension::layout::NodeImage::blocks`]); `hooks`
/// lend the image's nodes ([`PaintParts::nodes`],
/// [`crate::extension::layout::NodeImage::nodes`]) and no extension. A scale or
/// a rotation is the front end's to apply around this ([`ImageTransform`]).
pub fn run_image(
    image: &crate::view::layout::NodeImage,
    opacity: f32,
    painter: &mut dyn Painter,
    hooks: &mut dyn Hooks,
) {
    if opacity.is_nan() || opacity <= 0.0 {
        return;
    }
    if opacity >= 1.0 {
        run(image.steps(), painter, hooks);
        return;
    }
    let mut faded = Faded {
        inner: painter,
        alpha: opacity,
    };
    run(image.steps(), &mut faded, hooks);
}

/// Where and how a host draws a node's image
/// ([`crate::extension::layout::NodeImage`]): its top-left at `translate`, one
/// uniform `scale` and a `rotate` (radians, clockwise) about its center,
/// at `opacity`. Contents are never squashed or stretched, so there is no
/// scale per axis. A front end draws what it can and refuses the rest
/// ([`ImageTransform::check`]): it never approximates a rotation it cannot
/// do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageTransform {
    /// Where the image's top-left goes, in the front end's coordinates.
    pub translate: (f32, f32),
    /// One scale for both axes, about the image's center: above 0.
    pub scale: f32,
    /// A rotation about the image's center, in radians, clockwise.
    pub rotate: f32,
    /// How opaque, 0..1.
    pub opacity: f32,
}

impl ImageTransform {
    /// The image as it is, its top-left at `(x, y)`.
    pub fn at(x: f32, y: f32) -> ImageTransform {
        ImageTransform {
            translate: (x, y),
            scale: 1.0,
            rotate: 0.0,
            opacity: 1.0,
        }
    }

    /// This transform with a uniform `scale`.
    #[must_use]
    pub fn scaled(self, scale: f32) -> ImageTransform {
        ImageTransform { scale, ..self }
    }

    /// This transform rotated by `radians`, clockwise.
    #[must_use]
    pub fn rotated(self, radians: f32) -> ImageTransform {
        ImageTransform {
            rotate: radians,
            ..self
        }
    }

    /// This transform at `opacity`.
    #[must_use]
    pub fn with_opacity(self, opacity: f32) -> ImageTransform {
        ImageTransform { opacity, ..self }
    }

    /// Whether a front end draws it: a finite place, a finite scale above
    /// 0 (and exactly 1 for one that cannot scale), no rotation for one
    /// that cannot rotate. GPUI rotates and scales (the fork's
    /// `Window::with_transformation`); egui scales but does not rotate
    /// (`TSTransform`).
    ///
    /// # Errors
    ///
    /// The [`ImageRefusal`] that says what the front end cannot draw.
    pub fn check(&self, scales: bool, rotates: bool) -> Result<(), ImageRefusal> {
        if !self.translate.0.is_finite() || !self.translate.1.is_finite() {
            return Err(ImageRefusal::Translation);
        }
        if !self.scale.is_finite() || self.scale <= 0.0 || (!scales && self.scale != 1.0) {
            return Err(ImageRefusal::Scale);
        }
        if !self.rotate.is_finite() || (!rotates && self.rotate != 0.0) {
            return Err(ImageRefusal::Rotation);
        }
        Ok(())
    }
}

/// Why a front end did not draw a node's image ([`ImageTransform::check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageRefusal {
    /// The place is not a finite point.
    Translation,
    /// The scale is not finite and above 0, or the front end cannot
    /// scale.
    Scale,
    /// The rotation is not finite, or the front end cannot rotate.
    Rotation,
}

impl std::fmt::Display for ImageRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageRefusal::Translation => write!(f, "the image's place is not a finite point"),
            ImageRefusal::Scale => write!(f, "this front end cannot draw the image at that scale"),
            ImageRefusal::Rotation => write!(f, "this front end cannot draw the image rotated"),
        }
    }
}

impl std::error::Error for ImageRefusal {}

/// A painter that draws everything through another one at an opacity:
/// what a node the presentation dims, and a block, a table or an atom that
/// fades while text moves ([`crate::view::reflow`]), is drawn through.
/// What it fills and labels is faded for the painter it wraps; a hook or a
/// renderer that draws with its own backend reads [`Painter::opacity`] and
/// fades itself.
pub struct Faded<'p> {
    /// The painter it draws through.
    pub inner: &'p mut dyn Painter,
    /// The opacity, 0..1.
    pub alpha: f32,
}

impl std::fmt::Debug for Faded<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Faded")
            .field("alpha", &self.alpha)
            .finish_non_exhaustive()
    }
}

impl Faded<'_> {
    fn fade(&self, color: Color) -> Color {
        Color {
            a: color.a * self.alpha.clamp(0.0, 1.0),
            ..color
        }
    }
}

impl Painter for Faded<'_> {
    fn frame(&self) -> &crate::view::extension::Frame {
        self.inner.frame()
    }

    fn origin(&self) -> (f32, f32) {
        self.inner.origin()
    }

    fn exposed_blocks(&self) -> &[(usize, (f32, f32), std::rc::Rc<BlockLayout>)] {
        self.inner.exposed_blocks()
    }

    fn request_animation_frame(&mut self) {
        self.inner.request_animation_frame();
    }

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        let color = self.fade(color);
        self.inner.fill_rect(rect, radius, color);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        let (fill, border) = (self.fade(fill), self.fade(border));
        self.inner
            .fill_bordered_rect(rect, radius, fill, border_width, border);
    }

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        self.inner.measure_label(text, family, size)
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        let color = self.fade(color);
        self.inner.draw_label(rect, text, family, size, color);
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        let color = self.fade(color);
        self.inner.stroke_polyline(points, width, color);
    }

    fn backend(&mut self) -> &mut dyn std::any::Any {
        self.inner.backend()
    }

    fn surface(&mut self) -> Option<&mut dyn crate::view::seam::Surface> {
        self.inner.surface()
    }

    fn opacity(&self) -> f32 {
        self.inner.opacity() * self.alpha
    }

    #[cfg(feature = "reflow")]
    fn reflow(&self) -> Option<&crate::view::reflow::Moment> {
        self.inner.reflow()
    }
}

fn fill(painter: &mut dyn Painter, q: &Quad) {
    painter.fill_bordered_rect(q.rect, q.radius, q.fill, q.border_width, q.border);
}

pub(crate) fn merge_rects(rects: Vec<Rect>) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::with_capacity(rects.len());
    for r in rects {
        match out.last_mut() {
            Some(last)
                if (last.y - r.y).abs() < 0.01
                    && (last.height - r.height).abs() < 0.01
                    && r.x <= last.right() + 0.5 =>
            {
                last.width = r.right().max(last.right()) - last.x;
            }
            _ => out.push(r),
        }
    }
    out
}

fn shift(r: &Rect, bx: f32, by: f32) -> Rect {
    Rect::new(bx + r.x, by + r.y, r.width, r.height)
}

crate::model::pub_for_internals_item! {
    /// The quote bar: at the block's left edge, inside the inset, as tall as
    /// the rows, [`Typography::quote_bar_width`] of the block's text inset
    /// wide.
    pub fn quote_bar(layout: &BlockLayout, bx: f32, by: f32, typography: &Typography) -> Rect {
        Rect::new(
            bx,
            by + layout.text_y,
            typography.quote_bar_width.of(layout.text_x),
            layout.rows_height(),
        )
    }
}

crate::model::pub_for_internals_item! {
    /// The gap between a list marker and the text column, on the start
    /// side: [`Typography::marker_gap`] of the block's text inset on that
    /// side, the left in a left-to-right paragraph and the right in a
    /// right-to-left one.
    pub fn marker_gap(layout: &BlockLayout, typography: &Typography) -> f32 {
        let inset = if layout.visual.rtl {
            layout.width - layout.text_x - layout.text_width
        } else {
            layout.text_x
        };
        typography.marker_gap.of(inset)
    }
}

crate::model::pub_for_internals_item! {
    /// The cell an inline atom's sentinel occupies, in document space, with
    /// the block's origin at `(bx, by)`. `None` when the sentinel is not on
    /// a row (an atom in a block that has not been shaped).
    pub fn atom_cell(layout: &BlockLayout, offset: usize, bx: f32, by: f32) -> Option<Rect> {
        let (row, x0, x1) = layout.atom_box(offset)?;
        Some(Rect::new(
            bx + layout.text_x + x0,
            by + layout.text_y + layout.row_top(row),
            (x1 - x0).max(0.0),
            layout.style.line_height,
        ))
    }
}

/// The default chip an inline atom with no registered renderer draws: a
/// box in [`Theme::chip_background`], inset vertically inside the cell,
/// with the fallback text centered in it, all sized by
/// [`crate::view::typography::ChipStyle`].
///
/// Clipping rather than eliding: the cell is a whole number of no-break
/// spaces wide and the label is measured at a different size, so the two
/// never agree exactly, and a chip that grew past its box would sit over
/// the character beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    /// The chip's box, in document space; also the clip for its label.
    pub rect: Rect,
    /// Corner radius ([`crate::view::typography::ChipStyle::radius`]).
    pub radius: f32,
    /// The background. When `blend_with_selection` is set this is the
    /// *unblended* color.
    pub fill: Color,
    /// Whether the fill has to be blended with `Theme::selection`
    /// first. The selection quad is under the text and the chip is over
    /// it, so an opaque chip would hide the selection on the one
    /// character the atom is.
    pub blend_with_selection: bool,
    /// The label's ink.
    pub ink: Color,
    /// The label's font size: the block's, scaled by
    /// [`crate::view::typography::ChipStyle::text_scale`].
    pub font_size: f32,
}

/// The default chip for an atom in `bounds`, its sentinel's cell.
pub fn chip(
    bounds: Rect,
    style: BlockStyle,
    selected: bool,
    theme: &Theme,
    typography: &Typography,
) -> Chip {
    let pad_y = typography.chip.padding_y.of(bounds.height);
    Chip {
        rect: Rect::new(
            bounds.x,
            bounds.y + pad_y,
            bounds.width,
            bounds.height - 2.0 * pad_y,
        ),
        radius: typography.chip.radius,
        fill: theme.chip_background,
        blend_with_selection: selected,
        ink: theme.chip_text,
        font_size: style.font_size * typography.chip.text_scale,
    }
}

/// Where a chip's label goes once the adapter has measured it: centered
/// in the cell, never left of it.
///
/// Measure and paint the label in the **same family the layout measured
/// the chip with** — the reading family, which the layout names in its
/// `Shaper::shape_label` call — or the box and the text do not agree and
/// the chip clips its own label.
pub fn chip_label_origin(bounds: Rect, label_width: f32, line_height: f32) -> (f32, f32) {
    (
        bounds.x + (bounds.width - label_width).max(0.0) / 2.0,
        bounds.y + (bounds.height - line_height) / 2.0,
    )
}
