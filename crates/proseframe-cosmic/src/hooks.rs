use proseframe::adapter::front_end::paint;
use proseframe::adapter::front_end::paint::{Hooks, PaintParts};
use proseframe::adapter::front_end::shaper::{DrawnBullet, MarkerInk};
use proseframe::extension::shaper::Shaper;
use proseframe::extension::{AtomInfo, Painter};
use proseframe::view::Rect;
use proseframe::view::theme::Theme;

use crate::painter::{Placement, SkiaPainter};
use crate::shaper::CosmicLine;

pub struct SkiaHooks<'a> {
    pub theme: Theme,
    pub parts: PaintParts<'a>,
}

impl Hooks for SkiaHooks<'_> {
    fn layer(
        &mut self,
        painter: &mut dyn Painter,
        body: &mut dyn FnMut(&mut dyn Painter, &mut dyn Hooks),
    ) {
        body(painter, self);
    }

    fn parts(&mut self) -> PaintParts<'_> {
        self.parts.reborrow()
    }

    fn marker(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter) {
        let layout = painter.exposed_blocks()[exposed].2.clone();
        if let Some(bullet) = layout
            .marker
            .as_ref()
            .and_then(|marker| marker.shaped.line.as_ref())
            .and_then(MarkerInk::downcast::<DrawnBullet>)
        {
            let q = bullet
                .in_color(self.theme.muted)
                .quad(origin, layout.style.line_height);
            painter.fill_bordered_rect(q.rect, q.radius, q.fill, q.border_width, q.border);
            return;
        }
        let Some(line) = layout
            .marker
            .as_ref()
            .and_then(|marker| marker.shaped.line.as_ref())
            .and_then(MarkerInk::downcast::<CosmicLine>)
        else {
            return;
        };
        let Some(row) = line.rows.first() else {
            return;
        };
        let line_height = layout.style.line_height;
        let box_top = (line_height - row.ascent - row.descent) / 2.0;
        let placement = Placement {
            left: origin.0,
            top: origin.1,
            line_height,
            glyph_box_top: box_top,
            ascent: row.ascent,
        };
        let muted = self.theme.muted;
        SkiaPainter::of(painter).draw_line(line, placement, muted);
    }

    fn text(&mut self, exposed: usize, origin: (f32, f32), painter: &mut dyn Painter) {
        let layout = painter.exposed_blocks()[exposed].2.clone();
        let skia = SkiaPainter::of(painter);
        let (box_top, ascent) = (layout.glyph_box_top(), layout.ascent);
        for line in &layout.paint {
            let Some(cosmic) = line.line.downcast::<CosmicLine>() else {
                continue;
            };
            skia.draw_line(
                cosmic,
                Placement {
                    left: origin.0 + layout.line_left(line),
                    top: origin.1 + layout.row_top(line.row),
                    line_height: layout.style.line_height,
                    glyph_box_top: box_top,
                    ascent,
                },
                self.theme.text,
            );
        }
    }

    fn text_shadow(
        &mut self,
        exposed: usize,
        origin: (f32, f32),
        shadow: &paint::TextShadow,
        painter: &mut dyn Painter,
    ) {
        let layout = painter.exposed_blocks()[exposed].2.clone();
        let opacity = painter.opacity();
        let skia = SkiaPainter::of(painter);
        let (box_top, ascent) = (layout.glyph_box_top(), layout.ascent);
        for line in &layout.paint {
            let Some(cosmic) = line.line.downcast::<CosmicLine>() else {
                continue;
            };
            let placement = Placement {
                left: origin.0 + layout.line_left(line),
                top: origin.1 + layout.row_top(line.row),
                line_height: layout.style.line_height,
                glyph_box_top: box_top,
                ascent,
            };
            skia.draw_shadow(
                cosmic,
                (placement, line.start_byte, &layout.atom_bytes),
                shadow,
                opacity,
            );
        }
    }

    fn chip(&mut self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let chip = paint::chip(
            bounds,
            atom.style,
            atom.selected,
            &self.theme,
            self.parts.typography,
        );
        let fill = if chip.blend_with_selection {
            paint::over(self.theme.selection, chip.fill)
        } else {
            chip.fill
        };
        let skia = SkiaPainter::of(painter);
        skia.quad(
            chip.rect,
            chip.radius,
            fill,
            0.0,
            proseframe::view::theme::Color::TRANSPARENT,
        );
        if atom.text.is_empty() {
            return;
        }
        let shaper = skia.shaper();
        let label = shaper.shape_label(
            atom.text,
            Some(&self.parts.typography.family),
            chip.font_size,
            chip.ink,
        );
        let Some(line) = label
            .line
            .as_ref()
            .and_then(MarkerInk::downcast::<CosmicLine>)
        else {
            return;
        };
        let Some(row) = line.rows.first() else {
            return;
        };
        let (width, ascent, descent) = (row.width, row.ascent, row.descent);
        let (x, y) = paint::chip_label_origin(bounds, width, atom.style.line_height);
        let box_top = (atom.style.line_height - ascent - descent) / 2.0;
        let placement = Placement {
            left: x,
            top: y,
            line_height: atom.style.line_height,
            glyph_box_top: box_top,
            ascent,
        };
        skia.clipped(chip.rect, |skia| {
            skia.draw_line(line, placement, chip.ink);
        });
    }
}
