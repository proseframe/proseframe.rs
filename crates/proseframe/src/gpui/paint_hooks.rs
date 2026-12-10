use std::rc::Rc;

use gpui::{App, Bounds, Pixels, TextAlign, Window, point, px, size};

use crate::gpui::compat::{content_mask, paint_line, text_run};

use crate::view::extension::{AtomInfo, Painter};
use crate::view::layout::{BlockLayout, Rect};
use crate::view::paint::{self, Ellipsis, Faded, Hooks, PaintParts};
#[cfg(feature = "reflow")]
use crate::view::reflow::GlyphDraw;
#[cfg(feature = "reflow")]
use crate::view::shaper::PaintGlyphs;
use crate::view::theme::Theme;
use crate::view::typography::Typography;

use crate::gpui::convert::{color as to_color, hsla};
use crate::gpui::painter::{GpuiPainter, to_quad, to_scaled_rect};
use crate::gpui::shaper::GpuiLine;
use crate::view::bullet::DrawnBullet;
use crate::view::shaper::MarkerInk;

type Exposed = (usize, (f32, f32), Rc<BlockLayout>);

pub(crate) struct ElementHooks<'a> {
    /// The frame as an extension sees it.
    pub frame: crate::view::extension::Frame,
    /// Window coordinates of document `(0, 0)`.
    pub origin: (f32, f32),
    /// The element's bounds, which is every layer's bounds.
    pub bounds: Bounds<Pixels>,
    /// The exposed blocks, in **document space**, indexed by the
    /// `exposed` of each step.
    pub blocks: &'a [Exposed],
    /// The colors in effect.
    pub theme: Theme,
    /// The extensions (moved out of the view for the paint), this
    /// frame's annotations, the typography and whether the caret is
    /// drawn.
    pub parts: PaintParts<'a>,
    /// Set when any extension asked for another frame.
    pub animate: bool,
}

