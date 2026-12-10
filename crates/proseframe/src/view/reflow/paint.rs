use std::ops::Range;
use std::rc::Rc;

use crate::view::extension::{Frame, Painter};
use crate::view::inline::ExposedInline;
use crate::view::layout::{BlockLayout, DecorationKind, Rect, RunDecoration};
use crate::view::node::ExposedNode;
use crate::view::paint::{self, Decorations, ExposedBlock, Faded, Hooks, PaintParts, Quad, Step};
use crate::view::shaper::PaintGlyphs;
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

use super::moment::{GlyphDraw, Moment};
use super::motion::{BlockRole, Reflow};

/// A run of glyphs drawn from one shaped line ([`Hooks::paint_glyphs`]).
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    /// The line: an index into [`Reflow::lines`].
    pub line: usize,
    /// Its glyphs: a range of [`ReflowFrame::glyphs`].
    pub glyphs: Range<usize>,
}

/// Steps painted together at one opacity ([`ReflowFrame::passes`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    /// The opacity everything in it is painted at, through a painter that
    /// fades ([`Faded`]) when below 1.
    pub opacity: f32,
    /// What it paints: [`crate::adapter::front_end::paint::Step`]s whose `exposed`
    /// indices name [`ReflowFrame::blocks`].
    pub steps: Vec<Step>,
}

/// One frame of a motion, ready to paint ([`frame`]): the blocks at their
/// places, the steps that draw them, and the glyphs of the text that
/// moves. A front end paints it with [`paint()`], through a painter whose
/// exposed blocks are [`ReflowFrame::blocks`], instead of the frame's own
/// steps.
#[derive(Debug)]
pub struct ReflowFrame {
    /// The motion at this frame, which an extension reads while it
    /// paints ([`crate::extension::Canvas::reflow`]).
    pub moment: Moment,
    /// The motion, whose [`Reflow::lines`] the glyphs are drawn from.
    pub reflow: Rc<Reflow>,
    /// Every block the motion draws, document space: what the steps'
    /// `exposed` indices name, and what a painter hands out as its
    /// exposed blocks while the motion is painted.
    pub blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)>,
    /// What is painted, in order.
    pub passes: Vec<Pass>,
    /// The glyphs of the text that moves in pieces or fades, run by run.
    pub glyphs: Vec<GlyphDraw>,
    /// The glyphs by the shaped line each is drawn from.
    pub runs: Vec<GlyphRun>,
    /// For each of [`ReflowFrame::blocks`], the runs its text is drawn
    /// from instead of its layout's lines (a range of
    /// [`ReflowFrame::runs`]), when it is.
    pub text: Vec<Option<Range<usize>>>,
    /// The height of a view fitted to its content.
    pub height: Option<f32>,
    /// The page's exposed nodes ([`crate::extension::frame::Prepared::nodes`])
    /// where the motion has them now (`frame_with_nodes`): each one's top
    /// moves with its first block that takes room and its bottom with its
    /// last, and it is as opaque as the most opaque of its blocks. What a
    /// [`Step::Node`] in [`ReflowFrame::passes`] indexes, and where a front
    /// end hosts a node's live element while text moves. Empty from
    /// [`frame`].
    pub nodes: Vec<ExposedNode>,
    /// The gaps the presentation opens ([`crate::extension::frame::Prepared::gaps`])
    /// where the motion has them now: each one's top moves with the block
    /// above it and its bottom with the block below, so an indicator drawn
    /// in one rides with the flow. Empty from [`frame`] and
    /// `frame_with_nodes`.
    pub gaps: Vec<(usize, Rect)>,
}

/// The motion at `moment`, as a front end paints it. The caret, the
/// selection and the composition are not drawn while text moves. No node
/// view is painted: `frame_with_nodes` paints them.
pub fn frame(moment: &Moment, theme: &Theme, typography: &Typography) -> ReflowFrame {
    frame_with_nodes(moment, theme, typography, &[])
}

pub(crate) fn frame_with_nodes(
    moment: &Moment,
    theme: &Theme,
    typography: &Typography,
    nodes: &[ExposedNode],
) -> ReflowFrame {
    frame_presented(moment, theme, typography, (nodes, &[]), &|_| 1.0, &|_| 1.0)
}

