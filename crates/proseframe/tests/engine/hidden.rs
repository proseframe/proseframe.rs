use crate::support::schema_with_annotations;
use std::cell::RefCell;
use std::rc::Rc;

use proseframe::engine::hidden::{
    HiddenKind, HiddenRange, HiddenText, HideAnnotations, HideMarks, Placeholder,
};
use proseframe::engine::{
    Command, Direction, Editor, Granularity, MoveUnit, Outcome, Platform, Rejection, Selection,
    SurfaceConfig, TextUnit,
};
use proseframe::model::{
    Annotation, BlockType, Contents, Document, Mark, MarkSpec, Range, Schema, builtin, testing,
};

fn schema() -> Schema {
    schema_with_annotations(&["filler", "repeat", "false-start"])
}

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.annotations = SurfaceConfig::every_annotation_of(&schema());
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema());
    config
}

fn doc(text: &str) -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, text).unwrap();
    doc.take_changes();
    doc
}

fn paragraphs(texts: &[&str]) -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    doc.take_changes();
    doc
}

fn annotate(doc: &mut Document, range: impl Into<Range>, kind: &str) {
    doc.annotate(range, &Annotation::of_kind(kind)).unwrap();
    doc.take_changes();
}

fn hiding_fillers(doc: Document) -> Editor {
    let mut ed = Editor::with_document(doc, config());
    ed.set_hidden_text(
        "fillers",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])),
    );
    ed
}

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

struct Sections(Rc<RefCell<Vec<String>>>);

impl HiddenText for Sections {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let folded = self.0.borrow();
        let blocks: Vec<_> = doc.blocks().collect();
        let mut out = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            if block.block.type_name != builtin::HEADING {
                continue;
            }
            let title = doc.block_text(block.index).unwrap_or_default();
            if !folded.contains(&title) {
                continue;
            }
            let end = blocks[i + 1..]
                .iter()
                .find(|b| b.block.type_name == builtin::HEADING)
                .map_or(doc.len(), |b| b.range.start);
            if end > block.range.end {
                out.push(HiddenRange::folded(Range::new(block.range.end, end)));
            }
        }
        out
    }
}

fn caret(ed: &Editor) -> usize {
    let selection = ed.selection();
    assert!(selection.is_collapsed(), "{selection:?}");
    selection.head()
}

fn run(ed: &mut Editor, command: Command) -> Outcome {
    ed.execute(command).unwrap()
}

fn step(ed: &mut Editor, unit: MoveUnit, direction: Direction, extend: bool) {
    let outcome = run(
        ed,
        Command::MoveBy {
            unit,
            direction,
            extend,
        },
    );
    assert!(outcome.rejection().is_none(), "{outcome:?}");
}

