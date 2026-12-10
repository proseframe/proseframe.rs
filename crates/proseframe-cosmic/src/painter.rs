use std::any::Any;
use std::rc::Rc;

use cosmic_text::{CacheKey, SwashContent, SwashImage};
use proseframe::adapter::front_end::shaper::MarkerInk;
use proseframe::extension::layout::BlockLayout;
use proseframe::extension::shaper::Shaper;
use proseframe::extension::{Frame, MITER_LIMIT, Painter, polyline_is_drawable};
use proseframe::view::Rect;
use proseframe::view::theme::Color;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Rect as SkRect,
    Stroke, Transform,
};

use crate::shaper::{CosmicLine, CosmicShaper};

pub type Exposed = (usize, (f32, f32), Rc<BlockLayout>);

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub left: f32,
    pub top: f32,
    pub line_height: f32,
    pub glyph_box_top: f32,
    pub ascent: f32,
}

pub struct SkiaPainter {
    pixmap: Pixmap,
    scale: f32,
    origin: (f32, f32),
    frame: Frame,
    blocks: Vec<Exposed>,
    shaper: Rc<CosmicShaper>,
    swash: cosmic_text::SwashCache,
    clip: Option<(i32, i32, i32, i32)>,
    animate: bool,
}

impl SkiaPainter {
    pub fn new(
        size: (f32, f32),
        scale: f32,
        origin: (f32, f32),
        frame: Frame,
        blocks: Vec<Exposed>,
        shaper: Rc<CosmicShaper>,
    ) -> SkiaPainter {
        let width = (size.0 * scale).round().max(1.0) as u32;
        let height = (size.1 * scale).round().max(1.0) as u32;
        let mut pixmap = Pixmap::new(width, height).expect("a page has a positive size");
        pixmap.fill(sk_color(frame.theme.background));
        SkiaPainter {
            pixmap,
            scale,
            origin,
            frame,
            blocks,
            shaper,
            swash: cosmic_text::SwashCache::new(),
            clip: None,
            animate: false,
        }
    }

    pub fn finish(self) -> Pixmap {
        self.pixmap
    }

    pub fn wants_animation(&self) -> bool {
        self.animate
    }

    pub fn shaper(&self) -> Rc<CosmicShaper> {
        Rc::clone(&self.shaper)
    }

    pub fn of(painter: &mut dyn Painter) -> &mut SkiaPainter {
        painter
            .backend()
            .downcast_mut::<SkiaPainter>()
            .expect("this Painter is not tiny-skia's")
    }

