use crate::support::no_attrs;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::document::Feature;
use proseframe::extension::inline::{
    InlineGeometry, InlineNodeInfo, InlineNodeView, InlinePart, InlineState,
};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::{Shaper, StyledRun};
use proseframe::extension::{AtomInfo, InlineRenderer, MeasureText, Painter};
use proseframe::model::{
    Document, InlineChild, InlineSpec, InstanceId, MarkSpec, Payload, Schema, TokenRole, testing,
};
use proseframe::view::Rect;
use proseframe::view::theme::Color;
use proseframe::view::typography::Typography;

use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "tokens_stay_on_their_contents_rows_at_every_width",
        tokens_stay_on_their_contents_rows_at_every_width,
    ),
    (
        "a_room_that_breaks_after_ends_a_row_as_a_space_does_and_never_starts_one",
        a_room_that_breaks_after_ends_a_row_as_a_space_does_and_never_starts_one,
    ),
    (
        "an_inline_atom_is_whole_on_one_row_at_every_width",
        an_inline_atom_is_whole_on_one_row_at_every_width,
    ),
    (
        "an_inline_view_is_painted_under_and_over_the_text_and_hears_the_hover",
        an_inline_view_is_painted_under_and_over_the_text_and_hears_the_hover,
    ),
];

fn schema(families: &[&str]) -> Schema {
    let mut schema = Schema::builtin();
    for family in families {
        schema.add_inline(InlineSpec::container(*family)).unwrap();
    }
    schema
}

fn sweep(
    d: &mut dyn Driver,
    doc: &Document,
    widths: impl Iterator<Item = usize> + Clone,
    configure: &dyn Fn(&mut DocumentLayout),
    check: &mut dyn FnMut(f32, &mut DocumentLayout, &dyn Shaper),
) {
    d.with_layout(|layout, _, shaper| {
        let typography: Typography = layout.typography().clone();
        for width in widths.clone() {
            let width = width as f32;
            let mut fresh = DocumentLayout::new(typography.clone());
            fresh.set_width(width);
            configure(&mut fresh);
            fresh.sync(doc);
            fresh.ensure_block(doc, 0, shaper);
            check(width, &mut fresh, shaper);
        }
    });
}

struct Asks {
    open: f32,
    close: f32,
}

impl InlineNodeView for Asks {
    fn token_width(&self, _: &InlineNodeInfo<'_>, role: TokenRole, _: &dyn MeasureText) -> f32 {
        match role {
            TokenRole::Open => self.open,
            _ => self.close,
        }
    }
}

pub fn tokens_stay_on_their_contents_rows_at_every_width(d: &mut dyn Driver) {
    let mut doc = testing::fresh_with_schema(schema(&["footnote"]));
    doc.insert(1, &"lorem ipsum ".repeat(50)).unwrap();
    let mut ids = Vec::new();
    for k in (0..50).rev() {
        let start = 1 + 12 * k + 6;
        ids.push(
            doc.wrap_inline(start..start + 5, "footnote", &no_attrs())
                .unwrap(),
        );
    }
    doc.take_changes();
    d.open(paragraph_view(), SIZE);
    let configure = |layout: &mut DocumentLayout| {
        layout.set_inline_view(
            "footnote",
            Rc::new(Asks {
                open: 13.37,
                close: 6.2,
            }),
        );
    };
    sweep(
        d,
        &doc,
        (100..=520).step_by(20),
        &configure,
        &mut |width, layout, shaper| {
            let block = layout.ensure_block(&doc, 0, shaper);
            assert_eq!(block.tokens.len(), 100);
            assert!(block.fragments.len() > 1, "the paragraph wraps at {width}");
            for frag in &block.fragments {
                assert!(
                    frag.width() <= width + 1e-3,
                    "a row overflows at {width}: {frag:?}"
                );
            }
            let row = |offset| block.atom_box(offset).unwrap().0;
            for id in &ids {
                let node = doc.inline(id).unwrap();
                let (open, close) = (node.open - 1, node.close - 1);
                assert_eq!(row(open), row(open + 1), "`(` left alone at {width}");
                assert_eq!(row(close), row(close - 1), "`)` left alone at {width}");
            }
            assert_eq!(
                layout.no_break_violations(),
                0,
                "a row ended inside a token's glue at width {width}"
            );
        },
    );
}

fn paragraph_view() -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "x").unwrap();
    doc.take_changes();
    doc
}

