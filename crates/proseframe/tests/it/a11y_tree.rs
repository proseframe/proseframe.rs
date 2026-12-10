use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px,
};
use proseframe::document::testing::Chosen;
use proseframe::document::{Profile, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::extension::ViewGeometry;
use proseframe::gpui::EditorView;
use proseframe::model::{Block, Document, builtin, testing};
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::typography::Typography;
use serde_json::Value;

const LEFT: f32 = 70.0;
const TOP: f32 = 40.0;
const WIDTH: f32 = 500.0;
const HEIGHT: f32 = 300.0;

fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = 20.0;
    t.block_gap = 10.0;
    t.padding = 30.0;
    t.max_width = 360.0;
    t
}

fn document(count: usize) -> Document {
    let mut doc = testing::fresh();
    for i in 0..count {
        if i > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        let end = doc.len();
        doc.insert(
            end,
            &format!(
                "Speaker {i}: lorem ipsum dolor sit amet, consectetur adipiscing elit, \
                 sed do eiusmod tempor incididunt ut labore."
            ),
        )
        .unwrap();
    }
    testing::without_history(&mut doc)
}

struct Root {
    editor: Entity<EditorView>,
    fitted: bool,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let host = div().w(px(WIDTH)).child(self.editor.clone());
        let host = if self.fitted {
            host
        } else {
            host.h(px(HEIGHT))
        };
        div().size_full().pl(px(LEFT)).pt(px(TOP)).child(host)
    }
}

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    doc: proseframe::Document<Chosen>,
    view: Entity<EditorView>,
}

fn open(cx: &mut TestAppContext, blocks: usize, fitted: bool) -> Rig<'_> {
    open_with(cx, blocks, fitted, true)
}

fn open_with(cx: &mut TestAppContext, blocks: usize, fitted: bool, reader: bool) -> Rig<'_> {
    let slot: std::rc::Rc<std::cell::RefCell<Option<Entity<EditorView>>>> = Default::default();
    let filled = slot.clone();
    let document = document(blocks);
    let profile = Profile::new(
        "a11y-tree",
        document.schema().clone(),
        SurfaceConfig::rich_text(),
    );
    let session = Session::new("a11y-tree").with_clock(ManualClock::new(0));
    let doc = proseframe::Document::adopt(Chosen, document, profile, session).unwrap();
    let mounted = doc.clone();
    let (_root, cx) = cx.add_window_view(move |_, cx| {
        let editor = cx.new(|cx| {
            let mut view = EditorView::new(mounted, cx);
            view.style_mut().set_typography(typography());
            view.set_a11y_label("Source");
            if fitted {
                view.style_mut()
                    .set_sizing(Sizing::FitContent(FitContent::default()));
            }
            view
        });
        *filled.borrow_mut() = Some(editor.clone());
        Root { editor, fitted }
    });
    cx.run_until_parked();
    let view = slot.borrow().clone().expect("the root made its editor");
    if reader {
        assert!(
            cx.update(|window, _| window.simulate_a11y_activation()),
            "the test window plays a screen reader"
        );
    }
    let mut rig = Rig { cx, doc, view };
    rig.frame();
    rig
}

#[derive(Clone, Debug)]
struct Seen {
    id: u64,
    role: String,
    label: Option<String>,
    value: Option<String>,
    bounds: (f32, f32, f32, f32),
    placed: bool,
    children: Vec<String>,
}

