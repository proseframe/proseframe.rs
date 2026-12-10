use crate::engine::common::editors::caret;
use crate::harness;
use harness::*;

use proseframe::engine::{ClipboardPayload, Command, Editor, Platform, SurfaceConfig};
use proseframe::model::{
    Alignment, AttrValue, Block, Document, HangingIndent, ListMarker, ListNumbering, TabKind,
    TabStop, TabStops, TextDirection, builtin, testing,
};

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&proseframe::model::Schema::builtin());
    config
}

const BUSY: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Winner {
    Here,
    Peer,
}

fn replicas(base: &mut Document, winner: Winner) -> (Editor, Editor) {
    let (mut here, mut peer) = loop {
        let here = base.fork().unwrap();
        let peer = base.fork().unwrap();
        if testing::store_name() != "yrs" {
            break (here, peer);
        }
        let client = |doc: &Document| doc.actor_id().parse::<u64>().unwrap();
        if (client(&peer) > client(&here)) == (winner == Winner::Peer) {
            break (here, peer);
        }
    };
    if testing::store_name() == "automerge" {
        let busy = match winner {
            Winner::Here => &mut here,
            Winner::Peer => &mut peer,
        };
        for k in 0..BUSY {
            busy.set_meta("busy", k.to_string()).unwrap();
        }
    }
    assert!(
        !here.can_undo() && !peer.can_undo(),
        "a fork starts a history"
    );
    (
        Editor::with_document(here, config()),
        Editor::with_document(peer, config()),
    )
}

fn merge_both_ways(here: &mut Editor, peer: &mut Editor) {
    here.merge(peer.document_mut()).unwrap();
    peer.merge(here.document_mut()).unwrap();
    for ed in [&*here, &*peer] {
        let doc = ed.document();
        assert_eq!(doc.validate(), vec![], "{}", render(doc, None));
        doc.verify_cache().unwrap();
    }
    assert_eq!(here.document().spans(), peer.document().spans());
}

fn paste_html(ed: &mut Editor, html: &str) {
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html.into()),
    }))
    .unwrap();
}

fn quote() -> Command {
    Command::ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE))
}

#[test]
fn a_peers_alignment_and_direction_and_a_peers_heading_level_language_tab_stops_and_hanging_indent_survive_a_merge_and_two_alignments_converge()
 {
    if !testing::skip_unless_merge() {
        return;
    }
    let heading = |level: i64| Block::new(builtin::HEADING).with_attr("level", level);
    for winner in [Winner::Here, Winner::Peer] {
        let mut base = doc!(p!("a")).document();
        base.set_block_type(0, heading(1)).unwrap();
        let (mut here, mut peer) = replicas(&mut base, winner);
        here.execute(Command::SetAlignment(Alignment::Center))
            .unwrap();
        here.execute(Command::SetTextDirection(TextDirection::Rtl))
            .unwrap();
        let stops = TabStops::from(vec![TabStop {
            position: 96.0,
            kind: TabKind::End,
        }]);
        let hang = HangingIndent::from(72.0);
        peer.execute(Command::SetBlockType(
            heading(2)
                .with_attr(builtin::LANG, "fr")
                .with_attr(builtin::TAB_STOPS, &stops)
                .with_attr(builtin::HANGING_INDENT, &hang),
        ))
        .unwrap();
        merge_both_ways(&mut here, &mut peer);
        assert_eq!(
            here.document().block(0).unwrap().block,
            heading(2)
                .with_attr(builtin::ALIGN, Alignment::Center)
                .with_attr(builtin::LANG, "fr")
                .with_attr(builtin::TAB_STOPS, &stops)
                .with_attr(builtin::HANGING_INDENT, &hang)
                .with_attr(builtin::DIR, TextDirection::Rtl),
            "{winner:?} wins"
        );

        here.execute(Command::SetAlignment(Alignment::End)).unwrap();
        peer.execute(Command::SetAlignment(Alignment::Justify))
            .unwrap();
        merge_both_ways(&mut here, &mut peer);
        let merged = here.document().block(0).unwrap().block;
        assert_eq!(merged, peer.document().block(0).unwrap().block);
        let kept = merged.attr(builtin::ALIGN).cloned();
        assert!(
            [Alignment::End, Alignment::Justify]
                .map(|a| Some(AttrValue::from(a)))
                .contains(&kept),
            "{winner:?} wins: {kept:?}"
        );
    }
}

