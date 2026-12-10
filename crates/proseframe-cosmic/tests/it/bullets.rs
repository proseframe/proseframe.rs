use proseframe::model::BlockType;
use proseframe::view::theme::Theme;
use proseframe_cosmic::documents::block;
use proseframe_cosmic::render::Surface;
use tiny_skia::Pixmap;

use crate::common::shaper;

const SCALE: f32 = 4.0;
const EDGE_TOLERANCE_PX: f32 = 0.5;

#[derive(Debug, Clone, Copy)]
struct Ink {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Ink {
    fn moved(self, dx: f32, dy: f32) -> Ink {
        Ink {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right + dx,
            bottom: self.bottom + dy,
        }
    }

    fn center(self) -> (f32, f32) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    fn size(self) -> (f32, f32) {
        (self.right - self.left, self.bottom - self.top)
    }
}

struct Rendered {
    surface: Surface,
    pixmap: Pixmap,
}

impl Rendered {
    fn nested_bullets(theme: Theme) -> Rendered {
        let mut doc = proseframe::model::testing::fresh();
        let mut first = true;
        for (depth, text) in ["Disc", "Circle", "Square"].into_iter().enumerate() {
            block(
                &mut doc,
                &mut first,
                BlockType::bullet(depth as u8),
                &[(text, &[])],
            );
        }
        doc.take_changes();
        let mut surface = Surface::new(doc, shaper(), theme, (320.0, 160.0));
        surface.set_scale(SCALE);
        let pixmap = surface.render();
        Rendered { surface, pixmap }
    }

    fn inked(&self, x: u32, y: u32) -> bool {
        self.pixmap.pixel(x, y) != self.pixmap.pixel(0, 0)
    }

    fn row(&mut self, block: usize) -> (f32, f32) {
        let padding = self.surface.layout.typography().padding;
        let top = padding + self.surface.layout.block_top(block);
        let laid = self.surface.layout.block_layout(block).expect("laid out");
        (top + laid.text_y, top + laid.text_y + laid.row_top(1))
    }

    fn marker(&mut self, block: usize) -> Ink {
        let (top, bottom) = self.row(block);
        let rows = (top * SCALE) as u32..(bottom * SCALE) as u32;
        let column = |x: u32| {
            rows.clone()
                .filter(|&y| self.inked(x, y))
                .collect::<Vec<_>>()
        };
        let left = (0..self.pixmap.width())
            .find(|&x| !column(x).is_empty())
            .unwrap_or_else(|| panic!("block {block} has no ink"));
        let right = (left..self.pixmap.width())
            .find(|&x| column(x).is_empty())
            .unwrap_or(self.pixmap.width());
        let ys: Vec<u32> = (left..right).flat_map(column).collect();
        let (y0, y1) = (ys.iter().min().unwrap(), ys.iter().max().unwrap());
        Ink {
            left: left as f32 / SCALE,
            top: *y0 as f32 / SCALE,
            right: right as f32 / SCALE,
            bottom: (y1 + 1) as f32 / SCALE,
        }
    }

    fn inked_at(&self, (x, y): (f32, f32)) -> bool {
        self.inked((x * SCALE) as u32, (y * SCALE) as u32)
    }
}

#[test]
fn a_nested_circle_and_square_bullet_are_drawn_to_the_face_s_own_disc() {
    for theme in [Theme::light(), Theme::dark()] {
        let mut page = Rendered::nested_bullets(theme);
        let disc = page.marker(0);
        let circle = page.marker(1);
        let square = page.marker(2);
        let indent =
            |page: &Rendered, block: usize| page.surface.layout.block_layout(block).unwrap().text_x;
        let back = |page: &mut Rendered, ink: Ink, block: usize| {
            let dx = indent(page, block) - indent(page, 0);
            let dy = page.row(block).0 - page.row(0).0;
            ink.moved(-dx, -dy)
        };
        let (ring, filled) = (back(&mut page, circle, 1), back(&mut page, square, 2));
        for (edge, got, want) in [
            ("left", ring.left, disc.left),
            ("top", ring.top, disc.top),
            ("right", ring.right, disc.right),
            ("bottom", ring.bottom, disc.bottom),
        ] {
            assert!(
                (got - want).abs() <= EDGE_TOLERANCE_PX,
                "the circle's {edge} edge is at {got}, the disc's at {want}: {ring:?} {disc:?}"
            );
        }
        let (sx, sy) = filled.center();
        let (dx, dy) = disc.center();
        assert!(
            (sx - dx).abs() <= EDGE_TOLERANCE_PX && (sy - dy).abs() <= EDGE_TOLERANCE_PX,
            "the square is centered at {:?}, the disc at {:?}",
            filled.center(),
            disc.center()
        );
        let diameter = (disc.size().0 + disc.size().1) / 2.0;
        let equal_area = diameter * std::f32::consts::PI.sqrt() / 2.0;
        let (side_x, side_y) = filled.size();
        for side in [side_x, side_y] {
            assert!(
                (side - equal_area).abs() <= 2.0 * EDGE_TOLERANCE_PX,
                "the square's side is {side}, not the {equal_area} of a square with the disc's area"
            );
        }
        assert!(
            !page.inked_at(circle.center()),
            "the circle is a ring, open in the middle"
        );
        assert!(page.inked_at(square.center()), "the square is filled");
    }
}
