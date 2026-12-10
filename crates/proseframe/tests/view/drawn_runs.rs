use std::rc::Rc;

use proseframe::engine::drawn::{ReadingPiece, TextEnd};
use proseframe::engine::html::{InlineText, InstanceCodec};
use proseframe::engine::{ClipboardPayload, Command, Granularity, Rejection};
use proseframe::extension::layout::{Affinity, LaidOutDrawn};
use proseframe::model::{Range, testing};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

use crate::view::drawn_common::{DRAWN, EmptySlots, GROUP, LEN, P, document, head, schema};

const MONO: MonoShaper = MonoShaper { advance: 10.0 };

fn host_over(
    doc: proseframe::model::Document,
    column: f32,
    slots: Option<&EmptySlots>,
) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (column + 2.0 * TestHost::typography().padding, 600.0);
    if let Some(slots) = slots {
        host.editor.set_drawn_text("slots", slots.rc());
    }
    host.prepare();
    host
}

fn host(column: f32) -> (TestHost, EmptySlots) {
    let slots = EmptySlots::new();
    (host_over(document(), column, Some(&slots)), slots)
}

fn caret_x(host: &mut TestHost, end: TextEnd) -> f32 {
    host.layout
        .caret_row_at(host.editor.document(), end, Affinity::Downstream, &MONO)
        .x
}

fn text_x(host: &mut TestHost) -> f32 {
    caret_x(host, TextEnd::at(1))
}

fn painted_caret_x(host: &mut TestHost) -> Option<f32> {
    let caret = host.prepare().decorations.caret?;
    Some(caret.x + caret.width / 2.0)
}

fn painted_selection(host: &mut TestHost) -> Vec<(f32, f32)> {
    let x = text_x(host);
    host.prepare()
        .decorations
        .selection
        .iter()
        .filter(|r| r.width > 0.0)
        .map(|r| (r.x - x, r.right() - x))
        .collect()
}

#[test]
fn a_drawn_run_is_laid_out_as_characters_of_its_block() {
    let (mut host, _) = host(400.0);
    let layout = host.layout.block_layout(0).unwrap().clone();
    let s = '\u{fffc}';
    assert_eq!(layout.text, format!("As shown {s}{s}{s}{DRAWN}{s}{s}{s}."));
    assert_eq!(
        layout.drawn,
        vec![LaidOutDrawn {
            offset: 12,
            start: 12,
            len: LEN,
            text: DRAWN.to_owned(),
            inner: 0,
            preview: false,
        }]
    );
    assert_eq!(layout.layout_offset(12, 0), 12, "before the run");
    assert_eq!(layout.layout_offset(12, LEN), 24, "after it");
    assert_eq!(layout.laid_char(12), 24, "the slot's close token");
    assert_eq!(layout.laid_char(15), 27, "the full stop");
    assert_eq!(layout.block_offset(18), (12, 6), "inside the run");
    assert_eq!(layout.block_offset(24), (12, LEN));
    assert_eq!(layout.block_offset(27), (15, 0));

    let x = text_x(&mut host);
    assert_eq!(caret_x(&mut host, TextEnd::at(P)) - x, 90.0);
    assert_eq!(caret_x(&mut host, TextEnd::new(P, LEN)) - x, 210.0);
    let doc = host.editor.document();
    let stop = host.layout.rects_for_range(doc, Range::new(16, 17), &MONO);
    assert_eq!((stop[0].x - x, stop[0].right() - x), (210.0, 220.0));

    let close = host.layout.token_room(doc, 13, &MONO).unwrap();
    assert_eq!((close.room.x - x, close.room.width), (210.0, 0.0));
    let slot = host.layout.rects_for_range(doc, Range::new(12, 14), &MONO);
    assert_eq!((slot[0].x - x, slot[0].right() - x), (90.0, 210.0));
    assert!(
        host.layout
            .rects_for_range(doc, Range::new(13, 13), &MONO)
            .is_empty()
    );
    let group = doc.inline_at(12).into_iter().last().unwrap();
    assert_eq!(group.family(), GROUP);
    let geometry = host.inline_geometry(&group.id).unwrap();
    let row = geometry.rows[0].line;
    assert_eq!((row.x - x, row.right() - x), (90.0, 210.0));
}

