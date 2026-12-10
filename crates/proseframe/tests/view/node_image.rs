use crate::support::schema_with_aside;
use crate::view::view_rig::docs::nested;
use std::rc::Rc;

use proseframe::adapter::front_end::paint::{ImageRefusal, ImageTransform};
use proseframe::document::Feature;
use proseframe::engine::NodeRef;
use proseframe::extension::node::{Insets, NodeInfo, NodeView};
use proseframe::extension::{Canvas, Extension, Layer, MeasureText, Painter, Slot};
use proseframe::model::builtin;
use proseframe::view::Rect;
use proseframe::view::presentation::{NodeLook, Presentation};
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;

const P: &str = builtin::PARAGRAPH;

struct Card;

const UNDER: Color = Color {
    r: 0.0,
    g: 1.0,
    b: 0.0,
    a: 1.0,
};
const OVER: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 1.0,
    a: 0.5,
};

impl NodeView for Card {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::new(12.0, 8.0, 6.0, 10.0)
    }

    fn paint(&self, _node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        painter.fill_rect(frame, 4.0, UNDER);
    }

    fn paint_over(&self, _node: &NodeInfo<'_>, frame: Rect, painter: &mut dyn Painter) {
        painter.fill_rect(Rect::new(frame.x, frame.y, 4.0, frame.height), 0.0, OVER);
    }
}

struct Marks;

const MARK: Color = Color {
    r: 1.0,
    g: 0.0,
    b: 1.0,
    a: 1.0,
};

impl Extension for Marks {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::AboveText.into(), Layer::BelowText.into()]
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        canvas.fill_rect(Rect::new(0.0, 0.0, 3.0, 3.0), 0.0, MARK);
    }
}

fn host(blocks: &[(&str, &[&str], &str)]) -> TestHost {
    let mut host = TestHost::new(nested(schema_with_aside(), blocks.iter().copied()));
    host.layout.set_node_view("aside", Rc::new(Card));
    host.add_feature(Feature::new("probe").extension(move || Marks))
        .unwrap();
    host.prepare();
    host
}

fn marker(host: &TestHost, index: usize) -> usize {
    host.editor.document().block(index).unwrap().range.start
}

fn page_of(host: &mut TestHost, frame: Rect, blocks: std::ops::Range<usize>) -> Vec<Drawn> {
    let theme = host.theme();
    host.draw()
        .into_iter()
        .filter(|d| ![Some(theme.selection), Some(theme.caret), Some(MARK)].contains(&d.fill()))
        .filter(|d| match d {
            Drawn::Text { block, .. } => blocks.contains(block),
            other => other.rect().is_some_and(|r| frame.contains_rect(&r)),
        })
        .collect()
}

fn image_in_place(host: &mut TestHost, node: NodeRef) -> (Vec<Drawn>, Rect) {
    let image = host
        .layout
        .node_image(host.editor.document(), node, host_shaper())
        .expect("an image");
    let frame = image.frame();
    let drawn = host
        .draw_node_image(node, ImageTransform::at(frame.x, frame.y))
        .unwrap();
    (drawn, frame)
}

fn host_shaper() -> &'static proseframe::view::MonoShaper {
    &proseframe::view::MonoShaper { advance: 10.0 }
}

#[test]
fn a_paragraphs_image_is_its_own_drawing_moved() {
    let long = "a paragraph that wraps onto a second row, with words";
    let mut host = host(&[(P, &[], "one"), (P, &[], long), (P, &[], "three")]);
    let node = NodeRef::block(marker(&host, 1));
    let (image, frame) = image_in_place(&mut host, node);
    assert_eq!(
        frame,
        Rect::new(0.0, 30.0, 420.0, 40.0),
        "two rows, the gap left out"
    );
    assert_eq!(image, page_of(&mut host, frame, 1..2));
    let moved = host
        .draw_node_image(node, ImageTransform::at(100.0, 300.0))
        .unwrap();
    let expected: Vec<Drawn> = image
        .iter()
        .map(|d| match d {
            Drawn::Text {
                block,
                origin,
                opacity,
                inks,
            } => Drawn::Text {
                block: *block,
                origin: (origin.0 + 100.0, origin.1 + 270.0),
                opacity: *opacity,
                inks: inks.clone(),
            },
            Drawn::Rect {
                rect,
                radius,
                fill,
                border_width,
                border,
            } => Drawn::Rect {
                rect: rect.translated(100.0, 270.0),
                radius: *radius,
                fill: *fill,
                border_width: *border_width,
                border: *border,
            },
            other => other.clone(),
        })
        .collect();
    assert_eq!(moved, expected);
}

#[test]
fn a_containers_image_is_its_frame_with_its_views_drawing() {
    let mut host = host(&[
        (P, &[], "before"),
        (P, &["aside:a1"], "first"),
        (builtin::CODE_BLOCK, &["aside:a1"], "let x = 1;"),
        (P, &["aside:a1"], "last"),
        (P, &[], "after"),
    ]);
    let node = NodeRef {
        pos: marker(&host, 1),
        level: Some(0),
    };
    let (image, frame) = image_in_place(&mut host, node);
    let page_frame = host.node_frames()[0].frame;
    assert_eq!(frame, page_frame, "the view's frame, insets included");
    assert_eq!(image, page_of(&mut host, frame, 1..4));
    assert!(image.iter().any(|d| d.fill() == Some(UNDER)));
    assert!(image.iter().any(|d| d.fill() == Some(OVER)));
    let image = host
        .layout
        .node_image(host.editor.document(), node, host_shaper())
        .unwrap();
    assert_eq!(image.size(), (frame.width, frame.height));
    assert_eq!(image.nodes().len(), 1);
    assert_eq!(image.nodes()[0].frame.x, 0.0, "node-local");
}

