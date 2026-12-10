use std::collections::HashMap;

use proptest::prelude::*;
use proseframe::adapter::store::Side;
use proseframe::engine::{
    Boundary, ClipboardPayload, Command, Editor, NodeRef, Platform, Selection, SurfaceConfig,
};
use proseframe::model::{BlockType, Document, Range, RecordedSelection};
use proseframe::store::Cursor;

fn stores() -> Vec<(&'static str, Document)> {
    #[allow(unused_mut)]
    let mut out = vec![("memory", Document::in_memory())];
    #[cfg(feature = "automerge")]
    out.push(("automerge", Document::new()));
    #[cfg(feature = "yrs")]
    out.push((
        "yrs",
        Document::with_store(
            Box::new(proseframe::store::yrs::YrsStore::new()),
            proseframe::model::Schema::builtin(),
        )
        .unwrap(),
    ));
    out
}

fn with_text(text: &str) -> Vec<(&'static str, Document)> {
    stores()
        .into_iter()
        .map(|(store, mut d)| {
            d.insert(1, text).unwrap();
            d.close_history();
            (store, d)
        })
        .collect()
}

fn at(d: &Document, needle: &str) -> usize {
    let text = d.text();
    let byte = text.find(needle).expect("in the text");
    text[..byte].chars().count()
}

fn char_at(d: &Document, cursor: &Cursor) -> Option<char> {
    let pos = d.position(cursor).unwrap();
    d.text().chars().nth(pos)
}

#[test]
fn a_cursor_follows_text_undo_puts_back() {
    for (store, mut d) in with_text("Alpha beta gamma.") {
        let b = at(&d, "beta");
        let first = d.cursor_at(b).unwrap();
        let third = d.cursor_at(b + 2).unwrap();
        let space = d.cursor_at(b + 4).unwrap();
        d.delete(b..b + 4).unwrap();
        assert_eq!(d.position(&first).unwrap(), b, "{store}: on the space");
        assert_eq!(d.position(&third).unwrap(), b, "{store}: on the space");
        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}Alpha beta gamma.");
        assert_eq!(d.position(&first).unwrap(), b, "{store}: on the b");
        assert_eq!(d.position(&third).unwrap(), b + 2, "{store}: on the t");
        assert_eq!(d.position(&space).unwrap(), b + 4, "{store}");
        for round in 0..3 {
            assert!(d.redo().unwrap());
            assert_eq!(d.position(&third).unwrap(), b, "{store} {round}: deleted");
            assert!(d.undo().unwrap());
            assert_eq!(d.position(&third).unwrap(), b + 2, "{store} {round}");
            assert_eq!(char_at(&d, &first), Some('b'), "{store} {round}");
        }
    }
}

#[test]
fn a_cursor_follows_one_character_undo_puts_back() {
    for (store, mut d) in with_text("Delta epsilon zeta.") {
        let e = at(&d, "epsilon");
        let start = d.cursor_at(e).unwrap();
        let end = d.cursor_at(e + 7).unwrap();
        d.delete(e..e + 1).unwrap();
        assert!(d.undo().unwrap());
        let range = Range::new(d.position(&start).unwrap(), d.position(&end).unwrap());
        assert_eq!(d.text_range(range), "epsilon", "{store}");
    }
}

#[test]
fn a_cursor_follows_text_redo_puts_back() {
    for (store, mut d) in with_text("Alpha gamma.") {
        let g = at(&d, "gamma");
        d.insert(g, "beta ").unwrap();
        let t = d.cursor_at(g + 2).unwrap();
        assert!(d.undo().unwrap());
        assert_eq!(d.position(&t).unwrap(), g, "{store}: on the g");
        assert!(d.redo().unwrap());
        assert_eq!(d.text(), "\u{fffc}Alpha beta gamma.");
        assert_eq!(d.position(&t).unwrap(), g + 2, "{store}: on the t");
    }
}