#[test]
fn nothing_drawn_lays_out_as_before() {
    let mut plain = host_over(document(), 400.0, None);
    let layout = plain.layout.block_layout(0).unwrap().clone();
    assert!(layout.drawn.is_empty());
    assert_eq!(layout.char_count, 16);
    let x = text_x(&mut plain);
    assert_eq!(
        caret_x(&mut plain, TextEnd::new(P, LEN)) - x,
        90.0,
        "no run, no offset"
    );
}

#[test]
fn the_painted_caret_crosses_a_drawn_run_in_one_press() {
    let (mut host, _) = host(400.0);
    let x = text_x(&mut host);
    host.select(P, P);
    assert_eq!(painted_caret_x(&mut host).unwrap() - x, 90.0);
    host.key("right");
    assert_eq!(head(&host), TextEnd::new(P, LEN));
    assert_eq!(painted_caret_x(&mut host).unwrap() - x, 210.0);
}

#[test]
fn a_selection_that_holds_a_run_paints_over_it() {
    let (mut host, _) = host(400.0);
    host.select(P, P);
    host.key("shift-right");
    assert_eq!(painted_selection(&mut host), vec![(90.0, 210.0)]);
    assert!(host.prepare().decorations.caret.is_none());
    host.select(3, 17);
    assert_eq!(painted_selection(&mut host), vec![(20.0, 220.0)]);
    host.select(P, P);
    host.key("right");
    host.key("shift-right");
    assert_eq!(head(&host), TextEnd::at(14));
    assert!(
        painted_selection(&mut host)
            .iter()
            .all(|&(a, _)| a >= 210.0),
        "nothing over the run: {:?}",
        painted_selection(&mut host)
    );
}

#[test]
fn backspace_and_delete_do_not_reach_across_a_run() {
    let (mut host, _) = host(400.0);
    let text = host.editor.document().text();
    let refused = |host: &mut TestHost, cmd: Command| {
        let outcome = host.editor.execute(cmd).unwrap();
        outcome.rejection().cloned()
    };
    host.select(P, P);
    host.key("right");
    assert_eq!(
        refused(&mut host, Command::DeleteBackward(Granularity::Grapheme)),
        Some(Rejection::DrawnText)
    );
    host.select(P, P);
    assert_eq!(
        refused(&mut host, Command::DeleteForward(Granularity::Grapheme)),
        Some(Rejection::DrawnText)
    );
    host.select(P, P);
    host.key("shift-right");
    assert_eq!(
        refused(&mut host, Command::DeleteBackward(Granularity::Grapheme)),
        Some(Rejection::DrawnText)
    );
    assert_eq!(host.editor.document().text(), text, "nothing was removed");
    host.select(P, P);
    host.key("right");
    assert!(host.type_text("x"));
    assert_eq!(host.editor.document().text_range(Range::new(13, 14)), "x");
    host.prepare();
    assert!(host.layout.block_layout(0).unwrap().drawn.is_empty());
}

#[test]
fn screen_readers_read_a_drawn_run() {
    let (mut host, _) = host(400.0);
    host.select(P, P);
    host.key("right");
    let snapshot = host.a11y_snapshot();
    let run = &snapshot.runs[0];
    assert!(run.value.contains(DRAWN), "{:?}", run.value);
    assert_eq!(
        run.drawn,
        vec![proseframe::extension::a11y::DrawnChars {
            chars: 12..24,
            inner: 0
        }]
    );
    assert_eq!(run.char_len, 28);
    assert_eq!(run.block_chars(), 16);
    let (anchor, focus) = snapshot.selection.unwrap();
    assert_eq!((anchor.character_index, focus.character_index), (24, 24));
    assert_eq!(run.block_offset(18), (12, 6));
    assert_eq!(run.block_offset(25), (13, 0));
    assert_eq!(
        proseframe::adapter::front_end::a11y::document_position(
            &snapshot.runs,
            0,
            18,
            &host.layout
        ),
        Some(P)
    );
    host.select(P, P);
    let (_, focus) = host.a11y_snapshot().selection.unwrap();
    assert_eq!(focus.character_index, 12);
}

#[derive(Debug)]
struct Bracketed;

