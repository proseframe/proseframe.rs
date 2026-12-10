use std::time::Duration;

use egui::epaint::Mesh;
use egui::{Rect as EguiRect, Shape, Stroke, StrokeKind, Vec2, pos2};

use crate::view::bullet::DrawnBullet;
use crate::view::extension::CursorIcon;
use crate::view::layout::Rect;
use crate::view::seam::{
    ClipContent, ClipKinds, Clipboard, GlyphPlace, Glyphs, PartKey, Platform, Surface,
};
use crate::view::shaper::{GlyphIndex, ShapedLineData};
use crate::view::theme::Color;

use crate::egui::shaper::{EguiLine, color32};

#[derive(Clone, Copy, Debug)]
struct Placement {
    left: f32,
    top: f32,
    line_height: f32,
    glyph_box_top: f32,
    ascent: f32,
}

pub(crate) struct EguiSurface {
    painter: egui::Painter,
    opacity: f32,
    transform: Option<egui::emath::TSTransform>,
}

impl std::fmt::Debug for EguiSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EguiSurface")
            .field("opacity", &self.opacity)
            .finish_non_exhaustive()
    }
}

fn screen(r: Rect) -> EguiRect {
    EguiRect::from_min_size(
        pos2(r.x, r.y),
        Vec2::new(r.width.max(0.0), r.height.max(0.0)),
    )
}

fn line_metrics(line: &EguiLine) -> Option<(f32, f32)> {
    let glyph = line
        .galley
        .rows
        .first()
        .and_then(|placed| placed.row.glyphs.first())?;
    Some((glyph.font_ascent, glyph.font_height - glyph.font_ascent))
}

fn corner_radius(radius: f32, rect: Rect) -> egui::CornerRadius {
    let limit = (rect.width.min(rect.height) / 2.0).max(0.0);
    #[expect(clippy::cast_sign_loss, reason = "clamped to be non-negative first")]
    let r = radius.clamp(0.0, limit).round().min(255.0) as u8;
    egui::CornerRadius::same(r)
}

impl EguiSurface {
    pub(crate) fn new(painter: egui::Painter) -> EguiSurface {
        EguiSurface {
            painter,
            opacity: 1.0,
            transform: None,
        }
    }

    fn atlas(&self) -> (f32, f32) {
        let atlas = self.painter.ctx().fonts(|fonts| fonts.font_image_size());
        (atlas[0].max(1) as f32, atlas[1].max(1) as f32)
    }

    #[cfg(feature = "internals")]
    #[must_use]
    pub(crate) fn transformed(mut self, transform: egui::emath::TSTransform) -> EguiSurface {
        self.transform = Some(transform);
        self
    }

    fn add(&self, mut shape: Shape) {
        if let Some(transform) = self.transform {
            shape.transform(transform);
        }
        self.painter.add(shape);
    }

    fn clip_of(&self, r: EguiRect) -> EguiRect {
        match self.transform {
            Some(transform) => transform * r,
            None => r,
        }
    }

    fn line(&self, line: &EguiLine, at: Placement, opacity: f32) {
        let atlas = self.atlas();
        for (r, placed) in line.galley.rows.iter().enumerate() {
            if placed.row.visuals.mesh.is_empty() {
                continue;
            }
            let egui_baseline = placed.row.glyphs.first().map_or(0.0, |g| g.pos.y);
            let baseline = at.top + r as f32 * at.line_height + at.glyph_box_top + at.ascent;
            let mut mesh: Mesh = placed.row.visuals.mesh.clone();
            let shift = Vec2::new(at.left, baseline - egui_baseline);
            for vertex in &mut mesh.vertices {
                vertex.pos += shift;
                if opacity < 1.0 {
                    vertex.color = vertex.color.gamma_multiply(opacity.clamp(0.0, 1.0));
                }
                if vertex.uv != egui::epaint::WHITE_UV {
                    vertex.uv.x /= atlas.0;
                    vertex.uv.y /= atlas.1;
                }
            }
            self.add(Shape::Mesh(std::sync::Arc::new(mesh)));
        }
    }

