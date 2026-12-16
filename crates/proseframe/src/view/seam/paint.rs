use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use crate::view::extension::{self, AtomInfo, Extension, Frame, Painter};
use crate::view::frame::MeasuredAnnotation;
use crate::view::layout::{BlockLayout, Rect};
use crate::view::node::ExposedNode;
use crate::view::paint::{self, Ellipsis, Faded, Hooks, PaintParts, Part, Step};
use crate::view::shaper::Shaper;
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

use super::toolkit::{BlockText, GlyphPlace, Glyphs, Label, LabelKind, PartKey, Surface};

pub(crate) type Exposed = (usize, (f32, f32), Rc<BlockLayout>);

#[derive(Debug, Default)]
pub(crate) struct SeamBackend;

fn to_window(origin: (f32, f32), r: Rect) -> Rect {
    Rect::new(r.x + origin.0, r.y + origin.1, r.width, r.height)
}

pub(crate) struct SeamPainter<'a> {
    pub(crate) surface: &'a mut dyn Surface,
    pub(crate) frame: Frame,
    pub(crate) origin: (f32, f32),
    pub(crate) blocks: &'a [Exposed],
    pub(crate) shaper: &'a dyn Shaper,
    pub(crate) animate: bool,
    pub(crate) backend: SeamBackend,
}

impl<'a> SeamPainter<'a> {
    pub(crate) fn new(
        surface: &'a mut dyn Surface,
        frame: Frame,
        origin: (f32, f32),
        blocks: &'a [Exposed],
        shaper: &'a dyn Shaper,
    ) -> SeamPainter<'a> {
        SeamPainter {
            surface,
            frame,
            origin,
            blocks,
            shaper,
            animate: false,
            backend: SeamBackend,
        }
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

fn draw_label(
    surface: &mut dyn Surface,
    shaper: &dyn Shaper,
    origin: (f32, f32),
    label: LabelText<'_>,
) {
    let LabelText {
        rect,
        text,
        family,
        size,
        color,
        clip,
        kind,
    } = label;
    let shaped = shaper.shape_label(text, Some(family), size, color);
    let at = GlyphPlace {
        left: rect.x + (rect.width - shaped.width) / 2.0 + origin.0,
        top: rect.y + origin.1,
        line_height: rect.height,
        baseline: None,
    };
    surface.set_opacity(1.0);
    surface.draw_glyphs(Glyphs::Label(Label {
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

impl Painter for SeamPainter<'_> {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn origin(&self) -> (f32, f32) {
        self.origin
    }

    fn exposed_blocks(&self) -> &[Exposed] {
        self.blocks
    }

    fn request_animation_frame(&mut self) {
        self.animate = true;
    }

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.surface
            .fill_rect(to_window(self.origin, rect), radius, color);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        self.surface.fill_bordered_rect(
            to_window(self.origin, rect),
            radius,
            fill,
            border_width,
            border,
        );
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        let label = LabelText {
            rect,
            text,
            family,
            size,
            color,
            clip: false,
            kind: LabelKind::Plain,
        };
        draw_label(&mut *self.surface, self.shaper, self.origin, label);
    }

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        self.shaper
            .shape_label(text, Some(family), size, Color::TRANSPARENT)
            .width
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        if !extension::polyline_is_drawable(points, width, color) {
            return;
        }
        let (x, y) = self.origin;
        let points: Vec<(f32, f32)> = points.iter().map(|(px, py)| (px + x, py + y)).collect();
        self.surface.stroke_polyline(&points, width, color);
    }

    fn backend(&mut self) -> &mut dyn Any {
        match self.surface.native() {
            Some(native) => native,
            None => &mut self.backend,
        }
    }

    fn surface(&mut self) -> Option<&mut dyn Surface> {
        Some(&mut *self.surface)
    }
}

pub(crate) struct SeamHooks<'a> {
    pub(crate) parts: PaintParts<'a>,
    pub(crate) shaper: &'a dyn Shaper,
    pub(crate) blocks: &'a [Exposed],
}