impl Hooks for ElementHooks<'_> {
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) {
        let (frame, origin, bounds, blocks) = (self.frame, self.origin, self.bounds, self.blocks);
        let mut animate = false;
        {
            let (window, cx) = GpuiPainter::from(painter).window_and_app();
            crate::gpui::compat::paint_layer(window, bounds, |window| {
                let mut painter = GpuiPainter::new(window, cx, frame, origin, blocks);
                body(&mut painter, self);
                animate |= painter.wants_animation();
            });
        }
        self.animate |= animate;
    }

    fn parts(&mut self) -> PaintParts<'_> {
        self.parts.reborrow()
    }

    /// A content mask over `rect`, inside the one in effect: a line
    /// clamp's parts. The body draws through a painter made inside it, at
    /// the opacity and scale of the one this was called with.
    fn clip(
        &mut self,
        rect: Rect,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) -> bool {
        let (frame, origin, blocks) = (self.frame, self.origin, self.blocks);
        let opacity = painter.opacity();
        let target = GpuiPainter::from(painter);
        let scale = target.scale();
        let (window, cx) = target.window_and_app();
        let mask = Bounds::new(
            point(px(origin.0 + rect.x * scale), px(origin.1 + rect.y * scale)),
            size(px(rect.width * scale), px(rect.height * scale)),
        );
        let mut animate = false;
        window.with_content_mask(Some(content_mask(mask)), |window| {
            let mut painter = GpuiPainter::new(window, cx, frame, origin, blocks).scaled(scale);
            if opacity < 1.0 {
                let mut faded = Faded {
                    inner: &mut painter,
                    alpha: opacity,
                };
                body(&mut faded, self);
            } else {
                body(&mut painter, self);
            }
            animate |= painter.wants_animation();
        });
        self.animate |= animate;
        true
    }

    /// The ellipsis shaped as a list marker is (the reading family's
    /// regular face, through the host's font builder), on the row's
    /// baseline.
    fn ellipsis(&mut self, ellipsis: &Ellipsis, painter: &mut dyn Painter) {
        let origin = self.origin;
        let typography = self.parts.typography.clone();
        let opacity = painter.opacity();
        let scale = GpuiPainter::from(&mut *painter).scale();
        let (window, cx) = GpuiPainter::from(painter).window_and_app();
        let label = {
            let shaper = crate::gpui::shaper::GpuiShaper {
                window: &*window,
                typography,
            };
            crate::view::shaper::Shaper::shape_label(
                &shaper,
                crate::view::fit::ELLIPSIS,
                None,
                ellipsis.font_size,
                ellipsis.color,
            )
        };
        let Some(line) = label
            .line
            .as_ref()
            .and_then(MarkerInk::downcast::<gpui::ShapedLine>)
        else {
            return;
        };
        let (x, y) = ellipsis.origin;
        if opacity < 1.0 || scale != 1.0 {
            let at = point(px(origin.0 + x * scale), px(origin.1 + y * scale));
            let ink = hsla(ellipsis.color).opacity(opacity);
            paint_line_glyphs(
                line,
                at,
                px(ellipsis.line_height * scale),
                ink,
                scale,
                window,
            );
            return;
        }
        let at = point(px(origin.0 + x), px(origin.1 + y));
        paint_line(line, at, px(ellipsis.line_height), window, cx);
    }

    fn marker(&mut self, exposed: usize, at: (f32, f32), painter: &mut dyn Painter) {
        let blocks = self.blocks;
        let origin = self.origin;
        let layout = &blocks[exposed].2;
        if let Some(bullet) = layout
            .marker
            .as_ref()
            .and_then(|marker| marker.shaped.line.as_ref())
            .and_then(MarkerInk::downcast::<DrawnBullet>)
        {
            let opacity = painter.opacity();
            let scale = GpuiPainter::from(&mut *painter).scale();
            let mut q = bullet
                .in_color(self.theme.muted)
                .quad(at, layout.style.line_height);
            q.fill.a *= opacity;
            q.border.a *= opacity;
            let bounds = to_scaled_rect(q.rect, origin, scale);
            let (window, _) = GpuiPainter::from(painter).window_and_app();
            window.paint_quad(to_quad(
                &paint::Quad {
                    rect: Rect::new(0.0, 0.0, q.rect.width * scale, q.rect.height * scale),
                    radius: q.radius * scale,
                    border_width: q.border_width * scale,
                    ..q
                },
                (bounds.origin.x.into(), bounds.origin.y.into()),
            ));
            return;
        }
        let Some(line) = layout
            .marker
            .as_ref()
            .and_then(|marker| marker.shaped.line.as_ref())
            .and_then(MarkerInk::downcast::<gpui::ShapedLine>)
        else {
            return;
        };
        let line_height = layout.style.line_height;
        let opacity = painter.opacity();
        let scale = GpuiPainter::from(&mut *painter).scale();
        let (window, cx) = GpuiPainter::from(painter).window_and_app();
        if opacity < 1.0 || scale != 1.0 {
            let at = point(px(origin.0 + at.0 * scale), px(origin.1 + at.1 * scale));
            let ink = hsla(self.theme.muted).opacity(opacity);
            paint_line_glyphs(line, at, px(line_height * scale), ink, scale, window);
            return;
        }
        let at = point(px(at.0 + origin.0), px(at.1 + origin.1));
        paint_line(line, at, px(line_height), window, cx);
    }

    fn text(&mut self, exposed: usize, at: (f32, f32), painter: &mut dyn Painter) {
        let blocks = self.blocks;
        let origin = self.origin;
        let layout = &blocks[exposed].2;
        let opacity = painter.opacity();
        let scale = GpuiPainter::from(&mut *painter).scale();
        let (window, cx) = GpuiPainter::from(painter).window_and_app();
        if opacity < 1.0 || scale != 1.0 {
            let block = (at.0 - layout.text_x, at.1 - layout.text_y);
            paint_block_glyphs(
                layout,
                (origin, block, scale),
                (self.theme, opacity),
                window,
            );
            return;
        }
        paint_block_text((at.0 + origin.0, at.1 + origin.1), layout, window, cx);
    }

    fn text_shadow(
        &mut self,
        exposed: usize,
        at: (f32, f32),
        shadow: &paint::TextShadow,
        painter: &mut dyn Painter,
    ) {
        let layout = &self.blocks[exposed].2;
        let opacity = painter.opacity();
        let scale = GpuiPainter::from(&mut *painter).scale();
        let window = GpuiPainter::from(painter).window();
        let block = (at.0 - layout.text_x, at.1 - layout.text_y);
        paint_block_shadow(
            layout,
            (self.origin, block, scale),
            (shadow, opacity),
            window,
        );
    }

    /// GPUI's own chip: the label is clipped to the box with a content
    /// mask and the selection is blended in GPUI's color space, neither
    /// of which the neutral default can do.
    fn chip(&mut self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let (theme, typography, origin) = (self.theme, self.parts.typography, self.origin);
        let opacity = painter.opacity();
        let scale = GpuiPainter::from(&mut *painter).scale();
        let (window, cx) = GpuiPainter::from(painter).window_and_app();
        paint_atom_chip(
            atom,
            bounds,
            (origin, scale),
            (theme, opacity),
            typography,
            window,
            cx,
        );
    }

    /// The text of a block while it moves after a change of what is
    /// hidden: each glyph painted on its own from the font and glyph ids
    /// GPUI shaped (the line itself is not needed), translated and faded,
    /// never shaped again.
    #[cfg(feature = "reflow")]
    fn paint_glyphs(
        &mut self,
        _line: &PaintGlyphs,
        glyphs: &[GlyphDraw],
        painter: &mut dyn Painter,
    ) {
        let origin = self.origin;
        let window = GpuiPainter::from(painter).window();
        paint_glyphs(glyphs, origin, window);
    }
}