fn text(ed: &Editor) -> String {
    let doc = ed.document();
    doc.blocks()
        .map(|b| doc.block_text(b.index).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

fn spans(ed: &Editor) -> Vec<Range> {
    ed.hidden().spans().to_vec()
}

const FORWARD: Direction = Direction::Forward;
const BACKWARD: Direction = Direction::Backward;

fn so_um_we() -> Editor {
    let mut doc = doc("so um we went");
    annotate(&mut doc, 4..7, "filler");
    hiding_fillers(doc)
}

#[test]
fn an_arrow_steps_over_a_hidden_range_in_one_move() {
    let mut ed = so_um_we();
    assert_eq!(spans(&ed), vec![Range::new(4, 7)]);
    ed.set_selection(Selection::caret(4)).unwrap();
    step(&mut ed, MoveUnit::Grapheme, FORWARD, false);
    assert_eq!(caret(&ed), 8, "past the filler and the w in one move");
    step(&mut ed, MoveUnit::Grapheme, BACKWARD, false);
    assert_eq!(caret(&ed), 7, "back over the w, on the filler's right side");
    step(&mut ed, MoveUnit::Grapheme, BACKWARD, false);
    assert_eq!(
        caret(&ed),
        3,
        "back over the filler and the space before it"
    );
    step(&mut ed, MoveUnit::Grapheme, FORWARD, false);
    assert_eq!(caret(&ed), 4, "over the space, on the filler's left side");
}

#[test]
fn an_arrow_steps_over_a_placeholder_as_one_character() {
    let mut ed = Editor::with_document(doc("so um we went"), config());
    ed.set_hidden_text(
        "fixed",
        Rc::new(Fixed(vec![
            HiddenRange::omitted(4..7).with_placeholder(Placeholder::inline(20.0, "filler")),
        ])),
    );
    ed.set_selection(Selection::caret(4)).unwrap();
    step(&mut ed, MoveUnit::Grapheme, FORWARD, false);
    assert_eq!(caret(&ed), 7);
    step(&mut ed, MoveUnit::Grapheme, BACKWARD, false);
    assert_eq!(caret(&ed), 4);
}

#[test]
fn shift_movement_extends_over_a_hidden_range_whole() {
    let mut ed = so_um_we();
    ed.set_selection(Selection::caret(3)).unwrap();
    step(&mut ed, MoveUnit::Grapheme, FORWARD, true);
    assert_eq!(ed.selection(), Selection::new(3, 4));
    step(&mut ed, MoveUnit::Grapheme, FORWARD, true);
    assert_eq!(ed.selection(), Selection::new(3, 8));
    step(&mut ed, MoveUnit::Grapheme, BACKWARD, true);
    assert_eq!(ed.selection(), Selection::new(3, 7));
}

#[test]
fn word_movement_is_computed_over_the_visible_text() {
    let mut doc = doc("alpha um beta");
    annotate(&mut doc, 7..10, "filler");
    let mut ed = hiding_fillers(doc);
    ed.set_selection(Selection::caret(1)).unwrap();
    step(&mut ed, MoveUnit::Word, FORWARD, false);
    assert_eq!(caret(&ed), 6);
    step(&mut ed, MoveUnit::Word, FORWARD, false);
    assert_eq!(caret(&ed), 14, "the filler is no word to stop at");
    step(&mut ed, MoveUnit::Word, BACKWARD, false);
    assert_eq!(caret(&ed), 10);
    step(&mut ed, MoveUnit::Word, BACKWARD, false);
    assert_eq!(caret(&ed), 1);
}

fn quiick() -> Editor {
    let mut doc = doc("the quiick fox");
    annotate(&mut doc, 8..9, "filler");
    hiding_fillers(doc)
}

#[test]
fn a_word_with_hidden_text_inside_is_one_visible_word() {
    let mut ed = quiick();
    ed.set_selection(Selection::caret(5)).unwrap();
    step(&mut ed, MoveUnit::Word, FORWARD, false);
    assert_eq!(caret(&ed), 11);
    run(
        &mut ed,
        Command::SelectUnit {
            pos: 6,
            unit: TextUnit::Word,
        },
    );
    assert_eq!(ed.selection(), Selection::new(5, 11));
}

#[test]
fn backspace_and_delete_beside_a_hidden_range_remove_the_visible_character_beyond() {
    let mut ed = so_um_we();
    ed.set_selection(Selection::caret(7)).unwrap();
    run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(text(&ed), "soum we went");
    assert_eq!(caret(&ed), 3, "where the space was, beside the filler");
    assert_eq!(
        spans(&ed),
        vec![Range::new(3, 6)],
        "the filler is all there"
    );

    let mut ed = so_um_we();
    ed.set_selection(Selection::caret(4)).unwrap();
    run(&mut ed, Command::DeleteForward(Granularity::Grapheme));
    assert_eq!(text(&ed), "so um e went");
    assert_eq!(caret(&ed), 4);
    assert_eq!(spans(&ed), vec![Range::new(4, 7)]);
}

#[test]
fn backspace_beside_a_placeholder_skips_it() {
    let mut ed = Editor::with_document(doc("so um we went"), config());
    ed.set_hidden_text(
        "fixed",
        Rc::new(Fixed(vec![
            HiddenRange::omitted(4..7).with_placeholder(Placeholder::inline(20.0, "filler")),
        ])),
    );
    ed.set_selection(Selection::caret(7)).unwrap();
    run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(text(&ed), "soum we went");
}

#[test]
fn a_word_delete_leaves_the_hidden_text_in_its_reach() {
    let mut ed = quiick();
    ed.set_selection(Selection::caret(11)).unwrap();
    run(&mut ed, Command::DeleteBackward(Granularity::Word));
    assert_eq!(
        text(&ed),
        "the i fox",
        "q, u, i, c and k went; the hidden i stayed"
    );
    assert_eq!(caret(&ed), 5);
    assert_eq!(spans(&ed), vec![Range::new(5, 6)]);

    let mut ed = quiick();
    ed.set_selection(Selection::caret(5)).unwrap();
    run(&mut ed, Command::DeleteForward(Granularity::Word));
    assert_eq!(text(&ed), "the i fox");
    assert_eq!(caret(&ed), 5);
}

#[test]
fn deleting_the_visible_text_of_a_reach_leaves_the_hidden_text() {
    let mut ed = so_um_we();
    ed.set_selection(Selection::caret(14)).unwrap();
    run(&mut ed, Command::DeleteVisibleText(Range::new(1, 14)));
    assert_eq!(text(&ed), "um ");
    assert_eq!(spans(&ed), vec![Range::new(1, 4)]);
    assert_eq!(caret(&ed), 1);
}

#[test]
fn a_selection_over_hidden_text_deletes_it() {
    let mut ed = so_um_we();
    ed.set_selection(Selection::new(3, 8)).unwrap();
    run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(text(&ed), "soe went");
    assert!(spans(&ed).is_empty());

    let mut ed = so_um_we();
    ed.set_selection(Selection::new(3, 8)).unwrap();
    run(&mut ed, Command::InsertText("-".into()));
    assert_eq!(text(&ed), "so-e went");
    assert!(spans(&ed).is_empty());
}

#[test]
fn typing_at_either_edge_goes_outside_with_the_visible_sides_marks() {
    let mut doc = doc("so um we went");
    let italic = Mark::flag(builtin::ITALIC);
    let bold = Mark::flag(builtin::BOLD);
    doc.set_mark(1..4, &italic, true).unwrap();
    doc.set_mark(4..7, &italic, true).unwrap();
    doc.set_mark(4..7, &bold, true).unwrap();
    annotate(&mut doc, 4..7, "filler");
    let mut ed = hiding_fillers(doc);

    ed.set_selection(Selection::caret(4)).unwrap();
    run(&mut ed, Command::InsertText("X".into()));
    assert_eq!(text(&ed), "so Xum we went");
    assert_eq!(spans(&ed), vec![Range::new(5, 8)], "X is not hidden");
    let marks = ed.document().marks_at(4);
    assert!(
        marks.contains(&italic) && !marks.contains(&bold),
        "{marks:?}"
    );

    ed.set_selection(Selection::caret(8)).unwrap();
    run(&mut ed, Command::InsertText("Y".into()));
    assert_eq!(text(&ed), "so Xum Ywe went");
    assert_eq!(spans(&ed), vec![Range::new(5, 8)], "Y is not hidden");
    assert!(ed.document().marks_at(8).is_empty());
}

#[test]
fn a_caret_inside_text_that_becomes_hidden_moves_to_its_edge() {
    let with_filler = || {
        let mut doc = doc("so um we went");
        annotate(&mut doc, 4..7, "filler");
        doc
    };
    let mut ed = Editor::with_document(with_filler(), config());
    ed.set_selection(Selection::caret(5)).unwrap();
    ed.set_hidden_text(
        "fillers",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])),
    );
    assert_eq!(caret(&ed), 4);

    let mut ed = Editor::with_document(with_filler(), config());
    ed.set_selection(Selection::new(2, 5)).unwrap();
    ed.set_hidden_text(
        "fillers",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])),
    );
    assert_eq!(ed.selection(), Selection::new(2, 7));
    run(
        &mut ed,
        Command::MoveTo {
            pos: 6,
            extend: false,
        },
    );
    assert!([4, 7].contains(&caret(&ed)), "{:?}", ed.selection());
}

