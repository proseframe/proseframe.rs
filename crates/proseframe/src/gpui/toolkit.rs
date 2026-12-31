use std::any::Any;
use std::time::Duration;

use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, PathBuilder, PathStyle, Pixels, Point, ShapedLine,
    SharedString, StrokeOptions, TextAlign, Window, point, px, quad, size,
};

use crate::gpui::compat::{content_mask, text_run};
use crate::gpui::convert::{hsla, rgba};
use crate::gpui::glyphs::{
    paint_block_glyphs, paint_block_shadow, paint_block_text, paint_line_glyphs,
};
use crate::gpui::painter::{GpuiPainter, to_quad};
use crate::gpui::shaper::GpuiShaper;
use crate::view::bullet::DrawnBullet;
use crate::view::extension::{CursorIcon, Frame, MITER_LIMIT, polyline_is_drawable};
use crate::view::layout::Rect;
use crate::view::paint::Quad;
use crate::view::seam::{
    ClipContent, ClipKinds, Clipboard, Glyphs, Label, LabelKind, PartKey, Platform, Surface,
};
use crate::view::shaper::{MarkerInk, Shaper};
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

fn bounds(r: Rect) -> Bounds<Pixels> {
    Bounds::new(point(px(r.x), px(r.y)), size(px(r.width), px(r.height)))
}

pub(crate) struct GpuiSurface<'a> {
    painter: GpuiPainter<'a>,
    theme: Theme,
    typography: &'a Typography,
    opacity: f32,
}

impl<'a> GpuiSurface<'a> {
    pub(crate) fn new(
        window: &'a mut Window,
        cx: &'a mut App,
        (frame, origin): (Frame, (f32, f32)),
        typography: &'a Typography,
    ) -> GpuiSurface<'a> {
        GpuiSurface {
            painter: GpuiPainter::new(window, cx, frame, origin),
            theme: frame.theme,
            typography,
            opacity: 1.0,
        }
    }

    pub(crate) fn scaled(mut self, scale: f32) -> GpuiSurface<'a> {
        self.painter = self.painter.scaled(scale);
        self
    }

    fn offset_and_scale(&self) -> ((f32, f32), f32) {
        let (_, origin) = self.painter.placed();
        let scale = self.painter.scale();
        ((origin.0 * (1.0 - scale), origin.1 * (1.0 - scale)), scale)
    }

    fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (offset, scale) = self.offset_and_scale();
        (offset.0 + x * scale, offset.1 + y * scale)
    }

    fn rect(&self, r: Rect) -> Rect {
        let scale = self.painter.scale();
        let (x, y) = self.at((r.x, r.y));
        Rect::new(x, y, r.width * scale, r.height * scale)
    }

    fn inside(
        &mut self,
        scope: impl FnOnce(&mut Window, &mut dyn FnMut(&mut Window)),
        paint: &mut dyn FnMut(&mut dyn Surface),
    ) {
        let (placed, scale) = (self.painter.placed(), self.painter.scale());
        let (typography, opacity) = (self.typography, self.opacity);
        let (window, cx) = self.painter.window_and_app();
        scope(window, &mut |window| {
            let mut inner = GpuiSurface::new(window, &mut *cx, placed, typography).scaled(scale);
            inner.opacity = opacity;
            paint(&mut inner);
        });
    }

    fn label(&mut self, label: &Label<'_>) {
        let scale = self.painter.scale();
        let area = bounds(self.rect(label.bounds));
        let (window, cx) = self.painter.window_and_app();
        match label.kind {
            LabelKind::Plain => {
                let at = area;
                let run = text_run(
                    label.text.len(),
                    gpui::font(label.family.to_owned()),
                    hsla(label.color),
                );
                let line = window.text_system().shape_line(
                    label.text.to_owned().into(),
                    px(label.size * scale),
                    &[run],
                    None,
                );
                let x = at.origin.x + (at.size.width - line.width) / 2.0;
                let y = at.origin.y + at.size.height / 2.0 - px(label.size * scale);
                paint_line(&line, point(x, y), px(label.size * 2.0 * scale), window, cx);
            }
            LabelKind::Chip {
                cell,
                view_origin,
                line_height,
            } => {
                let run = text_run(
                    label.text.len(),
                    gpui::font(label.family.to_owned()),
                    hsla(label.color),
                );
                let line = window.text_system().shape_line(
                    SharedString::from(label.text.to_owned()),
                    px(label.size * scale),
                    &[run],
                    None,
                );
                let (x, y) = crate::view::paint::chip_label_origin(
                    cell,
                    f32::from(line.width) / scale,
                    line_height,
                );
                let (x, y) = self.at((view_origin.0 + x, view_origin.1 + y));
                let (window, cx) = self.painter.window_and_app();
                window.with_content_mask(Some(content_mask(area)), |window| {
                    paint_line(
                        &line,
                        point(px(x), px(y)),
                        px(line_height * scale),
                        window,
                        cx,
                    );
                });
            }
            LabelKind::Ellipsis {
                at: (x, y),
                view_origin,
                line_height,
                ink,
                opacity,
            } => {
                let shaped = {
                    let shaper = GpuiShaper {
                        window: &*window,
                        typography: self.typography.clone(),
                    };
                    shaper.shape_label(label.text, None, label.size, ink)
                };
                let Some(line) = shaped
                    .line
                    .as_ref()
                    .and_then(MarkerInk::downcast::<gpui::ShapedLine>)
                else {
                    return;
                };
                let (x, y) = self.at((view_origin.0 + x, view_origin.1 + y));
                let at = point(px(x), px(y));
                let (window, cx) = self.painter.window_and_app();
                if opacity < 1.0 || scale != 1.0 {
                    let ink = hsla(ink).opacity(opacity);
                    paint_line_glyphs(line, at, px(line_height * scale), ink, scale, window);
                    return;
                }
                paint_line(line, at, px(line_height), window, cx);
            }
        }
    }
}