impl Rig<'_> {
    fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn tree(&mut self) -> std::collections::HashMap<String, Seen> {
        let json = self
            .cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("the tree is active");
        let dump: Value = serde_json::from_str(&json).unwrap();
        let scale = dump["frame"]["scale_factor"].as_f64().unwrap() as f32;
        assert_eq!(scale, 2.0, "the test window's backing scale");
        dump["nodes"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, node)| {
                let b = &node["bounds"];
                let side = |name: &str| b[name].as_f64().unwrap_or(0.0) as f32 / scale;
                let text = |v: &Value| v.as_str().map(str::to_owned);
                (
                    key.clone(),
                    Seen {
                        id: text(&node["accesskit_id"])
                            .and_then(|id| id.parse().ok())
                            .expect("an id"),
                        role: text(&node["aria"]["role"]).unwrap_or_default(),
                        label: text(&node["aria"]["label"]),
                        value: text(&node["aria"]["value"]),
                        bounds: (side("x0"), side("y0"), side("x1"), side("y1")),
                        placed: b.is_object(),
                        children: node["children"]
                            .as_array()
                            .map(|c| c.iter().filter_map(text).collect())
                            .unwrap_or_default(),
                    },
                )
            })
            .collect()
    }

    fn editor_and_runs(&mut self) -> (Seen, Vec<Seen>) {
        let tree = self.tree();
        let editor = tree
            .values()
            .find(|node| {
                node.role == "MultilineTextInput" && node.label.as_deref() == Some("Source")
            })
            .cloned()
            .expect("the editor's node");
        let runs: Vec<Seen> = editor
            .children
            .iter()
            .map(|key| tree[key].clone())
            .filter(|node| node.role == "TextRun")
            .collect();
        assert!(!runs.is_empty());
        (editor, runs)
    }

    fn assert_runs_on_their_text(&mut self, runs: &[Seen]) -> usize {
        let view = self.view.clone();
        let exposed = self.cx.update(|_, cx| view.read(cx).exposed_text_runs());
        let runs: Vec<&Seen> = runs.iter().filter(|run| run.placed).collect();
        assert_eq!(
            exposed.len(),
            runs.len(),
            "one placed node per laid-out run"
        );
        for (seen, run) in runs.iter().zip(&exposed) {
            let value = seen.value.as_deref().unwrap_or_default();
            assert_eq!(
                value.trim_end_matches('\n'),
                run.value.trim_end_matches('\n')
            );
            let place = self
                .doc
                .with_editor(|editor| {
                    let doc = editor.document();
                    doc.place_at(doc.block(run.block).unwrap().range.start + 1 + run.char_start)
                })
                .unwrap();
            let caret = self
                .cx
                .update(|window, cx| {
                    view.update(cx, |view, _| view.bounds_for_place(&place, window))
                })
                .expect("a caret");
            let (x0, y0, _, y1) = seen.bounds;
            let near = |a: f32, b: f32| (a - b).abs() < 0.01;
            assert!(
                near(x0, f32::from(caret.origin.x)),
                "{:?} starts at x {x0}, its first character is painted at {:?}",
                run.value,
                caret.origin
            );
            assert!(
                y0 - 0.01 <= f32::from(caret.origin.y) && f32::from(caret.bottom()) <= y1 + 0.01,
                "{:?} spans {y0}..{y1}, its caret {:?}",
                run.value,
                caret
            );
        }
        runs.len()
    }
}

fn inside(inner: (f32, f32, f32, f32), outer: (f32, f32, f32, f32)) -> bool {
    let e = 0.01;
    inner.0 >= outer.0 - e
        && inner.1 >= outer.1 - e
        && inner.2 <= outer.2 + e
        && inner.3 <= outer.3 + e
}

#[gpui::test]
fn every_run_lies_on_its_text_inside_the_editor(cx: &mut TestAppContext) {
    let mut rig = open(cx, 3, false);
    let (editor, runs) = rig.editor_and_runs();
    assert_eq!(editor.bounds, (LEFT, TOP, LEFT + WIDTH, TOP + HEIGHT));
    for run in &runs {
        assert!(
            inside(run.bounds, editor.bounds),
            "{run:?} outside {editor:?}"
        );
        assert!(
            run.bounds.0 >= LEFT + (WIDTH - 360.0) / 2.0 - 0.01,
            "{run:?}"
        );
        assert!(
            run.bounds.2 <= LEFT + (WIDTH + 360.0) / 2.0 + 0.01,
            "{run:?}"
        );
    }
    assert!(runs.iter().any(|run| run.bounds.2 - run.bounds.0 > 300.0));
    rig.assert_runs_on_their_text(&runs);
}

#[gpui::test]
fn scrolled_runs_stay_on_their_text(cx: &mut TestAppContext) {
    let mut rig = open(cx, 12, false);
    let view = rig.view.clone();
    rig.cx
        .update(|_, cx| view.update(cx, |view, _| view.set_scroll_y(137.0)));
    rig.frame();
    assert_eq!(rig.cx.update(|_, cx| view.read(cx).scroll_y()), 137.0);
    let (editor, runs) = rig.editor_and_runs();
    assert!(rig.assert_runs_on_their_text(&runs) > 3);
    let shown: Vec<&Seen> = runs
        .iter()
        .filter(|run| run.bounds.3 > editor.bounds.1 && run.bounds.1 < editor.bounds.3)
        .collect();
    assert!(shown.len() > 3);
    for run in shown {
        assert!(
            run.bounds.0 >= editor.bounds.0 && run.bounds.2 <= editor.bounds.2,
            "{run:?} in {editor:?}"
        );
    }
}