fn paint_atom_chip(
    atom: &AtomInfo<'_>,
    bounds: Rect,
    (origin, scale): ((f32, f32), f32),
    (theme, opacity): (Theme, f32),
    typography: &Typography,
    window: &mut Window,
    cx: &mut App,
) {
    let mut chip = paint::chip(bounds, atom.style, atom.selected, &theme, typography);
    chip.fill.a *= opacity;
    chip.ink.a *= opacity;
    let background = if chip.blend_with_selection {
        to_color(gpui::Rgba::from(
            hsla(chip.fill).blend(hsla(theme.selection)),
        ))
    } else {
        chip.fill
    };
    let chip_bounds = to_scaled_rect(chip.rect, origin, scale);
    window.paint_quad(to_quad(
        &paint::Quad::rounded(
            Rect::new(0.0, 0.0, chip.rect.width * scale, chip.rect.height * scale),
            chip.radius * scale,
            background,
        ),
        (chip_bounds.origin.x.into(), chip_bounds.origin.y.into()),
    ));
    if atom.text.is_empty() {
        return;
    }
    let run = text_run(
        atom.text.len(),
        gpui::font(typography.family.clone()),
        hsla(chip.ink),
    );
    let line = window.text_system().shape_line(
        gpui::SharedString::from(atom.text.to_owned()),
        px(chip.font_size * scale),
        &[run],
        None,
    );
    let (x, y) = paint::chip_label_origin(
        bounds,
        f32::from(line.width) / scale,
        atom.style.line_height,
    );
    window.with_content_mask(Some(content_mask(chip_bounds)), |window| {
        paint_line(
            &line,
            point(px(origin.0 + x * scale), px(origin.1 + y * scale)),
            px(atom.style.line_height * scale),
            window,
            cx,
        );
    });
}