#[test]
fn a_cursor_follows_a_respelled_letter() {
    for (store, mut d) in with_text("so we went. Delta") {
        let s = d.cursor_at(1).unwrap();
        let o = d.cursor_at(2).unwrap();
        let delta = d.cursor_at(at(&d, "Delta")).unwrap();
        d.respell(1..3, "SO").unwrap();
        assert_eq!(d.position(&s).unwrap(), 1, "{store}: on the S");
        assert_eq!(d.position(&o).unwrap(), 2, "{store}: on the O");
        let big_o = d.cursor_at(2).unwrap();
        d.unrecorded(|d| d.respell(1..3, "so")).unwrap();
        assert_eq!(d.position(&s).unwrap(), 1, "{store}");
        assert_eq!(d.position(&o).unwrap(), 2, "{store}");
        assert_eq!(d.position(&big_o).unwrap(), 2, "{store}");
        let d_at = at(&d, "Delta");
        d.unrecorded(|d| d.respell(d_at..d_at + 1, "d")).unwrap();
        assert_eq!(char_at(&d, &delta), Some('d'), "{store}");
    }
}

#[test]
fn a_cursor_follows_a_respelling_undone_and_redone() {
    for (store, mut d) in with_text("delta epsilon") {
        let lower = d.cursor_at(1).unwrap();
        d.respell(1..2, "D").unwrap();
        let upper = d.cursor_at(1).unwrap();
        for round in 0..3 {
            assert!(d.undo().unwrap());
            assert_eq!(d.text(), "\u{fffc}delta epsilon");
            assert_eq!(char_at(&d, &lower), Some('d'), "{store} {round}");
            assert_eq!(char_at(&d, &upper), Some('d'), "{store} {round}");
            assert!(d.redo().unwrap());
            assert_eq!(d.text(), "\u{fffc}Delta epsilon");
            assert_eq!(char_at(&d, &lower), Some('D'), "{store} {round}");
            assert_eq!(char_at(&d, &upper), Some('D'), "{store} {round}");
        }
    }
}

#[test]
fn a_cursor_follows_a_redo_next_to_a_respelled_letter() {
    for (store, mut d) in with_text("so we went") {
        let s = d.cursor_at(1).unwrap();
        d.insert(1, "x").unwrap();
        d.insert(2, " ").unwrap();
        let x = d.cursor_at(1).unwrap();
        d.unrecorded(|d| d.respell(3..4, "S")).unwrap();
        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}So we went", "{store}");
        assert_eq!(char_at(&d, &s), Some('S'), "{store}");
        d.unrecorded(|d| d.respell(1..2, "s")).unwrap();
        assert!(d.redo().unwrap());
        assert_eq!(d.text(), "\u{fffc}x so we went", "{store}");
        assert_eq!(d.position(&x).unwrap(), 1, "{store}: on the x");
        assert_eq!(d.position(&s).unwrap(), 3, "{store}: on the s");
    }
}

#[test]
fn cursors_in_a_large_restored_text_follow_it() {
    for (store, mut d) in stores() {
        let text = "lorem ipsum ".repeat(450);
        d.unrecorded(|d| d.insert(1, &text)).unwrap();
        let len = d.len();
        let cursors: Vec<(usize, Cursor)> = (1..len)
            .step_by(97)
            .map(|p| (p, d.cursor_at(p).unwrap()))
            .collect();
        d.delete(1..len).unwrap();
        assert!(d.undo().unwrap());
        for (p, c) in &cursors {
            assert_eq!(d.position(c).unwrap(), *p, "{store}");
        }
    }
}

#[test]
fn current_cursor_names_what_stands_for_a_cursor_now() {
    for (store, mut d) in with_text("Alpha beta gamma.") {
        let b = at(&d, "beta");
        let c = d.cursor_at(b).unwrap();
        assert_eq!(d.current_cursor(&c), c, "{store}: nothing written again");
        assert_eq!(d.current_cursor(&Cursor::Start), Cursor::Start);
        assert_eq!(d.current_cursor(&Cursor::End), Cursor::End);
        d.delete(b..b + 1).unwrap();
        assert_eq!(d.current_cursor(&c), c, "{store}: deleted only");
        assert!(d.undo().unwrap());
        let now = d.current_cursor(&c);
        assert_ne!(now, c, "{store}");
        assert_eq!(d.position(&now).unwrap(), b, "{store}");
        assert_eq!(d.current_cursor(&now), now, "{store}");
        if d.capabilities().merge {
            let other = d.fork().unwrap();
            assert_eq!(other.position(&now).unwrap(), b, "{store}");
        }
    }
}

