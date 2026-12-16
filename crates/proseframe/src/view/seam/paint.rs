use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use crate::view::extension::{
    self, AtomInfo, BlockInfo, Canvas, Extension, Frame, Painter, Slot, slot_groups,
};
use crate::view::frame::MeasuredAnnotation;
use crate::view::inline::{InlineKind, InlineNodeInfo, InlineState, NO_ATTRS};
use crate::view::layout::{BlockLayout, NodeImage, Rect};
use crate::view::node::ExposedNode;
use crate::view::paint::{self, Ellipsis, PaintParts, Part, Quad, Step, TextShadow};
use crate::view::shaper::Shaper;
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

use super::toolkit::{BlockText, GlyphPlace, Glyphs, Label, LabelKind, PartKey, Surface};

pub(crate) type Exposed = (usize, (f32, f32), Rc<BlockLayout>);

#[derive(Debug, Default)]
struct SeamBackend;

fn to_window(origin: (f32, f32), r: Rect) -> Rect {
    Rect::new(r.x + origin.0, r.y + origin.1, r.width, r.height)
}

/// Where a frame is drawn onto a [`Surface`], beside its steps and the
/// blocks they name: the frame's facts, the toolkit's coordinates of
/// document-space `(0, 0)`, and the shaper that shaped the blocks (labels
/// are shaped with it as they are drawn).
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// The frame being painted ([`crate::extension::frame::Prepared::frame`]).
    pub frame: Frame,
    /// The toolkit's coordinates of document-space `(0, 0)`
    /// ([`crate::adapter::front_end::Bound::place`]).
    pub origin: (f32, f32),
    /// The toolkit's shaper.
    pub shaper: &'a dyn Shaper,
}

impl std::fmt::Debug for Scene<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene")
            .field("frame", &self.frame)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
struct Place<'a> {
    scene: Scene<'a>,
    blocks: &'a [Exposed],
    opacity: f32,
    #[cfg(feature = "reflow")]
    motion: Option<&'a crate::view::reflow::ReflowFrame>,
}

pub(crate) struct SurfacePainter<'a> {
    surface: &'a mut dyn Surface,
    at: Place<'a>,
    animate: bool,
    backend: SeamBackend,
}