pub(crate) fn frame_presented(
    moment: &Moment,
    theme: &Theme,
    typography: &Typography,
    (nodes, inline): (&[ExposedNode], &[Rc<ExposedInline>]),
    block_fade: &dyn Fn(usize) -> f32,
    table_fade: &dyn Fn(&crate::model::TableId) -> f32,
) -> ReflowFrame {
    let reflow = moment.reflow().clone();
    let mut at = moment.blocks();
    for block in &mut at {
        block.alpha *= block_fade(block.index);
    }
    let (solid, fading): (Vec<_>, Vec<_>) = at.iter().enumerate().partition(|(_, b)| {
        matches!(b.role, BlockRole::Moves | BlockRole::Pieces) && b.alpha >= 0.999
    });
    let order: Vec<usize> = solid.iter().chain(fading.iter()).map(|(i, _)| *i).collect();
    let blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)> = order
        .iter()
        .map(|&i| (at[i].index, at[i].origin, at[i].layout.clone()))
        .collect();
    let positions: std::collections::HashMap<usize, usize> = blocks
        .iter()
        .enumerate()
        .map(|(e, (index, _, _))| (*index, e))
        .collect();
    let exposed_of = |index: usize| positions.get(&index).copied();
    let in_pieces: Vec<bool> = order
        .iter()
        .map(|&i| at[i].role == BlockRole::Pieces)
        .collect();

    let mut draws = Vec::new();
    moment.glyphs(&mut draws);
    for draw in &mut draws {
        let fade = block_fade(draw.block);
        if fade < 1.0 {
            draw.opacity *= fade;
            draw.color.a *= fade;
        }
    }
    let mut by_block: Vec<Vec<(usize, Range<usize>)>> = vec![Vec::new(); blocks.len()];
    let mut i = 0;
    while i < draws.len() {
        let (block, line) = (draws[i].block, draws[i].line);
        let start = i;
        while i < draws.len() && draws[i].block == block && draws[i].line == line {
            i += 1;
        }
        if let Some(e) = exposed_of(block) {
            by_block[e].push((line, start..i));
        }
    }
    let mut glyphs = Vec::with_capacity(draws.len());
    let mut runs = Vec::new();
    let mut text = Vec::with_capacity(blocks.len());
    for (e, block_runs) in by_block.into_iter().enumerate() {
        let first = runs.len();
        for (line, range) in block_runs {
            let start = glyphs.len();
            glyphs.extend_from_slice(&draws[range]);
            runs.push(GlyphRun {
                line,
                glyphs: start..glyphs.len(),
            });
        }
        let role = at[order[e]].role;
        text.push((role != BlockRole::Moves).then_some(first..runs.len()));
    }

    let exposed: Vec<ExposedBlock<'_>> = blocks
        .iter()
        .map(|(index, origin, layout)| ExposedBlock {
            index: *index,
            origin: *origin,
            layout: layout.as_ref(),
        })
        .collect();

    let mut tables = Vec::new();
    let mut faded_tables = Vec::new();
    for mut table in moment.tables() {
        table.opacity *= table_fade(&table.id);
        let painted = paint::Table {
            frame: table.painting.frame,
            headers: table.painting.headers,
            rules: table.painting.rules,
            resize_handle: None,
        };
        if table.opacity >= 0.999 {
            tables.push(painted);
        } else if table.opacity > 0.0 {
            faded_tables.push(Pass {
                opacity: table.opacity,
                steps: table_steps(&painted, theme, typography),
            });
        }
    }
    let nodes = nodes_at(moment, nodes);
    let (solid_nodes, faded_nodes): (Vec<_>, Vec<_>) = crate::view::frame::painted_nodes(&nodes)
        .into_iter()
        .partition(|&(node, _)| nodes[node].opacity >= 0.999);
    let kept = Decorations {
        tables,
        nodes: solid_nodes,
        ..Decorations::default()
    };
    let inline_at: Vec<Rc<ExposedInline>> = inline
        .iter()
        .filter_map(|node| {
            let e = exposed_of(node.block)?;
            if in_pieces[e] {
                return None;
            }
            let motion = reflow.blocks.iter().find(|m| m.index == node.block)?;
            let now = &blocks[e].1;
            Some(Rc::new(
                node.translated(now.0 - motion.to.0, now.1 - motion.to.1),
            ))
        })
        .collect();
    let inline_of = |e: usize| -> Vec<Rc<ExposedInline>> {
        inline_at
            .iter()
            .filter(|node| node.block == blocks[e].0)
            .cloned()
            .collect()
    };
    let solid_inline: Vec<Rc<ExposedInline>> = (0..solid.len()).flat_map(inline_of).collect();
    let mut solid_steps = paint::steps_with_inline(
        &exposed[..solid.len()],
        &kept,
        &solid_inline,
        theme,
        typography,
    );
    let under: Vec<Step> = match solid_steps.get(1) {
        Some(Step::Node { over: false, .. }) => {
            let end = solid_steps
                .iter()
                .position(|step| matches!(step, Step::EndLayer))
                .map_or(0, |end| end + 1);
            solid_steps.drain(..end).collect()
        }
        _ => Vec::new(),
    };
    solid_steps.retain(|step| !matches!(step, Step::Atom { exposed, .. } if in_pieces[*exposed]));
    let split = solid_steps
        .iter()
        .position(|s| matches!(s, Step::Layer(crate::view::extension::Layer::AboveText)))
        .unwrap_or(solid_steps.len());
    let rest = solid_steps.split_off(split);

    let mut passes: Vec<Pass> = Vec::new();
    let push = |passes: &mut Vec<Pass>, opacity: f32, steps: Vec<Step>| {
        if steps.is_empty() {
            return;
        }
        match passes.last_mut() {
            Some(last) if opacity >= 0.999 && last.opacity >= 0.999 => last.steps.extend(steps),
            _ => passes.push(Pass { opacity, steps }),
        }
    };
    for &(node, frame) in &faded_nodes {
        push(
            &mut passes,
            nodes[node].opacity,
            vec![Step::Node {
                node,
                frame,
                over: false,
            }],
        );
    }
    push(&mut passes, 1.0, under);
    let mut backgrounds = Vec::new();
    let mut rules = Vec::new();
    for d in moment.decorations() {
        let quad = |color: Color| {
            crate::view::paint::rule_step(d.rect, d.radius, d.wave, faded(color, d.opacity))
        };
        match d.kind {
            DecorationKind::Code => backgrounds.push(Step::Quad(Quad::rounded(
                d.rect,
                typography.code_radius,
                faded(theme.code_background, d.opacity),
            ))),
            DecorationKind::Underline | DecorationKind::Strikethrough => {
                rules.push(quad(theme.decoration));
            }
            DecorationKind::LinkUnderline => rules.push(quad(theme.link)),
        }
    }
    push(&mut passes, 1.0, backgrounds);
    for pass in faded_tables {
        push(&mut passes, pass.opacity, pass.steps);
    }
    push(&mut passes, 1.0, solid_steps);
    push(&mut passes, 1.0, rules);
    let mut atoms: Vec<(f32, Step)> = moment
        .atoms()
        .into_iter()
        .filter_map(|atom| {
            Some((
                atom.opacity * block_fade(atom.block),
                Step::Atom {
                    exposed: exposed_of(atom.block)?,
                    offset: atom.offset,
                    bounds: atom.bounds,
                    selected: false,
                },
            ))
        })
        .collect();
    atoms.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (opacity, step) in atoms {
        push(&mut passes, opacity, vec![step]);
    }
    push(&mut passes, 1.0, rest);
    for (k, &i) in order[solid.len()..].iter().enumerate() {
        let block = &at[i];
        if block.alpha <= 0.0 {
            continue;
        }
        let e = solid.len() + k;
        let own = paint::steps_with_inline(
            &exposed[e..=e],
            &Decorations::default(),
            &inline_of(e),
            theme,
            typography,
        );
        let mut steps: Vec<Step> = own
            .into_iter()
            .filter_map(|s| renumbered(s, e))
            .filter(|s| !(in_pieces[e] && matches!(s, Step::Atom { .. })))
            .collect();
        let motion = &reflow.blocks[i];
        steps.extend(rule_steps(&motion.rules, block.origin, theme));
        push(&mut passes, block.alpha, steps);
    }
    for &(node, frame) in &faded_nodes {
        push(
            &mut passes,
            nodes[node].opacity,
            vec![Step::Node {
                node,
                frame,
                over: true,
            }],
        );
    }

    ReflowFrame {
        height: moment.height(),
        moment: moment.clone(),
        reflow,
        blocks,
        passes,
        glyphs,
        runs,
        text,
        nodes,
        gaps: Vec::new(),
    }
}

