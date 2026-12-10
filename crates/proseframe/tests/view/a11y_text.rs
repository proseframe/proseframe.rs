use std::rc::Rc;

use crate::view::common::Laid;
use proseframe::adapter::front_end::a11y::{A11yNode, A11yRequest, RunPosition};
use proseframe::document::Feature;
use proseframe::engine::drawn::{DrawnPreview, TextEnd};
use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder};
use proseframe::engine::{Access, Command, Selection};
use proseframe::extension::a11y::{A11ySnapshot, TextRunNode};
use proseframe::extension::{Extension, InputOwner};
use proseframe::model::{
    Block, Contents, Document, MarkSpec, Payload, Range, Schema, builtin, testing,
};
use proseframe::view::test_host::TestHost;

const LONG: &str = "Alpha beta gamma delta epsilon zeta eta theta iota kappa \
                    lambda mu nu xi omicron pi rho sigma tau upsilon phi";

fn blocks(texts: &[&str]) -> Document {
    let mut doc = testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        let block = if *text == "---" {
            Block::new(builtin::HORIZONTAL_RULE)
        } else {
            Block::new(builtin::PARAGRAPH)
        };
        if i == 0 {
            if *text == "---" {
                doc.set_block_type(0, block).unwrap();
            }
        } else {
            doc.split_block(doc.len(), block).unwrap();
        }
        if *text != "---" && !text.is_empty() {
            let end = doc.len();
            doc.insert(end, text).unwrap();
        }
    }
    doc.take_changes();
    doc
}

fn platform_text(snapshot: &A11ySnapshot) -> String {
    snapshot.runs.iter().map(|run| run.value.as_str()).collect()
}

fn selected_text(snapshot: &A11ySnapshot) -> String {
    let (anchor, focus) = snapshot.selection.expect("a selection");
    let global = |p: RunPosition| -> usize {
        snapshot.runs[..p.run]
            .iter()
            .map(|run| run.value.chars().count())
            .sum::<usize>()
            + p.character_index
    };
    platform_text(snapshot)
        .chars()
        .skip(global(anchor))
        .take(global(focus) - global(anchor))
        .collect()
}

fn values(snapshot: &A11ySnapshot) -> Vec<&str> {
    snapshot.runs.iter().map(|run| run.value.as_str()).collect()
}

fn assert_consistent(run: &TextRunNode) {
    let n = run.character_lengths.len();
    assert_eq!(run.char_len, n, "{run:?}");
    assert_eq!(run.laid().character_positions.len(), n, "{run:?}");
    assert_eq!(run.laid().character_widths.len(), n, "{run:?}");
    let bytes: usize = run.character_lengths.iter().map(|&l| usize::from(l)).sum();
    assert_eq!(bytes, run.value.len(), "{run:?}");
}

#[test]
fn blocks_are_separated_by_a_newline_and_wrapped_rows_are_not() {
    let mut host = TestHost::new(blocks(&[
        "Speaker A: lorem.",
        LONG,
        "Speaker B: héllo wörld.",
    ]));
    let snapshot = host.a11y_snapshot();
    assert!(
        snapshot.runs.iter().filter(|run| run.block == 1).count() >= 3,
        "the long paragraph wraps: {:?}",
        values(&snapshot)
    );
    assert_eq!(
        platform_text(&snapshot),
        format!("Speaker A: lorem.\n{LONG}\nSpeaker B: héllo wörld.")
    );
    for run in &snapshot.runs {
        assert_consistent(run);
        let last_of_block = snapshot
            .runs
            .iter()
            .rposition(|r| r.block == run.block)
            .is_some_and(|i| std::ptr::eq(&snapshot.runs[i], run));
        let last_block = run.block == 2;
        assert_eq!(
            run.value.ends_with('\n'),
            last_of_block && !last_block,
            "only a block's last run ends a paragraph: {:?}",
            run.value
        );
        if run.value.ends_with('\n') {
            assert_eq!(run.laid().character_widths.last(), Some(&0.0));
            let n = run.char_len;
            assert_eq!(
                run.laid().character_positions[n - 1],
                run.laid().character_positions[n - 2] + run.laid().character_widths[n - 2]
            );
            assert_eq!(
                run.laid().bounds.width,
                run.laid().character_positions[n - 1]
            );
        }
    }
}