#[test]
fn a_cursor_refreshed_after_each_change_follows_through_any_number_of_undos() {
    for (store, mut d) in with_text("ab") {
        let text = "x".repeat(3000);
        d.insert(2, &text).unwrap();
        let mut c = d.cursor_at(1500).unwrap();
        for round in 0..8 {
            assert!(d.undo().unwrap());
            c = d.current_cursor(&c);
            assert_eq!(d.position(&c).unwrap(), 2, "{store} {round}: on the b");
            assert!(d.redo().unwrap());
            c = d.current_cursor(&c);
            assert_eq!(d.position(&c).unwrap(), 1500, "{store} {round}");
        }
    }
}

#[test]
fn a_before_cursor_follows_text_undo_puts_back() {
    for (store, mut d) in with_text("Alpha beta") {
        let b = at(&d, "beta");
        let Cursor::At(id, _) = d.cursor_at(b + 1).unwrap() else {
            panic!("a character");
        };
        let before = Cursor::At(id, Side::Before);
        d.delete(b..b + 4).unwrap();
        assert!(d.undo().unwrap());
        assert_eq!(d.position(&before).unwrap(), b + 1, "{store}");
        let refreshed = d.current_cursor(&before);
        assert!(
            matches!(refreshed, Cursor::At(_, Side::Before)),
            "{store}: {refreshed:?}"
        );
    }
}

#[test]
fn a_cursor_read_at_a_version_names_what_stood_for_it_then() {
    let mut checked = 0;
    let mut docs = stores();
    docs.push((
        "memory with history",
        Document::with_store(
            Box::new(proseframe::store::MemoryStore::with_history()),
            proseframe::model::Schema::builtin(),
        )
        .unwrap(),
    ));
    for (store, mut d) in docs {
        if !d.capabilities().history {
            continue;
        }
        checked += 1;
        d.insert(1, "Alpha beta").unwrap();
        d.close_history();
        let l = d.cursor_at(2).unwrap();
        let typed = d.version();
        d.delete(1..7).unwrap();
        let deleted = d.version();
        assert!(d.undo().unwrap());
        let restored = d.version();
        assert_eq!(d.position_at_version(&l, &typed).unwrap(), 2, "{store}");
        assert_eq!(d.position_at_version(&l, &deleted).unwrap(), 1, "{store}");
        assert_eq!(d.position_at_version(&l, &restored).unwrap(), 2, "{store}");
        let now = d.current_cursor(&l);
        assert_eq!(
            d.position_at_version(&now, &restored).unwrap(),
            2,
            "{store}"
        );
    }
    assert!(checked > 0, "some store reads at a version");
}

#[test]
fn a_cursor_follows_a_moved_block() {
    for (store, mut d) in with_text("first") {
        d.split_block(d.len(), BlockType::Paragraph).unwrap();
        d.insert(d.len(), "second").unwrap();
        d.split_block(d.len(), BlockType::Paragraph).unwrap();
        d.insert(d.len(), "third").unwrap();
        let e = at(&d, "second") + 3;
        let c = d.cursor_at(e).unwrap();
        let config = {
            let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
            config.allowed_blocks = SurfaceConfig::every_block_of(d.schema());
            config
        };
        let mut ed = Editor::with_document(d, config);
        let marker = ed.document().block(1).unwrap().range.start;
        ed.execute(Command::MoveNode {
            node: NodeRef::block(marker),
            to: Boundary::new(3, 0),
        })
        .unwrap();
        let d = ed.document();
        assert_eq!(d.block_text(2).unwrap(), "second", "{store}: moved");
        assert_eq!(d.position(&c).unwrap(), at(d, "second") + 3, "{store}");
    }
}

fn take_in(a: &mut Document, b: &mut Document) {
    a.merge(b).unwrap();
    b.merge(a).unwrap();
}

