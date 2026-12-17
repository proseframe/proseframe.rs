use crate::view::Rect;
use crate::view::paint::Quad;
use crate::view::shaper::{MarkerInk, ShapedMarker};
use crate::view::theme::Color;

pub(crate) const DISC: &str = "\u{2022}";

const RING_OF_DIAMETER: f32 = 2.0 / 9.0;

crate::model::pub_for_internals_item! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BulletShape {
        Circle,
        Square,
    }
}

impl BulletShape {
    crate::model::pub_for_internals_item! {
        pub fn of_label(text: &str) -> Option<BulletShape> {
            match text {
                "\u{25E6}" => Some(BulletShape::Circle),
                "\u{25AA}" => Some(BulletShape::Square),
                _ => None,
            }
        }
    }

    crate::model::pub_for_internals_item! {
        pub fn disc() -> &'static str {
            DISC
        }
    }
}

crate::model::pub_for_internals_item! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct DrawnBullet {
        pub shape: BulletShape,
        pub disc: Rect,
        pub glyph_box: f32,
        pub color: Color,
    }
}

impl DrawnBullet {
    crate::model::pub_for_internals_item! {
        pub fn from_ink_rect(
            shape: BulletShape,
            disc: Rect,
            glyph_box: f32,
            color: Color,
        ) -> Option<DrawnBullet> {
            (disc.width > 0.0 && disc.height > 0.0).then_some(DrawnBullet {
                shape,
                disc,
                glyph_box,
                color,
            })
        }
    }

    crate::model::pub_for_internals_item! {
        pub fn marker(self, width: f32) -> ShapedMarker {
            ShapedMarker {
                width,
                line: Some(MarkerInk::new(std::rc::Rc::new(self))),
            }
        }
    }

    crate::model::pub_for_internals_item! {
        pub fn quad(&self, origin: (f32, f32), line_height: f32) -> Quad {
            let top = origin.1 + (line_height - self.glyph_box) / 2.0;
            let cx = origin.0 + self.disc.x + self.disc.width / 2.0;
            let cy = top + self.disc.y + self.disc.height / 2.0;
            let diameter = (self.disc.width + self.disc.height) / 2.0;
            match self.shape {
                BulletShape::Circle => Quad {
                    rect: Rect::new(cx - diameter / 2.0, cy - diameter / 2.0, diameter, diameter),
                    radius: diameter / 2.0,
                    fill: Color::TRANSPARENT,
                    border_width: diameter * RING_OF_DIAMETER,
                    border: self.color,
                },
                BulletShape::Square => {
                    let side = diameter * std::f32::consts::PI.sqrt() / 2.0;
                    Quad::fill(
                        Rect::new(cx - side / 2.0, cy - side / 2.0, side, side),
                        self.color,
                    )
                }
            }
        }
    }

    crate::model::pub_for_internals_item! {
        #[must_use]
        pub fn in_color(self, color: Color) -> DrawnBullet {
            DrawnBullet { color, ..self }
        }
    }
}