    fn shadow(
        &self,
        line: &EguiLine,
        (at, start_byte, bytes): (Placement, usize, &crate::view::layout::AtomByteMap),
        shadow: &crate::view::paint::TextShadow,
    ) {
        let atlas = self.atlas();
        let copies = shadow.copies();
        let mut mesh = Mesh::default();
        for (r, placed) in line.galley.rows.iter().enumerate() {
            let egui_baseline = placed.row.glyphs.first().map_or(0.0, |g| g.pos.y);
            let baseline = at.top + r as f32 * at.line_height + at.glyph_box_top + at.ascent;
            for (i, glyph) in placed.row.glyphs.iter().enumerate() {
                let byte = ShapedLineData::glyph(line, GlyphIndex { run: r, glyph: i })
                    .and_then(|g| bytes.real_byte(g.byte_index + start_byte));
                if glyph.uv_rect.is_nothing() || !byte.is_some_and(|b| shadow.bytes.contains(&b)) {
                    continue;
                }
                let first = glyph.first_vertex as usize;
                let Some(vertices) = placed.row.visuals.mesh.vertices.get(first..first + 4) else {
                    continue;
                };
                for ((dx, dy), color) in &copies {
                    let shift = Vec2::new(at.left + dx, baseline - egui_baseline + dy);
                    let ink = color32(*color).gamma_multiply(self.opacity.clamp(0.0, 1.0));
                    let base = mesh.vertices.len() as u32;
                    for vertex in vertices {
                        let mut vertex = *vertex;
                        vertex.pos += shift;
                        vertex.color = ink;
                        if vertex.uv != egui::epaint::WHITE_UV {
                            vertex.uv.x /= atlas.0;
                            vertex.uv.y /= atlas.1;
                        }
                        mesh.vertices.push(vertex);
                    }
                    mesh.add_triangle(base, base + 1, base + 2);
                    mesh.add_triangle(base + 2, base + 1, base + 3);
                }
            }
        }
        if !mesh.is_empty() {
            self.add(Shape::Mesh(std::sync::Arc::new(mesh)));
        }
    }

    fn bullet(&self, bullet: &DrawnBullet, at: GlyphPlace) {
        let q = bullet.quad((at.left, at.top), at.line_height);
        let center = pos2(
            q.rect.x + q.rect.width / 2.0,
            q.rect.y + q.rect.height / 2.0,
        );
        let ink = |color: Color| color32(color).gamma_multiply(self.opacity.clamp(0.0, 1.0));
        if q.border_width > 0.0 {
            let radius = (q.rect.width - q.border_width) / 2.0;
            self.add(Shape::circle_stroke(
                center,
                radius,
                Stroke::new(q.border_width, ink(q.border)),
            ));
        } else {
            self.add(Shape::rect_filled(screen(q.rect), 0.0, ink(q.fill)));
        }
    }

    fn centered(&self, line: &EguiLine, at: GlyphPlace, opacity: f32) {
        let Some((ascent, descent)) = line_metrics(line) else {
            return;
        };
        let placement = Placement {
            left: at.left,
            top: at.top,
            line_height: at.line_height,
            glyph_box_top: (at.line_height - ascent - descent) / 2.0,
            ascent,
        };
        self.line(line, placement, opacity);
    }

    fn label(&mut self, line: &EguiLine, bounds: Rect, clip: bool) {
        let Some((ascent, descent)) = line_metrics(line) else {
            return;
        };
        let width = line.galley.rect.width();
        let placement = Placement {
            left: bounds.x + (bounds.width - width).max(0.0) / 2.0,
            top: bounds.y + (bounds.height - (ascent + descent)) / 2.0,
            line_height: ascent + descent,
            glyph_box_top: 0.0,
            ascent,
        };
        if !clip {
            self.line(line, placement, 1.0);
            return;
        }
        let clipped = self.painter.with_clip_rect(self.clip_of(screen(bounds)));
        let outer = std::mem::replace(&mut self.painter, clipped);
        self.line(line, placement, 1.0);
        self.painter = outer;
    }

    #[cfg(feature = "reflow")]
    fn moving(&self, line: &EguiLine, glyphs: &[crate::view::reflow::GlyphDraw]) {
        let atlas = self.atlas();
        let mut mesh = Mesh::default();
        for g in glyphs {
            if g.opacity <= 0.0 {
                continue;
            }
            let Some(placed) = line.galley.rows.get(g.at.run) else {
                continue;
            };
            let Some(glyph) = placed.row.glyphs.get(g.at.glyph) else {
                continue;
            };
            if glyph.uv_rect.is_nothing() {
                continue;
            }
            let first = glyph.first_vertex as usize;
            let Some(vertices) = placed.row.visuals.mesh.vertices.get(first..first + 4) else {
                continue;
            };
            let shift = Vec2::new(g.x - glyph.pos.x, g.y - glyph.pos.y);
            let opacity = g.opacity.clamp(0.0, 1.0);
            let base = mesh.vertices.len() as u32;
            for vertex in vertices {
                let mut vertex = *vertex;
                vertex.pos += shift;
                vertex.color = vertex.color.gamma_multiply(opacity);
                if vertex.uv != egui::epaint::WHITE_UV {
                    vertex.uv.x /= atlas.0;
                    vertex.uv.y /= atlas.1;
                }
                mesh.vertices.push(vertex);
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base + 2, base + 1, base + 3);
        }
        if !mesh.is_empty() {
            self.add(Shape::Mesh(std::sync::Arc::new(mesh)));
        }
    }
}

