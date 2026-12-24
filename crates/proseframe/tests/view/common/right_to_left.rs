#![allow(unreachable_pub)]
#![allow(dead_code)]

use proseframe::adapter::front_end::shaper::{
    LineMetrics, LineShape, ShapeRequest, ShapedMarker, ShapedText, line_fragments,
};
use proseframe::extension::shaper::{GlyphDetail, Shaper};
use proseframe::view::MonoShaper;
use proseframe::view::theme::Color;

pub const HEBREW: &str = "שלום עולם טוב";
pub const ARABIC: &str = "مرحبا بالعالم";
pub const MIXED: &str = "abc שלום def";
pub const MIXED_RTL_BASE: &str = "שלום abc עולם";

pub fn long_hebrew(words: usize) -> String {
    const WORDS: [&str; 6] = ["שלום", "עולם", "טוב", "בוקר", "ערב", "לילה"];
    (0..words)
        .map(|i| WORDS[i % WORDS.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_rtl(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

fn is_strong(c: char) -> bool {
    is_rtl(c) || c.is_alphanumeric()
}

pub fn visual_order(text: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let base_rtl = chars
        .iter()
        .find(|(_, c)| is_strong(*c))
        .is_some_and(|(_, c)| is_rtl(*c));
    let mut rtl: Vec<bool> = chars.iter().map(|(_, c)| is_rtl(*c)).collect();
    for i in 0..chars.len() {
        if is_strong(chars[i].1) {
            continue;
        }
        let before = chars[..i]
            .iter()
            .rev()
            .find(|(_, c)| is_strong(*c))
            .map(|(_, c)| is_rtl(*c));
        let after = chars[i + 1..]
            .iter()
            .find(|(_, c)| is_strong(*c))
            .map(|(_, c)| is_rtl(*c));
        rtl[i] = match (before, after) {
            (Some(a), Some(b)) if a == b => a,
            _ => base_rtl,
        };
    }
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for (i, (b, _)) in chars.iter().enumerate() {
        match runs.last_mut() {
            Some(run) if rtl[i] == rtl[i - 1] => run.push(*b),
            _ => runs.push(vec![*b]),
        }
    }
    let mut start = 0;
    for run in &mut runs {
        if rtl[start] {
            run.reverse();
        }
        start += run.len();
    }
    if base_rtl {
        runs.reverse();
    }
    runs.into_iter().flatten().collect()
}

pub struct VisualOrderShaper {
    pub inner: MonoShaper,
}

impl VisualOrderShaper {
    pub const fn new(advance: f32) -> VisualOrderShaper {
        VisualOrderShaper {
            inner: MonoShaper { advance },
        }
    }
}

impl Shaper for VisualOrderShaper {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        let mut shaped = self.inner.shape(request);
        let advance = self.inner.advance;
        let mut fragments = Vec::new();
        let mut row = 0;
        let mut line_start_byte = 0;
        let mut line_start_char = 0;
        let lines: Vec<&str> = request.text.split('\n').collect();
        for (li, line) in lines.iter().enumerate() {
            let order = visual_order(line);
            let glyphs: Vec<(usize, f32)> = order
                .iter()
                .enumerate()
                .map(|(k, b)| (*b, k as f32 * advance))
                .collect();
            #[expect(
                clippy::cast_sign_loss,
                reason = "a float cast saturates; nothing here is negative"
            )]
            let per_row = ((request.wrap_width / advance).floor() as usize).max(1);
            let boundaries: Vec<usize> = line
                .char_indices()
                .map(|(byte, _)| byte)
                .skip(per_row)
                .step_by(per_row)
                .collect();
            let first_row = row;
            fragments.extend(line_fragments(
                LineShape {
                    text: line,
                    glyphs,
                    width: order.len() as f32 * advance,
                    boundaries,
                },
                line_start_byte,
                line_start_char,
                &mut row,
                li + 1 < lines.len(),
            ));
            if let Some(paint) = shaped.paint.get_mut(li) {
                paint.row = first_row;
                paint.rows = row - first_row;
            }
            line_start_byte += line.len() + 1;
            line_start_char += line.chars().count() + 1;
        }
        shaped.fragments = fragments;
        shaped
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker {
        self.inner.shape_label(text, family, font_size, color)
    }

    fn glyph_detail(&self) -> GlyphDetail {
        self.inner.glyph_detail()
    }

    fn line_metrics(&self, font_size: f32, bold: bool, mono: bool) -> LineMetrics {
        self.inner.line_metrics(font_size, bold, mono)
    }
}
