use crate::view::Rect;
use crate::view::paint::Quad;
use crate::view::shaper::{MarkerInk, ShapedMarker};
use crate::view::theme::Color;

pub(crate) const DISC: &str = "\u{2022}";

const RING_OF_DIAMETER: f32 = 2.0 / 9.0;

crate::model::pub_for_internals_item! {
    /// A list bullet drawn as a shape rather than a glyph, so a face
    /// without the character still shows it the size of its own disc.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BulletShape {
        /// CSS `circle`, `◦`: a ring with the disc's outer diameter.
        Circle,
        /// CSS `square`, `▪`: a filled square of the disc's area.
        Square,
    }
}

impl BulletShape {
    crate::model::pub_for_internals_item! {
        /// The shape a marker label is drawn as, if any: the circle and the
        /// square markers' characters.
        pub fn of_label(text: &str) -> Option<BulletShape> {
            match text {
                "\u{25E6}" => Some(BulletShape::Circle),
                "\u{25AA}" => Some(BulletShape::Square),
                _ => None,
            }
        }
    }

    crate::model::pub_for_internals_item! {
        /// What a shaper sets in place of the label to measure the disc: the
        /// face's own bullet, U+2022.
        pub fn disc() -> &'static str {
            DISC
        }
    }
}

crate::model::pub_for_internals_item! {
    /// A bullet a shaper measured against the face's own disc, which a
    /// front end paints as one quad ([`DrawnBullet::quad`]).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct DrawnBullet {
        /// Which shape.
        pub shape: BulletShape,
        /// The disc's ink box, its x from the label's left and its y from
        /// the top of the label's glyph box.
        pub disc: Rect,
        /// The label's glyph box height, its ascent and descent.
        pub glyph_box: f32,
        /// The ink.
        pub color: Color,
    }
}

impl DrawnBullet {
    crate::model::pub_for_internals_item! {
        /// The bullet whose disc's ink box is `disc`, in a label whose
        /// glyph box is `glyph_box` tall; `None` when the box is empty
        /// (the face drew no disc).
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
        /// The marker a shaper hands back for the bullet, as wide as the
        /// label (`width`).
        pub fn marker(self, width: f32) -> ShapedMarker {
            ShapedMarker {
                width,
                line: Some(MarkerInk::new(std::rc::Rc::new(self))),
            }
        }
    }

    crate::model::pub_for_internals_item! {
        /// The quad that draws the bullet for a marker whose row's top-left
        /// is `origin`, its glyph box centered in `line_height`, as every
        /// front end centers a label.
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
        /// The same bullet in another ink: a marker painted faded.
        #[must_use]
        pub fn in_color(self, color: Color) -> DrawnBullet {
            DrawnBullet { color, ..self }
        }
    }
}