struct Reference {
    breaks: bool,
}

impl Reference {
    fn separator(node: &InlineNodeInfo<'_>) -> bool {
        node.family == "member"
            && node.index_in_parent.is_some_and(|index| {
                node.siblings[index + 1..]
                    .iter()
                    .any(|child| matches!(child, InlineChild::Inline(r) if r.family() == "member"))
            })
    }
}

impl InlineNodeView for Reference {
    fn token_width(
        &self,
        node: &InlineNodeInfo<'_>,
        token: TokenRole,
        text: &dyn MeasureText,
    ) -> f32 {
        let (family, size) = (node.typography.family.as_str(), node.style.font_size);
        match (node.family, token) {
            ("group", TokenRole::Open) => text.label_width("(", family, size),
            ("group", TokenRole::Close) => text.label_width(")", family, size),
            ("member", TokenRole::Close) if Self::separator(node) => {
                text.label_width("; ", family, size)
            }
            _ => 0.0,
        }
    }

    fn break_after(&self, node: &InlineNodeInfo<'_>, token: TokenRole) -> bool {
        self.breaks && token == TokenRole::Close && Self::separator(node)
    }

    fn shows_caret_inside(&self, _: &InlineNodeInfo<'_>) -> bool {
        true
    }
}

pub fn a_room_that_breaks_after_ends_a_row_as_a_space_does_and_never_starts_one(
    d: &mut dyn Driver,
) {
    let mut doc = testing::fresh_with_schema(schema(&["group", "member"]));
    doc.insert(1, &"lorem aaa bbbccc ddd ".repeat(12)).unwrap();
    let mut groups: Vec<(InstanceId, InstanceId)> = Vec::new();
    for k in (0..12).rev() {
        let start = 1 + 21 * k;
        let b = doc
            .wrap_inline(start + 13..start + 20, "member", &no_attrs())
            .unwrap();
        let a = doc
            .wrap_inline(start + 6..start + 13, "member", &no_attrs())
            .unwrap();
        doc.wrap_inline(start + 6..start + 24, "group", &no_attrs())
            .unwrap();
        groups.push((a, b));
    }
    doc.take_changes();
    d.open(paragraph_view(), SIZE);
    for breaks in [true, false] {
        let mut broke_after = 0;
        let configure = |layout: &mut DocumentLayout| {
            let view = Rc::new(Reference { breaks });
            layout.set_inline_view("group", view.clone());
            layout.set_inline_view("member", view);
        };
        sweep(
            d,
            &doc,
            (60..=520).step_by(7),
            &configure,
            &mut |width, layout, shaper| {
                let block = layout.ensure_block(&doc, 0, shaper);
                let row = |offset| block.atom_box(offset).unwrap().0;
                for (a, b) in &groups {
                    let (a, b) = (doc.inline(a).unwrap(), doc.inline(b).unwrap());
                    let group = doc.inline(a.parent.as_ref().unwrap()).unwrap();
                    let (open, close) = (group.open - 1, group.close - 1);
                    assert_eq!(row(open), row(open + 2), "`(` left alone at {width}");
                    assert_eq!(row(close), row(close - 2), "`)` left alone at {width}");
                    let separator = a.close - 1;
                    assert_eq!(
                        row(separator),
                        row(separator - 1),
                        "`; ` started a row at {width}"
                    );
                    if row(b.open) > row(separator) {
                        broke_after += 1;
                    }
                }
                assert_eq!(layout.no_break_violations(), 0, "at {width}");
            },
        );
        assert_eq!(
            broke_after > 0,
            breaks,
            "rows ended after `; ` {broke_after} times with breaks {breaks}"
        );
    }
}

struct FixedWidth(f32);

impl InlineRenderer for FixedWidth {
    fn measure(&self, _atom: &AtomInfo<'_>, _text: &dyn MeasureText) -> f32 {
        self.0
    }