#[test]
fn a_cursor_on_a_teammates_letter_stays_on_it_through_undo_of_a_recase_or_a_move() {
    for (store, mut a) in with_text("the abcde word") {
        let Ok(mut b) = a.fork() else {
            continue;
        };
        a.respell(5..10, "ABCDE").unwrap();
        take_in(&mut a, &mut b);
        b.insert(7, "X").unwrap();
        take_in(&mut a, &mut b);
        let x = a.cursor_at(7).unwrap();
        assert!(a.undo().unwrap(), "{store}");
        assert_eq!(a.block_text(0).unwrap(), "the abXcde word", "{store}");
        assert_eq!(char_at(&a, &x), Some('X'), "{store}: after a recase's undo");
    }
    for (store, mut d) in with_text("first") {
        if d.fork().is_err() {
            continue;
        }
        d.split_block(d.len(), BlockType::Paragraph).unwrap();
        d.insert(d.len(), "second").unwrap();
        d.split_block(d.len(), BlockType::Paragraph).unwrap();
        d.insert(d.len(), "third").unwrap();
        let mut ed = Editor::with_document(d, SurfaceConfig::rich_text_for(Platform::Mac));
        let marker = ed.document().block(1).unwrap().range.start;
        assert!(
            ed.execute(Command::MoveNode {
                node: NodeRef::block(marker),
                to: Boundary::new(3, 0),
            })
            .unwrap()
            .is_applied()
        );
        let mut a = ed.into_document();
        let mut b = a.fork().unwrap();
        b.insert(at(&b, "second") + 3, "X").unwrap();
        take_in(&mut a, &mut b);
        let x = a.cursor_at(at(&a, "X")).unwrap();
        assert!(a.undo().unwrap(), "{store}");
        assert_eq!(a.block_text(1).unwrap(), "secXond", "{store}");
        assert_eq!(char_at(&a, &x), Some('X'), "{store}: after a move's undo");
        assert!(a.redo().unwrap(), "{store}");
        assert_eq!(char_at(&a, &x), Some('X'), "{store}: after its redo");
    }
}

#[test]
fn a_cursor_follows_plain_edits_alike_on_every_store() {
    for (store, mut d) in with_text("Alpha beta gamma.") {
        let g = d.cursor_at(at(&d, "gamma")).unwrap();
        let b = d.cursor_at(at(&d, "beta")).unwrap();
        d.insert(1, "Oh. ").unwrap();
        assert_eq!(d.position(&g).unwrap(), at(&d, "gamma"), "{store}");
        let split = at(&d, "Alpha");
        d.split_block(split, BlockType::Paragraph).unwrap();
        assert_eq!(d.position(&g).unwrap(), at(&d, "gamma"), "{store}");
        let beta = at(&d, "beta");
        d.delete(beta..beta + 5).unwrap();
        assert_eq!(d.position(&b).unwrap(), at(&d, "gamma"), "{store}");
        d.join_block(split).unwrap();
        assert_eq!(d.position(&g).unwrap(), at(&d, "gamma"), "{store}");
        assert_eq!(
            d.current_cursor(&g),
            g,
            "{store}: plain edits write nothing again"
        );
    }
}

fn passage(d: &Document, text: &str) -> (Cursor, Cursor) {
    let start = at(d, text);
    let end = start + text.chars().count();
    (d.cursor_at(start).unwrap(), d.cursor_at(end).unwrap())
}

fn read(d: &Document, (start, end): &(Cursor, Cursor)) -> String {
    let (start, end) = (d.position(start).unwrap(), d.position(end).unwrap());
    if start >= end {
        return String::new();
    }
    d.text_range(Range::new(start, end))
}

fn before(cursor: &Cursor) -> Cursor {
    let Cursor::At(id, _) = cursor else {
        panic!("a character");
    };
    Cursor::At(id.clone(), Side::Before)
}

#[test]
fn a_retyped_first_word_stays_in_the_passage() {
    for (store, mut d) in with_text("Alpha beta gamma delta.") {
        let code = passage(&d, "beta gamma");
        let b = at(&d, "beta");
        d.replace(b..b + 4, "Zed").unwrap();
        assert_eq!(d.text(), "\u{fffc}Alpha Zed gamma delta.");
        assert_eq!(read(&d, &code), "Zed gamma", "{store}");
        assert_eq!(char_at(&d, &before(&code.0)), Some('Z'), "{store}");
        let now = d.current_cursor(&code.0);
        assert_ne!(now, code.0, "{store}: the Z stands for the b");
        assert_eq!(char_at(&d, &now), Some('Z'), "{store}");
        d.unrecorded(|d| d.replace(b..b + 3, "Zeta")).unwrap();
        assert_eq!(read(&d, &code), "Zeta gamma", "{store}");
        if d.capabilities().merge {
            let other = d.fork().unwrap();
            let now = d.current_cursor(&code.0);
            assert_eq!(other.position(&now).unwrap(), b, "{store}");
            let by_place = if store == "yrs" { b } else { b + 4 };
            assert_eq!(other.position(&code.0).unwrap(), by_place, "{store}");
        }
    }
}

