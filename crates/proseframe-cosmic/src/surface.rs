use std::any::Any;
use std::rc::Rc;

use cosmic_text::{CacheKey, SwashContent, SwashImage};
use proseframe::adapter::front_end::paint::TextShadow;
use proseframe::adapter::front_end::shaper::{DrawnBullet, MarkerInk};
use proseframe::adapter::front_end::{BlockText, GlyphPlace, Glyphs, Label, PartKey, Surface};
use proseframe::extension::{MITER_LIMIT, polyline_is_drawable};
use proseframe::view::Rect;
use proseframe::view::theme::{Color, Theme};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, PremultipliedColorU8,
    Rect as SkRect, Stroke, Transform,
};

use crate::shaper::{CosmicLine, CosmicShaper};

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub left: f32,
    pub top: f32,
    pub line_height: f32,
    pub glyph_box_top: f32,
    pub ascent: f32,
}

type Clip = (i32, i32, i32, i32);

pub struct SkiaSurface {
    pixmap: Pixmap,
    scale: f32,
    theme: Theme,
    shaper: Rc<CosmicShaper>,
    swash: cosmic_text::SwashCache,
    clip: Option<Clip>,
    opacity: f32,
}

impl SkiaSurface {
    pub fn new(
        size: (f32, f32),
        scale: f32,
        theme: Theme,
        shaper: Rc<CosmicShaper>,
    ) -> SkiaSurface {
        let width = (size.0 * scale).round().max(1.0) as u32;
        let height = (size.1 * scale).round().max(1.0) as u32;
        let mut pixmap = Pixmap::new(width, height).expect("a page has a positive size");
        pixmap.fill(sk_color(theme.background));
        SkiaSurface {
            pixmap,
            scale,
            theme,
            shaper,
            swash: cosmic_text::SwashCache::new(),
            clip: None,
            opacity: 1.0,
        }
    }

    pub fn finish(self) -> Pixmap {
        self.pixmap
    }

