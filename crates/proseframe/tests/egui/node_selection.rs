use crate::egui::common;

use common::Driver;
use proseframe::engine::Selection;
use proseframe::model::builtin;

fn selected_block_node(editor: &proseframe::engine::Editor) -> bool {
    matches!(editor.selection(), Selection::Node { pos, .. } if editor.document().is_block(pos))
}

fn marks() -> (Driver, usize) {
    let doc = proseframe_cosmic::documents::marks_document();
    let image = (0..doc.block_count())
        .find(|i| doc.block(*i).unwrap().block.type_name == builtin::IMAGE)
        .expect("the demo has an image block");
    let mut driver = Driver::new(doc);
    driver.widget.front_end_mut().set_focused(true);
    (driver, image)
}

#[test]
fn arrowing_onto_the_image_below_the_fold_paints_it_selected() {
    let (mut driver, image) = marks();
    let short = [common::SIZE[0], 400.0];
    let before = driver.model(|doc| doc.block(image - 2).unwrap());
    driver
        .engine(|editor| editor.set_selection(Selection::caret(before.range.end)))
        .unwrap();
    driver.pass_sized(Vec::new(), short);
    let right = || egui::Event::Key {
        key: egui::Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for _ in 0..2 {
        driver.pass_sized(vec![right()], short);
    }
    assert!(matches!(
        driver.engine(|editor| editor.selection()),
        Selection::Gap { .. }
    ));
    let shaper = common::shaper();
    let prepared = driver.widget.prepare(&shaper, (short[0], short[1]));
    assert!(prepared.decorations.caret.is_none());
    assert!(
        prepared.decorations.gap_cursor.is_some(),
        "the gap cursor's line is in the frame"
    );
    driver.pass_sized(vec![right()], short);
    assert!(driver.engine(|editor| selected_block_node(editor)));
    let shaper = common::shaper();
    let prepared = driver.widget.prepare(&shaper, (short[0], short[1]));
    assert!(
        prepared.decorations.caret.is_none(),
        "no caret with the image selected; drew {:?}",
        prepared.decorations.caret
    );
    assert!(
        prepared.blocks.iter().any(|(i, _, _)| *i == image),
        "the selected image was revealed"
    );
    assert!(
        prepared.decorations.node_selection.is_some(),
        "the selected image's box is painted"
    );
}

#[test]
fn a_selected_image_whose_view_draws_its_selection_gets_no_fill() {
    use proseframe::egui::EguiNodeView;
    use proseframe::extension::node::{NodeInfo, NodeView};

    struct OwnLook;
    impl NodeView for OwnLook {
        fn draws_selection(&self, _node: &NodeInfo<'_>) -> bool {
            true
        }
    }
    impl EguiNodeView for OwnLook {}

    let (mut driver, image) = marks();
    let pos = driver.model(|doc| doc.block(image).unwrap().range.start);
    driver
        .doc
        .execute(proseframe::engine::Command::SelectNode { pos, level: None })
        .unwrap();
    driver.pass(Vec::new());
    let shaper = common::shaper();
    let size = (common::SIZE[0], common::SIZE[1]);
    let prepared = driver.widget.prepare(&shaper, size);
    assert!(
        prepared.decorations.node_selection.is_some(),
        "the editor fills it by default"
    );
    driver
        .widget
        .nodes()
        .set_node_view(builtin::IMAGE, std::rc::Rc::new(OwnLook));
    driver.pass(Vec::new());
    let prepared = driver.widget.prepare(&shaper, size);
    assert_eq!(prepared.decorations.node_selection, None);
    assert!(
        prepared.nodes.iter().any(|node| node.selected),
        "the view hears it"
    );
}

#[test]
fn a_selected_image_whose_view_answers_a_fill_is_filled_in_it() {
    use proseframe::adapter::front_end::paint::Step;
    use proseframe::egui::EguiNodeView;
    use proseframe::extension::node::{NodeInfo, NodeView};
    use proseframe::view::theme::Color;

    const TINT: Color = Color::rgb(0x00aa55);
    struct Tinted;
    impl NodeView for Tinted {
        fn selection_color(&self, _node: &NodeInfo<'_>) -> Option<Color> {
            Some(TINT)
        }
    }
    impl EguiNodeView for Tinted {}

    let (mut driver, image) = marks();
    let pos = driver.model(|doc| doc.block(image).unwrap().range.start);
    driver
        .doc
        .execute(proseframe::engine::Command::SelectNode { pos, level: None })
        .unwrap();
    driver
        .widget
        .nodes()
        .set_node_view(builtin::IMAGE, std::rc::Rc::new(Tinted));
    driver.pass(Vec::new());
    let shaper = common::shaper();
    let size = (common::SIZE[0], common::SIZE[1]);
    let prepared = driver.widget.prepare(&shaper, size);
    let rect = prepared
        .decorations
        .node_selection
        .expect("the editor fills the image");
    assert_eq!(prepared.decorations.node_selection_tint, Some(TINT));
    assert!(
        prepared
            .steps
            .iter()
            .any(|step| matches!(step, Step::Quad(q) if q.rect == rect && q.fill == TINT)),
        "filled in the view's color"
    );
}