#[test]
fn a_retype_inside_a_passage_keeps_its_ends() {
    for (store, mut d) in with_text("Alpha beta gamma delta.") {
        let code = passage(&d, "beta gamma delta");
        let g = at(&d, "gamma");
        let first = d.cursor_at(g).unwrap();
        let third = d.cursor_at(g + 2).unwrap();
        let last = d.cursor_at(g + 4).unwrap();
        d.replace(g..g + 5, "Ka").unwrap();
        assert_eq!(read(&d, &code), "beta Ka delta", "{store}");
        assert_eq!(char_at(&d, &first), Some('K'), "{store}");
        assert_eq!(d.position(&third).unwrap(), g + 2, "{store}: after Ka");
        assert_eq!(d.position(&last).unwrap(), g + 2, "{store}: after Ka");
        assert_eq!(
            d.current_cursor(&third),
            third,
            "{store}: none stands for it"
        );
    }
}

#[test]
fn a_retyped_passage_is_the_text_typed() {
    for (store, mut d) in with_text("Alpha beta gamma delta.") {
        let code = passage(&d, "beta gamma");
        let b = at(&d, "beta");
        d.replace(b..b + 10, "Zed").unwrap();
        assert_eq!(read(&d, &code), "Zed", "{store}");
        d.replace(b..b + 3, "Epsilon zeta").unwrap();
        assert_eq!(read(&d, &code), "Epsilon zeta", "{store}");
    }
}

#[test]
fn passages_beside_a_retyped_word_keep_their_ends() {
    for (store, mut d) in with_text("Alpha beta gamma.") {
        let through = passage(&d, "Alpha beta");
        let up_to = passage(&d, "Alpha ");
        let next = passage(&d, " gamma");
        let b = at(&d, "beta");
        d.replace(b..b + 4, "Zed").unwrap();
        assert_eq!(read(&d, &through), "Alpha Zed", "{store}");
        assert_eq!(read(&d, &up_to), "Alpha ", "{store}");
        assert_eq!(read(&d, &next), " gamma", "{store}");
        assert_eq!(d.position(&before(&through.1)).unwrap(), b + 3, "{store}");
        assert_eq!(d.position(&before(&up_to.1)).unwrap(), b, "{store}");
    }
}

#[test]
fn a_retype_undone_and_redone_brings_cursors_back() {
    for (store, mut d) in with_text("Alpha beta gamma.") {
        let b = at(&d, "beta");
        let code = passage(&d, "beta gamma");
        let t = d.cursor_at(b + 2).unwrap();
        d.replace(b..b + 4, "Zed").unwrap();
        let e = d.cursor_at(b + 1).unwrap();
        let mut refreshed = [code.0.clone(), code.1.clone(), t.clone()];
        let refresh = |d: &Document, cursors: &mut [Cursor; 3]| {
            for c in cursors.iter_mut() {
                *c = d.current_cursor(c);
            }
        };
        refresh(&d, &mut refreshed);
        for round in 0..3 {
            assert!(d.undo().unwrap());
            refresh(&d, &mut refreshed);
            assert_eq!(d.text(), "\u{fffc}Alpha beta gamma.");
            for (start, end) in [(&code.0, &code.1), (&refreshed[0], &refreshed[1])] {
                let pair = (start.clone(), end.clone());
                assert_eq!(read(&d, &pair), "beta gamma", "{store} {round}");
            }
            assert_eq!(char_at(&d, &t), Some('t'), "{store} {round}");
            assert_eq!(char_at(&d, &refreshed[2]), Some('t'), "{store} {round}");
            assert_eq!(d.position(&e).unwrap(), b + 4, "{store} {round}");
            assert!(d.redo().unwrap());
            refresh(&d, &mut refreshed);
            assert_eq!(d.text(), "\u{fffc}Alpha Zed gamma.");
            assert_eq!(read(&d, &code), "Zed gamma", "{store} {round}");
            let pair = (refreshed[0].clone(), refreshed[1].clone());
            assert_eq!(read(&d, &pair), "Zed gamma", "{store} {round}");
            assert_eq!(d.position(&t).unwrap(), b + 3, "{store} {round}");
            assert_eq!(char_at(&d, &e), Some('e'), "{store} {round}");
        }
    }
}

