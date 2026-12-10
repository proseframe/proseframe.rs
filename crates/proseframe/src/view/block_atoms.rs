use crate::view::extension::{BlockInfo, BlockRenderer, MeasureText, Painter};
use crate::view::layout::Rect;

fn column_of(block: &BlockInfo<'_>, width: f32) -> (f32, f32) {
    let left = block.style.indent;
    let column = (width - left - block.style.inset_right).max(1.0);
    (left, column)
}

#[derive(Debug)]
pub(crate) struct HorizontalRule;

impl BlockRenderer for HorizontalRule {
    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let theme = painter.frame().theme;
        let y = bounds.y + block.style.gap_before + block.style.line_height / 2.0;
        let (left, width) = column_of(block, bounds.width);
        let thickness = block.typography.rule_thickness;
        let rect = Rect::new(bounds.x + left, y - thickness / 2.0, width, thickness);
        painter.fill_rect(rect, 0.0, theme.decoration);
    }

    fn paints_text(&self) -> bool {
        false
    }
}

#[derive(Debug)]
pub(crate) struct ImagePlaceholder;

impl ImagePlaceholder {
    fn box_of(block: &BlockInfo<'_>, column: f32) -> (f32, f32) {
        let want_w = block.block.int_attr("width").unwrap_or(0).max(0) as f32;
        let want_h = block.block.int_attr("height").unwrap_or(0).max(0) as f32;
        let width = if want_w > 0.0 {
            want_w.min(column)
        } else {
            column
        };
        let height = if want_h > 0.0 {
            want_h
        } else {
            block.typography.image.default_height
        };
        let height = if want_w > 0.0 && want_h > 0.0 && want_w > column {
            height * (column / want_w)
        } else {
            height
        };
        (width, height)
    }
}

impl BlockRenderer for ImagePlaceholder {
    fn measure(&self, block: &BlockInfo<'_>, _text: &dyn MeasureText) -> f32 {
        let (_, column) = column_of(block, block.width);
        let (_, height) = ImagePlaceholder::box_of(block, column);
        block.style.gap_before + height + block.style.gap_after
    }

    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let theme = painter.frame().theme;
        let (left, column) = column_of(block, bounds.width);
        let (width, height) = ImagePlaceholder::box_of(block, column);
        let rect = Rect::new(
            bounds.x + left,
            bounds.y + block.style.gap_before,
            width,
            height.min((bounds.height - block.style.gap_before).max(1.0)),
        );
        let style = block.typography.image;
        painter.fill_bordered_rect(
            rect,
            style.radius,
            theme.code_background,
            style.border_width,
            theme.decoration,
        );
        let label = block.block.str_attr("alt").unwrap_or("");
        if label.is_empty() {
            return;
        }
        let size = block.style.font_size * style.label_scale;
        painter.draw_label(rect, label, &block.typography.family, size, theme.muted);
    }

    fn paints_text(&self) -> bool {
        false
    }
}
