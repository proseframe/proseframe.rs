#![allow(unreachable_pub)]
#![allow(dead_code)]

pub mod geometry;
pub mod pattern_colors;
pub mod right_to_left;

use proseframe::extension::a11y::{RunGeometry, TextRunNode};

pub trait Laid {
    fn laid(&self) -> &RunGeometry;
}

impl Laid for TextRunNode {
    fn laid(&self) -> &RunGeometry {
        self.geometry.as_ref().expect("a run of a laid-out block")
    }
}