impl InstanceCodec for Bracketed {
    fn inline_text(&self, node: &InlineText<'_>) -> Option<String> {
        Some(format!("({})", node.content))
    }
}

#[test]
fn a_copy_that_holds_a_run_writes_its_text() {
    let (mut host, _) = host(400.0);
    let copy = |host: &mut TestHost| -> ClipboardPayload {
        let outcome = host.editor.execute(Command::Copy).unwrap();
        outcome.clipboard().cloned().expect("a copy")
    };
    host.select(1, 17);
    let payload = copy(&mut host);
    assert_eq!(payload.text, "As shown Desmond 2016.");
    let html = payload.html.clone().unwrap();
    assert!(
        html.contains("<span data-proseframe-drawn=\"\">Desmond 2016</span>"),
        "{html}"
    );
    let fragment = payload.fragment.clone().unwrap();
    assert!(
        !fragment
            .plain_text(host.editor.document().schema())
            .contains("Desmond")
    );
    let blocks = proseframe::engine::from_html(&html, host.editor.document().schema()).blocks;
    let stored: String = blocks.iter().map(|b| b.plain_text()).collect();
    assert!(!stored.contains("Desmond"), "{stored:?}");

    host.editor.register_atom_codec(GROUP, Rc::new(Bracketed));
    assert_eq!(copy(&mut host).text, "As shown (Desmond 2016).");

    host.select(P, P);
    host.key("shift-right");
    let payload = copy(&mut host);
    assert_eq!(payload.text, DRAWN);
    assert!(payload.fragment.is_none());
    host.select(P, P);
    host.key("right");
    host.key("shift-right");
    host.key("shift-right");
    host.key("shift-right");
    assert_eq!(head(&host), TextEnd::at(17));
    assert!(!copy(&mut host).text.contains("Desmond"));
}