fn nodes_at(moment: &Moment, nodes: &[ExposedNode]) -> Vec<ExposedNode> {
    let reflow = moment.reflow();
    let at = |index: usize| {
        let motion = reflow.blocks.iter().find(|m| m.index == index)?;
        let now = moment.block(index)?;
        Some((now.origin.1 - motion.to.1, now.alpha))
    };
    nodes
        .iter()
        .map(|node| {
            let mut node = node.clone();
            let (first, last) = node.shown;
            let top = at(first);
            let bottom = if last == first { top } else { at(last) };
            let dy_top = top.or(bottom).map_or(0.0, |(dy, _)| dy);
            let dy_bottom = bottom.or(top).map_or(0.0, |(dy, _)| dy);
            node.translate_y(dy_top, dy_bottom);
            let alphas = (first..=last).filter_map(|index| at(index).map(|(_, alpha)| alpha));
            node.opacity *= alphas
                .fold(None, |most: Option<f32>, alpha| {
                    Some(most.map_or(alpha, |most| most.max(alpha)))
                })
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            node
        })
        .collect()
}

fn faded(color: Color, opacity: f32) -> Color {
    Color {
        a: color.a * opacity.clamp(0.0, 1.0),
        ..color
    }
}

fn table_steps(table: &paint::Table, theme: &Theme, typography: &Typography) -> Vec<Step> {
    let mut out = Vec::new();
    for header in &table.headers {
        out.push(Step::Quad(Quad::fill(
            *header,
            theme.table_header_background,
        )));
    }
    for rule in &table.rules {
        out.push(Step::Quad(Quad::fill(*rule, theme.table_border)));
    }
    out.push(Step::Quad(Quad::bordered(
        table.frame,
        typography.table.border,
        theme.table_border,
    )));
    out
}