#[test]
fn typing_or_pasting_over_a_first_word_keeps_it_in_the_passage() {
    for (store, d) in with_text("Alpha beta gamma.") {
        let code = passage(&d, "beta gamma");
        let b = at(&d, "beta");
        let t = d.cursor_at(b + 2).unwrap();
        let mut ed = Editor::with_document(d, SurfaceConfig::rich_text_for(Platform::Mac));
        ed.set_selection(Selection::Text {
            anchor: b,
            head: b + 4,
            anchor_inner: 0,
            head_inner: 0,
        })
        .unwrap();
        ed.execute(Command::InsertText("Zed".into())).unwrap();
        assert_eq!(read(ed.document(), &code), "Zed gamma", "{store}: typed");
        assert_eq!(ed.document().position(&t).unwrap(), b + 3, "{store}");
        let e = ed.document().cursor_at(b + 1).unwrap();
        ed.document_mut().close_history();
        ed.set_selection(Selection::Text {
            anchor: b,
            head: b + 3,
            anchor_inner: 0,
            head_inner: 0,
        })
        .unwrap();
        ed.execute(Command::Paste(ClipboardPayload::plain("Kappa")))
            .unwrap();
        assert_eq!(read(ed.document(), &code), "Kappa gamma", "{store}: pasted");
        assert_eq!(ed.document().position(&t).unwrap(), b + 5, "{store}");
        assert_eq!(ed.document().position(&e).unwrap(), b + 5, "{store}");
        assert!(ed.document_mut().undo().unwrap());
        assert_eq!(read(ed.document(), &code), "Zed gamma", "{store}: undone");
        assert_eq!(char_at(ed.document(), &e), Some('e'), "{store}");
    }
}

#[test]
fn a_later_letter_read_at_a_version_falls_past_the_new_word() {
    let mut docs = with_text("Alpha beta gamma.");
    docs.push((
        "memory with history",
        Document::with_store(
            Box::new(proseframe::store::MemoryStore::with_history()),
            proseframe::model::Schema::builtin(),
        )
        .unwrap(),
    ));
    let mut checked = 0;
    for (store, mut d) in docs {
        if !d.capabilities().history {
            continue;
        }
        checked += 1;
        if d.text() == "\u{fffc}" {
            d.insert(1, "Alpha beta gamma.").unwrap();
        }
        let b = at(&d, "beta");
        let t = d.cursor_at(b + 2).unwrap();
        let typed = d.version();
        d.replace(b..b + 4, "Zed").unwrap();
        let retyped = d.version();
        assert_eq!(d.position_at_version(&t, &typed).unwrap(), b + 2, "{store}");
        assert_eq!(
            d.position_at_version(&t, &retyped).unwrap(),
            b + 3,
            "{store}"
        );
        assert_eq!(d.position(&t).unwrap(), b + 3, "{store}");
    }
    assert!(checked > 0, "some store reads at a version");
}

#[test]
fn text_typed_in_a_deleted_characters_place_falls_on_a_side_the_store_picks() {
    for (store, mut d) in with_text("Alpha beta gamma.") {
        let b = at(&d, "beta");
        let start = d.cursor_at(b).unwrap();
        let t = d.cursor_at(b + 2).unwrap();
        d.delete(b..b + 4).unwrap();
        d.insert(b, "Zed").unwrap();
        let expected = if store == "yrs" { b } else { b + 3 };
        assert_eq!(d.position(&start).unwrap(), expected, "{store}");
        assert_eq!(d.position(&t).unwrap(), expected, "{store}");
        assert_eq!(d.current_cursor(&start), start, "{store}: no alias");
    }
}

#[derive(Clone, Debug)]
enum Op {
    Type { pos: u8, len: u8 },
    Delete { start: u8, len: u8 },
    Respell { start: u8, len: u8, recorded: bool },
    Replace { start: u8, len: u8, typed: u8 },
    AppReplace { start: u8, len: u8, typed: u8 },
    Split { pos: u8 },
    Join { which: u8 },
    Undo,
    Redo,
    Close,
    Keep { pos: u8 },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (any::<u8>(), 1..5u8).prop_map(|(pos, len)| Op::Type { pos, len }),
        3 => (any::<u8>(), 1..6u8).prop_map(|(start, len)| Op::Delete { start, len }),
        3 => (any::<u8>(), 1..4u8, any::<bool>())
            .prop_map(|(start, len, recorded)| Op::Respell { start, len, recorded }),
        2 => (any::<u8>(), 1..6u8, 1..4u8)
            .prop_map(|(start, len, typed)| Op::Replace { start, len, typed }),
        1 => (any::<u8>(), 1..6u8, 1..4u8)
            .prop_map(|(start, len, typed)| Op::AppReplace { start, len, typed }),
        1 => any::<u8>().prop_map(|pos| Op::Split { pos }),
        1 => any::<u8>().prop_map(|which| Op::Join { which }),
        4 => Just(Op::Undo),
        3 => Just(Op::Redo),
        2 => Just(Op::Close),
        2 => any::<u8>().prop_map(|pos| Op::Keep { pos }),
    ]
}

