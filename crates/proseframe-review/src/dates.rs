use proseframe::extension::{AtomInfo, InlineRenderer, MeasureText, Painter};
use proseframe::view::Rect;

use crate::ink::{Colors, PILL_PAD_X, PILL_ROUNDNESS, PILL_TEXT_SCALE};

#[derive(Clone, Copy, Debug, Default)]
pub struct DatePill {
    colors: Colors,
}

impl DatePill {
    pub fn new(colors: Colors) -> DatePill {
        DatePill { colors }
    }

    pub fn label_size(font_size: f32) -> f32 {
        font_size * PILL_TEXT_SCALE
    }
}

impl InlineRenderer for DatePill {
    fn measure(&self, atom: &AtomInfo<'_>, text: &dyn MeasureText) -> f32 {
        let size = DatePill::label_size(atom.style.font_size);
        text.label_width(atom.text, &atom.typography.family, size) + 2.0 * PILL_PAD_X
    }

    fn paint(&self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let palette = self.colors.palette(&painter.frame().theme);
        let pad_y = (bounds.height * 0.16).clamp(1.0, 4.0);
        let pill = Rect::new(
            bounds.x,
            bounds.y + pad_y,
            bounds.width,
            bounds.height - 2.0 * pad_y,
        );
        painter.fill_rect(pill, pill.height * PILL_ROUNDNESS, palette.pill);
        if atom.text.is_empty() {
            return;
        }
        painter.draw_label(
            pill,
            atom.text,
            &atom.typography.family,
            DatePill::label_size(atom.style.font_size),
            palette.pill_ink,
        );
    }
}