fn rule_steps(rules: &[RunDecoration], origin: (f32, f32), theme: &Theme) -> Vec<Step> {
    rules
        .iter()
        .filter_map(|d| {
            let color = match d.kind {
                DecorationKind::Code => return None,
                DecorationKind::Underline | DecorationKind::Strikethrough => theme.decoration,
                DecorationKind::LinkUnderline => theme.link,
            };
            Some(crate::view::paint::rule_step(
                Rect::new(
                    origin.0 + d.rect.x,
                    origin.1 + d.rect.y,
                    d.rect.width,
                    d.rect.height,
                ),
                d.radius,
                d.wave,
                color,
            ))
        })
        .collect()
}

fn renumbered(step: Step, at: usize) -> Option<Step> {
    Some(match step {
        Step::BeginLayer | Step::EndLayer | Step::Layer(_) | Step::Caret(_) | Step::Node { .. } => {
            return None;
        }
        Step::Inline { node, over } => Step::Inline { node, over },
        Step::Quad(q) => Step::Quad(q),
        step @ Step::Polyline { .. } => step,
        Step::BlockRenderer { bounds, .. } => Step::BlockRenderer {
            exposed: at,
            bounds,
        },
        Step::Marker { origin, .. } => Step::Marker {
            exposed: at,
            origin,
        },
        Step::Shadow { origin, shadow, .. } => Step::Shadow {
            exposed: at,
            origin,
            shadow,
        },
        Step::Text { origin, .. } => Step::Text {
            exposed: at,
            origin,
        },
        Step::Atom {
            offset,
            bounds,
            selected,
            ..
        } => Step::Atom {
            exposed: at,
            offset,
            bounds,
            selected,
        },
        Step::Fade { opacity, steps } => Step::Fade {
            opacity,
            steps: steps
                .into_iter()
                .filter_map(|step| renumbered(step, at))
                .collect(),
        },
        Step::Clip { rect, steps } => Step::Clip {
            rect,
            steps: steps
                .into_iter()
                .filter_map(|step| renumbered(step, at))
                .collect(),
        },
        Step::Ellipsis(ellipsis) => Step::Ellipsis(ellipsis),
    })
}

/// Paint one frame of a motion: every pass in order, through `painter`
/// (faded for a pass below full opacity), with the text of every block in
/// pieces or fading drawn glyph by glyph through
/// [`Hooks::paint_glyphs`].
///
/// `painter` must hand out [`ReflowFrame::blocks`] as its exposed blocks
/// ([`Painter::exposed_blocks`]): the steps' indices name those.
pub fn paint(frame: &ReflowFrame, painter: &mut dyn Painter, hooks: &mut dyn Hooks) {
    let mut motion = MotionHooks {
        inner: hooks,
        frame,
    };
    let mut painter = MotionPainter {
        inner: painter,
        moment: &frame.moment,
    };
    for pass in &frame.passes {
        if pass.opacity >= 0.999 {
            paint::run(&pass.steps, &mut painter, &mut motion);
        } else {
            let mut faded = Faded {
                inner: &mut painter,
                alpha: pass.opacity,
            };
            paint::run(&pass.steps, &mut faded, &mut motion);
        }
    }
}