impl Surface for EguiSurface {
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
        if !(rect.width.is_finite() && rect.height.is_finite())
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return;
        }
        let stroke = if border_width > 0.0 && border.a > 0.0 {
            Stroke::new(border_width, color32(border))
        } else {
            Stroke::NONE
        };
        if fill.a <= 0.0 && stroke == Stroke::NONE {
            return;
        }
        self.add(Shape::Rect(egui::epaint::RectShape::new(
            screen(rect),
            corner_radius(radius, rect),
            color32(fill),
            stroke,
            StrokeKind::Inside,
        )));
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        let points: Vec<egui::Pos2> = points.iter().map(|&(x, y)| pos2(x, y)).collect();
        self.add(Shape::line(points, Stroke::new(width, color32(color))));
    }

    fn draw_glyphs(&mut self, glyphs: Glyphs<'_>) {
        match glyphs {
            Glyphs::Text(text) => {
                for (line, at) in text.lines() {
                    let (Some(line), Some((glyph_box_top, ascent))) =
                        (line.downcast::<EguiLine>(), at.baseline)
                    else {
                        continue;
                    };
                    let placement = Placement {
                        left: at.left,
                        top: at.top,
                        line_height: at.line_height,
                        glyph_box_top,
                        ascent,
                    };
                    self.line(line, placement, self.opacity);
                }
            }
            Glyphs::Shadow { text, shadow } => {
                let layout = text.layout();
                for ((line, at), paint) in text.lines().zip(&layout.paint) {
                    let (Some(line), Some((glyph_box_top, ascent))) =
                        (line.downcast::<EguiLine>(), at.baseline)
                    else {
                        continue;
                    };
                    let placement = Placement {
                        left: at.left,
                        top: at.top,
                        line_height: at.line_height,
                        glyph_box_top,
                        ascent,
                    };
                    self.shadow(
                        line,
                        (placement, paint.start_byte, &layout.atom_bytes),
                        shadow,
                    );
                }
            }
            Glyphs::Marker { ink, at, .. } => {
                if let Some(bullet) = ink.and_then(|ink| ink.downcast::<DrawnBullet>()) {
                    self.bullet(bullet, at);
                } else if let Some(line) = ink.and_then(|ink| ink.downcast::<EguiLine>()) {
                    self.centered(line, at, self.opacity);
                }
            }
            Glyphs::Label(label) => {
                if let Some(line) = label.ink.and_then(|ink| ink.downcast::<EguiLine>()) {
                    self.label(line, label.bounds, label.clip);
                }
            }
            #[cfg(feature = "reflow")]
            Glyphs::Moving { line, glyphs } => {
                if let Some(line) = line.downcast::<EguiLine>() {
                    self.moving(line, glyphs);
                }
            }
        }
    }

    fn clip(&mut self, rect: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
        let inner = self.painter.with_clip_rect(self.clip_of(screen(rect)));
        let outer = std::mem::replace(&mut self.painter, inner);
        paint(self);
        self.painter = outer;
    }

    fn part(&mut self, _: PartKey, paint: &mut dyn FnMut(&mut dyn Surface)) {
        paint(self);
    }

    fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity;
    }
}

#[derive(Debug, Default)]
pub(crate) struct EguiClipboard {
    pub(crate) copied: Option<String>,
    pub(crate) dropped_html: usize,
}

impl Clipboard for EguiClipboard {
    fn read(&mut self, _kinds: ClipKinds) -> ClipContent {
        ClipContent::default()
    }

    fn write(&mut self, content: &ClipContent) {
        if content.html.is_some() {
            self.dropped_html += 1;
        }
        if let Some(text) = &content.text {
            self.copied = Some(text.clone());
        }
    }
}

#[derive(Debug)]
pub(crate) struct EguiPlatform {
    pub(crate) ctx: egui::Context,
    pub(crate) id: egui::Id,
    pub(crate) cursor: CursorIcon,
    pub(crate) focus: bool,
}

impl EguiPlatform {
    pub(crate) fn new(ctx: egui::Context, id: egui::Id) -> EguiPlatform {
        EguiPlatform {
            ctx,
            id,
            cursor: CursorIcon::IBeam,
            focus: false,
        }
    }
}

impl Platform for EguiPlatform {
    fn request_frame(&mut self, after: Option<Duration>) {
        match after {
            Some(wait) => self.ctx.request_repaint_after(wait),
            None => self.ctx.request_repaint(),
        }
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.cursor = cursor;
    }

    fn request_focus(&mut self) {
        self.focus = true;
        let id = self.id;
        self.ctx.memory_mut(|memory| memory.request_focus(id));
    }
}