#[test]
fn a_reading_tells_drawn_text_from_stored_text() {
    let (host, _) = host(400.0);
    let doc = host.editor.document();
    let reading = host.editor.drawn().reading(doc, Range::new(1, 17));
    let drawn: Vec<(&str, usize)> = reading
        .pieces
        .iter()
        .filter_map(|(bytes, piece)| match piece {
            ReadingPiece::Drawn(pos) => Some((&reading.text[bytes.clone()], *pos)),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, vec![(DRAWN, P)]);
    assert!(reading.text.starts_with("As shown "));
    assert!(reading.text.ends_with('.'));
}

#[test]
fn the_provider_is_asked_once_per_document_state() {
    let (mut host, slots) = host(400.0);
    let asked = slots.calls.get();
    assert_eq!(asked, 1, "the editor and the layout shared one answer");
    for _ in 0..3 {
        host.key("right");
        host.prepare();
        host.a11y_snapshot();
    }
    assert_eq!(slots.calls.get(), asked, "moving the caret asks nothing");
    host.select(1, 1);
    host.type_text("Yes, ");
    let after = slots.calls.get();
    assert!(
        after > asked && after <= asked + 2,
        "asked again after the edit: {after}"
    );
    host.prepare();
    assert_eq!(slots.calls.get(), after);
    *slots.text.borrow_mut() = "Desmond 2016a".to_owned();
    host.editor.redraw();
    host.prepare();
    assert_eq!(slots.calls.get(), after + 1);
    let layout = host.layout.block_layout(0).unwrap().clone();
    assert_eq!(layout.drawn[0].text, "Desmond 2016a");
}

#[test]
fn a_slot_with_a_drawn_run_and_no_stored_text_survives_a_round_trip() {
    let mut doc = document();
    let reloaded = testing::reload_with_schema(&mut doc, schema());
    assert_eq!(reloaded.text(), doc.text());
    let slots = EmptySlots::new();
    let mut host = host_over(reloaded, 400.0, Some(&slots));
    assert_eq!(host.editor.drawn().runs().len(), 1);
    assert_eq!(host.editor.drawn().runs()[0].pos, P);
    host.select(P, P);
    host.key("right");
    assert_eq!(head(&host), TextEnd::new(P, LEN));

    if !testing::skip_unless_merge() {
        return;
    }
    let mut peer = host.editor.document_mut().fork().unwrap();
    peer.insert(1, "Yes. ").unwrap();
    host.merge(&mut peer).unwrap();
    assert_eq!(host.editor.drawn().runs()[0].pos, P + 5);
    assert_eq!(head(&host), TextEnd::new(P + 5, LEN));
    peer.merge(host.editor.document_mut()).unwrap();
    assert_eq!(peer.text(), host.editor.document().text());
}

#[test]
fn a_run_inside_hidden_text_is_not_drawn() {
    let (mut host, _) = host(400.0);
    #[derive(Debug)]
    struct HideGroup;
    impl proseframe::engine::hidden::HiddenText for HideGroup {
        fn hidden(
            &self,
            _: &proseframe::model::Contents,
        ) -> Vec<proseframe::engine::hidden::HiddenRange> {
            vec![proseframe::engine::hidden::HiddenRange::omitted(
                Range::new(10, 16),
            )]
        }
    }
    host.editor.set_hidden_text("group", Rc::new(HideGroup));
    host.prepare();
    assert!(host.editor.drawn().is_empty());
    assert!(host.layout.block_layout(0).unwrap().drawn.is_empty());
    host.editor.remove_hidden_text("group");
    host.prepare();
    assert_eq!(host.layout.block_layout(0).unwrap().drawn.len(), 1);
}

#[cfg(feature = "reflow")]
#[test]
fn a_motion_over_a_drawn_run_settles_where_the_run_is_laid_out() {
    #[derive(Debug)]
    struct Switch(Rc<std::cell::Cell<bool>>);
    impl proseframe::engine::hidden::HiddenText for Switch {
        fn hidden(
            &self,
            _: &proseframe::model::Contents,
        ) -> Vec<proseframe::engine::hidden::HiddenRange> {
            if self.0.get() {
                vec![proseframe::engine::hidden::HiddenRange::omitted(
                    Range::new(1, 4),
                )]
            } else {
                Vec::new()
            }
        }
    }
    let (mut host, _) = host(150.0);
    let clock = proseframe::view::clock::ManualClock::new(0);
    host.set_clock(clock.clone());
    host.set_reduced_motion(false);
    host.set_reflow(true);
    let on = Rc::new(std::cell::Cell::new(false));
    host.editor
        .set_hidden_text("switch", Rc::new(Switch(on.clone())));
    host.draw();
    on.set(true);
    host.editor.rehide();
    host.prepare();
    assert!(host.reflow().current().is_some(), "a motion runs");
    let length = host.reflow().length().unwrap().as_millis() as u64;
    for _ in 0..4 {
        clock.advance(length / 3);
        host.draw();
    }
    host.select(5, 5);
    host.animate_next_edit();
    host.type_text("a few more words ");
    for _ in 0..4 {
        clock.advance(length / 3);
        host.draw();
    }
    assert!(host.reflow().current().is_none(), "at rest");
    let layout = host.layout.block_layout(0).unwrap().clone();
    assert_eq!(layout.drawn.len(), 1);
    assert_eq!(layout.drawn[0].text, DRAWN);
}

#[test]
fn an_edit_above_keeps_the_layout_of_a_block_with_a_drawn_run() {
    let mut doc = document();
    doc.split_block(1, proseframe::model::BlockType::Paragraph)
        .unwrap();
    doc.insert(1, "Above").unwrap();
    doc.take_changes();
    let slots = EmptySlots::new();
    let mut host = host_over(doc, 400.0, Some(&slots));
    let before = host.layout.block_layout(1).expect("laid out").clone();
    let run_at = |host: &TestHost| host.layout.drawn().runs()[0].pos;
    let pos = run_at(&host);
    let performed = host.layout.layouts_performed();

    host.select(3, 3);
    host.editor
        .execute(Command::InsertText("x".to_owned()))
        .unwrap();
    host.prepare();

    let after = host.layout.block_layout(1).expect("laid out");
    assert!(
        std::rc::Rc::ptr_eq(after, &before),
        "the block below kept its layout"
    );
    assert_eq!(
        host.layout.layouts_performed() - performed,
        1,
        "only the edited block"
    );
    assert_eq!(run_at(&host), pos + 1, "the run moved with the text");
    assert_eq!(after.drawn[0].text, DRAWN);
}
