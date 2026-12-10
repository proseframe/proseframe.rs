use proseframe::engine::{Command, Keystroke};
use proseframe::extension::{
    Canvas, CursorIcon, Extension, Handled, Host, InputOwner, Layer, Painter, PointerEvent,
    PointerKind, Slot,
};
use proseframe::model::{Annotation, InstanceId, Payload, Range};
use proseframe::view::Rect;

use crate::COMMENT_KIND;
use crate::ink::{Colors, MARGIN_GAP, MARKER_PITCH, MARKER_SIZE, UNDERLINE_DROP, squiggle};

const COMMENT_KEY: &str = "m";

const BLEED_X: f32 = 1.0;

const WASH_RADIUS: f32 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub id: InstanceId,
    pub range: Range,
    pub rect: Rect,
    pub stack: usize,
}

#[derive(Default)]
pub struct ReviewExtension {
    colors: Colors,
    hovered: Option<InstanceId>,
    selected: Option<InstanceId>,
    markers: Vec<Marker>,
}

impl ReviewExtension {
    pub fn new(colors: Colors) -> ReviewExtension {
        ReviewExtension {
            colors,
            ..ReviewExtension::default()
        }
    }

    pub fn set_hovered(&mut self, id: Option<InstanceId>) {
        self.hovered = id;
    }

    pub fn hovered(&self) -> Option<&InstanceId> {
        self.hovered.as_ref()
    }

    pub fn selected(&self) -> Option<&InstanceId> {
        self.selected.as_ref()
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    fn is_active(&self, id: &InstanceId) -> bool {
        self.hovered.as_ref() == Some(id) || self.selected.as_ref() == Some(id)
    }

    fn marker_at(&self, x: f32, y: f32) -> Option<&Marker> {
        self.markers
            .iter()
            .find(|m| x >= m.rect.x && x <= m.rect.right() && y >= m.rect.y && y <= m.rect.bottom())
    }

    fn paint_washes(&self, canvas: &mut Canvas<'_>) {
        let palette = self.colors.palette(canvas.theme());
        for comment in canvas.annotations_of(COMMENT_KIND) {
            let color = palette.highlight_for(self.is_active(&comment.id));
            for row in &comment.rows {
                let wash = Rect::new(
                    row.line.x - BLEED_X,
                    row.line.y,
                    row.line.width + 2.0 * BLEED_X,
                    row.line.height,
                );
                canvas.fill_rect(wash, WASH_RADIUS, color);
            }
        }
    }

    fn paint_underlines_and_markers(&mut self, canvas: &mut Canvas<'_>) {
        let palette = self.colors.palette(canvas.theme());
        let margin_x = canvas.frame().viewport.width + MARGIN_GAP;
        let mut markers: Vec<Marker> = Vec::new();
        for comment in canvas.annotations_of(COMMENT_KIND) {
            let ink = palette.ink_for(self.is_active(&comment.id));
            for row in &comment.rows {
                squiggle(
                    row.ink.x,
                    row.ink.width,
                    row.baseline + UNDERLINE_DROP,
                    ink,
                    canvas,
                );
            }
            let Some(first) = comment.rows.first() else {
                continue;
            };
            let y = first.ink.y + (first.ink.height - MARKER_SIZE) / 2.0;
            let stack = markers
                .iter()
                .filter(|m| (m.rect.y - y).abs() < 1.0)
                .count();
            markers.push(Marker {
                id: comment.id.clone(),
                range: comment.range,
                rect: Rect::new(
                    margin_x + stack as f32 * MARKER_PITCH,
                    y,
                    MARKER_SIZE,
                    MARKER_SIZE,
                ),
                stack,
            });
        }
        for marker in &markers {
            let active = self.is_active(&marker.id);
            let fill = palette.ink_for(active);
            let radius = marker.rect.height / 2.0;
            if active {
                canvas.fill_bordered_rect(marker.rect, radius, fill, 1.5, palette.marker_ring);
            } else {
                canvas.fill_rect(marker.rect, radius, fill);
            }
        }
        self.markers = markers;
    }
}

impl Extension for ReviewExtension {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowSelection.into(), Layer::AboveText.into()]
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        match slot.layer {
            Layer::BelowSelection => self.paint_washes(canvas),
            Layer::AboveText => self.paint_underlines_and_markers(canvas),
            _ => {}
        }
    }

    fn mouse_move(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        let hovered = if event.inside && !event.dragging {
            self.marker_at(event.point.0, event.point.1)
                .map(|m| m.id.clone())
        } else {
            None
        };
        if hovered != self.hovered {
            self.hovered = hovered;
            host.notify();
        }
        Handled::Pass
    }

    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        if event.kind != PointerKind::Down {
            return Handled::Pass;
        }
        let Some(marker) = self.marker_at(event.point.0, event.point.1).cloned() else {
            return Handled::Pass;
        };
        self.selected = Some(marker.id.clone());
        self.hovered = Some(marker.id);
        if event.click_count >= 2 {
            let text = host.document().text_range(marker.range);
            host.write_clipboard(text);
        }
        host.set_selection(marker.range);
        host.notify();
        Handled::Consumed
    }

    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        let bare = !key.cmd && !key.ctrl && !key.alt && !key.shift;
        if key.key == "escape" && bare {
            if self.hovered.take().is_none() {
                return Handled::Pass;
            }
            host.notify();
            return Handled::Consumed;
        }
        if !((key.cmd || key.ctrl) && key.alt && key.key == COMMENT_KEY) {
            return Handled::Pass;
        }
        let annotation = Annotation::new(COMMENT_KIND, Payload::new().with("body", ""));
        let done = host
            .execute(Command::Annotate {
                range: None,
                annotation,
            })
            .is_ok();
        if done {
            host.notify();
            return Handled::Consumed;
        }
        Handled::Pass
    }

    fn cursor(&self, _input: InputOwner) -> Option<CursorIcon> {
        self.hovered.is_some().then_some(CursorIcon::PointingHand)
    }
}