struct MotionPainter<'p> {
    inner: &'p mut dyn Painter,
    moment: &'p Moment,
}

impl Painter for MotionPainter<'_> {
    fn frame(&self) -> &Frame {
        self.inner.frame()
    }

    fn origin(&self) -> (f32, f32) {
        self.inner.origin()
    }

    fn exposed_blocks(&self) -> &[(usize, (f32, f32), Rc<BlockLayout>)] {
        self.inner.exposed_blocks()
    }

    fn request_animation_frame(&mut self) {
        self.inner.request_animation_frame();
    }

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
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
        self.inner
            .fill_bordered_rect(rect, radius, fill, border_width, border);
    }

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        self.inner.measure_label(text, family, size)
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        self.inner.draw_label(rect, text, family, size, color);
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        self.inner.stroke_polyline(points, width, color);
    }

    fn backend(&mut self) -> &mut dyn std::any::Any {
        self.inner.backend()
    }

    fn surface(&mut self) -> Option<&mut dyn crate::view::seam::Surface> {
        self.inner.surface()
    }

    fn opacity(&self) -> f32 {
        self.inner.opacity()
    }

    fn reflow(&self) -> Option<&Moment> {
        Some(self.moment)
    }
}

struct MotionHooks<'a> {
    inner: &'a mut dyn Hooks,
    frame: &'a ReflowFrame,
}

impl Hooks for MotionHooks<'_> {
    /// The front end's layer, its body still painted as the motion is: a
    /// layer may hand the body a painter of its own (GPUI's does), which
    /// knows nothing of the motion, so the body gets it wrapped to answer
    /// the moment ([`Painter::reflow`]), and these hooks around the front
    /// end's. An extension painting in a layer reads
    /// [`crate::extension::Canvas::reflow`] as one painting outside does.
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) {
        let frame = self.frame;
        self.inner.layer(painter, &mut |painter, hooks| {
            let mut painter = MotionPainter {
                inner: painter,
                moment: &frame.moment,
            };
            let mut hooks = MotionHooks {
                inner: hooks,
                frame,
            };
            body(&mut painter, &mut hooks);
        });
    }

    fn parts(&mut self) -> PaintParts<'_> {
        self.inner.parts()
    }

    fn marker(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter) {
        self.inner.marker(exposed, origin, painter);
    }

    fn text(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter) {
        let Some(Some(runs)) = self.frame.text.get(exposed) else {
            self.inner.text(exposed, origin, painter);
            return;
        };
        for run in &self.frame.runs[runs.clone()] {
            let Some(line) = self.frame.reflow.lines.get(run.line) else {
                continue;
            };
            self.inner
                .paint_glyphs(line, &self.frame.glyphs[run.glyphs.clone()], painter);
        }
    }

    fn text_shadow(
        &mut self,
        exposed: usize,
        origin: (f32, f32),
        shadow: &crate::view::paint::TextShadow,
        painter: &mut dyn Painter,
    ) {
        if !matches!(self.frame.text.get(exposed), Some(Some(_))) {
            self.inner.text_shadow(exposed, origin, shadow, painter);
        }
    }

    fn block_renderer(&mut self, exposed: usize, bounds: Rect, painter: &mut dyn Painter) {
        self.inner.block_renderer(exposed, bounds, painter);
    }

    fn atom(
        &mut self,
        exposed: usize,
        offset: usize,
        bounds: Rect,
        selected: bool,
        painter: &mut dyn Painter,
    ) {
        self.inner.atom(exposed, offset, bounds, selected, painter);
    }

    fn chip(
        &mut self,
        atom: &crate::view::extension::AtomInfo<'_>,
        bounds: Rect,
        painter: &mut dyn Painter,
    ) {
        self.inner.chip(atom, bounds, painter);
    }

    fn paint_glyphs(
        &mut self,
        line: &PaintGlyphs,
        glyphs: &[GlyphDraw],
        painter: &mut dyn Painter,
    ) {
        self.inner.paint_glyphs(line, glyphs, painter);
    }
}
