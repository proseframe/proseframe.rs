#[cfg(feature = "gpui")]
use gpui::accesskit;

#[cfg(feature = "gpui")]
pub(crate) fn reading_order(
    elements: &[accesskit::NodeId],
    hosted: &[(usize, usize)],
    runs: &[(accesskit::NodeId, usize)],
) -> Option<Vec<accesskit::NodeId>> {
    if elements.len() != hosted.len() {
        return None;
    }
    let mut after: Vec<(usize, usize, accesskit::NodeId)> = hosted
        .iter()
        .zip(elements)
        .map(|(&(last, level), &id)| (last, level, id))
        .collect();
    after.sort_by_key(|&(last, level, _)| (last, std::cmp::Reverse(level)));
    let mut out = Vec::with_capacity(elements.len() + runs.len());
    let mut next = 0;
    for &(id, block) in runs {
        while let Some(&(last, _, element)) = after.get(next)
            && last < block
        {
            out.push(element);
            next += 1;
        }
        out.push(id);
    }
    out.extend(after[next..].iter().map(|&(_, _, element)| element));
    Some(out)
}

#[cfg(all(target_os = "macos", feature = "gpui"))]
pub(crate) fn install_macos_focus_forwarder() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for name in ["GPUIWindow", "GPUIPanel"] {
            let Some(class) = objc2::runtime::AnyClass::get(name) else {
                continue;
            };
            let sel = objc2::sel!(accessibilityFocusedUIElement);
            if class.instance_methods().iter().any(|m| m.name() == sel) {
                continue;
            }
            // Safety: the class is a subclass of `NSWindow` (GPUI builds
            // both from `NSWindow` / `NSPanel`), this crate is linked into
            // the binary for its lifetime, and the method is added once.
            unsafe { accesskit_macos::add_focus_forwarder_to_window_class(name) };
        }
    });
}

#[cfg(not(all(target_os = "macos", feature = "gpui")))]
pub(crate) fn install_macos_focus_forwarder() {}

#[cfg(all(test, feature = "gpui"))]
mod tests {
    use super::*;
    use crate::view::a11y::TextRunNode;
    use crate::view::seam::run_key;
    use gpui::accesskit::Role;

    trait Laid {
        fn laid(&self) -> &crate::view::a11y::RunGeometry;
    }

    impl Laid for crate::view::a11y::TextRunNode {
        fn laid(&self) -> &crate::view::a11y::RunGeometry {
            self.geometry.as_ref().expect("a run of a laid-out block")
        }
    }
    use crate::document::testing::Chosen;
    use crate::document::{Profile, Session};
    use crate::engine::{Command, Granularity, SurfaceConfig};
    use crate::gpui::EditorView;
    use crate::model::{BlockType, Document, testing};
    use crate::view::typography::Typography;
    use gpui::{
        AppContext, Entity, IntoElement, TestAppContext, VisualTestContext, point, px, size,
    };

