use crate::support::no_attrs;
use crate::view::view_rig::SHAPER;
use crate::view::view_rig::typography;
use std::rc::Rc;

use proseframe::adapter::front_end::editing::EditState;
use proseframe::engine::{Editor, Selection, SurfaceConfig};
use proseframe::extension::MeasureText;
use proseframe::extension::inline::{InlineNodeInfo, InlineNodeView};
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::model::{
    Block, Document, InlineFragment, InlineRef, InlineSpec, MarkSpec, Payload, Schema,
    TokenBoundary, TokenRole, TokenSide, builtin, testing,
};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("reference").atomic())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("member")
                .content("reference text*")
                .unwrap()
                .boundaries(
                    TokenBoundary::Merge {
                        prefer: TokenSide::Outside,
                    },
                    TokenBoundary::Distinct,
                )
                .caret_where_text_allowed(true),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .content("(text* member)+")
                .unwrap()
                .caret_where_text_allowed(true),
        )
        .unwrap();
    schema
}

fn two_paragraphs() -> (Document, usize, InlineRef) {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "abcdefghij").unwrap();
    d.split_block(d.len(), Block::new(builtin::PARAGRAPH))
        .unwrap();
    let t = d.len();
    d.insert(t, "xyz").unwrap();
    let member = InlineFragment::new().atom("reference", Payload::new().with("text", "R"));
    let content = InlineFragment::new()
        .text("s")
        .inline("member", no_attrs(), member);
    let id = d
        .insert_inline_with(t + 2, "group", &no_attrs(), &content)
        .unwrap();
    let group = d.inline(&id).unwrap();
    assert_eq!((group.open, group.close), (t + 2, t + 7));
    (testing::without_history(&mut d), t, group)
}

struct Rooms {
    group: (f32, f32),
    member_close: f32,
}

impl InlineNodeView for Rooms {
    fn token_width(&self, node: &InlineNodeInfo<'_>, token: TokenRole, _: &dyn MeasureText) -> f32 {
        match (node.family, token) {
            ("group", TokenRole::Open) => self.group.0,
            ("group", TokenRole::Close) => self.group.1,
            ("member", TokenRole::Close) => self.member_close,
            _ => 0.0,
        }
    }
}

fn fixture(rooms: Rooms) -> (Editor, DocumentLayout, usize) {
    let (doc, t, _) = two_paragraphs();
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    let rooms: Rc<dyn InlineNodeView> = Rc::new(rooms);
    layout.set_inline_view("group", rooms.clone());
    layout.set_inline_view("member", rooms);
    layout.sync(&doc);
    let editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    (editor, layout, t)
}

fn x_of(editor: &Editor, layout: &mut DocumentLayout, pos: usize) -> f32 {
    layout
        .caret_row(editor.document(), pos, Affinity::Downstream, &SHAPER)
        .x
}

#[test]
fn a_press_on_a_position_that_is_no_stop_lands_on_the_nearer_stop() {
    for (close, want) in [(10.0, 8), (30.0, 6)] {
        let (mut editor, mut layout, t) = fixture(Rooms {
            group: (10.0, close),
            member_close: 20.0,
        });
        assert!(!editor.is_caret_stop(t + 7));
        let x = x_of(&editor, &mut layout, t + 7);
        assert_eq!(x_of(&editor, &mut layout, t + 6) + 20.0, x);
        let y = layout
            .caret_row(editor.document(), t + 7, Affinity::Downstream, &SHAPER)
            .y
            + 10.0;
        let mut state = EditState::new();
        state
            .click(&mut editor, &mut layout, &SHAPER, (x, y), 1, false)
            .unwrap();
        assert_eq!(
            editor.selection(),
            Selection::caret(t + want),
            "]g {close} px"
        );
    }
}

#[test]
fn a_vertical_move_lands_on_the_stop_nearest_its_goal() {
    for (close, want) in [(10.0, 8), (30.0, 6)] {
        let (mut editor, mut layout, t) = fixture(Rooms {
            group: (10.0, close),
            member_close: 20.0,
        });
        let goal = x_of(&editor, &mut layout, t + 7);
        let above = (1..=11)
            .find(|&p| x_of(&editor, &mut layout, p) == goal)
            .unwrap();
        editor.set_selection(Selection::caret(above)).unwrap();
        let mut state = EditState::new();
        state
            .move_vertical(&mut editor, &mut layout, &SHAPER, 1, false)
            .unwrap();
        assert_eq!(
            editor.selection(),
            Selection::caret(t + want),
            "]g {close} px"
        );
    }
}