    fn path(&self, r: Rect, radius: f32) -> Option<tiny_skia::Path> {
        let (x, y) = (r.x + self.origin.0, r.y + self.origin.1);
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

    pub fn quad(&mut self, rect: Rect, radius: f32, fill: Color, border_width: f32, border: Color) {
        let transform = Transform::from_scale(self.scale, self.scale);
        if fill.a > 0.0
            && let Some(path) = self.path(rect, radius)
        {
            let mut paint = Paint::default();
            paint.set_color(sk_color(fill));
            paint.anti_alias = true;
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
        if border_width > 0.0 && border.a > 0.0 {
            let inset = border_width / 2.0;
            let inner = Rect::new(
                rect.x + inset,
                rect.y + inset,
                (rect.width - border_width).max(0.0),
                (rect.height - border_width).max(0.0),
            );
            if let Some(path) = self.path(inner, (radius - inset).max(0.0)) {
                let mut paint = Paint::default();
                paint.set_color(sk_color(border));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: border_width,
                    ..Stroke::default()
                };
                self.pixmap
                    .stroke_path(&path, &paint, &stroke, transform, None);
            }
        }
    }

    pub fn draw_line(&mut self, line: &CosmicLine, at: Placement, fallback: Color) {
        for (r, row) in line.rows.iter().enumerate() {
            let baseline = at.top + r as f32 * at.line_height + at.glyph_box_top + at.ascent;
            for (i, glyph) in row.glyphs.iter().enumerate() {
                let color = row
                    .colors
                    .get(i)
                    .copied()
                    .map(view_color)
                    .unwrap_or(fallback);
                self.glyph(glyph, at.left, baseline, color);
            }
        }
    }

    pub fn draw_shadow(
        &mut self,
        line: &CosmicLine,
        (at, start_byte, bytes): (
            Placement,
            usize,
            &proseframe::extension::layout::AtomByteMap,
        ),
        shadow: &proseframe::adapter::front_end::paint::TextShadow,
        opacity: f32,
    ) {
        let copies = shadow.copies();
        for (r, row) in line.rows.iter().enumerate() {
            let baseline = at.top + r as f32 * at.line_height + at.glyph_box_top + at.ascent;
            for glyph in &row.glyphs {
                if !bytes
                    .real_byte(glyph.start + start_byte)
                    .is_some_and(|byte| shadow.bytes.contains(&byte))
                {
                    continue;
                }
                for ((dx, dy), color) in &copies {
                    let mut ink = *color;
                    ink.a *= opacity;
                    self.glyph(glyph, at.left + dx, baseline + dy, ink);
                }
            }
        }
    }

    fn glyph(&mut self, glyph: &cosmic_text::LayoutGlyph, left: f32, baseline: f32, color: Color) {
        let physical = glyph.physical(
            (
                (left + self.origin.0) * self.scale,
                (baseline + self.origin.1) * self.scale,
            ),
            self.scale,
        );
        self.blit(physical.cache_key, physical.x, physical.y, color);
    }

    pub fn clipped(&mut self, rect: Rect, body: impl FnOnce(&mut SkiaPainter)) {
        let previous = self.clip;
        let x0 = ((rect.x + self.origin.0) * self.scale).floor() as i32;
        let y0 = ((rect.y + self.origin.1) * self.scale).floor() as i32;
        let x1 = ((rect.right() + self.origin.0) * self.scale).ceil() as i32;
        let y1 = ((rect.bottom() + self.origin.1) * self.scale).ceil() as i32;
        self.clip = Some((x0, y0, x1, y1));
        body(self);
        self.clip = previous;
    }

    fn blit(&mut self, key: CacheKey, x: i32, y: i32, color: Color) {
        let mut fonts = self.shaper.font_system().borrow_mut();
        let Some(image) = self.swash.get_image(&mut fonts, key) else {
            return;
        };
        blit_image(&mut self.pixmap, image, x, y, color, self.clip);
    }
}

impl Painter for SkiaPainter {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn origin(&self) -> (f32, f32) {
        self.origin
    }

    fn exposed_blocks(&self) -> &[Exposed] {
        &self.blocks
    }

    fn request_animation_frame(&mut self) {
        self.animate = true;
    }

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

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        let label = self
            .shaper
            .shape_label(text, Some(family), size, Color::TRANSPARENT);
        match label
            .line
            .as_ref()
            .and_then(MarkerInk::downcast::<CosmicLine>)
        {
            Some(line) => line.rows.first().map_or(0.0, |row| row.width),
            None => label.width,
        }
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        let shaper = self.shaper();
        let label = shaper.shape_label(text, Some(family), size, color);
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
        let placement = Placement {
            left: rect.x + (rect.width - width).max(0.0) / 2.0,
            top: rect.y + (rect.height - (ascent + descent)) / 2.0,
            line_height: ascent + descent,
            glyph_box_top: 0.0,
            ascent,
        };
        self.draw_line(line, placement, color);
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        if !polyline_is_drawable(points, width, color) {
            return;
        }
        let mut builder = PathBuilder::new();
        for (i, (x, y)) in points.iter().enumerate() {
            let (x, y) = (x + self.origin.0, y + self.origin.1);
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
            None,
        );
    }

    fn backend(&mut self) -> &mut dyn Any {
        self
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