#[gpui::test]
fn a_fitted_editors_runs_lie_inside_it(cx: &mut TestAppContext) {
    let mut rig = open(cx, 3, true);
    let (editor, runs) = rig.editor_and_runs();
    assert!(
        editor.bounds.3 - editor.bounds.1 < HEIGHT,
        "fitted: {editor:?}"
    );
    for run in &runs {
        assert!(
            inside(run.bounds, editor.bounds),
            "{run:?} outside {editor:?}"
        );
    }
    rig.assert_runs_on_their_text(&runs);
}

#[gpui::test]
fn the_editors_value_is_the_text_its_runs_read(cx: &mut TestAppContext) {
    let mut rig = open(cx, 2, false);
    let (editor, runs) = rig.editor_and_runs();
    let joined: String = runs.iter().filter_map(|run| run.value.clone()).collect();
    assert_eq!(editor.value.as_deref(), Some(joined.as_str()));
    assert!(joined.contains("labore.\nSpeaker 1: lorem"), "{joined:?}");
    assert!(!joined.ends_with('\n'));
}

#[gpui::test]
fn the_whole_document_is_read_and_only_laid_out_runs_are_placed(cx: &mut TestAppContext) {
    let mut rig = open(cx, 80, false);
    let text: Vec<String> = rig
        .doc
        .with_editor(|editor| {
            let doc = editor.document();
            (0..doc.block_count())
                .map(|i| doc.block_text(i).unwrap_or_default())
                .collect()
        })
        .unwrap();
    let (editor, runs) = rig.editor_and_runs();
    assert_eq!(editor.value.as_deref(), Some(text.join("\n").as_str()));
    let joined: String = runs.iter().filter_map(|run| run.value.clone()).collect();
    assert_eq!(joined, text.join("\n"));
    assert!(
        runs.iter().any(|run| !run.placed),
        "the end is not laid out"
    );
    assert!(rig.assert_runs_on_their_text(&runs) > 3);
}

#[gpui::test]
fn no_runs_are_built_with_no_screen_reader_connected(cx: &mut TestAppContext) {
    let mut rig = open_with(cx, 80, false, false);
    rig.frame();
    let view = rig.view.clone();
    let built = rig
        .cx
        .update(|_, cx| view.read(cx).layout().spoken_blocks_built());
    assert_eq!(built, 0);
    assert!(
        rig.cx
            .update(|window, _| window.debug_a11y_tree_json())
            .is_none()
    );
}

#[gpui::test]
fn scroll_into_view_on_a_run_not_laid_out_brings_it_into_the_box(cx: &mut TestAppContext) {
    use gpui::VisualContext;
    use gpui::accesskit::{Action, ActionData, ActionRequest, NodeId, ScrollHint, TreeId};
    let mut rig = open(cx, 80, false);
    let first_of = |runs: &[Seen]| {
        runs.iter()
            .find(|run| {
                run.value
                    .as_deref()
                    .is_some_and(|v| v.starts_with("Speaker 70:"))
            })
            .cloned()
            .expect("block 70's first run")
    };
    let (_, runs) = rig.editor_and_runs();
    let far = first_of(&runs);
    assert!(!far.placed);
    let window = rig.cx.window_handle();
    let request = ActionRequest {
        action: Action::ScrollIntoView,
        target_tree: TreeId::ROOT,
        target_node: NodeId(far.id),
        data: Some(ActionData::ScrollHint(ScrollHint::TopEdge)),
    };
    assert!(rig.cx.simulate_a11y_action(window, request));
    rig.frame();
    let (editor, runs) = rig.editor_and_runs();
    let now = first_of(&runs);
    assert_eq!(now.id, far.id, "a block's first run keeps its node");
    assert!(now.placed);
    assert!(inside(now.bounds, editor.bounds), "{now:?} in {editor:?}");
}