impl SeamHooks<'_> {
    fn within(
        &mut self,
        painter: &mut dyn Painter,
        scope: impl FnOnce(&mut dyn Surface, &mut dyn FnMut(&mut dyn Surface)),
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) -> bool {
        let (frame, origin, opacity) = (*painter.frame(), painter.origin(), painter.opacity());
        let (blocks, shaper) = (self.blocks, self.shaper);
        let mut animate = false;
        let Some(surface) = painter.surface() else {
            return false;
        };
        scope(surface, &mut |inner| {
            let mut fresh = SeamPainter::new(inner, frame, origin, blocks, shaper);
            if opacity < 1.0 {
                let mut faded = Faded {
                    inner: &mut fresh,
                    alpha: opacity,
                };
                body(&mut faded, self);
            } else {
                body(&mut fresh, self);
            }
            animate |= fresh.animate;
        });
        if animate {
            painter.request_animation_frame();
        }
        true
    }

    fn label(&self, painter: &mut dyn Painter, label: LabelText<'_>) {
        let origin = painter.origin();
        let color = label.color;
        let faded = Color {
            a: color.a * painter.opacity().clamp(0.0, 1.0),
            ..color
        };
        let shaper = self.shaper;
        if let Some(surface) = painter.surface() {
            draw_label(
                surface,
                shaper,
                origin,
                LabelText {
                    color: faded,
                    ..label
                },
            );
        }
    }
}

impl Hooks for SeamHooks<'_> {
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) {
        if !self.within(
            painter,
            |surface, paint| surface.part(PartKey::layer(), paint),
            body,
        ) {
            body(painter, self);
        }
    }

    fn parts(&mut self) -> PaintParts<'_> {
        self.parts.reborrow()
    }

    fn clip(
        &mut self,
        rect: Rect,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) -> bool {
        let window = to_window(painter.origin(), rect);
        let opacity = painter.opacity();
        if let Some(surface) = painter.surface() {
            surface.set_opacity(opacity);
        }
        self.within(painter, |surface, paint| surface.clip(window, paint), body)
    }

    fn ellipsis(&mut self, ellipsis: &Ellipsis, painter: &mut dyn Painter) {
        let family = self.parts.typography.family.clone();
        let text = crate::view::fit::ELLIPSIS;
        let width = painter.measure_label(text, &family, ellipsis.font_size);
        let (x, y) = ellipsis.origin;
        let rect = Rect::new(x, y, width, ellipsis.line_height);
        let view_origin = painter.origin();
        let opacity = painter.opacity();
        self.label(
            painter,
            LabelText {
                rect,
                text,
                family: &family,
                size: ellipsis.font_size,
                color: ellipsis.color,
                clip: false,
                kind: LabelKind::Ellipsis {
                    at: (x, y),
                    view_origin,
                    line_height: ellipsis.line_height,
                    ink: ellipsis.color,
                    opacity,
                },
            },
        );
    }

    fn chip(&mut self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let theme = painter.frame().theme;
        let chip = paint::chip(
            bounds,
            atom.style,
            atom.selected,
            &theme,
            self.parts.typography,
        );
        let fill = if chip.blend_with_selection {
            paint::over(theme.selection, chip.fill)
        } else {
            chip.fill
        };
        let family = self.parts.typography.family.clone();
        painter.fill_rect(chip.rect, chip.radius, fill);
        if !atom.text.is_empty() {
            let view_origin = painter.origin();
            self.label(
                painter,
                LabelText {
                    rect: chip.rect,
                    text: atom.text,
                    family: &family,
                    size: chip.font_size,
                    color: chip.ink,
                    clip: true,
                    kind: LabelKind::Chip {
                        cell: bounds,
                        view_origin,
                        line_height: atom.style.line_height,
                    },
                },
            );
        }
    }

    fn marker(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter) {
        let (block, _, layout) = painter.exposed_blocks()[exposed].clone();
        let view_origin = painter.origin();
        let opacity = painter.opacity();
        let ink = layout
            .marker
            .as_ref()
            .and_then(|marker| marker.shaped.line.as_ref());
        let at = GlyphPlace {
            left: origin.0 + view_origin.0,
            top: origin.1 + view_origin.1,
            line_height: layout.style.line_height,
            baseline: None,
        };
        if let Some(surface) = painter.surface() {
            surface.set_opacity(opacity);
            surface.draw_glyphs(Glyphs::Marker { block, ink, at });
        }
    }

    fn text(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter) {
        let (block, _, layout) = painter.exposed_blocks()[exposed].clone();
        let view_origin = painter.origin();
        let opacity = painter.opacity();
        let text = BlockText::new(block, origin, view_origin, &layout);
        if let Some(surface) = painter.surface() {
            surface.set_opacity(opacity);
            surface.draw_glyphs(Glyphs::Text(text));
        }
    }

    fn text_shadow(
        &mut self,
        exposed: usize,
        origin: (f32, f32),
        shadow: &crate::view::paint::TextShadow,
        painter: &mut dyn Painter,
    ) {
        let (block, _, layout) = painter.exposed_blocks()[exposed].clone();
        let view_origin = painter.origin();
        let opacity = painter.opacity();
        let text = BlockText::new(block, origin, view_origin, &layout);
        if let Some(surface) = painter.surface() {
            surface.set_opacity(opacity);
            surface.draw_glyphs(Glyphs::Shadow { text, shadow });
        }
    }

    #[cfg(feature = "reflow")]
    fn paint_glyphs(
        &mut self,
        line: &crate::view::shaper::PaintGlyphs,
        glyphs: &[crate::view::reflow::GlyphDraw],
        painter: &mut dyn Painter,
    ) {
        let (dx, dy) = painter.origin();
        let placed: Vec<crate::view::reflow::GlyphDraw> = glyphs
            .iter()
            .map(|g| crate::view::reflow::GlyphDraw {
                x: g.x + dx,
                y: g.y + dy,
                ..*g
            })
            .collect();
        if let Some(surface) = painter.surface() {
            surface.set_opacity(1.0);
            surface.draw_glyphs(Glyphs::Moving {
                line,
                glyphs: &placed,
            });
        }
    }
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
    parts: PaintParts<'_>,
    surface: &mut dyn Surface,
) -> bool {
    let mut painter = SeamPainter::new(surface, scene.frame, scene.origin, blocks, scene.shaper);
    let mut hooks = SeamHooks {
        parts,
        shaper: scene.shaper,
        blocks,
    };
    paint::run(steps, &mut painter, &mut hooks);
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
    parts: PaintParts<'_>,
    surface: &mut dyn Surface,
) -> bool {
    let mut painter = SeamPainter::new(surface, scene.frame, scene.origin, blocks, scene.shaper);
    let mut hooks = SeamHooks {
        parts,
        shaper: scene.shaper,
        blocks,
    };
    paint::run_part(steps, part, &mut painter, &mut hooks);
    painter.animate
}

