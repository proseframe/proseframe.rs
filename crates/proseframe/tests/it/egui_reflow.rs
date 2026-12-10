use crate::egui_common as common;

use std::cell::Cell;
use std::rc::Rc;

use common::{Handle, PIXELS_PER_POINT, context, engine};
use proseframe::document::EditOptions;
use proseframe::egui::EditorWidget;
use proseframe::egui::shaper::EguiLine;
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::model::{BlockType, Contents, testing};
use proseframe::view::clock::ManualClock;

const SIZE: [f32; 2] = [420.0, 600.0];

struct Switch {
    on: Rc<Cell<bool>>,
    ranges: Vec<HiddenRange>,
}

impl HiddenText for Switch {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        if self.on.get() {
            self.ranges.clone()
        } else {
            Vec::new()
        }
    }
}

struct Rig {
    ctx: egui::Context,
    doc: Handle,
    widget: EditorWidget,
    clock: ManualClock,
    on: Rc<Cell<bool>>,
    time: f64,
    shapes: Vec<egui::epaint::ClippedShape>,
}

fn rig() -> Rig {
    let mut doc = testing::fresh();
    doc.insert(
        1,
        "so um we went down to the river on uh saturday early and it was cold",
    )
    .unwrap();
    doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
    doc.insert(doc.len(), "the mist sat on the water until almost ten")
        .unwrap();
    doc.take_changes();
    let text = doc.block_text(0).unwrap();
    let ranges = ["um ", "uh "]
        .iter()
        .map(|w| {
            let at = 1 + text.find(w).unwrap();
            HiddenRange::omitted(at..at + w.len())
        })
        .collect();
    let on = Rc::new(Cell::new(false));
    let ctx = context();
    let (doc, mut widget) = common::mounted(doc, SurfaceConfig::rich_text(), &ctx);
    let clock = ManualClock::new(0);
    widget.front_end_mut().set_clock(clock.clone());
    widget.front_end_mut().set_reduced_motion(false);
    engine(&doc, |editor| {
        editor.set_hidden_text(
            "switch",
            Rc::new(Switch {
                on: on.clone(),
                ranges,
            }),
        )
    });
    widget.style_mut().set_reflow(true);
    let mut rig = Rig {
        ctx,
        doc,
        widget,
        clock,
        on,
        time: 1.0,
        shapes: Vec::new(),
    };
    rig.pass(Vec::new());
    rig.pass(Vec::new());
    rig
}

impl Rig {
    fn pass(&mut self, events: Vec<egui::Event>) {
        self.time += 0.016;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(SIZE[0], SIZE[1]),
            )),
            time: Some(self.time),
            events,
            ..egui::RawInput::default()
        };
        let ctx = self.ctx.clone();
        let widget = &mut self.widget;
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            widget.show_in(ui, rect);
        });
        output.textures_delta.clear();
        self.shapes = output.shapes.clone();
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    }

    fn switch(&mut self, on: bool) {
        self.on.set(on);
        engine(&self.doc, |editor| editor.rehide());
        self.pass(Vec::new());
    }

    fn length(&self) -> u64 {
        let length = self.widget.front_end().reflow().length();
        u64::try_from(length.expect("a motion runs").as_millis()).unwrap()
    }

    fn vertices(&self) -> Vec<(egui::Pos2, egui::Color32)> {
        self.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) => Some(mesh.vertices.iter().map(|v| (v.pos, v.color))),
                _ => None,
            })
            .flatten()
            .collect()
    }
}

fn move_the_last_word_down(rig: &mut Rig) {
    rig.widget.animate_next_edit();
    rig.doc
        .edit(EditOptions::undoable("Move a word down"), |w| {
            let (second, cold) = {
                let read = w.read();
                let blocks: Vec<_> = read.blocks().collect();
                (blocks[1].id().clone(), blocks[0].find("cold").unwrap())
            };
            let met = w.join(&second)?;
            w.insert(&met, " ")?;
            let cold = w.moved(cold.start()).unwrap();
            let space = w.read().range(&cold.before(1).unwrap(), &cold).unwrap();
            let at = w.delete(&space)?;
            w.split(&at, BlockType::Paragraph)?;
            Ok::<_, proseframe::document::Error>(())
        })
        .unwrap();
    rig.pass(Vec::new());
}

fn assert_each_moving_glyph_is_drawn_where_the_motion_has_it(rig: &Rig, what: &str) {
    let moment = rig.widget.front_end().reflow().moment().expect("moving");
    let mut draws = Vec::new();
    moment.glyphs(&mut draws);
    let origin = rig.widget.origin();
    let vertices = rig.vertices();
    let mut checked = 0;
    for d in draws.iter().filter(|d| d.opacity > 0.05) {
        let line = moment.reflow().lines[d.line]
            .downcast::<EguiLine>()
            .expect("egui's own line");
        let row = &line.galley.rows[d.at.run].row;
        let glyph = &row.glyphs[d.at.glyph];
        if glyph.uv_rect.is_nothing() {
            continue;
        }
        let at_rest = row.visuals.mesh.vertices[glyph.first_vertex as usize];
        let expected = egui::pos2(
            at_rest.pos.x + d.x - glyph.pos.x + origin.0,
            at_rest.pos.y + d.y - glyph.pos.y + origin.1,
        );
        let color = at_rest.color.gamma_multiply(d.opacity);
        assert!(
            vertices
                .iter()
                .any(|(pos, c)| (pos.x - expected.x).abs() < 0.01
                    && (pos.y - expected.y).abs() < 0.01
                    && *c == color),
            "{what}: no quad for {d:?} at {expected:?} in {color:?}"
        );
        checked += 1;
    }
    assert!(checked > 10, "{what}: {checked} glyphs checked");
}

type Change = (&'static str, fn(&mut Rig));

#[test]
fn egui_draws_every_moving_glyph_where_the_motion_has_it() {
    let changes: [Change; 2] = [
        ("hidden words", |rig| rig.switch(true)),
        ("a host's edit", move_the_last_word_down),
    ];
    for (what, change) in changes {
        let mut rig = rig();
        change(&mut rig);
        let length = rig.length();
        for _ in 0..3 {
            rig.clock.advance(length / 4);
            rig.pass(Vec::new());
            assert_each_moving_glyph_is_drawn_where_the_motion_has_it(&rig, what);
        }
    }
}
