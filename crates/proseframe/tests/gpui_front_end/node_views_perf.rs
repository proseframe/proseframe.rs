use crate::mounted::typography;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, Styled, TestAppContext, Window, div, px,
};
use proseframe::engine::SurfaceConfig;
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::{GpuiNodeView, ViewGeometry};
use proseframe::extension::{MeasureText, Painter};
use proseframe::gpui::EditorView;
use proseframe::model::{Block, BlockSpec, Document, Schema, testing};
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::theme::Color;

const PARAGRAPHS: usize = 200;
const FRAMES: usize = 60;

fn document() -> Document {
    let mut schema = Schema::builtin();
    schema.add_block(BlockSpec::container("aside")).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    for i in 0..PARAGRAPHS {
        let block = if i % 5 == 0 {
            Block::new("paragraph").within("aside")
        } else {
            Block::new("paragraph")
        };
        if i == 0 {
            doc.set_block_type(0, block).unwrap();
        } else {
            doc.split_block(doc.len(), block).unwrap();
        }
        doc.insert(doc.len(), &format!("paragraph {i}, a line of a few words"))
            .unwrap();
    }
    doc.take_changes();
    doc
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Config {
    None,
    PaintOnly,
    Hosted,
}

struct Aside {
    host: bool,
    builds: Rc<Cell<usize>>,
}

impl NodeView for Aside {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::new(24.0, 8.0, 12.0, 12.0)
    }

    fn paint(&self, _node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        painter.fill_bordered_rect(frame, 6.0, Color::rgb(0xf4f4f4), 1.0, Color::rgb(0xdddddd));
    }
}

impl GpuiNodeView for Aside {
    fn element(
        &self,
        _node: &NodeInfo<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        if !self.host {
            return None;
        }
        self.builds.set(self.builds.get() + 1);
        Some(
            div()
                .size_full()
                .child(div().id("hover").absolute().size_full().hover(|s| s))
                .child(
                    div()
                        .id("button")
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(20.0))
                        .h(px(20.0))
                        .block_mouse_except_scroll()
                        .on_mouse_down(MouseButton::Left, |_, _, _| {}),
                )
                .into_any_element(),
        )
    }
}

struct Root {
    editor: Entity<EditorView>,
    height: f32,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .w(px(600.0))
                .h(px(self.height))
                .child(self.editor.clone()),
        )
    }
}

fn measure(cx: &mut TestAppContext, config: Config, height: f32) -> (Duration, f64, usize) {
    let builds = Rc::new(Cell::new(0));
    let counter = builds.clone();
    let document = document();
    let mut surface = SurfaceConfig::rich_text();
    surface.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
    let doc = crate::mounted::handle(document, surface, &ManualClock::new(0));
    let (root, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| {
            let mut view = crate::mounted::view(&doc, typography(), cx);
            if config != Config::None {
                view.nodes().set_node_view(
                    "aside",
                    Rc::new(Aside {
                        host: config == Config::Hosted,
                        builds: counter,
                    }),
                );
            }
            view
        });
        Root { editor, height }
    });
    cx.run_until_parked();
    let editor = cx.update(|_, cx| root.read(cx).editor.clone());
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    builds.set(0);
    let mut times = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        let started = Instant::now();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        times.push(started.elapsed());
    }
    times.sort();
    let exposed = cx.update(|_, cx| editor.read(cx).exposed_nodes().len());
    (
        times[times.len() / 2],
        builds.get() as f64 / FRAMES as f64,
        exposed,
    )
}

#[gpui::test]
#[ignore = "a measurement: run in release with --ignored --nocapture"]
fn hosting_node_elements_costs_one_build_per_exposed_node_per_frame(cx: &mut TestAppContext) {
    for (label, height) in [("every node exposed", 7_000.0), ("a 600 px window", 600.0)] {
        let (none, _, _) = measure(cx, Config::None, height);
        let (paint_only, built, exposed) = measure(cx, Config::PaintOnly, height);
        assert_eq!(built, 0.0);
        let (hosted, built, hosted_exposed) = measure(cx, Config::Hosted, height);
        assert_eq!(exposed, hosted_exposed);
        assert_eq!(
            built, exposed as f64,
            "one build of the element per exposed node per frame"
        );
        println!(
            "{label}: {exposed} nodes exposed; median frame: no view {none:?}, \
             paint only {paint_only:?}, hosted {hosted:?} ({built} builds a frame)"
        );
    }
}