    fn paint(&self, _atom: &AtomInfo<'_>, _bounds: Rect, _painter: &mut dyn Painter) {}
}

const SENTINEL: usize = 20;

pub fn an_inline_atom_is_whole_on_one_row_at_every_width(d: &mut dyn Driver) {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "Supercalifragilistic and more words after it")
        .unwrap();
    doc.insert_atom(
        1 + SENTINEL,
        "mention",
        &Payload::new().with("text", "cite"),
    )
    .unwrap();
    doc.take_changes();
    let chip = 60.0;
    d.open(paragraph_view(), SIZE);
    let configure = |layout: &mut DocumentLayout| {
        layout.set_inline_renderer("mention", Rc::new(FixedWidth(chip)));
    };
    let mut wide = None;
    sweep(
        d,
        &doc,
        std::iter::once(4000),
        &configure,
        &mut |_, layout, shaper| {
            let block = layout.ensure_block(&doc, 0, shaper);
            let (_, x0, x1) = block.atom_box(SENTINEL).expect("the atom has a box");
            let size = layout.typography().body_size;
            let space =
                shaper.measure_run_text("\u{00A0}", size, &StyledRun::plain(2), false, false);
            assert!(
                (x1 - x0 - chip).abs() <= space,
                "the chip is {} wide, not {chip}",
                x1 - x0
            );
            wide = Some(x1 - x0);
        },
    );
    let wide = wide.expect("measured");
    sweep(
        d,
        &doc,
        20..=400,
        &configure,
        &mut |width, layout, shaper| {
            let block = layout.ensure_block(&doc, 0, shaper);
            let rows: Vec<usize> = (0..block.fragments.len())
                .filter(|row| block.fragments[*row].char_range.contains(&SENTINEL))
                .collect();
            assert_eq!(rows.len(), 1, "the chip is on one row at width {width}");
            let (row, x0, x1) = block.atom_box(SENTINEL).expect("the atom has a box");
            assert_eq!(row, rows[0], "the box is on the atom's row");
            assert!(x1 - x0 > 0.0, "the chip has no width at width {width}");
            if width >= 2.0 * chip {
                assert!(
                    (x1 - x0 - wide).abs() <= 0.5,
                    "the chip is {} wide at width {width}, not its whole {wide}",
                    x1 - x0
                );
            }
            assert_eq!(
                layout.no_break_violations(),
                0,
                "a row ended inside the atom at width {width}"
            );
        },
    );
}

type Calls = Rc<RefCell<Vec<(bool, InlineState)>>>;

struct Tinted(Calls);

impl InlineNodeView for Tinted {
    fn token_width(&self, _: &InlineNodeInfo<'_>, _: TokenRole, _: &dyn MeasureText) -> f32 {
        8.0
    }

    fn paint_below(
        &self,
        _: &InlineNodeInfo<'_>,
        state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        self.0.borrow_mut().push((false, *state));
        for row in &geometry.rows {
            painter.fill_rect(row.line, 3.0, Color::rgb(0xeeddaa));
        }
    }

    fn paint_over(
        &self,
        node: &InlineNodeInfo<'_>,
        state: &InlineState,
        geometry: &InlineGeometry,
        painter: &mut dyn Painter,
    ) {
        self.0.borrow_mut().push((true, *state));
        let family = node.typography.family.clone();
        painter.draw_label(
            geometry.open.chrome,
            "(",
            &family,
            geometry.font_size,
            Color::rgb(0x333333),
        );
    }
}

pub fn an_inline_view_is_painted_under_and_over_the_text_and_hears_the_hover(d: &mut dyn Driver) {
    let mut doc = testing::fresh_with_schema(schema(&["footnote"]));
    doc.insert(1, "See the note here.").unwrap();
    let id = doc.wrap_inline(5..13, "footnote", &no_attrs()).unwrap();
    doc.take_changes();
    d.open(doc, SIZE);
    let calls: Calls = Rc::default();
    d.add_feature(Feature::new("tinted").inline_view("footnote", Tinted(calls.clone())));
    d.frame();
    let painted: Vec<bool> = calls.borrow().iter().map(|(over, _)| *over).collect();
    assert!(
        painted.ends_with(&[false, true]),
        "under and over each frame: {painted:?}"
    );

    let geometry = d
        .with_layout(|layout, doc, shaper| layout.inline_geometry(doc, &id, shaper))
        .expect("the footnote's geometry");
    let content = geometry.children[0][0];
    let y = content.y + content.height / 2.0;
    d.hover((content.x + content.width / 2.0, y));
    let last = calls.borrow().last().copied().unwrap();
    assert_eq!(last.1.hovered, Some(InlinePart::Child(0)));
    let start = d.caret_point(proseframe::engine::drawn::TextEnd::at(1)).0;
    d.hover((start + 1.0, y));
    let last = calls.borrow().last().copied().unwrap();
    assert_eq!(last.1.hovered, None);
}