    fn paragraphs(lines: &[&str]) -> Document {
        let mut doc = testing::fresh();
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
            }
            doc.insert(doc.len(), line).unwrap();
        }
        doc.take_changes();
        doc
    }

    fn open(
        cx: &mut TestAppContext,
        document: Document,
    ) -> (
        &mut VisualTestContext,
        Entity<EditorView>,
        crate::Document<Chosen>,
    ) {
        let profile = Profile::new(
            "a11y",
            document.schema().clone(),
            SurfaceConfig::rich_text(),
        );
        let doc = crate::Document::adopt(Chosen, document, profile, Session::new("a11y")).unwrap();
        let cx = cx.add_empty_window();
        let view = cx.update(|_, cx| {
            cx.new(|cx| {
                let mut view = EditorView::new(doc.clone(), cx);
                view.style_mut()
                    .set_typography(Typography::with_family("Mono", None));
                view
            })
        });
        draw(cx, &view);
        (cx, view, doc)
    }

    fn draw(cx: &mut VisualTestContext, view: &Entity<EditorView>) {
        let element = view.clone();
        cx.draw(
            point(px(0.0), px(0.0)),
            size(px(600.0), px(400.0)),
            |_, _| element.into_any_element(),
        );
        cx.run_until_parked();
    }

    fn key_of(cx: &mut VisualTestContext, view: &Entity<EditorView>, value: &str) -> u64 {
        let runs = cx.update(|_, cx| view.read(cx).exposed_text_runs());
        let found: Vec<&TextRunNode> = runs.iter().filter(|run| run.value == value).collect();
        assert_eq!(found.len(), 1, "one run reads {value:?}");
        run_key(found[0], found[0].chunk)
    }

    fn execute(cx: &mut VisualTestContext, view: &Entity<EditorView>, command: Command) {
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.execute(command).unwrap();
                cx.notify();
            })
        });
        draw(cx, view);
    }

    fn merge(
        cx: &mut VisualTestContext,
        view: &Entity<EditorView>,
        doc: &crate::Document<Chosen>,
        peer: &mut Document,
    ) {
        doc.with_editor(|editor| editor.merge(peer).unwrap())
            .unwrap();
        draw(cx, view);
    }

    fn text_start(cx: &mut VisualTestContext, view: &Entity<EditorView>, index: usize) -> usize {
        cx.update(|_, cx| {
            view.read(cx)
                .read_engine(|editor| editor.document().block(index).unwrap().range.start + 1)
        })
    }

    fn block_text(cx: &mut VisualTestContext, view: &Entity<EditorView>, index: usize) -> String {
        cx.update(|_, cx| {
            view.read(cx)
                .read_engine(|editor| editor.document().block_text(index).unwrap_or_default())
        })
    }

    #[gpui::test]
    fn a_named_inline_is_a_node_over_its_runs(cx: &mut TestAppContext) {
        use crate::document::Feature;
        use crate::model::{InlineSpec, Schema};
        use crate::view::inline::{InlineKind, InlineNodeInfo, InlineNodeView, InlineRole};
        use std::collections::{BTreeMap, HashMap};

        struct Cite;
        impl InlineNodeView for Cite {
            fn accessible_name(&self, node: &InlineNodeInfo<'_>, doc: &Document) -> Option<String> {
                let InlineKind::Container(container) = node.kind else {
                    return None;
                };
                Some(format!("Citation: {}", doc.text_range(container.content())))
            }
            fn accessible_role(&self, _: &InlineNodeInfo<'_>, _: &Document) -> InlineRole {
                InlineRole::BibliographyReference
            }
        }

        let mut schema = Schema::builtin();
        schema
            .add_inline(InlineSpec::container("cite").content("text*").unwrap())
            .unwrap();
        let mut doc = testing::fresh_with_schema(schema);
        doc.insert(1, "as shown Desmond 2016 here").unwrap();
        let cite = doc.wrap_inline(10..22, "cite", &BTreeMap::new()).unwrap();
        doc.take_changes();
        let (cx, view, doc) = open(cx, doc);
        doc.add_feature(Feature::new("cite").inline_view("cite", Cite))
            .unwrap();
        draw(cx, &view);
        let accessible = cx.update(|_, cx| view.update(cx, |view, _| view.exposed_accessible()));
        let frame = &accessible.snapshot;
        assert_eq!(frame.inlines.len(), 1, "{:?}", frame.runs);
        assert_eq!(frame.inlines[0].id, cite);

        let tree = accessible.tree("", 1.0, &accesskit::NodeId);
        let run_id = |run: &TextRunNode, chunk: usize| accesskit::NodeId(run_key(run, chunk));
        let top: Vec<(accesskit::NodeId, usize)> =
            tree.root.children().iter().map(|&id| (id, 0)).collect();
        let nodes: Vec<(accesskit::NodeId, accesskit::Node)> = tree
            .nodes
            .into_iter()
            .map(|node| (node.id, node.node))
            .collect();
        let inline = nodes
            .iter()
            .find(|(_, node)| node.role() == Role::DocBiblioRef)
            .map(|(id, _)| *id)
            .expect("the citation's node");
        let by_id: HashMap<accesskit::NodeId, accesskit::Node> = nodes.into_iter().collect();
        assert_eq!(
            by_id.len(),
            frame.runs.len() + 1,
            "one node each, no id twice"
        );

        let id = inline;
        let node = &by_id[&id];
        assert_eq!(node.role(), Role::DocBiblioRef);
        assert_eq!(node.label(), Some("Citation: Desmond 2016"));
        let bounds = node.bounds().expect("bounds");
        let runs = &frame.runs[frame.inlines[0].runs.clone()];
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert!(run.value.contains("Desmond 2016"), "{:?}", run.value);
        assert!(bounds.width() > 0.0);
        assert_eq!(
            (bounds.x0, bounds.y0, bounds.x1, bounds.y1),
            (
                f64::from(run.laid().bounds.x),
                f64::from(run.laid().bounds.y),
                f64::from(run.laid().bounds.right()),
                f64::from(run.laid().bounds.bottom())
            )
        );
        let child = run_id(run, run.chunk);
        assert_eq!(node.children(), [child]);
        assert_eq!(by_id[&child].role(), Role::TextRun);

        let top: Vec<accesskit::NodeId> = top.into_iter().map(|(id, _)| id).collect();
        assert_eq!(top.len(), 3, "{:?}", frame.children);
        assert_eq!(top[1], id);
        assert!(!top.contains(&child));
        for id in [top[0], top[2]] {
            assert_eq!(by_id[&id].role(), Role::TextRun);
        }
        let mut parents: HashMap<accesskit::NodeId, usize> = HashMap::new();
        for id in top.iter().chain(node.children()) {
            *parents.entry(*id).or_default() += 1;
        }
        for run in &frame.runs {
            assert_eq!(parents.get(&run_id(run, run.chunk)), Some(&1));
        }
    }

    #[gpui::test]
    fn the_platform_reads_the_pushed_nodes_on_their_text(cx: &mut TestAppContext) {
        use std::collections::HashMap;
        let (cx, view, _) = open(
            cx,
            paragraphs(&["Speaker A: lorem.", "", "Speaker B: ipsum."]),
        );
        let accessible = cx.update(|_, cx| view.update(cx, |view, _| view.exposed_accessible()));
        let frame = &accessible.snapshot;
        let ids: HashMap<u64, u64> = frame
            .runs
            .iter()
            .enumerate()
            .map(|(i, run)| (run_key(run, run.chunk), 10 + i as u64))
            .collect();
        let scale = 2.0;
        let id = |key: u64| accesskit::NodeId(ids.get(&key).copied().unwrap_or(9));
        let tree = accessible.tree("", scale, &id);
        let top: Vec<(accesskit::NodeId, usize)> =
            tree.root.children().iter().map(|&id| (id, 0)).collect();
        let nodes: Vec<(accesskit::NodeId, accesskit::Node)> = tree
            .nodes
            .into_iter()
            .map(|node| (node.id, node.node))
            .collect();
        let (root, editor) = (accesskit::NodeId(1), accesskit::NodeId(2));
        let mut window = accesskit::Node::new(Role::Window);
        window.set_children(vec![editor]);
        let mut input = accesskit::Node::new(Role::MultilineTextInput);
        input.set_children(top.iter().map(|&(id, _)| id).collect::<Vec<_>>());
        let mut all = vec![(root, window), (editor, input)];
        all.extend(nodes);
        let tree = accesskit_consumer::Tree::new(
            accesskit::TreeUpdate {
                nodes: all,
                tree: Some(accesskit::Tree::new(root)),
                tree_id: accesskit::TreeId::ROOT,
                focus: editor,
            },
            true,
        );
        let node = tree
            .state()
            .node_by_tree_local_id(editor, accesskit::TreeId::ROOT)
            .unwrap();
        assert_eq!(
            node.document_range().text(),
            "Speaker A: lorem.\n\nSpeaker B: ipsum."
        );
        let second = node.line_range_from_index(1).unwrap();
        assert_eq!(second.text(), "\n", "the empty paragraph is a line");
        let third = node.line_range_from_index(2).unwrap();
        assert!(third.start().is_paragraph_start());

        let run = &frame.runs[2];
        assert_eq!(run.value, "Speaker B: ipsum.");
        let at = node.text_position_from_global_usv_index(19 + 8).unwrap();
        let mut range = at.to_degenerate_range();
        range.set_end(at.forward_to_character_end());
        assert_eq!(range.text(), "B");
        let boxes = range.bounding_boxes();
        assert_eq!(boxes.len(), 1);
        let x = run.laid().bounds.x + run.laid().character_positions[8];
        let near = |a: f64, b: f32| (a - f64::from(b * scale)).abs() < 0.01;
        assert!(near(boxes[0].x0, x), "{:?} against {x}", boxes[0]);
        assert!(
            near(boxes[0].x1, x + run.laid().character_widths[8]),
            "{:?}",
            boxes[0]
        );
        assert!(near(boxes[0].y0, run.laid().bounds.y), "{:?}", boxes[0]);
        assert!(
            near(boxes[0].y1, run.laid().bounds.bottom()),
            "{:?}",
            boxes[0]
        );
    }

    #[test]
    fn a_hosted_element_reads_after_its_nodes_text() {
        use gpui::accesskit::NodeId;
        let runs: Vec<(NodeId, usize)> = (0..5).map(|b| (NodeId(100 + b as u64), b)).collect();
        let elements = [NodeId(1), NodeId(2)];
        let hosted = [(2, 0), (2, 1)];
        let order = reading_order(&elements, &hosted, &runs).unwrap();
        assert_eq!(
            order,
            [
                NodeId(100),
                NodeId(101),
                NodeId(102),
                NodeId(2),
                NodeId(1),
                NodeId(103),
                NodeId(104),
            ]
        );
        let order = reading_order(&[NodeId(9)], &[(7, 0)], &runs).unwrap();
        assert_eq!(order.last(), Some(&NodeId(9)));
        assert_eq!(reading_order(&[], &hosted, &runs), None);
    }

    #[gpui::test]
    fn a_paragraph_keeps_its_node_while_the_user_adds_and_removes_blocks_above(
        cx: &mut TestAppContext,
    ) {
        let (cx, view, _) = open(cx, paragraphs(&["alpha", "beta", "gamma"]));
        let gamma = key_of(cx, &view, "gamma");

        let pos = text_start(cx, &view, 0);
        execute(cx, &view, Command::MoveTo { pos, extend: false });
        execute(cx, &view, Command::SplitBlock);
        assert_eq!(block_text(cx, &view, 3), "gamma");
        assert_eq!(key_of(cx, &view, "gamma"), gamma);

        let pos = text_start(cx, &view, 2);
        execute(cx, &view, Command::MoveTo { pos, extend: false });
        execute(cx, &view, Command::DeleteBackward(Granularity::Grapheme));
        assert_eq!(block_text(cx, &view, 1), "alphabeta");
        assert_eq!(block_text(cx, &view, 2), "gamma");
        assert_eq!(key_of(cx, &view, "gamma"), gamma);
    }

    #[gpui::test]
    fn a_paragraph_keeps_its_node_while_a_peer_adds_and_removes_blocks_above(
        cx: &mut TestAppContext,
    ) {
        if !testing::skip_unless_merge() {
            return;
        }
        let (cx, view, doc) = open(cx, paragraphs(&["alpha", "beta", "gamma"]));
        let gamma = key_of(cx, &view, "gamma");
        let mut peer = doc
            .with_editor(|editor| editor.document_mut().fork().unwrap())
            .unwrap();

        peer.split_block(1, BlockType::Paragraph).unwrap();
        merge(cx, &view, &doc, &mut peer);
        assert_eq!(block_text(cx, &view, 3), "gamma");
        assert_eq!(key_of(cx, &view, "gamma"), gamma);

        let beta = peer.block(2).unwrap().range.start;
        peer.delete(beta..beta + 1).unwrap();
        merge(cx, &view, &doc, &mut peer);
        assert_eq!(block_text(cx, &view, 1), "alphabeta");
        assert_eq!(block_text(cx, &view, 2), "gamma");
        assert_eq!(key_of(cx, &view, "gamma"), gamma);
    }
}