pub(crate) fn paint_block_text(
    origin: (f32, f32),
    layout: &BlockLayout,
    window: &mut Window,
    cx: &mut App,
) {
    for paint_line in &layout.paint {
        let Some(line) = paint_line.line.downcast::<GpuiLine>() else {
            continue;
        };
        let line = line.line();
        let y = origin.1 + layout.row_top(paint_line.row);
        let _ = line.paint(
            point(px(origin.0 + layout.line_left(paint_line)), px(y)),
            px(layout.style.line_height),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(feature = "reflow")]
pub(crate) fn paint_glyphs(glyphs: &[GlyphDraw], origin: (f32, f32), window: &mut Window) {
    for g in glyphs {
        if g.opacity <= 0.0 {
            continue;
        }
        let at = point(px(g.x + origin.0), px(g.y + origin.1));
        let font = gpui::FontId(g.font.0);
        let glyph = crate::gpui::compat::glyph_from_number(g.glyph.0);
        if g.is_emoji {
            if g.opacity >= 0.5 {
                let _ = window.paint_emoji(at, font, glyph, px(g.font_size));
            }
        } else {
            let _ = window.paint_glyph(at, font, glyph, px(g.font_size), hsla(g.color));
        }
    }
}

pub(crate) fn paint_block_glyphs(
    layout: &BlockLayout,
    (origin, block, scale): ((f32, f32), (f32, f32), f32),
    (theme, opacity): (Theme, f32),
    window: &mut Window,
) {
    if opacity <= 0.0 {
        return;
    }
    for row in 0..layout.rows() {
        for g in crate::view::glyphs::row_glyphs_at(layout, block.0, block.1, row) {
            let at = point(px(origin.0 + g.x * scale), px(origin.1 + g.y * scale));
            let font = gpui::FontId(g.font.0);
            let glyph = crate::gpui::compat::glyph_from_number(g.glyph.0);
            let size = px(g.font_size * scale);
            if g.is_emoji {
                if opacity >= 0.5 {
                    let _ = window.paint_emoji(at, font, glyph, size);
                }
                continue;
            }
            let mut ink = ink_at(layout, g.byte_index, &theme);
            ink.a *= opacity;
            let _ = window.paint_glyph(at, font, glyph, size, hsla(ink));
        }
    }
}

pub(crate) fn paint_block_shadow(
    layout: &BlockLayout,
    (origin, block, scale): ((f32, f32), (f32, f32), f32),
    (shadow, opacity): (&crate::view::paint::TextShadow, f32),
    window: &mut Window,
) {
    if opacity <= 0.0 {
        return;
    }
    let copies = shadow.copies();
    for row in 0..layout.rows() {
        for g in crate::view::glyphs::row_glyphs_at(layout, block.0, block.1, row) {
            if g.is_emoji || !shadow.bytes.contains(&g.byte_index) {
                continue;
            }
            let font = gpui::FontId(g.font.0);
            let glyph = crate::gpui::compat::glyph_from_number(g.glyph.0);
            let size = px(g.font_size * scale);
            for ((dx, dy), color) in &copies {
                let at = point(
                    px(origin.0 + (g.x + dx) * scale),
                    px(origin.1 + (g.y + dy) * scale),
                );
                let mut ink = *color;
                ink.a *= opacity;
                let _ = window.paint_glyph(at, font, glyph, size, hsla(ink));
            }
        }
    }
}

fn ink_at(
    layout: &crate::view::layout::BlockLayout,
    byte: usize,
    theme: &crate::view::theme::Theme,
) -> crate::view::theme::Color {
    let mut end = 0;
    let mut found = layout.runs.last();
    for run in &layout.runs {
        end += run.len;
        if byte < end {
            found = Some(run);
            break;
        }
    }
    match found {
        Some(run) => run.ink(run.code || layout.style.mono, theme.text, theme.marks()),
        None => theme.text,
    }
}

pub(crate) fn paint_line_glyphs(
    line: &gpui::ShapedLine,
    origin: gpui::Point<Pixels>,
    line_height: Pixels,
    color: gpui::Hsla,
    scale: f32,
    window: &mut Window,
) {
    let padding_top = (line_height - (line.ascent + line.descent) * scale) / 2.0;
    let baseline = origin.y + padding_top + line.ascent * scale;
    for run in &line.runs {
        let size = crate::gpui::compat::run_size(run).unwrap_or(line.font_size) * scale;
        for glyph in &run.glyphs {
            let at = point(origin.x + glyph.position.x * scale, baseline);
            let _ = if glyph.is_emoji {
                window.paint_emoji(at, run.font_id, glyph.id, size)
            } else {
                window.paint_glyph(at, run.font_id, glyph.id, size, color)
            };
        }
    }
}