    fn path(r: Rect, radius: f32) -> Option<tiny_skia::Path> {
        let (x, y) = (r.x, r.y);
        let (w, h) = (r.width, r.height);
        if !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
            return None;
        }
        let radius = radius.min(w / 2.0).min(h / 2.0).max(0.0);
        let mut b = PathBuilder::new();
        if radius <= 0.0 {
            b.push_rect(SkRect::from_xywh(x, y, w, h)?);
            return b.finish();
        }
        let k = radius * 0.552_285;
        b.move_to(x + radius, y);
        b.line_to(x + w - radius, y);
        b.cubic_to(
            x + w - radius + k,
            y,
            x + w,
            y + radius - k,
            x + w,
            y + radius,
        );
        b.line_to(x + w, y + h - radius);
        b.cubic_to(
            x + w,
            y + h - radius + k,
            x + w - radius + k,
            y + h,
            x + w - radius,
            y + h,
        );
        b.line_to(x + radius, y + h);
        b.cubic_to(
            x + radius - k,
            y + h,
            x,
            y + h - radius + k,
            x,
            y + h - radius,
        );
        b.line_to(x, y + radius);
        b.cubic_to(x, y + radius - k, x + radius - k, y, x + radius, y);
        b.close();
        b.finish()
    }

    fn mask(&self) -> Result<Option<Mask>, ()> {
        let Some((x0, y0, x1, y1)) = self.clip else {
            return Ok(None);
        };
        let rect = SkRect::from_ltrb(x0 as f32, y0 as f32, x1 as f32, y1 as f32).ok_or(())?;
        let mut mask = Mask::new(self.pixmap.width(), self.pixmap.height()).ok_or(())?;
        mask.fill_path(
            &PathBuilder::from_rect(rect),
            FillRule::Winding,
            false,
            Transform::identity(),
        );
        Ok(Some(mask))
    }

    fn quad(&mut self, rect: Rect, radius: f32, fill: Color, border_width: f32, border: Color) {
        let Ok(mask) = self.mask() else {
            return;
        };
        let transform = Transform::from_scale(self.scale, self.scale);
        if fill.a > 0.0
            && let Some(path) = Self::path(rect, radius)
        {
            let mut paint = Paint::default();
            paint.set_color(sk_color(fill));
            paint.anti_alias = true;
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, transform, mask.as_ref());
        }
        if border_width > 0.0 && border.a > 0.0 {
            let inset = border_width / 2.0;
            let inner = Rect::new(
                rect.x + inset,
                rect.y + inset,
                (rect.width - border_width).max(0.0),
                (rect.height - border_width).max(0.0),
            );
            if let Some(path) = Self::path(inner, (radius - inset).max(0.0)) {
                let mut paint = Paint::default();
                paint.set_color(sk_color(border));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: border_width,
                    ..Stroke::default()
                };
                self.pixmap
                    .stroke_path(&path, &paint, &stroke, transform, mask.as_ref());
            }
        }
    }

    fn draw_line(&mut self, line: &CosmicLine, at: Placement, fallback: Color, opacity: f32) {
        for (r, row) in line.rows.iter().enumerate() {
            let baseline = at.top + r as f32 * at.line_height + at.glyph_box_top + at.ascent;
            for (i, glyph) in row.glyphs.iter().enumerate() {
                let mut color = row
                    .colors
                    .get(i)
                    .copied()
                    .map(view_color)
                    .unwrap_or(fallback);
                color.a *= opacity;
                self.glyph(glyph, at.left, baseline, color);
            }
        }
    }

    fn text(&mut self, text: &BlockText<'_>) {
        let (ink, opacity) = (self.theme.text, self.opacity);
        for (line, at) in text.lines() {
            let (Some(cosmic), Some((glyph_box_top, ascent))) =
                (line.downcast::<CosmicLine>(), at.baseline)
            else {
                continue;
            };
            self.draw_line(cosmic, placed(at, glyph_box_top, ascent), ink, opacity);
        }
    }

    fn shadow(&mut self, text: &BlockText<'_>, shadow: &TextShadow) {
        let layout = text.layout();
        let copies = shadow.copies();
        for ((line, at), paint) in text.lines().zip(&layout.paint) {
            let (Some(cosmic), Some((glyph_box_top, ascent))) =
                (line.downcast::<CosmicLine>(), at.baseline)
            else {
                continue;
            };
            let at = placed(at, glyph_box_top, ascent);
            for (r, row) in cosmic.rows.iter().enumerate() {
                let baseline = at.top + r as f32 * at.line_height + at.glyph_box_top + at.ascent;
                for glyph in &row.glyphs {
                    if !layout
                        .atom_bytes
                        .real_byte(glyph.start + paint.start_byte)
                        .is_some_and(|byte| shadow.bytes.contains(&byte))
                    {
                        continue;
                    }
                    for ((dx, dy), color) in &copies {
                        let mut ink = *color;
                        ink.a *= self.opacity;
                        self.glyph(glyph, at.left + dx, baseline + dy, ink);
                    }
                }
            }
        }
    }

    fn marker(&mut self, ink: Option<&MarkerInk>, at: GlyphPlace) {
        let muted = self.theme.muted;
        if let Some(bullet) = ink.and_then(MarkerInk::downcast::<DrawnBullet>) {
            let q = bullet
                .in_color(faded(muted, self.opacity))
                .quad((at.left, at.top), at.line_height);
            self.quad(q.rect, q.radius, q.fill, q.border_width, q.border);
            return;
        }
        let Some(line) = ink.and_then(MarkerInk::downcast::<CosmicLine>) else {
            return;
        };
        let Some(row) = line.rows.first() else {
            return;
        };
        let box_top = (at.line_height - row.ascent - row.descent) / 2.0;
        let placement = placed(at, box_top, row.ascent);
        self.draw_line(line, placement, muted, self.opacity);
    }

    fn label(&mut self, label: &Label<'_>) {
        let Some(line) = label.ink.and_then(MarkerInk::downcast::<CosmicLine>) else {
            return;
        };
        let Some(row) = line.rows.first() else {
            return;
        };
        let (width, ascent, descent) = (row.width, row.ascent, row.descent);
        let rect = label.bounds;
        let placement = Placement {
            left: rect.x + (rect.width - width).max(0.0) / 2.0,
            top: rect.y + (rect.height - (ascent + descent)) / 2.0,
            line_height: ascent + descent,
            glyph_box_top: 0.0,
            ascent,
        };
        if label.clip {
            self.clipped(rect, |surface| {
                surface.draw_line(line, placement, label.color, 1.0);
            });
        } else {
            self.draw_line(line, placement, label.color, 1.0);
        }
    }

    fn clipped(&mut self, rect: Rect, body: impl FnOnce(&mut SkiaSurface)) {
        let previous = self.clip;
        let x0 = (rect.x * self.scale).floor() as i32;
        let y0 = (rect.y * self.scale).floor() as i32;
        let x1 = (rect.right() * self.scale).ceil() as i32;
        let y1 = (rect.bottom() * self.scale).ceil() as i32;
        self.clip = Some(match previous {
            Some((px0, py0, px1, py1)) => (x0.max(px0), y0.max(py0), x1.min(px1), y1.min(py1)),
            None => (x0, y0, x1, y1),
        });
        body(self);
        self.clip = previous;
    }

    fn glyph(&mut self, glyph: &cosmic_text::LayoutGlyph, left: f32, baseline: f32, color: Color) {
        let physical = glyph.physical((left * self.scale, baseline * self.scale), self.scale);
        self.blit(physical.cache_key, physical.x, physical.y, color);
    }

    fn blit(&mut self, key: CacheKey, x: i32, y: i32, color: Color) {
        let mut fonts = self.shaper.font_system().borrow_mut();
        let Some(image) = self.swash.get_image(&mut fonts, key) else {
            return;
        };
        blit_image(&mut self.pixmap, image, x, y, color, self.clip);
    }
}