struct Run {
    next: u32,
    replaced: HashMap<char, char>,
    kept: Vec<(Cursor, Cursor, char)>,
    landed: Vec<(usize, usize)>,
}

impl Run {
    fn fresh(&mut self, n: usize) -> String {
        (0..n)
            .map(|_| {
                let c = char::from_u32(0x4e00 + self.next).unwrap();
                self.next += 1;
                c
            })
            .collect()
    }

    fn origin(&self, mut c: char) -> char {
        while let Some(&old) = self.replaced.get(&c) {
            c = old;
        }
        c
    }
}

fn text_pos(d: &Document, raw: u8) -> Option<usize> {
    let text: Vec<usize> = (1..d.len()).filter(|&p| !d.is_block(p)).collect();
    (!text.is_empty()).then(|| text[raw as usize % text.len()])
}

fn replace(d: &mut Document, run: &mut Run, start: u8, len: u8, typed: u8, recorded: bool) {
    let start = 1 + start as usize % d.len();
    let end = (start + len as usize).min(d.len());
    if start >= end {
        return;
    }
    let old: Vec<char> = d.text().chars().skip(start).take(end - start).collect();
    let new = run.fresh(typed as usize);
    let first = old.iter().position(|&c| c != '\u{fffc}');
    if let Some(i) = first {
        run.replaced.insert(new.chars().next().unwrap(), old[i]);
    }
    let text: Vec<char> = d.text().chars().collect();
    for (k, (_, refreshed, _)) in run.kept.iter().enumerate() {
        let pos = d.position(refreshed).unwrap();
        let on_itself =
            pos < d.len() && text[pos] != '\u{fffc}' && d.cursor_at(pos).unwrap() == *refreshed;
        if on_itself && first.is_some_and(|i| start + i < pos) && pos < end {
            run.landed.push((k, start + typed as usize));
        }
    }
    if recorded {
        d.replace(start..end, &new).unwrap();
    } else {
        d.unrecorded(|d| d.replace(start..end, &new)).unwrap();
    }
}

fn apply(d: &mut Document, run: &mut Run, op: &Op) {
    match *op {
        Op::Type { pos, len } => {
            let pos = 1 + pos as usize % d.len();
            let s = run.fresh(len as usize);
            d.insert(pos, &s).unwrap();
        }
        Op::Delete { start, len } => {
            let start = 1 + start as usize % d.len();
            let end = (start + len as usize).min(d.len());
            if start < end {
                d.delete(start..end).unwrap();
            }
        }
        Op::Respell {
            start,
            len,
            recorded,
        } => {
            let Some(start) = text_pos(d, start) else {
                return;
            };
            let mut end = start;
            while end < d.len() && end - start < len as usize && !d.is_block(end) {
                end += 1;
            }
            let old: Vec<char> = d.text().chars().skip(start).take(end - start).collect();
            let new = run.fresh(old.len());
            for (o, n) in old.iter().zip(new.chars()) {
                run.replaced.insert(n, *o);
            }
            if recorded {
                d.respell(start..end, &new).unwrap();
            } else {
                d.unrecorded(|d| d.respell(start..end, &new)).unwrap();
            }
        }
        Op::Replace { start, len, typed } => replace(d, run, start, len, typed, true),
        Op::AppReplace { start, len, typed } => replace(d, run, start, len, typed, false),
        Op::Split { pos } => {
            let pos = 1 + pos as usize % d.len();
            d.split_block(pos, BlockType::Paragraph).unwrap();
        }
        Op::Join { which } => {
            let markers: Vec<usize> = (1..d.len()).filter(|&p| d.is_block(p)).collect();
            if !markers.is_empty() {
                d.join_block(markers[which as usize % markers.len()])
                    .unwrap();
            }
        }
        Op::Undo => {
            d.undo().unwrap();
        }
        Op::Redo => {
            d.redo().unwrap();
        }
        Op::Close => d.close_history(),
        Op::Keep { pos } => {
            if let Some(pos) = text_pos(d, pos) {
                let c = d.cursor_at(pos).unwrap();
                let ch = d.text().chars().nth(pos).unwrap();
                let name = format!("kept-{}", run.kept.len());
                d.unrecorded(|d| d.save_range(&name, pos..pos)).unwrap();
                run.kept.push((c.clone(), c, ch));
            }
        }
    }
    for (_, refreshed, _) in &mut run.kept {
        *refreshed = d.current_cursor(refreshed);
    }
}

