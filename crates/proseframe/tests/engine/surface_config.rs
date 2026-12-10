use crate::engine::common;
use crate::engine::common::editors::type_str;

use common::render::Render;

use proseframe::engine::{Command, Editor, Outcome, Platform, Rejection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{Block, BlockType, builtin};
use proseframe::model::{Mark, MarkSpec, Payload, Schema};

fn rich_text() -> SurfaceConfig {
    SurfaceConfig::rich_text_for(Platform::Mac)
}

fn switches(config: &SurfaceConfig) -> [bool; 4] {
    [
        config.input_rules,
        config.formatting,
        config.atoms,
        config.tables,
    ]
}

#[test]
fn rich_text_turns_everything_on() {
    let config = rich_text();
    assert_eq!(
        config.allowed_blocks,
        SurfaceConfig::every_block_of(&Schema::builtin())
    );
    assert_eq!(switches(&config), [true; 4]);
    assert!(config.annotations.is_empty());
}

#[test]
fn the_engine_obeys_each_restriction() {
    let mut ed = Editor::with_document(testing::fresh(), rich_text().blocks([builtin::PARAGRAPH]));
    type_str(&mut ed, "x");
    let heading = Block::from(&BlockType::Heading { level: 1 });
    assert_eq!(
        ed.execute(Command::SetBlockType(heading.clone())).unwrap(),
        Outcome::Rejected(Rejection::BlockTypeNotAllowed(heading))
    );

    let first_type = |ed: &Editor| {
        ed.document()
            .blocks()
            .next()
            .unwrap()
            .block
            .type_name
            .clone()
    };
    let mut ed = Editor::with_document(testing::fresh(), rich_text());
    type_str(&mut ed, "# x");
    assert_eq!(first_type(&ed), builtin::HEADING);
    let mut ed = Editor::with_document(testing::fresh(), rich_text().input_rules(false));
    type_str(&mut ed, "# x");
    assert_eq!(first_type(&ed), builtin::PARAGRAPH);
    assert_eq!(ed.render(), "# x|");

    let mut ed = Editor::with_document(testing::fresh(), rich_text().formatting(false));
    type_str(&mut ed, "x");
    ed.execute(Command::SelectAll).unwrap();
    assert_eq!(
        ed.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
            .unwrap(),
        Outcome::Rejected(Rejection::FormattingDisabled)
    );
    for typed in ["**b** ", "`c` ", "*i* ", "~~s~~ "] {
        let mut ed = Editor::with_document(testing::fresh(), rich_text().formatting(false));
        type_str(&mut ed, typed);
        assert_eq!(ed.document().block_text(0).unwrap(), typed);
        let runs = ed.document().block_runs(0).unwrap();
        assert!(
            runs.iter().all(|run| run.formatting.is_empty()),
            "typed {typed:?}: {runs:?}"
        );
    }

    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    let mut ed =
        Editor::with_document(testing::fresh_with_schema(schema), rich_text().atoms(false));
    assert_eq!(
        ed.execute(Command::InsertAtom {
            family: "mention".into(),
            meta: Payload::new(),
        })
        .unwrap(),
        Outcome::Rejected(Rejection::AtomsDisabled)
    );

    let mut ed = Editor::with_document(testing::fresh(), rich_text().tables(false));
    assert_eq!(
        ed.execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap(),
        Outcome::Rejected(Rejection::TablesDisabled)
    );
}