#[test]
fn an_image_draws_no_caret_no_selection_and_no_extension_layer() {
    let mut host = host(&[(P, &[], "one"), (P, &[], "two"), (P, &[], "three")]);
    let node = NodeRef::block(marker(&host, 1));
    let start = marker(&host, 1) + 1;
    host.select(start, start + 3);
    let theme = host.theme();
    let page = host.draw();
    assert!(page.iter().any(|d| d.fill() == Some(theme.selection)));
    assert!(page.iter().any(|d| d.fill() == Some(MARK)));
    let image = host
        .draw_node_image(node, ImageTransform::at(0.0, 0.0))
        .unwrap();
    assert!(!image.is_empty());
    assert!(
        image.iter().all(|d| {
            ![Some(theme.selection), Some(theme.caret), Some(MARK)].contains(&d.fill())
        })
    );
}

#[test]
fn a_node_scrolled_off_screen_has_its_image_laid_out() {
    let texts: Vec<String> = (0..120).map(|i| format!("paragraph {i}")).collect();
    let blocks: Vec<(&str, &[&str], &str)> =
        texts.iter().map(|t| (P, &[][..], t.as_str())).collect();
    let mut host = host(&blocks);
    let far = 110;
    assert!(host.layout.block_layout(far).is_none(), "never laid out");
    let node = NodeRef::block(marker(&host, far));
    let image = host
        .draw_node_image(node, ImageTransform::at(5.0, 7.0))
        .unwrap();
    let text = image.iter().find_map(|d| match d {
        Drawn::Text { block, origin, .. } => Some((*block, *origin)),
        _ => None,
    });
    assert_eq!(text, Some((far, (5.0, 7.0))));
    assert!(
        host.layout.block_layout(far).is_some(),
        "laid out for the image"
    );
    let top = host.layout.block_top(far);
    host.frame_state_mut().set_scroll_y(top);
    let image = host
        .layout
        .node_image(host.editor.document(), node, host_shaper())
        .unwrap();
    let frame = image.frame();
    let in_place = host
        .draw_node_image(node, ImageTransform::at(frame.x, frame.y))
        .unwrap();
    assert_eq!(in_place, page_of(&mut host, frame, far..far + 1));
}

#[test]
fn a_collapsed_nodes_image_is_its_drawing_before_it_collapsed() {
    let mut host = host(&[
        (P, &[], "before"),
        (P, &["aside:a1"], "first"),
        (P, &["aside:a1"], "second"),
        (P, &[], "after"),
    ]);
    let node = NodeRef {
        pos: marker(&host, 1),
        level: Some(0),
    };
    let (open, frame) = image_in_place(&mut host, node);
    host.set_presentation(Presentation::new().with_node(node, NodeLook::collapsed()));
    host.prepare();
    let image = host
        .layout
        .node_image(host.editor.document(), node, host_shaper())
        .unwrap();
    assert_eq!(image.frame(), frame, "placed where it would be");
    assert!(image.nodes()[0].collapsed);
    let collapsed = host
        .draw_node_image(node, ImageTransform::at(frame.x, frame.y))
        .unwrap();
    assert_eq!(collapsed, open);
    let page = host.draw();
    assert!(!page.iter().any(|d| d.fill() == Some(UNDER)));
    assert!(
        page.iter()
            .all(|d| !matches!(d, Drawn::Text { block: 1 | 2, .. }))
    );
}

#[test]
fn an_images_opacity_fades_every_step_and_zero_draws_nothing() {
    let mut host = host(&[
        (P, &[], "one"),
        (P, &["aside:a1"], "card"),
        (P, &[], "three"),
    ]);
    let node = NodeRef {
        pos: marker(&host, 1),
        level: Some(0),
    };
    let image = host
        .draw_node_image(node, ImageTransform::at(0.0, 0.0).with_opacity(0.4))
        .unwrap();
    assert!(!image.is_empty());
    for d in &image {
        match d {
            Drawn::Text { opacity, .. } => assert!((opacity - 0.4).abs() < 1e-6),
            Drawn::Rect { fill, .. } => {
                let full = [UNDER, OVER];
                assert!(
                    full.iter().any(|c| (c.a * 0.4 - fill.a).abs() < 1e-6),
                    "{fill:?}"
                );
            }
            _ => {}
        }
    }
    let none = host
        .draw_node_image(node, ImageTransform::at(0.0, 0.0).with_opacity(0.0))
        .unwrap();
    assert!(none.is_empty());
}

#[test]
fn a_scale_or_a_rotation_a_front_end_cannot_draw_is_refused() {
    let mut host = host(&[(P, &[], "one")]);
    let node = NodeRef::block(marker(&host, 0));
    assert_eq!(
        host.draw_node_image(node, ImageTransform::at(0.0, 0.0).scaled(1.05)),
        Err(ImageRefusal::Scale)
    );
    assert_eq!(
        host.draw_node_image(node, ImageTransform::at(0.0, 0.0).rotated(0.1)),
        Err(ImageRefusal::Rotation)
    );
    let tilt = ImageTransform::at(0.0, 0.0).scaled(1.03).rotated(0.02);
    assert_eq!(tilt.check(true, true), Ok(()));
    assert_eq!(tilt.check(true, false), Err(ImageRefusal::Rotation));
    assert_eq!(
        ImageTransform::at(0.0, 0.0).scaled(0.0).check(true, true),
        Err(ImageRefusal::Scale)
    );
    assert_eq!(
        ImageTransform::at(f32::NAN, 0.0).check(true, true),
        Err(ImageRefusal::Translation)
    );
}