fn paint_line(
    line: &ShapedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
}

impl Surface for GpuiSurface<'_> {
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
        let scale = self.painter.scale();
        let rect = self.rect(rect);
        let (window, _) = self.painter.window_and_app();
        window.paint_quad(quad(
            bounds(rect),
            px(radius * scale),
            rgba(fill),
            px(border_width * scale),
            rgba(border),
            if border_width > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::default()
            },
        ));
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        if !polyline_is_drawable(points, width, color) {
            return;
        }
        let scale = self.painter.scale();
        let mut builder = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: width * scale,
            miter_limit: MITER_LIMIT,
            ..StrokeOptions::default()
        }));
        let mut points = points.iter().map(|&p| {
            let (x, y) = self.at(p);
            point(px(x), px(y))
        });
        let Some(first) = points.next() else {
            return;
        };
        builder.move_to(first);
        for at in points {
            builder.line_to(at);
        }
        if let Ok(path) = builder.build() {
            let (window, _) = self.painter.window_and_app();
            window.paint_path(path, rgba(color));
        }
    }

    fn draw_glyphs(&mut self, glyphs: Glyphs<'_>) {
        let (theme, opacity, scale) = (self.theme, self.opacity, self.painter.scale());
        match glyphs {
            Glyphs::Text(text) => {
                let layout = text.layout();
                let view_origin = self.at(text.view_origin);
                let (window, cx) = self.painter.window_and_app();
                if opacity < 1.0 || scale != 1.0 {
                    let block = (text.at.0 - layout.text_x, text.at.1 - layout.text_y);
                    paint_block_glyphs(
                        layout,
                        (view_origin, block, scale),
                        (theme, opacity),
                        window,
                    );
                    return;
                }
                paint_block_text(text.origin, layout, window, cx);
            }
            Glyphs::Shadow { text, shadow } => {
                let layout = text.layout();
                let block = (text.at.0 - layout.text_x, text.at.1 - layout.text_y);
                let view_origin = self.at(text.view_origin);
                let (window, _) = self.painter.window_and_app();
                paint_block_shadow(
                    layout,
                    (view_origin, block, scale),
                    (shadow, opacity),
                    window,
                );
            }
            Glyphs::Marker { ink, at, .. } => {
                if let Some(bullet) = ink.and_then(MarkerInk::downcast::<DrawnBullet>) {
                    let mut q = bullet
                        .in_color(theme.muted)
                        .quad((at.left, at.top), at.line_height);
                    q.fill.a *= opacity;
                    q.border.a *= opacity;
                    let q = Quad {
                        rect: self.rect(q.rect),
                        radius: q.radius * scale,
                        border_width: q.border_width * scale,
                        ..q
                    };
                    let (window, _) = self.painter.window_and_app();
                    window.paint_quad(to_quad(&q, (0.0, 0.0)));
                    return;
                }
                let Some(line) = ink.and_then(MarkerInk::downcast::<gpui::ShapedLine>) else {
                    return;
                };
                let (x, y) = self.at((at.left, at.top));
                let place = point(px(x), px(y));
                let (window, cx) = self.painter.window_and_app();
                if opacity < 1.0 || scale != 1.0 {
                    let ink = hsla(theme.muted).opacity(opacity);
                    paint_line_glyphs(line, place, px(at.line_height * scale), ink, scale, window);
                    return;
                }
                paint_line(line, place, px(at.line_height), window, cx);
            }
            Glyphs::Label(label) => self.label(&label),
            #[cfg(feature = "reflow")]
            Glyphs::Moving { glyphs, .. } => {
                let placed = self.offset_and_scale();
                let (window, _) = self.painter.window_and_app();
                crate::gpui::glyphs::paint_glyphs(glyphs, placed, window);
            }
        }
    }

    fn clip(&mut self, rect: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
        let mask = content_mask(bounds(self.rect(rect)));
        self.inside(
            |window, body| window.with_content_mask(Some(mask), body),
            paint,
        );
    }

    fn part(&mut self, part: PartKey, paint: &mut dyn FnMut(&mut dyn Surface)) {
        if !part.layer {
            paint(self);
            return;
        }
        self.inside(|window, body| window.paint_layer(body), paint);
    }

    fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity;
    }

    fn native(&mut self) -> Option<&mut dyn Any> {
        Some(self.painter.backend())
    }
}