impl<'a> SurfacePainter<'a> {
    fn new(surface: &'a mut dyn Surface, blocks: &'a [Exposed], scene: Scene<'a>) -> Self {
        SurfacePainter {
            surface,
            at: Place {
                scene,
                blocks,
                opacity: 1.0,
                #[cfg(feature = "reflow")]
                motion: None,
            },
            animate: false,
            backend: SeamBackend,
        }
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn moving(
        surface: &'a mut dyn Surface,
        motion: &'a crate::view::reflow::ReflowFrame,
        scene: Scene<'a>,
    ) -> Self {
        let mut painter = SurfacePainter::new(surface, &motion.blocks, scene);
        painter.at.motion = Some(motion);
        painter
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn asked_for_a_frame(&self) -> bool {
        self.animate
    }

    pub(crate) fn faded(&mut self, alpha: f32, body: impl FnOnce(&mut Self)) {
        let was = self.at.opacity;
        self.at.opacity = was * alpha;
        body(self);
        self.at.opacity = was;
    }

    fn within(
        &mut self,
        scope: impl FnOnce(&mut dyn Surface, &mut dyn FnMut(&mut dyn Surface)),
        body: &mut dyn FnMut(&mut SurfacePainter<'_>),
    ) {
        let at = self.at;
        let mut animate = false;
        scope(&mut *self.surface, &mut |inner| {
            let mut painter = SurfacePainter {
                surface: inner,
                at,
                animate: false,
                backend: SeamBackend,
            };
            body(&mut painter);
            animate |= painter.animate;
        });
        self.animate |= animate;
    }

    fn layer(&mut self, body: &mut dyn FnMut(&mut SurfacePainter<'_>)) {
        self.within(|surface, paint| surface.part(PartKey::layer(), paint), body);
    }

    fn clip(&mut self, rect: Rect, body: &mut dyn FnMut(&mut SurfacePainter<'_>)) {
        let window = to_window(self.at.scene.origin, rect);
        self.surface.set_opacity(self.at.opacity);
        self.within(|surface, paint| surface.clip(window, paint), body);
    }

    fn fade(&self, color: Color) -> Color {
        Color {
            a: color.a * self.at.opacity.clamp(0.0, 1.0),
            ..color
        }
    }

    fn label(&mut self, label: LabelText<'_>) {
        let LabelText {
            rect,
            text,
            family,
            size,
            color,
            clip,
            kind,
        } = label;
        let Scene { origin, shaper, .. } = self.at.scene;
        let shaped = shaper.shape_label(text, Some(family), size, color);
        let at = GlyphPlace {
            left: rect.x + (rect.width - shaped.width) / 2.0 + origin.0,
            top: rect.y + origin.1,
            line_height: rect.height,
            baseline: None,
        };
        self.surface.set_opacity(1.0);
        self.surface.draw_glyphs(Glyphs::Label(Label {
            text,
            family,
            size,
            color,
            bounds: to_window(origin, rect),
            clip,
            ink: shaped.line.as_ref(),
            at,
            kind,
        }));
    }

    fn block_text(&mut self, exposed: usize, origin: (f32, f32), shadow: Option<&TextShadow>) {
        #[cfg(feature = "reflow")]
        if let Some(motion) = self.at.motion
            && let Some(Some(runs)) = motion.text.get(exposed)
        {
            if shadow.is_none() {
                for run in &motion.runs[runs.clone()] {
                    if let Some(line) = motion.reflow.lines.get(run.line) {
                        self.moving_glyphs(line, &motion.glyphs[run.glyphs.clone()]);
                    }
                }
            }
            return;
        }
        let blocks = self.at.blocks;
        let (block, _, layout) = &blocks[exposed];
        let text = BlockText::new(*block, origin, self.at.scene.origin, layout);
        self.surface.set_opacity(self.at.opacity);
        self.surface.draw_glyphs(match shadow {
            Some(shadow) => Glyphs::Shadow { text, shadow },
            None => Glyphs::Text(text),
        });
    }

    #[cfg(feature = "reflow")]
    fn moving_glyphs(
        &mut self,
        line: &crate::view::shaper::PaintGlyphs,
        glyphs: &[crate::view::reflow::GlyphDraw],
    ) {
        let (dx, dy) = self.at.scene.origin;
        let placed: Vec<crate::view::reflow::GlyphDraw> = glyphs
            .iter()
            .map(|g| crate::view::reflow::GlyphDraw {
                x: g.x + dx,
                y: g.y + dy,
                ..*g
            })
            .collect();
        self.surface.set_opacity(1.0);
        self.surface.draw_glyphs(Glyphs::Moving {
            line,
            glyphs: &placed,
        });
    }

    fn marker(&mut self, exposed: usize, origin: (f32, f32)) {
        let blocks = self.at.blocks;
        let (block, _, layout) = &blocks[exposed];
        let view_origin = self.at.scene.origin;
        let at = GlyphPlace {
            left: origin.0 + view_origin.0,
            top: origin.1 + view_origin.1,
            line_height: layout.style.line_height,
            baseline: None,
        };
        let ink = layout
            .marker
            .as_ref()
            .and_then(|marker| marker.shaped.line.as_ref());
        self.surface.set_opacity(self.at.opacity);
        self.surface.draw_glyphs(Glyphs::Marker {
            block: *block,
            ink,
            at,
        });
    }

    fn ellipsis(&mut self, ellipsis: &Ellipsis, typography: &Typography) {
        let family = typography.family.as_str();
        let text = crate::view::fit::ELLIPSIS;
        let width = self.measure_label(text, family, ellipsis.font_size);
        let (x, y) = ellipsis.origin;
        self.label(LabelText {
            rect: Rect::new(x, y, width, ellipsis.line_height),
            text,
            family,
            size: ellipsis.font_size,
            color: self.fade(ellipsis.color),
            clip: false,
            kind: LabelKind::Ellipsis {
                at: (x, y),
                view_origin: self.at.scene.origin,
                line_height: ellipsis.line_height,
                ink: ellipsis.color,
                opacity: self.at.opacity,
            },
        });
    }

    fn chip(&mut self, atom: &AtomInfo<'_>, bounds: Rect) {
        let theme = self.at.scene.frame.theme;
        let chip = paint::chip(bounds, atom.style, atom.selected, &theme, atom.typography);
        let fill = if chip.blend_with_selection {
            paint::over(theme.selection, chip.fill)
        } else {
            chip.fill
        };
        self.fill_rect(chip.rect, chip.radius, fill);
        if atom.text.is_empty() {
            return;
        }
        self.label(LabelText {
            rect: chip.rect,
            text: atom.text,
            family: &atom.typography.family,
            size: chip.font_size,
            color: self.fade(chip.ink),
            clip: true,
            kind: LabelKind::Chip {
                cell: bounds,
                view_origin: self.at.scene.origin,
                line_height: atom.style.line_height,
            },
        });
    }

    fn atom(
        &mut self,
        (exposed, offset): (usize, usize),
        bounds: Rect,
        selected: bool,
        typography: &Typography,
    ) {
        let blocks = self.at.blocks;
        let (index, _, layout) = &blocks[exposed];
        let Some(atom) = layout.atoms.iter().find(|a| a.offset == offset) else {
            return;
        };
        let info = AtomInfo {
            block: *index,
            offset: layout.block_offset(atom.offset).0,
            family: atom.id.family(),
            id: &atom.id,
            meta: &atom.meta,
            text: &atom.text,
            style: layout.style,
            default_width: atom.default_width,
            requested_width: atom.requested_width,
            selected,
            typography,
        };
        let Some(view) = &atom.view else {
            self.chip(&info, bounds);
            return;
        };
        let node = InlineNodeInfo {
            kind: InlineKind::Atom(info),
            family: atom.id.family(),
            id: &atom.id,
            attrs: &NO_ATTRS,
            children: &[],
            siblings: &[],
            index_in_parent: None,
            style: layout.style,
            typography,
        };
        let row = layout.atom_box(offset).map_or(0, |(row, _, _)| row);
        let geometry = crate::view::inline::atom_geometry(
            layout,
            *index,
            (bounds, row),
            (&atom.id, offset),
            atom.requested_width,
        );
        let state = InlineState {
            selected,
            in_selection: selected,
            focused: self.at.scene.frame.focused,
            ..InlineState::default()
        };
        view.paint_over(&node, &state, &geometry, self);
    }

    fn block_renderer(&mut self, exposed: usize, bounds: Rect, typography: &Typography) {
        let blocks = self.at.blocks;
        let (index, _, layout) = &blocks[exposed];
        let Some(renderer) = &layout.renderer else {
            return;
        };
        let block = BlockInfo {
            index: *index,
            type_name: &layout.block.type_name,
            block: &layout.block,
            text: &layout.text,
            runs: &layout.runs,
            width: layout.width,
            style: layout.style,
            rows: layout.rows(),
            default_height: layout.default_height(),
            typography,
        };
        renderer.paint(&block, bounds, self);
    }

    fn node(&mut self, node: usize, frame: Rect, over: bool, parts: &PaintParts<'_>) {
        let Some(exposed) = parts.nodes.get(node) else {
            return;
        };
        let info = exposed.info(parts.typography);
        if over {
            exposed.view.paint_over(&info, frame, self);
        } else {
            exposed.view.paint(&info, frame, self);
        }
    }

    fn group(&mut self, slot: Slot, members: &[usize], parts: &mut PaintParts<'_>) {
        self.layer(&mut |painter| {
            let mut canvas = Canvas::new(painter, parts.typography, parts.annotations);
            for &index in members {
                parts.extensions[index].paint(slot, &mut canvas);
            }
        });
    }
}

struct LabelText<'t> {
    rect: Rect,
    text: &'t str,
    family: &'t str,
    size: f32,
    color: Color,
    clip: bool,
    kind: LabelKind,
}

impl Painter for SurfacePainter<'_> {
    fn frame(&self) -> &Frame {
        &self.at.scene.frame
    }

    fn origin(&self) -> (f32, f32) {
        self.at.scene.origin
    }

    fn exposed_blocks(&self) -> &[Exposed] {
        self.at.blocks
    }

    fn request_animation_frame(&mut self) {
        self.animate = true;
    }

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        let (rect, color) = (to_window(self.at.scene.origin, rect), self.fade(color));
        self.surface.fill_rect(rect, radius, color);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        let rect = to_window(self.at.scene.origin, rect);
        let (fill, border) = (self.fade(fill), self.fade(border));
        self.surface
            .fill_bordered_rect(rect, radius, fill, border_width, border);
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        self.label(LabelText {
            rect,
            text,
            family,
            size,
            color: self.fade(color),
            clip: false,
            kind: LabelKind::Plain,
        });
    }

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        let shaper = self.at.scene.shaper;
        shaper
            .shape_label(text, Some(family), size, Color::TRANSPARENT)
            .width
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        let color = self.fade(color);
        if !extension::polyline_is_drawable(points, width, color) {
            return;
        }
        let (x, y) = self.at.scene.origin;
        let points: Vec<(f32, f32)> = points.iter().map(|(px, py)| (px + x, py + y)).collect();
        self.surface.stroke_polyline(&points, width, color);
    }

    fn backend(&mut self) -> &mut dyn Any {
        match self.surface.native() {
            Some(native) => native,
            None => &mut self.backend,
        }
    }

    fn opacity(&self) -> f32 {
        self.at.opacity
    }

    #[cfg(feature = "reflow")]
    fn reflow(&self) -> Option<&crate::view::reflow::Moment> {
        self.at.motion.map(|motion| &motion.moment)
    }
}

fn fill(painter: &mut SurfacePainter<'_>, q: &Quad) {
    painter.fill_bordered_rect(q.rect, q.radius, q.fill, q.border_width, q.border);
}

pub(crate) fn run(steps: &[Step], painter: &mut SurfacePainter<'_>, parts: &mut PaintParts<'_>) {
    let mut i = 0;
    while i < steps.len() {
        match &steps[i] {
            Step::BeginLayer => {
                let end = steps[i + 1..]
                    .iter()
                    .position(|s| matches!(s, Step::EndLayer))
                    .map_or(steps.len(), |p| i + 1 + p);
                let inner = &steps[i + 1..end];
                painter.layer(&mut |painter| run(inner, painter, parts));
                i = end;
            }
            Step::EndLayer => {}
            Step::Quad(q) => fill(painter, q),
            Step::Polyline {
                points,
                width,
                color,
            } => painter.stroke_polyline(points, *width, *color),
            Step::Caret(q) => {
                if parts.caret_visible {
                    fill(painter, q);
                }
            }
            Step::BlockRenderer { exposed, bounds } => {
                painter.block_renderer(*exposed, *bounds, parts.typography);
            }
            Step::Marker { exposed, origin } => painter.marker(*exposed, *origin),
            Step::Text { exposed, origin } => painter.block_text(*exposed, *origin, None),
            Step::Shadow {
                exposed,
                origin,
                shadow,
            } => painter.block_text(*exposed, *origin, Some(shadow)),
            Step::Atom {
                exposed,
                offset,
                bounds,
                selected,
            } => painter.atom((*exposed, *offset), *bounds, *selected, parts.typography),
            Step::Layer(layer) => {
                for (slot, members) in slot_groups(*layer, parts.extensions) {
                    painter.group(slot, &members, parts);
                }
            }
            Step::Node { node, frame, over } => painter.node(*node, *frame, *over, parts),
            Step::Inline { node, over } => node.paint(parts.typography, *over, painter),
            Step::Clip { rect, steps } => {
                painter.clip(*rect, &mut |painter| run(steps, painter, parts))
            }
            Step::Ellipsis(ellipsis) => painter.ellipsis(ellipsis, parts.typography),
            Step::Fade { opacity, steps } => {
                if *opacity > 0.0 {
                    painter.faded(opacity.min(1.0), |painter| run(steps, painter, parts));
                }
            }
        }
        i += 1;
    }
}

/// Draw one frame's `steps` onto `surface`, in order: what the view owns
/// through the surface's verbs, and every renderer, node view, inline view
/// and extension through an [`crate::extension::Painter`] over it.
/// `blocks` are what the steps' `exposed` indices name
/// ([`crate::extension::frame::Prepared::blocks`]). Answers whether
/// anything drawn asked for another frame
/// ([`crate::extension::Painter::request_animation_frame`]).
pub fn draw(
    steps: &[Step],
    blocks: &[Exposed],
    scene: Scene<'_>,
    mut parts: PaintParts<'_>,
    surface: &mut dyn Surface,
) -> bool {
    let mut painter = SurfacePainter::new(surface, blocks, scene);
    run(steps, &mut painter, &mut parts);
    painter.animate
}

/// Draw one of the frame's [`paint::parts`] onto `surface`, as [`draw`]
/// draws the whole list. Painting the parts in order draws exactly what
/// [`draw`] draws.
pub fn draw_part(
    steps: &[Step],
    part: &Part,
    blocks: &[Exposed],
    scene: Scene<'_>,
    mut parts: PaintParts<'_>,
    surface: &mut dyn Surface,
) -> bool {
    let mut painter = SurfacePainter::new(surface, blocks, scene);
    match part {
        Part::Steps(range) => run(&steps[range.clone()], &mut painter, &mut parts),
        Part::Group { slot, members } => painter.group(*slot, members, &mut parts),
    }
    painter.animate
}

/// Draw a node's image ([`crate::extension::layout::NodeImage`]) onto
/// `surface` at `opacity`, node-local `(0, 0)` at the scene's origin: its
/// steps faded below 1, nothing at 0, with its own blocks and nodes and no
/// extension. A scale or a rotation is the toolkit's to apply around this
/// ([`paint::ImageTransform`]).
pub fn draw_image(
    image: &NodeImage,
    opacity: f32,
    scene: Scene<'_>,
    typography: &Typography,
    surface: &mut dyn Surface,
) -> bool {
    if opacity.is_nan() || opacity <= 0.0 {
        return false;
    }
    let mut no_extensions: Vec<Box<dyn Extension>> = Vec::new();
    let mut parts = PaintParts {
        extensions: &mut no_extensions,
        annotations: &[],
        typography,
        caret_visible: false,
        nodes: image.nodes(),
    };
    let mut painter = SurfacePainter::new(surface, image.blocks(), scene);
    painter.faded(opacity.min(1.0), |painter| {
        run(image.steps(), painter, &mut parts);
    });
    painter.animate
}

#[derive(Clone, Debug)]
pub(crate) enum Piece {
    Backdrop(Rect, Color),
    Whole,
    Part(Part),
}

pub(crate) struct Painting {
    pub(crate) steps: Vec<Step>,
    pub(crate) blocks: Vec<Exposed>,
    pub(crate) nodes: Vec<ExposedNode>,
    pub(crate) frame: Frame,
    pub(crate) annotations: Vec<MeasuredAnnotation>,
    pub(crate) caret_visible: bool,
    pub(crate) origin: (f32, f32),
    pub(crate) clip: Option<Rect>,
    pub(crate) pieces: Vec<(Piece, PartKey)>,
    #[cfg(feature = "reflow")]
    pub(crate) motion: Option<crate::view::reflow::ReflowFrame>,
}

impl std::fmt::Debug for Painting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painting")
            .field("pieces", &self.pieces.len())
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Walked {
    pub(crate) animate: bool,
    pub(crate) declined: bool,
}

impl Painting {
    pub(crate) fn walk(
        &self,
        extensions: &mut [Box<dyn Extension>],
        typography: &Typography,
        shaper: &dyn Shaper,
        surface: &mut dyn Surface,
    ) -> Walked {
        let mut walked = Walked::default();
        let mut pieces = |surface: &mut dyn Surface| {
            for (i, (_, key)) in self.pieces.iter().enumerate() {
                let mut ran = false;
                surface.part(*key, &mut |inner| {
                    ran = true;
                    walked.animate |= self.paint_piece(i, extensions, typography, shaper, inner);
                });
                walked.declined |= !ran;
            }
        };
        match self.clip {
            Some(area) => surface.clip(area, &mut pieces),
            None => pieces(surface),
        }
        walked
    }