#[test]
fn a_copy_over_a_folded_range_carries_it() {
    let mut doc = paragraphs(&["Alpha", "one", "two", "Beta", "three"]);
    doc.set_block_type(0, BlockType::heading(1).unwrap())
        .unwrap();
    doc.set_block_type(3, BlockType::heading(1).unwrap())
        .unwrap();
    doc.take_changes();
    let folded = Rc::new(RefCell::new(vec!["Alpha".to_owned()]));
    let mut ed = Editor::with_document(doc, config());
    ed.set_hidden_text("sections", Rc::new(Sections(folded.clone())));
    assert_eq!(ed.hidden().hidden_blocks(), &[1, 2]);

    let alpha_end = ed.document().block(0).unwrap().range.end;
    ed.set_selection(Selection::caret(alpha_end)).unwrap();
    step(&mut ed, MoveUnit::Grapheme, FORWARD, false);
    assert_eq!(caret(&ed), ed.document().block(3).unwrap().range.start + 1);

    ed.set_selection(Selection::new(1, ed.document().len()))
        .unwrap();
    let Outcome::Applied(applied) = run(&mut ed, Command::Copy) else {
        panic!("copy refused");
    };
    let payload = applied.clipboard.expect("a payload");
    assert!(payload.text.contains("one") && payload.text.contains("two"));
    assert!(payload.html.as_deref().unwrap().contains("two"));
    assert_eq!(payload.fragment.unwrap().blocks.len(), 5);

    folded.borrow_mut().clear();
    ed.rehide();
    assert!(ed.hidden().is_empty());
}