#[test]
fn every_position_round_trips_and_the_newline_is_the_block_end() {
    let mut host = TestHost::new(blocks(&["ab", LONG, "", "cd"]));
    for block in 0..4 {
        let start = host.block_start(block).unwrap();
        let text_len = [2, LONG.chars().count(), 0, 2][block];
        for offset in 0..=text_len {
            let pos = start + offset;
            host.select(pos, pos);
            let snapshot = host.a11y_snapshot();
            let (anchor, focus) = snapshot.selection.expect("a selection");
            assert_eq!(anchor, focus);
            let run = &snapshot.runs[focus.run];
            assert_eq!(run.block, block, "{pos}: {run:?}");
            if offset == text_len && block < 3 {
                assert_eq!(
                    focus.character_index,
                    run.char_len - 1,
                    "the end of block {block} is before its newline"
                );
            }
            host.select(1, 1);
            let response = host.a11y_request(
                &snapshot.runs,
                A11yRequest::SetSelection {
                    anchor: focus,
                    focus,
                },
            );
            assert!(response.redraw || pos == 1, "{pos}");
            assert_eq!(
                host.selection(),
                (pos, pos),
                "block {block}, offset {offset}"
            );
        }
    }
    let snapshot = host.a11y_snapshot();
    let first = &snapshot.runs[0];
    assert_eq!(first.value, "ab\n");
    let after = RunPosition {
        run: 0,
        character_index: first.char_len,
    };
    host.a11y_request(
        &snapshot.runs,
        A11yRequest::SetSelection {
            anchor: after,
            focus: after,
        },
    );
    let end = host.block_start(0).unwrap() + 2;
    assert_eq!(host.selection(), (end, end));
}

#[test]
fn a_selection_across_blocks_reads_with_the_newline_between() {
    let mut host = TestHost::new(blocks(&["Speaker A: lorem.", "Speaker B: ipsum."]));
    let from = host.block_start(0).unwrap() + 11;
    let to = host.block_start(1).unwrap() + 9;
    host.select(from, to);
    let snapshot = host.a11y_snapshot();
    let (anchor, focus) = snapshot.selection.unwrap();
    assert_eq!(selected_text(&snapshot), "lorem.\nSpeaker B");
    host.select(1, 1);
    host.a11y_request(&snapshot.runs, A11yRequest::SetSelection { anchor, focus });
    assert_eq!(host.selection(), (from, to));
}

#[test]
fn an_index_past_a_runs_end_stays_in_the_run_and_a_missing_run_is_ignored() {
    let mut host = TestHost::new(blocks(&[LONG, "cd"]));
    let snapshot = host.a11y_snapshot();
    let row = &snapshot.runs[0];
    assert!(!row.value.ends_with('\n'), "the first row wraps: {row:?}");
    let past = RunPosition {
        run: 0,
        character_index: 99,
    };
    host.a11y_request(
        &snapshot.runs,
        A11yRequest::SetSelection {
            anchor: past,
            focus: past,
        },
    );
    let end = host.block_start(0).unwrap() + row.char_len;
    assert_eq!(host.selection(), (end, end));
    let missing = RunPosition {
        run: snapshot.runs.len(),
        character_index: 0,
    };
    host.a11y_request(
        &snapshot.runs,
        A11yRequest::SetSelection {
            anchor: missing,
            focus: missing,
        },
    );
    assert_eq!(host.selection(), (end, end));
}