#[test]
fn a_peers_numbering_and_a_peers_marker_style_both_survive_a_merge_and_a_start_wins_over_continue()
{
    if !testing::skip_unless_merge() {
        return;
    }
    let attrs = |ed: &Editor, block: usize| ed.document().block(block).unwrap().block.attrs;
    for winner in [Winner::Here, Winner::Peer] {
        let mut base = doc!(
            ol!(li!(p!("one")), li!(p!("two"))),
            p!("note"),
            ol!(li!(p!("three")))
        )
        .document();
        let (mut here, mut peer) = replicas(&mut base, winner);
        let three = here.document().block(3).unwrap().range.start + 1;
        caret(&mut here, three);
        caret(&mut peer, three);
        here.execute(Command::SetListNumbering(ListNumbering::Continue))
            .unwrap();
        peer.execute(Command::SetListMarker(Some(ListMarker::UpperRoman)))
            .unwrap();
        merge_both_ways(&mut here, &mut peer);
        let merged = attrs(&here, 3);
        assert_eq!(merged, attrs(&peer, 3));
        assert_eq!(
            merged.get(builtin::CONTINUE),
            Some(&AttrValue::Bool(true)),
            "{winner:?}"
        );
        assert_eq!(
            merged.get(builtin::MARKER),
            Some(&AttrValue::from(ListMarker::UpperRoman)),
            "{winner:?}"
        );

        caret(&mut here, 2);
        caret(&mut peer, 2);
        here.execute(Command::SetListNumbering(ListNumbering::StartAt(7)))
            .unwrap();
        peer.execute(Command::SetListNumbering(ListNumbering::Continue))
            .unwrap();
        merge_both_ways(&mut here, &mut peer);
        let merged = attrs(&here, 0);
        assert_eq!(merged, attrs(&peer, 0));
        assert_eq!(
            merged.get(builtin::START),
            Some(&AttrValue::Int(7)),
            "{winner:?}"
        );
    }
}

const TABLE: &str = "<table><tr><td>p</td><td>q</td></tr></table>";

#[test]
fn a_table_pasted_into_the_only_paragraph_a_peer_quoted_keeps_its_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    for winner in [Winner::Here, Winner::Peer] {
        let mut base = doc!(p!("")).document();
        let (mut here, mut peer) = replicas(&mut base, winner);
        caret(&mut here, 1);
        paste_html(&mut here, TABLE);
        caret(&mut peer, 1);
        peer.execute(quote()).unwrap();
        merge_both_ways(&mut here, &mut peer);
        assert_eq!(
            render(here.document(), None),
            render(
                &doc!(table!(tr!(td!(p!("p")), td!(p!("q")))), p!()).document(),
                None
            ),
            "{winner:?} wins"
        );
    }
}

#[test]
fn a_table_pasted_into_an_empty_paragraph_a_peer_made_a_heading_keeps_its_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    for winner in [Winner::Here, Winner::Peer] {
        let mut base = doc!(p!("a"), p!(""), p!("b")).document();
        let (mut here, mut peer) = replicas(&mut base, winner);
        caret(&mut here, 3);
        paste_html(&mut here, TABLE);
        caret(&mut peer, 3);
        peer.execute(Command::SetBlockType(
            Block::new(builtin::HEADING).with_attr("level", 2i64),
        ))
        .unwrap();
        merge_both_ways(&mut here, &mut peer);
        assert_eq!(
            render(here.document(), None),
            render(
                &doc!(p!("a"), table!(tr!(td!(p!("p")), td!(p!("q")))), p!("b")).document(),
                None
            ),
            "{winner:?} wins"
        );
    }
}

#[test]
fn a_table_inserted_into_an_empty_paragraph_a_peer_quoted_keeps_its_cells() {
    if !testing::skip_unless_merge() {
        return;
    }
    for winner in [Winner::Here, Winner::Peer] {
        let mut base = doc!(p!("a"), p!("")).document();
        let (mut here, mut peer) = replicas(&mut base, winner);
        caret(&mut here, 3);
        here.execute(Command::InsertTable {
            rows: 1,
            cols: 2,
            header_row: false,
        })
        .unwrap();
        caret(&mut peer, 3);
        peer.execute(quote()).unwrap();
        merge_both_ways(&mut here, &mut peer);
        assert_eq!(
            render(here.document(), None),
            render(
                &doc!(p!("a"), table!(tr!(td!(p!()), td!(p!())))).document(),
                None
            ),
            "{winner:?} wins"
        );
    }
}