    pub(crate) fn paint_piece(
        &self,
        index: usize,
        extensions: &mut [Box<dyn Extension>],
        typography: &Typography,
        shaper: &dyn Shaper,
        surface: &mut dyn Surface,
    ) -> bool {
        let Some((piece, _)) = self.pieces.get(index) else {
            return false;
        };
        if let Piece::Backdrop(area, color) = piece {
            surface.fill_rect(*area, 0.0, *color);
            return false;
        }
        let scene = Scene {
            frame: self.frame,
            origin: self.origin,
            shaper,
        };
        let parts = PaintParts {
            extensions,
            annotations: &self.annotations,
            typography,
            caret_visible: self.caret_visible,
            nodes: &self.nodes,
        };
        #[cfg(feature = "reflow")]
        if let (Piece::Whole, Some(motion)) = (piece, &self.motion) {
            return crate::view::reflow::paint::paint(motion, scene, parts, surface);
        }
        match piece {
            Piece::Part(part) => draw_part(&self.steps, part, &self.blocks, scene, parts, surface),
            Piece::Whole | Piece::Backdrop(..) => {
                draw(&self.steps, &self.blocks, scene, parts, surface)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct FrameKey {
    area: Rect,
    scale: f32,
    origin: (f32, f32),
    frame: Frame,
    theme: Theme,
    typography: Typography,
    caret_visible: bool,
    blocks: Vec<(usize, (f32, f32), *const BlockLayout)>,
    steps: Vec<Step>,
    annotations: Vec<MeasuredAnnotation>,
    parts: Vec<Part>,
}

#[derive(Debug, Default)]
pub(crate) struct Replay {
    pub(crate) on: bool,
    pub(crate) forget: bool,
    last: Option<FrameKey>,
    keys: Vec<u64>,
    next: u64,
}

pub(crate) struct Plan<'a> {
    pub(crate) area: Rect,
    pub(crate) scale: f32,
    pub(crate) typography: &'a Typography,
    pub(crate) extensions: &'a [Box<dyn Extension>],
}

impl Replay {
    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub(crate) fn pieces(
        &mut self,
        painting: &Painting,
        backdrop: Option<Color>,
        plan: &Plan<'_>,
    ) -> Vec<(Piece, PartKey)> {
        let backdrop = backdrop.map(|color| Piece::Backdrop(plan.area, color));
        #[cfg(feature = "reflow")]
        let moving = painting.motion.is_some();
        #[cfg(not(feature = "reflow"))]
        let moving = false;
        if !self.on || moving {
            self.last = None;
            self.keys.clear();
            return backdrop
                .into_iter()
                .chain([Piece::Whole])
                .map(|piece| (piece, PartKey::named(None)))
                .collect();
        }
        let parts = paint::parts(&painting.steps, plan.extensions);
        let now = FrameKey {
            area: plan.area,
            scale: plan.scale,
            origin: painting.origin,
            frame: timeless(painting.frame),
            theme: painting.frame.theme,
            typography: plan.typography.clone(),
            caret_visible: painting.caret_visible,
            blocks: painting
                .blocks
                .iter()
                .map(|(i, at, layout)| (*i, *at, Rc::as_ptr(layout)))
                .collect(),
            steps: painting.steps.clone(),
            annotations: painting.annotations.clone(),
            parts: parts.clone(),
        };
        let same = !std::mem::take(&mut self.forget) && self.last.as_ref() == Some(&now);
        let pieces: Vec<Piece> = backdrop
            .into_iter()
            .chain(parts.into_iter().map(Piece::Part))
            .collect();
        let mut keys = Vec::with_capacity(pieces.len());
        for (i, piece) in pieces.iter().enumerate() {
            let unchanged = same
                && match piece {
                    Piece::Part(part @ Part::Steps(_)) => part.is_view_own(&painting.steps),
                    Piece::Part(Part::Group { slot, members }) => {
                        members.iter().all(|&m| !plan.extensions[m].repaints(*slot))
                    }
                    Piece::Backdrop(..) => true,
                    Piece::Whole => false,
                };
            let key = match self.keys.get(i) {
                Some(&key) if unchanged => key,
                _ => self.fresh(),
            };
            keys.push(key);
        }
        self.keys.clone_from(&keys);
        self.last = Some(now);
        pieces
            .into_iter()
            .zip(keys)
            .map(|(piece, key)| (piece, PartKey::named(Some(key))))
            .collect()
    }
}

fn timeless(frame: Frame) -> Frame {
    Frame {
        frame: 0,
        dt: Duration::ZERO,
        ..frame
    }
}
