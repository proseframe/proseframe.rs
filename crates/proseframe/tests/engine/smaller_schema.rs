use crate::engine::common::editors::{type_str, valid};
use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{Block, BlockType, Mark, Schema, builtin};

fn note_schema() -> Schema {
    let full = Schema::builtin();
    let mut schema = Schema::new(full.block(builtin::PARAGRAPH).unwrap().clone()).unwrap();
    for name in [builtin::BULLET_ITEM, builtin::ORDERED_ITEM] {
        schema.add_block(full.block(name).unwrap().clone()).unwrap();
    }
    for name in [builtin::BOLD, builtin::ITALIC, builtin::LINK] {
        schema.add_mark(full.mark(name).unwrap().clone()).unwrap();
    }
    schema
}

fn note() -> Editor {
    let schema = note_schema();
    let config = SurfaceConfig::rich_text()
        .blocks(SurfaceConfig::every_block_of(&schema))
        .tables(false);
    Editor::with_document(testing::fresh_with_schema(schema), config)
}

fn paste_html(ed: &mut Editor, html: &str) {
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        html: Some(html.into()),
        fragment: None,
    }))
    .unwrap();
}

fn blocks(ed: &Editor) -> Vec<(String, String)> {
    ed.document()
        .blocks()
        .map(|b| {
            (
                b.block.type_name.clone(),
                ed.document().block_text(b.index).unwrap(),
            )
        })
        .collect()
}

fn mark_names(ed: &Editor) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for i in 0..ed.document().block_count() {
        for run in ed.document().block_runs(i).unwrap().iter() {
            for mark in &run.formatting {
                let name = mark.name.clone();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.sort();
    names
}

#[test]
fn what_the_note_allows_is_typed_as_usual() {
    let mut ed = note();
    type_str(&mut ed, "- item");
    assert_eq!(
        blocks(&ed),
        vec![(builtin::BULLET_ITEM.into(), "item".into())]
    );
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "**bold** and *it* ");
    assert_eq!(
        mark_names(&ed),
        vec![builtin::BOLD.to_owned(), builtin::ITALIC.to_owned()]
    );
    valid(&ed);
}

#[test]
fn input_rules_for_blocks_and_marks_outside_it_do_not_fire() {
    for (typed, kept) in [
        ("# title", "# title"),
        ("> quote", "> quote"),
        ("```", "```"),
        ("---", "---"),
    ] {
        let mut ed = note();
        type_str(&mut ed, typed);
        assert_eq!(
            blocks(&ed),
            vec![(builtin::PARAGRAPH.into(), kept.into())],
            "typed {typed:?}"
        );
        valid(&ed);
    }
    for typed in ["`code` ", "~~struck~~ "] {
        let mut ed = note();
        type_str(&mut ed, typed);
        assert_eq!(ed.document().block_text(0).unwrap(), typed);
        assert!(mark_names(&ed).is_empty(), "typed {typed:?}");
    }
}

#[test]
fn commands_for_what_is_outside_it_are_refused() {
    let mut ed = note();
    type_str(&mut ed, "x");
    let heading = Block::from(&BlockType::Heading { level: 1 });
    assert_eq!(
        ed.execute(Command::SetBlockType(heading.clone())).unwrap(),
        Outcome::Rejected(Rejection::BlockTypeNotAllowed(heading))
    );
    assert_eq!(
        ed.execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap(),
        Outcome::Rejected(Rejection::TablesDisabled)
    );
    ed.execute(Command::SelectAll).unwrap();
    let code = Command::ToggleFormat(Mark::flag(builtin::CODE));
    assert!(!ed.can(&code));
    assert_eq!(
        ed.execute(code).unwrap(),
        Outcome::Rejected(Rejection::UnknownMark(builtin::CODE.to_owned()))
    );
    assert!(mark_names(&ed).is_empty());
    let bold = Command::ToggleFormat(Mark::flag(builtin::BOLD));
    assert!(ed.can(&bold));
    ed.execute(bold).unwrap();
    assert_eq!(mark_names(&ed), vec![builtin::BOLD.to_owned()]);
}

#[test]
fn a_pasted_table_becomes_its_text() {
    let mut ed = note();
    paste_html(
        &mut ed,
        "<table><tr><th>Name</th><th>Role</th></tr><tr><td>Ada</td><td>Lead</td></tr></table>",
    );
    valid(&ed);
    assert!(ed.document().tables().is_empty());
    let texts: Vec<String> = blocks(&ed).into_iter().map(|(_, text)| text).collect();
    let all = texts.join("\n");
    for cell in ["Name", "Role", "Ada", "Lead"] {
        assert!(all.contains(cell), "{cell} in {texts:?}");
    }
    assert!(
        blocks(&ed)
            .iter()
            .all(|(name, _)| name == builtin::PARAGRAPH),
        "{:?}",
        blocks(&ed)
    );
}

#[test]
fn pasted_headings_quotes_code_and_images_become_what_it_allows() {
    let mut ed = note();
    paste_html(
        &mut ed,
        "<h1>Title</h1><blockquote><p>Quoted</p></blockquote><pre><code>let x;</code></pre>\
         <p>See <code>x</code>, <u>under</u>, <s>gone</s>, <b>bold</b>, \
         <a href=\"https://example.com\">link</a>.</p><img src=\"a.png\" alt=\"a picture\">\
         <ul><li>kept</li></ul>",
    );
    valid(&ed);
    let names: Vec<String> = blocks(&ed).into_iter().map(|(name, _)| name).collect();
    assert!(
        names
            .iter()
            .all(|n| n == builtin::PARAGRAPH || n == builtin::BULLET_ITEM),
        "{:?}",
        blocks(&ed)
    );
    let text = ed.document().text();
    for kept in [
        "Title",
        "Quoted",
        "let x;",
        "See x, under, gone, bold, link.",
    ] {
        assert!(text.contains(kept), "{kept:?} in {text:?}");
    }
    assert!(
        names.iter().any(|n| n == builtin::BULLET_ITEM),
        "the list is kept"
    );
    assert_eq!(
        mark_names(&ed),
        vec![builtin::BOLD.to_owned(), builtin::LINK.to_owned()]
    );
}

#[test]
fn a_rich_copy_from_a_full_document_pastes_as_what_it_allows() {
    let mut full = Editor::with_document(testing::fresh(), SurfaceConfig::rich_text());
    paste_html(
        &mut full,
        "<h2>Plan</h2><table><tr><td>a</td><td>b</td></tr></table><p><i>it</i> and \
         <code>c</code></p>",
    );
    full.execute(Command::SelectAll).unwrap();
    let copied = full.copy_selection().expect("a copy");
    assert!(copied.fragment.is_some(), "a rich copy");
    let mut ed = note();
    ed.execute(Command::Paste(copied)).unwrap();
    valid(&ed);
    assert!(ed.document().tables().is_empty());
    assert!(
        blocks(&ed)
            .iter()
            .all(|(name, _)| name == builtin::PARAGRAPH),
        "{:?}",
        blocks(&ed)
    );
    let text = ed.document().text();
    for kept in ["Plan", "a", "b", "it and c"] {
        assert!(text.contains(kept), "{kept:?} in {text:?}");
    }
    assert_eq!(mark_names(&ed), vec![builtin::ITALIC.to_owned()]);
}