fn check(d: &Document, run: &Run, store: &str) -> Result<(), TestCaseError> {
    let text: Vec<char> = d.text().chars().collect();
    for (k, (cursor, refreshed, ch)) in run.kept.iter().enumerate() {
        let pos = d.position(cursor).unwrap();
        prop_assert!(pos <= d.len(), "{store}: cursor {k} past the end");
        let origin = run.origin(*ch);
        let standing: Vec<usize> = (0..text.len())
            .filter(|&p| text[p] != '\u{fffc}' && run.origin(text[p]) == origin)
            .collect();
        prop_assert!(
            standing.len() <= 1,
            "{store}: one character at a time stands for {ch}"
        );
        if let [at] = standing[..] {
            prop_assert_eq!(pos, at, "{}: cursor {} made on {}", store, k, ch);
        }
        prop_assert_eq!(
            d.position(refreshed).unwrap(),
            pos,
            "{}: refreshed {}",
            store,
            k
        );
        prop_assert_eq!(
            d.saved_range(&format!("kept-{k}")).map(|r| r.start),
            Some(pos),
            "{}: saved {}",
            store,
            k
        );
    }
    if let (Some(RecordedSelection::Text { anchor, head, .. }), Some((first, _, _))) =
        (d.recorded_selection(), run.kept.first())
    {
        let pos = d.position(first).unwrap();
        prop_assert_eq!(anchor, pos, "{}: the recorded selection", store);
        prop_assert_eq!(head, pos, "{}: the recorded selection", store);
    }
    Ok(())
}

fn random_run(start: u8, ops: &[Op]) -> Result<(), TestCaseError> {
    for (store, mut d) in stores() {
        let mut run = Run {
            next: 0,
            replaced: HashMap::new(),
            kept: Vec::new(),
            landed: Vec::new(),
        };
        let s = run.fresh(12);
        d.insert(1, &s).unwrap();
        d.close_history();
        let pos = 1 + start as usize % 12;
        d.set_selection(pos..pos).unwrap();
        apply(&mut d, &mut run, &Op::Keep { pos: pos as u8 - 1 });
        for op in ops {
            apply(&mut d, &mut run, op);
            check(&d, &run, store)?;
            for (k, pos) in std::mem::take(&mut run.landed) {
                let at = d.position(&run.kept[k].0).unwrap();
                prop_assert_eq!(at, pos, "{}: cursor {} after a replace", store, k);
            }
        }
        if let Some(loaded) = reloaded(store, &mut d) {
            prop_assert_eq!(loaded.text(), d.text(), "{}: reloaded", store);
            prop_assert_eq!(
                loaded.saved_ranges(),
                d.saved_ranges(),
                "{}: saved ranges reloaded",
                store
            );
        }
    }
    Ok(())
}

fn reloaded(store: &str, d: &mut Document) -> Option<Document> {
    match store {
        #[cfg(feature = "automerge")]
        "automerge" => Some(Document::load(&d.save().unwrap()).unwrap()),
        #[cfg(feature = "yrs")]
        "yrs" => {
            let store = proseframe::store::yrs::YrsStore::load(&d.save().unwrap()).unwrap();
            Some(
                Document::with_store(Box::new(store), proseframe::model::Schema::builtin())
                    .unwrap(),
            )
        }
        _ => {
            let _ = d;
            None
        }
    }
}

proptest! {
    #![proptest_config(crate::model::proptest_config::config(96))]

    #[test]
    fn kept_cursors_follow_random_edits_undo_and_redo(
        start in any::<u8>(),
        ops in prop::collection::vec(op(), 1..40),
    ) {
        random_run(start, &ops)?;
    }
}