#[test]
fn an_empty_paragraph_is_a_line_and_a_rule_has_no_run() {
    let mut host = TestHost::new(blocks(&["ab", "", "---", "cd"]));
    let snapshot = host.a11y_snapshot();
    assert_eq!(values(&snapshot), ["ab\n", "\n", "cd"]);
    assert_eq!(platform_text(&snapshot), "ab\n\ncd");
    let empty = &snapshot.runs[1];
    assert_eq!(empty.block, 1);
    assert!(
        empty.laid().bounds.height > 0.0,
        "{:?}",
        empty.laid().bounds
    );
    assert!(empty.laid().bounds.y > snapshot.runs[0].laid().bounds.y);
    assert_eq!(empty.laid().bounds.x, snapshot.runs[0].laid().bounds.x);
    assert!(
        snapshot.runs.iter().all(|run| run.block != 2),
        "no run for the rule"
    );

    let pos = host.block_start(1).unwrap();
    host.select(pos, pos);
    let (_, focus) = host.a11y_snapshot().selection.unwrap();
    assert_eq!(
        focus,
        RunPosition {
            run: 1,
            character_index: 0
        }
    );
}

#[test]
fn a_selected_rule_is_reported_before_the_text_after_it() {
    let mut host = TestHost::new(blocks(&["ab", "---", "cd", "ef"]));
    let rule = host.block_start(1).unwrap() - 1;
    host.editor.set_selection(Selection::node(rule)).unwrap();
    assert!(matches!(host.editor.selection(), Selection::Node { .. }));
    let snapshot = host.a11y_snapshot();
    let (_, focus) = snapshot.selection.expect("reported");
    assert_eq!(snapshot.runs[focus.run].block, 2, "{snapshot:?}");
    assert_eq!(focus.character_index, 0);
}

#[test]
fn an_extensions_reading_position_is_reported_as_the_selection() {
    struct Reading(Option<Range>);
    impl Extension for Reading {
        fn accessible_selection(&self) -> Option<Range> {
            self.0
        }
    }
    let mut host = TestHost::new(blocks(&["Speaker A: lorem ipsum.", "Speaker B: dolor."]));
    host.add_feature(Feature::new("probe").extension(move || Reading(None)))
        .unwrap();
    let caret = host.block_start(0).unwrap() + 2;
    host.select(caret, caret);
    let word = host.block_start(1).unwrap() + 11;
    host.extension_mut::<Reading>().unwrap().0 = Some(Range::new(word, word + 5));
    assert_eq!(selected_text(&host.a11y_snapshot()), "dolor");
    assert_eq!(
        host.selection(),
        (caret, caret),
        "the engine's selection stays"
    );

    host.extension_mut::<Reading>().unwrap().0 = None;
    let caret_at = RunPosition {
        run: 0,
        character_index: 2,
    };
    assert_eq!(host.a11y_snapshot().selection, Some((caret_at, caret_at)));
}

fn reading(snapshot: &A11ySnapshot) -> Vec<(String, usize, (usize, usize))> {
    let mut out = Vec::new();
    for run in &snapshot.runs {
        let mut byte = 0;
        for (i, &len) in run.character_lengths.iter().enumerate() {
            let len = usize::from(len);
            out.push((
                run.value[byte..byte + len].to_owned(),
                run.block,
                run.block_offset(i),
            ));
            byte += len;
        }
    }
    out
}

