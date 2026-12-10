use std::rc::Rc;

use proseframe::engine::Command;
use proseframe::engine::drawn::{DrawnRun, DrawnText};
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::engine::search::{self, SearchQuery};
use proseframe::model::{Contents, Document, Mark, Range, builtin, testing};
use proseframe::view::test_host::TestHost;

const SCENE: &str = "um, so this is the road\u{2026} then";
const READS: &str = "So this is the road, then";
const WORD: usize = 5;
const AFTER_WORD: usize = 7;
const ELLIPSIS: usize = 24;
const END: usize = 30;

struct Filler;

impl HiddenText for Filler {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        doc.blocks()
            .filter(|block| {
                doc.block_text(block.index)
                    .is_some_and(|text| text.starts_with("um, "))
            })
            .map(|block| {
                let start = block.text_range().start;
                HiddenRange::omitted(Range::new(start, start + 4))
            })
            .collect()
    }
}

type Rule = fn(&str, usize) -> Vec<DrawnRun>;

struct Tidy(Rule);

impl DrawnText for Tidy {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        doc.blocks()
            .flat_map(|block| {
                let text = doc.block_text(block.index).unwrap_or_default();
                (self.0)(&text, block.text_range().start)
            })
            .collect()
    }
}

fn capital_and_comma(text: &str, start: usize) -> Vec<DrawnRun> {
    let mut out = Vec::new();
    if text.starts_with("um, so ") {
        out.push(DrawnRun::in_place_of(
            Range::new(start + 4, start + 6),
            "So",
        ));
    }
    for (i, c) in text.chars().enumerate() {
        if c == '\u{2026}' {
            out.push(DrawnRun::in_place_of(
                Range::new(start + i, start + i + 1),
                ",",
            ));
        }
    }
    out
}

fn longer_and_shorter(text: &str, start: usize) -> Vec<DrawnRun> {
    let mut out = Vec::new();
    if text.starts_with("um, so ") {
        out.push(DrawnRun::in_place_of(
            Range::new(start + 4, start + 6),
            "So,",
        ));
    }
    if let Some(at) = text.find("road\u{2026}") {
        let at = text[..at].chars().count();
        out.push(DrawnRun::in_place_of(
            Range::new(start + at + 3, start + at + 5),
            "d",
        ));
    }
    out
}

fn scene_document(marked: Option<(Range, Mark)>) -> Document {
    document_of(SCENE, marked)
}

fn document_of(text: &str, marked: Option<(Range, Mark)>) -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, text).unwrap();
    if let Some((range, mark)) = marked {
        doc.set_mark(range, &mark, true).unwrap();
    }
    testing::without_history(&mut doc)
}

fn host_with(rule: Rule) -> TestHost {
    host_over(scene_document(None), rule)
}

fn host_over(doc: Document, rule: Rule) -> TestHost {
    let mut host = TestHost::new(doc);
    host.editor.set_hidden_text("filler", Rc::new(Filler));
    host.editor.set_drawn_text("tidy", Rc::new(Tidy(rule)));
    host.prepare();
    host
}

fn scene() -> TestHost {
    host_with(capital_and_comma)
}

fn stored(host: &TestHost) -> String {
    host.editor.document().block_text(0).unwrap()
}

fn reads(host: &TestHost) -> String {
    let doc = host.editor.document();
    host.editor
        .drawn()
        .reading(doc, doc.block(0).unwrap().text_range())
        .text
}

fn copied(host: &mut TestHost, from: usize, to: usize) -> String {
    host.select(from, to);
    let outcome = host.editor.execute(Command::Copy).unwrap();
    outcome.clipboard().expect("a copy").text.clone()
}

fn caret(host: &TestHost) -> usize {
    let (anchor, head) = host.selection();
    assert_eq!(anchor, head, "a caret");
    head
}