#[test]
fn a_selected_inline_container_is_filled_over_its_whole_range() {
    let (doc, t, group) = two_paragraphs();
    let mut host = TestHost::new(doc);
    host.layout.set_inline_view(
        "group",
        Rc::new(Rooms {
            group: (10.0, 10.0),
            member_close: 10.0,
        }),
    );
    host.editor
        .set_selection(Selection::inline(&group))
        .unwrap();
    let prepared = host.prepare();
    let fill = &prepared.decorations.selection;
    assert_eq!(fill.len(), 1, "{fill:?}");
    let doc = host.editor.document().scratch_copy();
    let shaper = MonoShaper { advance: 10.0 };
    let start = host
        .layout
        .caret_row(&doc, t + 2, Affinity::Downstream, &shaper);
    let end = host
        .layout
        .caret_row(&doc, t + 8, Affinity::Downstream, &shaper);
    assert!(end.x - start.x > 20.0, "more than one cell");
    assert!(
        (fill[0].width - (end.x - start.x)).abs() < 1e-3,
        "{fill:?} from {} to {}",
        start.x,
        end.x
    );
}

#[test]
fn the_accessibility_words_cross_tokens_as_the_engine_does() {
    for (boundary, starts) in [
        (TokenBoundary::Distinct, vec![0, 4, 6]),
        (
            TokenBoundary::Merge {
                prefer: TokenSide::Outside,
            },
            vec![0, 4],
        ),
    ] {
        let mut schema = Schema::builtin();
        schema
            .add_inline(
                InlineSpec::container("mention")
                    .content("text*")
                    .unwrap()
                    .boundaries(boundary, boundary),
            )
            .unwrap();
        let mut d = testing::fresh_with_schema(schema);
        d.insert(1, "ab cd").unwrap();
        d.wrap_inline(4..5, "mention", &no_attrs()).unwrap();
        let mut host = TestHost::new(testing::without_history(&mut d));
        let snapshot = host.a11y_snapshot();
        let words: Vec<u8> = snapshot.runs[0].word_starts.clone();
        let starts: Vec<u8> = starts.into_iter().collect();
        assert_eq!(words, starts, "{boundary:?}");
    }
}

#[test]
fn a_merge_token_and_a_token_beside_a_refused_position_are_no_invisible_stops() {
    let (doc, _, _) = two_paragraphs();
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.sync(&doc);
    let block = layout.ensure_block(&doc, 1, &SHAPER);
    let invisible: Vec<(String, TokenRole)> = block
        .tokens
        .iter()
        .filter(|token| token.invisible_stop)
        .map(|token| (token.id.family().to_owned(), token.role))
        .collect();
    assert_eq!(invisible, vec![("group".to_owned(), TokenRole::Open)]);
    assert_eq!(layout.invisible_stops(), 1);
    let member_open = block
        .tokens
        .iter()
        .find(|token| token.id.family() == "member" && token.role == TokenRole::Open)
        .unwrap();
    assert_eq!(
        member_open.boundary,
        TokenBoundary::Merge {
            prefer: TokenSide::Outside
        }
    );
}

#[test]
fn a_view_names_its_inline_node_for_assistive_technology() {
    use proseframe::adapter::front_end::a11y::named_inlines;
    use proseframe::document::Feature;
    use proseframe::extension::inline::InlineKind;

    struct Named;
    impl InlineNodeView for Named {
        fn accessible_name(&self, node: &InlineNodeInfo<'_>, doc: &Document) -> Option<String> {
            let InlineKind::Container(container) = node.kind else {
                return None;
            };
            Some(format!("Mention: {}", doc.text_range(container.content())))
        }
    }
    struct Plain;
    impl InlineNodeView for Plain {}

    let mut schema = Schema::builtin();
    for family in ["mention", "note"] {
        schema
            .add_inline(InlineSpec::container(family).content("text*").unwrap())
            .unwrap();
    }
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab cd ef").unwrap();
    let mention = d.wrap_inline(4..6, "mention", &no_attrs()).unwrap();
    let note = d.wrap_inline(9..11, "note", &no_attrs()).unwrap();
    let mut host = TestHost::new(testing::without_history(&mut d));
    host.add_feature(
        Feature::new("probe")
            .inline_view("mention", Named)
            .inline_view("note", Plain),
    )
    .unwrap();
    let doc = host.editor.document().scratch_copy();
    assert_eq!(
        host.layout.inline_accessible_name(&doc, &mention),
        Some("Mention: cd".to_owned())
    );
    assert_eq!(host.layout.inline_accessible_name(&doc, &note), None);
    let prepared = host.prepare();
    let named = named_inlines(&doc, &prepared.inline, host.layout.typography());
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0].id, mention);
    assert_eq!(named[0].name, "Mention: cd");
    assert_eq!(named[0].range, doc.inline(&mention).unwrap().range());
    assert_eq!(named[0].rows.len(), 1);
    assert!(named[0].rows[0].width > 0.0);
}
