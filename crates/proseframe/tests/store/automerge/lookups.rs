use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::{Command, Editor, Platform, Selection, SurfaceConfig};
use proseframe::model::{Block, Document, Mark, Range, Schema, builtin};
use proseframe::store::automerge::{AutomergeStore, LookupPasses, take_lookup_passes};

fn long_list(n: usize) -> Editor {
    let mut doc = Document::new();
    doc.set_block_type(0, Block::new(builtin::BULLET_ITEM))
        .unwrap();
    doc.insert(1, "item").unwrap();
    for _ in 1..n {
        doc.split_block(doc.len(), Block::new(builtin::BULLET_ITEM))
            .unwrap();
        doc.insert(doc.len(), "item").unwrap();
    }
    let doc = doc.fork().unwrap();
    Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac))
}

fn passes(n: usize, steps: &[Command]) -> LookupPasses {
    let mut ed = long_list(n);
    take_lookup_passes();
    for step in steps {
        ed.execute(step.clone()).unwrap();
    }
    take_lookup_passes()
}

#[test]
fn a_command_over_every_block_makes_no_pass_per_block() {
    let quote = Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE);
    for command in [
        Command::ToggleList(builtin::BULLET_ITEM.into()),
        Command::ToggleList(builtin::ORDERED_ITEM.into()),
        Command::IndentListItem,
        Command::OutdentListItem,
        Command::Lift,
        Command::ToggleBlockType(quote),
    ] {
        let steps = [Command::SelectAll, command.clone()];
        let small = passes(20, &steps);
        let large = passes(80, &steps);
        assert_eq!(
            small, large,
            "{command:?}: the passes grew with the list: {small:?} at 20 items, {large:?} at 80"
        );
    }
}

#[test]
fn by_default_a_debug_build_reads_cursors_through_the_probe() {
    let mut ed = long_list(40);
    let middle = ed.document().len() / 2;
    ed.execute(Command::MoveTo {
        pos: middle,
        extend: false,
    })
    .unwrap();
    let lines: Vec<String> = (0..20).map(|i| format!("pasted line {i}")).collect();
    ed.execute(Command::Paste(ClipboardPayload::plain(lines.join("\n"))))
        .unwrap();
    take_lookup_passes();
    ed.execute(Command::Undo).unwrap();
    let passes = take_lookup_passes();
    if cfg!(debug_assertions) {
        assert!(passes.slow_reads > 0, "undo of a paste: {passes:?}");
    } else {
        assert_eq!(passes.slow_reads, 0, "undo of a paste: {passes:?}");
    }
}

fn long_formatted(blocks: usize) -> Document {
    let mut doc = Document::with_store(Box::new(AutomergeStore::new()), Schema::builtin()).unwrap();
    for at in 0..blocks {
        if at > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        let start = doc.len();
        doc.insert(start, "a bold word and an italic one").unwrap();
        doc.set_mark(
            Range::new(start + 2, start + 6),
            &Mark::flag(builtin::BOLD),
            true,
        )
        .unwrap();
        doc.set_mark(
            Range::new(start + 19, start + 25),
            &Mark::flag(builtin::ITALIC),
            true,
        )
        .unwrap();
    }
    doc
}

fn typing_near_the_end_passes(mut doc: Document) -> [LookupPasses; 2] {
    let last = doc.block(doc.block_count() - 1).unwrap().text_range();
    take_lookup_passes();
    doc.insert(last.end, " and more").unwrap();
    doc.insert(last.start + 4, "l").unwrap();
    doc.insert(last.start + 21, "a").unwrap();
    let inserts = LookupPasses {
        copies: 0,
        ..take_lookup_passes()
    };
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    let end = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    take_lookup_passes();
    for letter in ["s", "o", "!"] {
        ed.execute(Command::InsertText(letter.into())).unwrap();
    }
    [inserts, take_lookup_passes()]
}

#[test]
fn typing_near_the_end_of_a_long_document_reads_nothing_from_the_start_of_its_text() {
    let mut written = long_formatted(500);
    let saved = Document::load(&written.save().unwrap()).unwrap();
    let mut received = written.fork().unwrap();
    let mut teammate = written.fork().unwrap();
    teammate.insert(3, "very ").unwrap();
    teammate
        .set_mark(Range::new(3, 7), &Mark::flag(builtin::ITALIC), true)
        .unwrap();
    received.merge(&mut teammate).unwrap();
    for (opened, doc) in [
        ("written here", written),
        ("opened from saved bytes", saved),
        ("after a teammate's change", received),
    ] {
        assert_eq!(
            typing_near_the_end_passes(doc),
            [LookupPasses::default(); 2],
            "{opened}: model inserts, then typing"
        );
    }
}

#[test]
fn typing_over_a_word_copies_no_document_and_searches_for_no_letter() {
    let mut ed = Editor::with_document(
        long_formatted(40),
        SurfaceConfig::rich_text_for(Platform::Mac),
    );
    for block in [10, 20] {
        let word = ed.document().block(block).unwrap().text_range().start + 2;
        ed.set_selection(Selection::new(word, word + 4)).unwrap();
        take_lookup_passes();
        ed.execute(Command::InsertText("calm".into())).unwrap();
        let LookupPasses {
            slow_reads, copies, ..
        } = take_lookup_passes();
        assert_eq!((slow_reads, copies), (0, 0), "the word in block {block}");
    }
}

#[test]
fn a_long_insert_into_a_long_document_reads_nothing_from_the_start_of_its_text() {
    let mut doc = long_formatted(500);
    let end = doc.len();
    take_lookup_passes();
    doc.insert(end, &"a long paragraph ".repeat(200)).unwrap();
    assert_eq!(take_lookup_passes().walks, 0);
}
