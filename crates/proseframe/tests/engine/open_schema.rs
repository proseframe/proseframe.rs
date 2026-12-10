use crate::engine::common::editors::{editor_for, type_str};
use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::{Command, Editor, Platform, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, BackspaceAtStart, Block, BlockSpec, Enter, EnterOnEmpty, FragmentBlock,
    FragmentRun, ListStyle, Mark, MarkSpec, Schema, builtin,
};

fn schema() -> Schema {
    let mut schema = Schema::new(BlockSpec::text("note").block_rules()).unwrap();
    schema
        .add_block(
            BlockSpec::text("title")
                .attr(AttrSpec::int_range("rank", 1, 3).with_default(1_i64))
                .enter(Enter::Default),
        )
        .unwrap()
        .add_block(BlockSpec::container("panel"))
        .unwrap()
        .add_block(
            BlockSpec::text("step")
                .list(ListStyle::Number)
                .can_be_parent()
                .enter_on_empty(EnterOnEmpty::Lift)
                .backspace_at_start(BackspaceAtStart::Lift),
        )
        .unwrap()
        .add_block(BlockSpec::atom("divider"))
        .unwrap()
        .add_mark(MarkSpec::flag("marker"))
        .unwrap()
        .add_mark(MarkSpec::with_attr(
            "citation",
            AttrSpec::new("source", AttrKind::Str),
        ))
        .unwrap();
    schema
}

fn editor() -> Editor {
    editor_for(schema())
}

fn blocks(ed: &Editor) -> Vec<Block> {
    ed.document().blocks().map(|b| b.block).collect()
}

fn text(ed: &Editor) -> String {
    (0..ed.document().block_count())
        .filter_map(|i| ed.document().block_text(i))
        .collect()
}

fn note() -> Block {
    Block::new("note")
}

fn title(rank: u8) -> Block {
    Block::new("title").with_attr("rank", rank)
}

fn step(parents: &[&str]) -> Block {
    Block::new("step").with_parents(parents.to_vec())
}

fn containers_schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("open-panel"))
        .unwrap()
        .add_block(BlockSpec::container("sealed").rules_inside(false))
        .unwrap();
    schema
}

#[test]
fn a_container_decides_whether_a_prefix_fires_inside_it() {
    for (container, fires) in [("open-panel", true), ("sealed", false)] {
        let schema = containers_schema();
        let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
        config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
        let mut ed = Editor::with_document(testing::fresh_with_schema(schema), config);
        ed.execute(Command::SetBlockType(
            Block::new(builtin::PARAGRAPH).within(container),
        ))
        .unwrap();
        type_str(&mut ed, "- x");
        let block = ed.document().block(0).unwrap().block;
        if fires {
            assert_eq!(
                block,
                Block::new(builtin::BULLET_ITEM).within(container),
                "{container}"
            );
            assert_eq!(text(&ed), "x", "{container}");
        } else {
            assert_eq!(
                block,
                Block::new(builtin::PARAGRAPH).within(container),
                "{container}"
            );
            assert_eq!(text(&ed), "- x", "{container}");
        }
    }
}

#[test]
fn the_default_block_is_the_schemas_own() {
    let ed = editor();
    assert_eq!(blocks(&ed), vec![note()]);
}

#[test]
fn enter_follows_the_specs_enter_and_enter_on_empty() {
    let mut ed = editor();
    ed.execute(Command::SetBlockType(title(2))).unwrap();
    type_str(&mut ed, "Heading");
    ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(blocks(&ed), vec![title(2), note()]);
    type_str(&mut ed, "body");

    ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(blocks(&ed), vec![title(2), note(), note()]);

    ed.execute(Command::SetBlockType(step(&["step"]))).unwrap();
    assert_eq!(blocks(&ed), vec![title(2), note(), note()]);
    ed.execute(Command::SetBlockType(step(&[]))).unwrap();
    type_str(&mut ed, "first");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(step(&["step"]))).unwrap();
    let above = vec![title(2), note(), step(&[])];
    assert_eq!(blocks(&ed), [above.clone(), vec![step(&["step"])]].concat());
    ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(blocks(&ed), [above.clone(), vec![step(&[])]].concat());
    ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(blocks(&ed), [above, vec![note()]].concat());
}

#[test]
fn backspace_at_the_start_follows_backspace_at_start() {
    let mut ed = editor();
    type_str(&mut ed, "one");
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "two");

    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::SetBlockType(step(&[]))).unwrap();
    ed.execute(Command::MoveTo {
        pos: ed.document().block(1).unwrap().text_range().start,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::SetBlockType(step(&["step"]))).unwrap();
    assert_eq!(blocks(&ed), vec![step(&[]), step(&["step"])]);
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(blocks(&ed), vec![step(&[]), step(&[])]);
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(blocks(&ed), vec![step(&[]), note()]);
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(blocks(&ed), vec![step(&[])]);
    assert_eq!(text(&ed), "onetwo");
}

#[test]
fn a_container_is_a_parent_and_lifting_leaves_it() {
    let mut ed = editor();
    type_str(&mut ed, "quoted");
    ed.execute(Command::SetBlockType(note().within("panel")))
        .unwrap();
    assert_eq!(blocks(&ed), vec![note().within("panel")]);
    ed.execute(Command::Lift).unwrap();
    assert_eq!(blocks(&ed), vec![note()]);
    let outcome = ed
        .execute(Command::SetBlockType(Block::new("panel")))
        .unwrap();
    assert!(!outcome.is_applied(), "{outcome:?}");
}