#[test]
fn a_copy_over_an_omitted_range_leaves_it_out() {
    let mut doc = paragraphs(&["so um we went", "Um.", "then home"]);
    annotate(&mut doc, 4..7, "filler");
    let um = doc.block(1).unwrap().text_range();
    annotate(&mut doc, um, "filler");
    let mut ed = hiding_fillers(doc);
    assert_eq!(ed.hidden().hidden_blocks(), &[1]);
    ed.set_selection(Selection::new(1, ed.document().len()))
        .unwrap();
    let Outcome::Applied(applied) = run(&mut ed, Command::Copy) else {
        panic!("copy refused");
    };
    let payload = applied.clipboard.expect("a payload");
    assert_eq!(payload.text, "so we went\n\nthen home");
    let html = payload.html.unwrap();
    assert!(!html.contains("um") && !html.contains("Um"), "{html}");
    let fragment = payload.fragment.unwrap();
    let texts: Vec<String> = fragment.blocks.iter().map(|b| b.text()).collect();
    assert_eq!(texts, vec!["so we went", "then home"]);
}

#[test]
fn a_cut_over_an_omitted_range_removes_it_and_copies_only_the_visible() {
    let mut ed = so_um_we();
    ed.set_selection(Selection::new(1, 14)).unwrap();
    let Outcome::Applied(applied) = run(&mut ed, Command::Cut) else {
        panic!("cut refused");
    };
    assert_eq!(applied.clipboard.unwrap().text, "so we went");
    assert_eq!(text(&ed), "");
    assert!(spans(&ed).is_empty());
}

#[test]
fn a_join_into_a_block_hidden_whole_is_refused() {
    let mut doc = paragraphs(&["so", "Um.", "we went"]);
    let um = doc.block(1).unwrap().text_range();
    annotate(&mut doc, um, "filler");
    let mut ed = hiding_fillers(doc);
    let before = text(&ed);
    let start = ed.document().block(2).unwrap().range.start + 1;
    ed.set_selection(Selection::caret(start)).unwrap();
    let outcome = run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(outcome.rejection(), Some(&Rejection::HiddenText));
    ed.set_selection(Selection::caret(3)).unwrap();
    let outcome = run(&mut ed, Command::DeleteForward(Granularity::Grapheme));
    assert_eq!(outcome.rejection(), Some(&Rejection::HiddenText));
    assert_eq!(text(&ed), before);
}

#[test]
fn backspace_past_hidden_text_at_a_blocks_start_joins_it_keeping_the_text() {
    let mut doc = paragraphs(&["so", "um we"]);
    let start = doc.block(1).unwrap().range.start + 1;
    annotate(&mut doc, start..start + 3, "filler");
    let mut ed = hiding_fillers(doc);
    ed.set_selection(Selection::caret(start + 3)).unwrap();
    run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(text(&ed), "soum we");
    assert_eq!(spans(&ed), vec![Range::new(3, 6)]);
}

