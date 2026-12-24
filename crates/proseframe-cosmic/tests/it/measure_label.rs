use std::cell::Cell;
use std::rc::Rc;

use proseframe::extension::{Canvas, Extension, Layer, Painter, Slot};
use proseframe::view::Rect;
use proseframe::view::theme::Color;
use tiny_skia::Pixmap;

const INK: Color = Color {
    r: 1.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

const BOX: (f32, f32, f32) = (40.0, 40.0, 30.0);

struct Labels {
    family: String,
    widths: Rc<Cell<(f32, f32)>>,
}

impl Extension for Labels {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::AboveCaret.into()]
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        let short = canvas.measure_label("Note", &self.family, 14.0);
        let long = canvas.measure_label("A longer note", &self.family, 14.0);
        self.widths.set((short, long));
        let (ox, oy) = canvas.origin();
        let (x, y, height) = BOX;
        canvas.draw_label(
            Rect::new(x - ox, y - oy, long, height),
            "A longer note",
            &self.family,
            14.0,
            INK,
        );
    }
}

fn inked_columns(page: &Pixmap) -> Option<(u32, u32)> {
    let mut span: Option<(u32, u32)> = None;
    let (top, bottom) = (BOX.1 as u32, (BOX.1 + BOX.2) as u32);
    for y in top..bottom {
        for x in 0..page.width() {
            let pixel = page.pixels()[(y * page.width() + x) as usize];
            if pixel.red() > 60 && pixel.blue() < 40 {
                span = Some(match span {
                    Some((a, b)) => (a.min(x), b.max(x)),
                    None => (x, x),
                });
            }
        }
    }
    span
}

#[test]
fn a_measured_label_is_as_wide_as_the_label_drawn() {
    let page = proseframe_cosmic::pages::page("article-light").expect("the article page");
    let mut surface = page.surface();
    let widths = Rc::new(Cell::new((0.0, 0.0)));
    let family = surface.layout.typography().family.clone();
    surface.extensions_mut().push(Box::new(Labels {
        family,
        widths: widths.clone(),
    }));
    let page = surface.render();

    let (short, long) = widths.get();
    assert!(short > 0.0 && long > short, "{short} then {long}");
    let (left, right) = inked_columns(&page).expect("the label was drawn");
    assert!((left as f32) >= BOX.0 - 1.0, "starts in the box: {left}");
    assert!(
        (right as f32) <= BOX.0 + long + 2.0,
        "ends in the box: {right} against {}",
        BOX.0 + long
    );
    assert!(
        (right as f32) >= BOX.0 + long - 6.0,
        "and fills it: {right} against {}",
        BOX.0 + long
    );
}