#[derive(Debug, Default)]
pub(crate) struct PlanSurface {
    pub(crate) parts: Vec<PartKey>,
}

impl Surface for PlanSurface {
    fn fill_rect(&mut self, _: Rect, _: f32, _: Color) {}

    fn fill_bordered_rect(&mut self, _: Rect, _: f32, _: Color, _: f32, _: Color) {}

    fn stroke_polyline(&mut self, _: &[(f32, f32)], _: f32, _: Color) {}

    fn draw_glyphs(&mut self, _: Glyphs<'_>) {}

    fn clip(&mut self, _: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
        paint(self);
    }

    fn part(&mut self, part: PartKey, _: &mut dyn FnMut(&mut dyn Surface)) {
        self.parts.push(part);
    }

    fn set_opacity(&mut self, _: f32) {}
}

pub(crate) struct GpuiClipboard<'a> {
    pub(crate) app: &'a mut App,
}

impl Clipboard for GpuiClipboard<'_> {
    fn read(&mut self, kinds: ClipKinds) -> ClipContent {
        let item = self.app.read_from_clipboard();
        let text = item.as_ref().and_then(ClipboardItem::text);
        let html = text
            .as_deref()
            .filter(|_| kinds.html)
            .and_then(crate::gpui::pasteboard::read_html);
        let token = item
            .as_ref()
            .and_then(|item| item.metadata().cloned())
            .filter(|_| kinds.token);
        ClipContent {
            text: text.filter(|_| kinds.text),
            html,
            token,
        }
    }

    fn write(&mut self, content: &ClipContent) {
        let text = content.text.clone().unwrap_or_default();
        let item = match &content.token {
            Some(token) => ClipboardItem::new_string_with_metadata(text, token.clone()),
            None => ClipboardItem::new_string(text),
        };
        let before = crate::gpui::pasteboard::change_count();
        self.app.write_to_clipboard(item);
        let after = crate::gpui::pasteboard::change_count();
        if let (Some(html), Some(count)) = (&content.html, after.filter(|_| after != before)) {
            crate::gpui::pasteboard::write_html(html, count);
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct GpuiPlatform {
    pub(crate) frame: bool,
    pub(crate) wait: Option<Duration>,
    pub(crate) cursor: Option<CursorIcon>,
    pub(crate) focus: bool,
}

impl GpuiPlatform {
    pub(crate) fn merge(&mut self, other: GpuiPlatform) {
        self.frame |= other.frame;
        if let Some(wait) = other.wait {
            self.request_frame(Some(wait));
        }
        if other.cursor.is_some() {
            self.cursor = other.cursor;
        }
        self.focus |= other.focus;
    }
}

impl Platform for GpuiPlatform {
    fn request_frame(&mut self, after: Option<Duration>) {
        match after {
            Some(wait) => self.wait = Some(self.wait.map_or(wait, |w| w.min(wait))),
            None => self.frame = true,
        }
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.cursor = Some(cursor);
    }

    fn request_focus(&mut self) {
        self.focus = true;
    }
}