#[test]
fn a_peers_insertions_inside_beside_and_across_land_where_the_rules_say() {
    if !testing::skip_unless_merge() {
        return;
    }
    struct Case {
        name: &'static str,
        edit: fn(&mut Document),
        text: &'static str,
        spans: Vec<Range>,
    }
    let cases = [
        Case {
            name: "inside",
            edit: |d| d.insert(5, "XX").unwrap(),
            text: "so uXXm we went",
            spans: vec![Range::new(4, 9)],
        },
        Case {
            name: "beside, after",
            edit: |d| d.insert(7, "YY").unwrap(),
            text: "so um YYwe went",
            spans: vec![Range::new(4, 7)],
        },
        Case {
            name: "beside, before",
            edit: |d| d.insert(4, "ZZ").unwrap(),
            text: "so ZZum we went",
            spans: vec![Range::new(6, 9)],
        },
        Case {
            name: "across the end",
            edit: |d| d.replace(6..8, "Q").unwrap(),
            text: "so umQe went",
            spans: vec![Range::new(4, 6)],
        },
    ];
    for Case {
        name,
        edit,
        text: want_text,
        spans: want_spans,
    } in cases
    {
        let mut base = doc("so um we went");
        annotate(&mut base, 4..7, "filler");
        let mut peer = base.fork().unwrap();
        let mut ed = hiding_fillers(base);
        edit(&mut peer);
        ed.merge(&mut peer).unwrap();
        assert_eq!(text(&ed), want_text, "{name}");
        assert_eq!(spans(&ed), want_spans, "{name}");
    }
}

#[test]
fn undo_of_a_delete_that_took_hidden_text_hides_it_again() {
    let mut ed = so_um_we();
    ed.set_selection(Selection::new(3, 8)).unwrap();
    run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert!(spans(&ed).is_empty());
    run(&mut ed, Command::Undo);
    assert_eq!(text(&ed), "so um we went");
    assert_eq!(spans(&ed), vec![Range::new(4, 7)]);
}

#[test]
fn layers_hide_and_show_one_at_a_time() {
    let mut doc = doc("I I went um to the the shop");
    annotate(&mut doc, 1..3, "repeat");
    annotate(&mut doc, 9..12, "filler");
    annotate(&mut doc, 15..19, "repeat");
    let mut ed = Editor::with_document(doc, config());
    ed.set_hidden_text(
        "filler",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])),
    );
    assert_eq!(spans(&ed), vec![Range::new(9, 12)]);
    ed.set_hidden_text(
        "repeat",
        Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["repeat"])),
    );
    assert_eq!(
        spans(&ed),
        vec![Range::new(1, 3), Range::new(9, 12), Range::new(15, 19)]
    );
    ed.remove_hidden_text("filler");
    assert_eq!(spans(&ed), vec![Range::new(1, 3), Range::new(15, 19)]);
}

#[test]
fn nothing_installed_hides_nothing() {
    let ed = Editor::with_document(doc("plain"), config());
    assert!(ed.hidden().is_empty());
    assert!(Rc::ptr_eq(&ed.hidden(), &ed.hidden()));
}

#[test]
fn nothing_visible_beyond_the_caret_leaves_it_where_it_is() {
    let mut at_end = doc("so um");
    annotate(&mut at_end, 4..6, "filler");
    let mut ed = hiding_fillers(at_end);
    ed.set_selection(Selection::caret(4)).unwrap();
    step(&mut ed, MoveUnit::Grapheme, FORWARD, false);
    assert_eq!(caret(&ed), 4);
    run(&mut ed, Command::DeleteForward(Granularity::Grapheme));
    assert_eq!(caret(&ed), 4);
    assert_eq!(text(&ed), "so um");

    let mut at_start = doc("um so");
    annotate(&mut at_start, 1..4, "filler");
    let mut ed = hiding_fillers(at_start);
    ed.set_selection(Selection::caret(4)).unwrap();
    step(&mut ed, MoveUnit::Grapheme, BACKWARD, false);
    assert_eq!(caret(&ed), 4);
    run(&mut ed, Command::DeleteBackward(Granularity::Grapheme));
    assert_eq!(caret(&ed), 4);
    assert_eq!(text(&ed), "um so");
}