#[test]
fn shown_letters_are_what_the_page_draws_copies_reads_and_assistive_technology_reads() {
    let mut host = scene();
    let laid = host.layout.block_layout(0).unwrap().text.clone();
    assert!(laid.contains(READS), "{laid:?}");
    let spoken = host.a11y_snapshot().runs[0].value.clone();
    assert!(spoken.contains(READS), "{spoken:?}");
    assert!(!spoken.contains("so this"), "{spoken:?}");
    assert_eq!(reads(&host), READS);
    assert_eq!(copied(&mut host, 1, END), READS);
    assert_eq!(copied(&mut host, WORD + 1, 12), "o this");
    assert_eq!(stored(&host), SCENE, "showing writes nothing");
}

#[test]
fn a_caret_before_the_shown_word_stands_at_its_start_and_steps_through_its_letters() {
    let mut host = scene();
    host.select(AFTER_WORD, AFTER_WORD);
    host.key("left");
    assert_eq!(caret(&host), WORD + 1);
    host.key("left");
    assert_eq!(caret(&host), WORD);
    host.key("left");
    assert_eq!(caret(&host), WORD, "only hidden text is before it");
    host.select(END, END);
    host.key("home");
    assert_eq!(caret(&host), WORD);
    host.select(1, 1);
    assert_eq!(caret(&host), WORD);
    host.key("right");
    assert_eq!(caret(&host), WORD + 1);
}

#[test]
fn a_selection_edge_before_the_shown_word_holds_its_first_letter() {
    let mut host = scene();
    host.select(AFTER_WORD + 1, AFTER_WORD + 1);
    for _ in 0..4 {
        host.key("shift-left");
    }
    assert_eq!(host.selection(), (AFTER_WORD + 1, WORD));
    host.select(1, 1);
    host.key("shift-right");
    host.key("shift-right");
    assert_eq!(host.selection(), (WORD, AFTER_WORD));
    assert_eq!(copied(&mut host, WORD, AFTER_WORD), "So");
}

#[test]
fn typing_inside_the_shown_word_keeps_its_shown_letters_and_marks_in_one_undo_step() {
    let bold = Mark::flag(builtin::BOLD);
    let doc = scene_document(Some((Range::new(WORD, AFTER_WORD), bold.clone())));
    let mut host = host_over(doc, capital_and_comma);
    host.select(WORD + 1, WORD + 1);
    host.type_text("x");
    assert_eq!(stored(&host), "um, Sxo this is the road\u{2026} then");
    assert_eq!(caret(&host), WORD + 2);
    let marks = host.editor.document().marks_at(WORD);
    assert!(marks.contains(&bold), "{marks:?}");
    assert!(host.editor.document().marks_at(WORD + 2).contains(&bold));
    host.key("cmd-z");
    assert_eq!(stored(&host), SCENE);
    assert_eq!(reads(&host), READS);
    host.key("cmd-shift-z");
    assert_eq!(stored(&host), "um, Sxo this is the road\u{2026} then");
}

#[test]
fn typing_before_or_after_the_shown_word_goes_outside_it_and_writes_nothing_else() {
    let mut host = scene();
    host.select(WORD, WORD);
    host.type_text("Well, ");
    assert_eq!(stored(&host), "um, Well, so this is the road\u{2026} then");
    assert_eq!(reads(&host), "Well, so this is the road, then");

    let mut host = scene();
    host.select(AFTER_WORD, AFTER_WORD);
    host.type_text(",");
    assert_eq!(stored(&host), "um, so, this is the road\u{2026} then");
}

#[test]
fn deleting_into_or_across_the_shown_word_writes_its_letters_first() {
    let mut host = scene();
    host.select(AFTER_WORD, AFTER_WORD);
    host.key("backspace");
    assert_eq!(stored(&host), "um, S this is the road\u{2026} then");
    host.key("cmd-z");
    assert_eq!(stored(&host), SCENE);

    host.select(WORD + 1, 12);
    host.key("backspace");
    assert_eq!(stored(&host), "um, S is the road\u{2026} then");
    host.key("cmd-z");
    assert_eq!(stored(&host), SCENE);

    host.select(ELLIPSIS + 1, ELLIPSIS + 1);
    host.key("backspace");
    assert_eq!(stored(&host), "um, so this is the road then");
    host.key("cmd-z");
    assert_eq!(stored(&host), SCENE);
    assert_eq!(reads(&host), READS);
}

