use proseframe::extension::{BlockInfo, BlockRenderer, MeasureText, Painter};
use proseframe::view::Rect;

use crate::ink::{
    CALLOUT_BAR, CALLOUT_LABEL_GAP, CALLOUT_LABEL_SCALE, CALLOUT_PAD_Y, CALLOUT_RADIUS, Colors,
};

const LABEL_ATTR: &str = "label";

const DEFAULT_LABEL: &str = "Note";

#[derive(Clone, Copy, Debug, Default)]
pub struct CalloutPanel {
    colors: Colors,
}

impl CalloutPanel {
    pub fn new(colors: Colors) -> CalloutPanel {
        CalloutPanel { colors }
    }

    pub fn label_for(block: &BlockInfo<'_>) -> String {
        match block.block.str_attr(LABEL_ATTR) {
            Some(label) if !label.trim().is_empty() => label.trim().to_owned(),
            _ => DEFAULT_LABEL.to_owned(),
        }
    }
}

impl BlockRenderer for CalloutPanel {
    fn measure(&self, block: &BlockInfo<'_>, _text: &dyn MeasureText) -> f32 {
        block.default_height + CALLOUT_PAD_Y
    }

    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let palette = self.colors.palette(&painter.frame().theme);
        let panel = Rect::new(
            bounds.x,
            bounds.y - CALLOUT_PAD_Y,
            bounds.width,
            (bounds.height - block.style.gap_after).max(0.0) + CALLOUT_PAD_Y,
        );
        painter.fill_rect(panel, CALLOUT_RADIUS, palette.callout);
        painter.fill_rect(
            Rect::new(panel.x, panel.y, CALLOUT_BAR, panel.height),
            CALLOUT_BAR / 2.0,
            palette.callout_bar,
        );

        let label = CalloutPanel::label_for(block);
        let family = &block.typography.family;
        let size = (block.style.font_size * CALLOUT_LABEL_SCALE).max(6.0);
        let width = painter.measure_label(&label, family, size);
        let label_box = Rect::new(
            (panel.right() - CALLOUT_LABEL_GAP - width).max(panel.x + CALLOUT_BAR),
            panel.y,
            width,
            CALLOUT_PAD_Y.max(size),
        );
        painter.draw_label(label_box, &label, family, size, palette.callout_bar);
    }

    fn paints_text(&self) -> bool {
        true
    }
}
