use gpui::{App, Pixels, TextAlign, Window, point, px};

use crate::gpui::convert::hsla;
use crate::gpui::shaper::GpuiLine;
use crate::view::layout::BlockLayout;
#[cfg(feature = "reflow")]
use crate::view::reflow::GlyphDraw;
use crate::view::theme::Theme;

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
pub(crate) fn paint_glyphs(
    glyphs: &[GlyphDraw],
    (origin, scale): ((f32, f32), f32),
    window: &mut Window,
) {
    for g in glyphs {
        if g.opacity <= 0.0 {
            continue;
        }
        let at = point(px(origin.0 + g.x * scale), px(origin.1 + g.y * scale));
        let font = gpui::FontId(g.font.0);
        let glyph = crate::gpui::compat::glyph_from_number(g.glyph.0);
        let size = px(g.font_size * scale);
        if g.is_emoji {
            if g.opacity >= 0.5 {
                let _ = window.paint_emoji(at, font, glyph, size);
            }
        } else {
            let _ = window.paint_glyph(at, font, glyph, size, hsla(g.color));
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
        let size = crate::gpui::runs::run_fields()
            .shaped_size(run)
            .unwrap_or(line.font_size)
            * scale;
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