impl Surface for SkiaSurface {
    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.quad(rect, radius, color, 0.0, Color::TRANSPARENT);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        self.quad(rect, radius, fill, border_width, border);
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        if !polyline_is_drawable(points, width, color) {
            return;
        }
        let Ok(mask) = self.mask() else {
            return;
        };
        let mut builder = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                builder.move_to(x, y);
            } else {
                builder.line_to(x, y);
            }
        }
        let Some(path) = builder.finish() else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(sk_color(color));
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: MITER_LIMIT,
            ..Stroke::default()
        };
        self.pixmap.stroke_path(
            &path,
            &paint,
            &stroke,
            Transform::from_scale(self.scale, self.scale),
            mask.as_ref(),
        );
    }

    fn draw_glyphs(&mut self, glyphs: Glyphs<'_>) {
        match glyphs {
            Glyphs::Text(text) => self.text(&text),
            Glyphs::Shadow { text, shadow } => self.shadow(&text, shadow),
            Glyphs::Marker { ink, at, .. } => self.marker(ink, at),
            Glyphs::Label(label) => self.label(&label),
            _ => {}
        }
    }

    fn clip(&mut self, rect: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
        self.clipped(rect, |surface| paint(surface));
    }

    fn part(&mut self, _: PartKey, paint: &mut dyn FnMut(&mut dyn Surface)) {
        paint(self);
    }

    fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    fn native(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

fn placed(at: GlyphPlace, glyph_box_top: f32, ascent: f32) -> Placement {
    Placement {
        left: at.left,
        top: at.top,
        line_height: at.line_height,
        glyph_box_top,
        ascent,
    }
}

fn faded(color: Color, opacity: f32) -> Color {
    Color {
        a: color.a * opacity,
        ..color
    }
}

pub fn sk_color(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
        c.a.clamp(0.0, 1.0),
    )
    .unwrap_or(tiny_skia::Color::TRANSPARENT)
}

pub fn view_color(c: cosmic_text::Color) -> Color {
    Color {
        r: f32::from(c.r()) / 255.0,
        g: f32::from(c.g()) / 255.0,
        b: f32::from(c.b()) / 255.0,
        a: f32::from(c.a()) / 255.0,
    }
}

fn blit_image(
    pixmap: &mut Pixmap,
    image: &SwashImage,
    x: i32,
    y: i32,
    color: Color,
    clip: Option<(i32, i32, i32, i32)>,
) {
    let left = x + image.placement.left;
    let top = y - image.placement.top;
    let (w, h) = (image.placement.width as i32, image.placement.height as i32);
    let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
    let stride = match image.content {
        SwashContent::Mask => 1,
        SwashContent::Color => 4,
        SwashContent::SubpixelMask => return,
    };
    let pixels = pixmap.pixels_mut();
    for row in 0..h {
        let py = top + row;
        if py < 0 || py >= ph {
            continue;
        }
        for col in 0..w {
            let px = left + col;
            if px < 0 || px >= pw {
                continue;
            }
            if let Some((cx0, cy0, cx1, cy1)) = clip
                && (px < cx0 || px >= cx1 || py < cy0 || py >= cy1)
            {
                continue;
            }
            let i = ((row * w + col) * stride) as usize;
            let (src, alpha) = match image.content {
                SwashContent::Color => (
                    Color {
                        r: f32::from(image.data[i]) / 255.0,
                        g: f32::from(image.data[i + 1]) / 255.0,
                        b: f32::from(image.data[i + 2]) / 255.0,
                        a: 1.0,
                    },
                    f32::from(image.data[i + 3]) / 255.0,
                ),
                _ => (color, f32::from(image.data[i]) / 255.0 * color.a),
            };
            if alpha <= 0.0 {
                continue;
            }
            let at = (py * pw + px) as usize;
            pixels[at] = over(pixels[at], src, alpha);
        }
    }
}

fn over(dst: PremultipliedColorU8, src: Color, alpha: f32) -> PremultipliedColorU8 {
    let inv = 1.0 - alpha;
    let byte = |s: f32, d: u8| ((s * alpha + f32::from(d) / 255.0 * inv) * 255.0).round() as u8;
    let a = byte(1.0, dst.alpha());
    let r = byte(src.r, dst.red());
    let g = byte(src.g, dst.green());
    let b = byte(src.b, dst.blue());
    PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a)
        .unwrap_or_else(|| PremultipliedColorU8::from_rgba(0, 0, 0, 0).expect("transparent"))
}