fn assert_reads_alike_laid_out_or_not(name: &str, host: &mut TestHost) {
    let laid = host.a11y_snapshot();
    assert!(
        laid.runs.iter().all(|run| run.geometry.is_some()),
        "{name}: the fixture fits the view: {:?}",
        values(&laid)
    );
    let unlaid = host.a11y_snapshot_unlaid();
    assert!(unlaid.runs.iter().all(|run| run.geometry.is_none()));
    assert_eq!(
        reading(&laid),
        reading(&unlaid),
        "{name}: {:?}",
        values(&unlaid)
    );
    let named = |snapshot: &A11ySnapshot| {
        snapshot
            .inlines
            .iter()
            .map(|inline| {
                (
                    inline.id.clone(),
                    inline.name.clone(),
                    !inline.runs.is_empty(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(named(&laid), named(&unlaid), "{name}");
    assert!(unlaid.inlines.iter().all(|inline| inline.bounds.is_none()));
}

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

#[test]
fn a_block_reads_the_same_characters_laid_out_or_not() {
    let wide = "x".repeat(300);
    let mut hosts: Vec<(&str, TestHost)> = Vec::new();
    hosts.push((
        "rows",
        TestHost::new(blocks(&[
            "Speaker A: lorem.",
            LONG,
            "",
            "---",
            "one\ntwo\n",
            "cd",
        ])),
    ));
    hosts.push((
        "a line longer than a run",
        TestHost::new(blocks(&[&format!("ab {wide} cd")])),
    ));
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("person").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "Met  today.").unwrap();
    doc.insert_atom(5, "person", &Payload::new().with("text", "Ada"))
        .unwrap();
    hosts.push((
        "an inline atom",
        TestHost::new(testing::without_history(&mut doc)),
    ));
    hosts.push((
        "named inlines",
        crate::view::inline_a11y::host(crate::view::inline_a11y::mention_and_note().0),
    ));
    let mut host = TestHost::new(crate::view::drawn_common::document());
    let slots = crate::view::drawn_common::EmptySlots::new();
    host.editor.set_drawn_text("slots", slots.rc());
    host.editor
        .set_drawn_preview(Some(DrawnPreview::new(TextEnd::at(4), "(Smith 2020) ")));
    hosts.push(("drawn runs and a preview", host));
    let mut host = TestHost::new(blocks(&["so um we went", "Fold", "inside", "after"]));
    let inside = host.block_start(2).unwrap();
    host.editor.set_hidden_text(
        "hidden",
        Rc::new(Fixed(vec![
            HiddenRange::omitted(4..7).with_placeholder(Placeholder::inline(40.0, "uh")),
            HiddenRange::folded(Range::new(inside - 1, inside + 6))
                .with_placeholder(Placeholder::block(30.0, "1 paragraph")),
        ])),
    );
    hosts.push(("hidden text", host));
    let mut doc = blocks(&["before"]);
    let table = doc.insert_table(doc.len(), 2, 2).unwrap();
    for (row, col, text) in [(0, 0, "Name"), (0, 1, "Age"), (1, 0, "Ada"), (1, 1, "36")] {
        let map = doc.table(&table).unwrap();
        let block = map.cell_at(row, col).unwrap().first_block().unwrap();
        let at = doc.block(block).unwrap().range.start + 1;
        doc.insert(at, text).unwrap();
    }
    hosts.push(("a table", TestHost::new(testing::without_history(&mut doc))));
    for (name, mut host) in hosts {
        assert_reads_alike_laid_out_or_not(name, &mut host);
    }
}

fn long_document(count: usize) -> (Document, String) {
    let texts: Vec<String> = (0..count).map(|i| format!("Speaker {i}: {LONG}")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    (blocks(&refs), texts.join("\n"))
}

fn view_the_end(host: &mut TestHost) {
    for _ in 0..50 {
        if !host.wheel(1.0e6) {
            break;
        }
        host.prepare();
    }
}

#[test]
fn the_whole_text_is_read_and_keeps_its_indices_as_the_view_scrolls() {
    let (doc, text) = long_document(150);
    let mut host = TestHost::new(doc);
    let top = host.a11y_snapshot();
    assert_eq!(top.text(), text);
    let last = top.runs.last().unwrap();
    assert!(
        last.geometry.is_none(),
        "the end is not laid out at the top"
    );
    assert!(top.runs[0].geometry.is_some());

    view_the_end(&mut host);
    let end = host.a11y_snapshot();
    assert_eq!(end.text(), text);
    assert!(
        end.runs[0].geometry.is_none(),
        "the top is not laid out at the end"
    );
    assert!(end.runs.last().unwrap().geometry.is_some());
    assert_eq!(reading(&top), reading(&end));
}

#[test]
fn a_selection_into_text_not_laid_out_is_reported_where_it_is() {
    let (doc, text) = long_document(150);
    let mut host = TestHost::new(doc);
    let from = host.block_start(0).unwrap() + 11;
    let to = host.block_start(140).unwrap() + 12;
    host.select(from, to);
    let snapshot = host.a11y_snapshot();
    let (anchor, focus) = snapshot.selection.unwrap();
    assert!(snapshot.runs[anchor.run].geometry.is_some());
    assert!(snapshot.runs[focus.run].geometry.is_none());
    let start = "Speaker 0: ".len();
    let end = text.find("Speaker 140: ").unwrap() + "Speaker 140:".len();
    assert_eq!(selected_text(&snapshot), text[start..end]);
    host.select(1, 1);
    host.a11y_request(&snapshot.runs, A11yRequest::SetSelection { anchor, focus });
    assert_eq!(host.selection(), (from, to));
}

#[test]
fn a_blocks_text_is_made_once_and_again_only_when_it_changes() {
    let (doc, _) = long_document(150);
    let mut host = TestHost::new(doc);
    host.a11y_snapshot();
    view_the_end(&mut host);
    host.a11y_snapshot();
    let built = host.layout.spoken_blocks_built();
    assert_eq!(built, 150);
    host.a11y_snapshot();
    host.wheel(-1.0e6);
    host.a11y_snapshot();
    view_the_end(&mut host);
    host.a11y_snapshot();
    assert_eq!(host.layout.spoken_blocks_built(), built);

    let caret = host.block_start(0).unwrap() + 1;
    host.select(caret, caret);
    host.type_text("x");
    assert!(host.a11y_snapshot().text().starts_with("Sxpeaker 0"));
    assert_eq!(host.layout.spoken_blocks_built(), built);

    if !testing::skip_unless_merge() {
        return;
    }
    let mut peer = host.editor.document_mut().fork().unwrap();
    let far = peer.block(120).unwrap().range.start + 1;
    peer.insert(far, "Q").unwrap();
    host.merge(&mut peer).unwrap();
    let snapshot = host.a11y_snapshot();
    assert!(snapshot.text().contains("\nQSpeaker 120: "));
    assert_eq!(host.layout.spoken_blocks_built(), built + 1);
}

#[test]
fn a_selection_or_a_scroll_into_text_not_laid_out_brings_it_on_screen() {
    let (doc, _) = long_document(150);
    let mut host = TestHost::new(doc);
    let on_screen = |host: &mut TestHost, snapshot: &A11ySnapshot, run: usize| {
        let viewport = host.prepare().frame.viewport;
        let bounds = snapshot.runs[run].laid().bounds;
        viewport.y <= bounds.y && bounds.bottom() <= viewport.bottom()
    };

    let snapshot = host.a11y_snapshot();
    let far = snapshot
        .runs
        .iter()
        .position(|run| run.block == 140)
        .unwrap();
    assert!(snapshot.runs[far].geometry.is_none());
    let at = RunPosition {
        run: far,
        character_index: 3,
    };
    host.a11y_request(
        &snapshot.runs,
        A11yRequest::SetSelection {
            anchor: at,
            focus: at,
        },
    );
    let caret = host.block_start(140).unwrap() + 3;
    assert_eq!(host.selection(), (caret, caret));
    let next = host.a11y_snapshot();
    let (_, focus) = next.selection.unwrap();
    assert_eq!(next.runs[focus.run].block, 140);
    assert!(on_screen(&mut host, &next, focus.run));

    let far = next.runs.iter().position(|run| run.block == 30).unwrap();
    assert!(next.runs[far].geometry.is_none());
    let response = host.a11y_request(&next.runs, A11yRequest::ScrollIntoView(far));
    assert!(response.redraw);
    let after = host.a11y_snapshot();
    let far = after.runs.iter().position(|run| run.block == 30).unwrap();
    assert!(on_screen(&mut host, &after, far));
    assert_eq!(host.selection(), (caret, caret), "the caret stays");
}

fn select_run(from: usize, to: usize) -> A11yRequest<'static> {
    let at = |character_index| RunPosition {
        run: 0,
        character_index,
    };
    A11yRequest::SetSelection {
        anchor: at(from),
        focus: at(to),
    }
}

#[test]
fn a_replacement_types_over_the_selection_and_a_value_replaces_the_whole_text_in_one_undo_step() {
    let mut host = TestHost::new(blocks(&["first", "second", "third"]));
    let runs = host.a11y_snapshot().runs;
    let before = host.editor.document().text();
    let set = host.a11y_request(&runs, A11yRequest::SetValue("one\ntwo"));
    assert!(set.redraw);
    assert_eq!(
        host.editor.document().text(),
        blocks(&["one", "two"]).text()
    );
    let end = host.editor.document().len();
    assert_eq!(host.selection(), (end, end), "the caret is at the end");
    host.key("cmd-z");
    assert_eq!(host.editor.document().text(), before);

    host.a11y_request(&runs, select_run(0, 5));
    let replaced = host.a11y_request(&runs, A11yRequest::ReplaceSelection("bye"));
    assert!(replaced.redraw);
    assert_eq!(host.editor.document().block_text(0).as_deref(), Some("bye"));
}

#[test]
fn a_value_replaces_tables_too_wherever_the_caret_was() {
    for (texts, caret_block, rows, value) in [
        (["first", "second"], 0, 2, ""),
        (["first", ""], 1, 1, "plain"),
    ] {
        let mut host = TestHost::new(blocks(&texts));
        let caret = host.block_start(caret_block).unwrap();
        host.select(caret, caret);
        host.editor
            .execute(Command::InsertTable {
                rows,
                cols: 2,
                header_row: false,
            })
            .unwrap();
        assert!(!host.editor.document().tables().is_empty());
        host.a11y_request(&[], A11yRequest::SetValue(value));
        let doc = host.editor.document();
        assert!(doc.tables().is_empty(), "{value:?}");
        assert_eq!(doc.block_count(), 1, "{value:?}");
        assert_eq!(doc.block_text(0).as_deref(), Some(value));
    }
}

type NodeCase = (Access, InputOwner, A11yNode);

#[test]
fn a_view_that_takes_no_edits_says_so_and_still_takes_a_selection() {
    let node = |text_input, read_only, accepts_edits| A11yNode {
        text_input,
        read_only,
        accepts_edits,
    };
    let cases: [NodeCase; 3] = [
        (Access::Writable, InputOwner::View, node(true, false, true)),
        (
            Access::Writable,
            InputOwner::Extensions,
            node(true, true, false),
        ),
        (
            Access::ReadOnly,
            InputOwner::View,
            node(false, false, false),
        ),
    ];
    for (access, input, expected) in cases {
        let mut host = TestHost::new(blocks(&["hello world"]));
        host.editor.set_access(access).unwrap();
        host.set_input_owner(input);
        assert_eq!(host.a11y_node(), expected);

        let runs = host.a11y_snapshot().runs;
        assert!(host.a11y_request(&runs, select_run(2, 5)).redraw);
        assert_eq!(host.selection(), (3, 6), "{access:?} {input:?}");
        let reported = host.a11y_snapshot().selection;
        assert_eq!(
            reported.map(|(anchor, focus)| (anchor.character_index, focus.character_index)),
            expected.text_input.then_some((2, 5)),
            "only a text input reports its selection"
        );

        for edit in [
            A11yRequest::ReplaceSelection("bye"),
            A11yRequest::SetValue("bye"),
        ] {
            let response = host.a11y_request(&runs, edit);
            assert_eq!(
                response.redraw, expected.accepts_edits,
                "{access:?} {input:?}"
            );
        }
        let text = host.editor.document().block_text(0).unwrap();
        assert_eq!(text == "hello world", !expected.accepts_edits);
    }
}