#[test]
fn a_custom_container_holds_a_custom_item_and_lifting_leaves_each_in_turn() {
    let mut ed = editor();
    type_str(&mut ed, "in a panel");
    ed.execute(Command::SetBlockType(Block::new("step").within("panel")))
        .unwrap();
    assert_eq!(blocks(&ed), vec![step(&["panel"])]);

    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "nested");
    ed.execute(Command::IndentListItem).unwrap();
    assert_eq!(
        blocks(&ed),
        vec![step(&["panel"]), step(&["panel", "step"])]
    );
    ed.execute(Command::OutdentListItem).unwrap();
    assert_eq!(blocks(&ed), vec![step(&["panel"]), step(&["panel"])]);

    ed.execute(Command::Lift).unwrap();
    assert_eq!(blocks(&ed), vec![step(&["panel"]), note().within("panel")]);
    ed.execute(Command::Lift).unwrap();
    assert_eq!(blocks(&ed), vec![step(&["panel"]), note()]);
    let outcome = ed.execute(Command::Lift).unwrap();
    assert!(!outcome.is_applied(), "{outcome:?}");
}

#[test]
fn pasting_an_atom_that_carries_text_keeps_the_text() {
    let mut ed = editor();
    ed.execute(Command::Paste(ClipboardPayload {
        text: "before\nsmuggled".into(),
        html: Some("<p>before</p><p data-block-type=\"divider\">smuggled</p>".into()),
        fragment: None,
    }))
    .unwrap();
    assert_eq!(blocks(&ed), vec![note(), note()]);
    assert_eq!(text(&ed), "beforesmuggled");

    let mut ed = editor();
    ed.execute(Command::Paste(ClipboardPayload {
        text: "before".into(),
        html: Some("<p>before</p><p data-block-type=\"divider\"></p>".into()),
        fragment: None,
    }))
    .unwrap();
    assert_eq!(blocks(&ed), vec![note(), Block::new("divider")]);
}

#[test]
fn a_list_item_the_schema_declares_indents_and_toggles() {
    let mut ed = editor();
    type_str(&mut ed, "first");
    ed.execute(Command::ToggleList("step".into())).unwrap();
    assert_eq!(blocks(&ed), vec![step(&[])]);
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "second");
    ed.execute(Command::IndentListItem).unwrap();
    assert_eq!(blocks(&ed), vec![step(&[]), step(&["step"])]);
    ed.execute(Command::OutdentListItem).unwrap();
    assert_eq!(blocks(&ed), vec![step(&[]), step(&[])]);
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::ToggleList("step".into())).unwrap();
    assert_eq!(blocks(&ed), vec![note(), note()]);
}

#[test]
fn a_mark_the_schema_declares_toggles_and_keeps_its_attribute() {
    let mut ed = editor();
    type_str(&mut ed, "cited text");
    let cite = Mark::with_attr("citation", "source", "smith2020");
    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: 6,
        extend: true,
    })
    .unwrap();
    ed.execute(Command::ToggleFormat(cite.clone())).unwrap();
    let runs = ed.document().block_runs(0).unwrap();
    assert_eq!(runs[0].text, "cited");
    assert_eq!(
        runs[0].formatting,
        [cite.clone()].into_iter().collect(),
        "{runs:?}"
    );
    ed.execute(Command::ToggleFormat(cite)).unwrap();
    assert!(
        ed.document().block_runs(0).unwrap()[0]
            .formatting
            .is_empty()
    );
}

#[test]
fn copy_and_paste_carry_the_schemas_types_and_marks() {
    let mut ed = editor();
    ed.execute(Command::SetBlockType(title(3))).unwrap();
    type_str(&mut ed, "Title");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(step(&[]))).unwrap();
    type_str(&mut ed, "outer");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(step(&["step"]))).unwrap();
    type_str(&mut ed, "nested");
    ed.execute(Command::ToggleFormat(Mark::flag("marker")))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed.copy_selection().expect("a selection");
    let fragment = payload.fragment.as_ref().expect("a fragment");
    assert_eq!(
        fragment
            .blocks
            .iter()
            .map(|b| b.block.clone())
            .collect::<Vec<_>>(),
        vec![title(3), step(&[]), step(&["step"])]
    );

    let mut other = editor();
    other.execute(Command::Paste(payload)).unwrap();
    assert_eq!(blocks(&other), vec![title(3), step(&[]), step(&["step"])]);
    assert_eq!(text(&other), "Titleouternested");
}

#[test]
fn html_round_trips_the_schemas_blocks_and_marks() {
    let schema = schema();
    let blocks = vec![
        FragmentBlock {
            block: title(2),
            runs: vec![FragmentRun::new("Title", Default::default())],
        },
        FragmentBlock {
            block: note().within("panel"),
            runs: vec![FragmentRun::new(
                "in a panel",
                [Mark::with_attr("citation", "source", "smith2020")]
                    .into_iter()
                    .collect(),
            )],
        },
        FragmentBlock {
            block: step(&["step"]),
            runs: vec![FragmentRun::new(
                "nested step",
                [Mark::flag("marker")].into_iter().collect(),
            )],
        },
    ];
    let html = proseframe::engine::html::to_html(&blocks, &schema);
    assert!(html.contains("<ol data-item-type=\"step\">"), "{html}");
    assert!(html.contains("<div data-block-parent=\"panel\">"), "{html}");
    assert_eq!(
        proseframe::engine::html::from_html(&html, &schema).blocks,
        blocks
    );
}

#[test]
fn an_atom_block_holds_no_text() {
    let mut ed = editor();
    type_str(&mut ed, "before");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(Block::new("divider")))
        .unwrap();
    assert_eq!(blocks(&ed), vec![note(), Block::new("divider")]);
    assert_eq!(ed.selection(), proseframe::engine::Selection::node(7));
    let outcome = ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(outcome.rejection(), None);
    assert_eq!(blocks(&ed), vec![note(), note()]);
    assert_eq!(text(&ed), "beforex");
}