#[test]
fn a_shown_text_longer_or_shorter_than_its_stored_letters_reads_and_types_as_shown() {
    let mut host = host_with(longer_and_shorter);
    assert_eq!(reads(&host), "So, this is the road then");
    assert_eq!(copied(&mut host, 1, END), "So, this is the road then");
    host.select(AFTER_WORD, AFTER_WORD);
    host.type_text("x");
    assert_eq!(stored(&host), "um, Sox, this is the road\u{2026} then");
    host.key("cmd-z");
    assert_eq!(stored(&host), SCENE);

    let road_end = ELLIPSIS;
    host.select(road_end - 1, road_end - 1);
    host.key("right");
    assert_eq!(
        caret(&host),
        ELLIPSIS + 1,
        "past the letter it has none for"
    );
    host.key("backspace");
    assert_eq!(stored(&host), "um, so this is the roa then");
}

fn and_a_full_stop(text: &str, start: usize) -> Vec<DrawnRun> {
    let mut out = capital_and_comma(text, start);
    out.push(DrawnRun::new(start + text.chars().count(), "."));
    out
}

fn found(host: &TestHost, search: &str, case_sensitive: bool) -> Vec<Range> {
    let query = SearchQuery::new(search).case_sensitive(case_sensitive);
    let doc = host.editor.document();
    search::find_all_as_read(doc, &host.editor.drawn(), &query, None)
        .into_iter()
        .map(|m| m.range)
        .collect()
}

#[test]
fn find_over_what_reads_finds_shown_and_drawn_letters_and_leaves_hidden_ones_out() {
    let host = host_with(and_a_full_stop);
    assert_eq!(reads(&host), "So this is the road, then.");
    assert_eq!(found(&host, "So this", true), [Range::new(WORD, 12)]);
    assert_eq!(found(&host, "so THIS", false), [Range::new(WORD, 12)]);
    assert!(found(&host, "so this", true).is_empty());
    assert_eq!(found(&host, "road,", true), [Range::new(20, ELLIPSIS + 1)]);
    assert!(found(&host, "road\u{2026}", false).is_empty());
    assert_eq!(found(&host, "then.", true), [Range::new(26, END)]);
    assert!(found(&host, "um", false).is_empty());
    let stored = search::find_all(host.editor.document(), &SearchQuery::new("um"), None);
    assert_eq!(stored.len(), 1, "the find over stored letters is unchanged");
}

fn you_shown_longer(text: &str, start: usize) -> Vec<DrawnRun> {
    text.find(" you ")
        .map(|at| DrawnRun::in_place_of(Range::new(start + at + 1, start + at + 4), "You."))
        .into_iter()
        .collect()
}

fn you_shown_shorter(text: &str, start: usize) -> Vec<DrawnRun> {
    text.find(" You. ")
        .map(|at| DrawnRun::in_place_of(Range::new(start + at + 1, start + at + 5), "you"))
        .into_iter()
        .collect()
}

#[test]
fn extra_shown_letters_are_drawn_after_the_last_stored_one_and_spare_stored_ones_are_hidden() {
    let mut host = host_over(document_of("and you went", None), you_shown_longer);
    assert_eq!(reads(&host), "and You. went");
    let drawn = host.editor.drawn();
    let extra: Vec<(usize, &str)> = drawn
        .runs()
        .iter()
        .map(|run| (run.pos, run.text.as_str()))
        .collect();
    assert_eq!(extra, [(8, ".")], "after the stored \"you\"");
    assert!(host.editor.hidden().spans().is_empty());
    assert_eq!(copied(&mut host, 1, 13), "and You. went");
    let laid = host.layout.block_layout(0).unwrap().text.clone();
    assert_eq!(laid, "and You. went");

    let mut host = host_over(document_of("and You. went", None), you_shown_shorter);
    assert_eq!(reads(&host), "and you went");
    assert_eq!(
        host.editor.hidden().spans(),
        [Range::new(8, 9)],
        "the spare full stop"
    );
    assert!(host.editor.drawn().runs().is_empty());
    assert_eq!(copied(&mut host, 1, 14), "and you went");
    host.select(8, 8);
    assert_eq!(caret(&host), 9, "no caret among the spare letters");
    assert_eq!(stored(&host), "and You. went", "showing writes nothing");
}