#[test]
fn a_merge_that_hides_a_composed_letter_ends_the_composition() {
    if !proseframe::model::testing::skip_unless_merge() {
        return;
    }
    let mut ed = hiding_fillers(doc("so um yes"));
    ed.set_selection(Selection::caret(4)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ka", 2).unwrap();
    assert_eq!(ed.composition_range(), Some(Range::new(4, 6)));
    let mut peer = ed.document_mut().fork().unwrap();
    annotate(&mut peer, 1..9, "filler");
    ed.merge(&mut peer).unwrap();
    assert!(!ed.is_composing());
    assert!(ed.document().block_text(0).unwrap().contains("ka"));
}

#[test]
fn a_merge_that_hides_text_beside_the_composed_letters_leaves_the_composition_open() {
    if !proseframe::model::testing::skip_unless_merge() {
        return;
    }
    let mut ed = hiding_fillers(doc("so um yes"));
    ed.set_selection(Selection::caret(4)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ka", 2).unwrap();
    let mut peer = ed.document_mut().fork().unwrap();
    annotate(&mut peer, 1..4, "filler");
    ed.merge(&mut peer).unwrap();
    assert!(ed.is_composing());
}

fn filler_marks() -> HideMarks {
    HideMarks::new(HiddenKind::Omitted, |marks| {
        marks.iter().any(|mark| mark.name == "filler-mark")
    })
}

fn filler_marked(texts: &[&str], marked: &[(usize, usize)]) -> Document {
    let mut schema = schema();
    schema.add_mark(MarkSpec::flag("filler-mark")).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    for &(from, to) in marked {
        doc.set_mark(from..to, &Mark::flag("filler-mark"), true)
            .unwrap();
    }
    doc.set_mark(6..8, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    doc
}

fn marked_in_uncached_spans(doc: &Document) -> Vec<Range> {
    let mut out: Vec<Range> = Vec::new();
    let mut at = 0;
    for span in doc.spans_uncached().unwrap() {
        let end = at + span.len();
        if let proseframe::model::Span::Text(run) = &span
            && run.formatting.iter().any(|mark| mark.name == "filler-mark")
        {
            match out.last_mut() {
                Some(last) if last.end == at => last.end = end,
                _ => out.push(Range::new(at, end)),
            }
        }
        at = end;
    }
    out
}

fn merged(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_by_key(|range| range.start);
    let mut out: Vec<Range> = Vec::new();
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

#[test]
fn hide_marks_hides_what_the_uncached_spans_mark_after_every_kind_of_change() {
    struct Case {
        name: &'static str,
        needs_merge: bool,
        edit: fn(&mut Document),
    }
    let cases = [
        Case {
            name: "typing inside a marked run",
            needs_merge: false,
            edit: |d| d.insert(7, "x").unwrap(),
        },
        Case {
            name: "typing in another block",
            needs_merge: false,
            edit: |d| d.insert(16, "x").unwrap(),
        },
        Case {
            name: "a mark across several runs",
            needs_merge: false,
            edit: |d| {
                d.set_mark(15..20, &Mark::flag(builtin::BOLD), true)
                    .unwrap()
            },
        },
        Case {
            name: "a mark at a block's edges",
            needs_merge: false,
            edit: |d| {
                let block = d.block(2).unwrap().range;
                d.set_mark(block.start + 1..block.end, &Mark::flag("filler-mark"), true)
                    .unwrap();
            },
        },
        Case {
            name: "a mark removed",
            needs_merge: false,
            edit: |d| d.set_mark(5..9, &Mark::flag("filler-mark"), false).unwrap(),
        },
        Case {
            name: "a block split inside a marked run",
            needs_merge: false,
            edit: |d| d.split_block(7, BlockType::Paragraph).unwrap(),
        },
        Case {
            name: "a block joined",
            needs_merge: false,
            edit: |d| {
                let start = d.block(1).unwrap().range.start;
                d.join_block(start).unwrap();
            },
        },
        Case {
            name: "a merge from a teammate",
            needs_merge: true,
            edit: |d| {
                let mut peer = d.fork().unwrap();
                let block = peer.block(2).unwrap().range;
                peer.set_mark(
                    block.start + 1..block.start + 4,
                    &Mark::flag("filler-mark"),
                    true,
                )
                .unwrap();
                peer.insert(17, "mm").unwrap();
                d.insert(1, "and ").unwrap();
                d.merge(&mut peer).unwrap();
            },
        },
    ];
    for case in cases {
        if case.needs_merge && !testing::skip_unless_merge() {
            continue;
        }
        let mut doc = filler_marked(
            &["so um we went", "uh to the", "shop um"],
            &[(4, 9), (15, 18), (30, 32)],
        );
        let hide = filler_marks();
        let before = hide.hidden(&doc).into_iter().map(|h| h.range).collect();
        assert_eq!(
            merged(before),
            marked_in_uncached_spans(&doc),
            "{}",
            case.name
        );
        (case.edit)(&mut doc);
        let after: Vec<Range> = hide.hidden(&doc).into_iter().map(|h| h.range).collect();
        assert!(after.iter().all(|range| !range.is_empty()), "{}", case.name);
        assert_eq!(
            merged(after),
            marked_in_uncached_spans(&doc),
            "{}",
            case.name
        );
    }
}