/// Draw a node's image ([`crate::extension::layout::NodeImage`]) onto
/// `surface` at `opacity`, node-local `(0, 0)` at the scene's origin: its
/// steps faded below 1, nothing at 0, with its own blocks and nodes and no
/// extension. A scale or a rotation is the toolkit's to apply around this
/// ([`paint::ImageTransform`]).
pub fn draw_image(
    image: &crate::view::layout::NodeImage,
    opacity: f32,
    scene: Scene<'_>,
    typography: &Typography,
    surface: &mut dyn Surface,
) -> bool {
    let blocks = image.blocks();
    let mut painter = SeamPainter::new(surface, scene.frame, scene.origin, blocks, scene.shaper);
    let mut no_extensions: Vec<Box<dyn Extension>> = Vec::new();
    let mut hooks = SeamHooks {
        parts: PaintParts {
            extensions: &mut no_extensions,
            annotations: &[],
            typography,
            caret_visible: false,
            nodes: image.nodes(),
        },
        shaper: scene.shaper,
        blocks,
    };
    paint::run_image(image, opacity, &mut painter, &mut hooks);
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
        let mut painter = SeamPainter::new(surface, self.frame, self.origin, &self.blocks, shaper);
        let mut hooks = SeamHooks {
            parts: PaintParts {
                extensions,
                annotations: &self.annotations,
                typography,
                caret_visible: self.caret_visible,
                nodes: &self.nodes,
            },
            shaper,
            blocks: &self.blocks,
        };
        match piece {
            Piece::Part(part) => paint::run_part(&self.steps, part, &mut painter, &mut hooks),
            #[cfg(feature = "reflow")]
            Piece::Whole if self.motion.is_some() => {
                if let Some(motion) = &self.motion {
                    crate::view::reflow::paint::paint(motion, &mut painter, &mut hooks);
                }
            }
            Piece::Whole | Piece::Backdrop(..) => {
                paint::run(&self.steps, &mut painter, &mut hooks);
            }
        }
        painter.animate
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
