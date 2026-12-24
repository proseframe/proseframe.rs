use crate::support::schema_with_atoms;
use crate::view::common::geometry;
use crate::view::common::right_to_left;
use crate::view::view_rig::typography;

use crate::view::proptest_config as props;

use props::edits::Edit;
use props::ops::{self, At, Finish, Op, Remote, Session, Whole};
use proptest::prelude::*;
use proseframe::adapter::front_end::FrontEnd;
use proseframe::adapter::front_end::clipboard::{PastePayload, Pasteboard};
use proseframe::engine::{
    Command, Editor, Granularity, Keystroke, Platform, Selection, SurfaceConfig,
};
use proseframe::extension::PointerInput;
use proseframe::extension::frame::Prepared;
use proseframe::extension::layout::{BlockLayout, DocumentLayout};
use proseframe::extension::shaper::Shaper;
use proseframe::model::{
    Block, BlockType, Document, ListMarker, ListNumbering, Mark, Payload, builtin, testing,
};
use proseframe::view::clock::ManualClock;
use proseframe::view::{MonoShaper, Rect};

use right_to_left::{ARABIC, HEBREW, MIXED, VisualOrderShaper};

const SLACK: f32 = 0.01;

const MENTION: &str = "mention";

const TEXTS: [&str; 10] = [
    "a",
    "bc ",
    " ",
    "- ",
    "1. ",
    "שלום ",
    "مرحبا",
    "x שלום y",
    "e\u{301}",
    "word word word word ",
];

const COMPOSED: [&str; 5] = ["に", "にほ", "x", "שׁ", "yz"];

const PASTES: [&str; 6] = [
    "<p>pasted</p>",
    "<p>x</p><hr><p>y</p>",
    "<ol><li>one</li><li>two</li></ol>",
    "<table><tr><td>p</td><td>q</td></tr></table>",
    "<p>שלום עולם</p><p>abc</p>",
    "<img src=\"y.png\" alt=\"pic\">",
];

const KEYS: [&str; 24] = [
    "backspace",
    "delete",
    "enter",
    "left",
    "right",
    "up",
    "down",
    "shift-down",
    "shift-up",
    "alt-left",
    "alt-backspace",
    "cmd-left",
    "cmd-right",
    "cmd-backspace",
    "pagedown",
    "shift-pageup",
    "cmd-z",
    "cmd-shift-z",
    "cmd-b",
    "tab",
    "shift-tab",
    "cmd-a",
    "escape",
    "shift-enter",
];

const WIDTHS: [f32; 3] = [120.0, 200.0, 400.0];

#[derive(Clone, Debug)]
enum Step {
    Type(u8),
    Key(u8),
    Click {
        x: u16,
        y: u16,
        count: u8,
        shift: bool,
    },
    Drag {
        from: (u16, u16),
        to: (u16, u16),
    },
    Compose {
        updates: Vec<u8>,
        peer: Option<Vec<Remote>>,
        finish: u8,
    },
    Paste(u8),
    Merge(Vec<Remote>),
    Engine(Op),
    Direct(u16, u8),
    DirectMerge(Vec<Remote>),
    Frame {
        width: u8,
        scroll: i16,
    },
    Sync,
    Check,
}

fn remote() -> impl Strategy<Value = Vec<Remote>> {
    let heading = || Block::from(BlockType::heading(3).unwrap());
    ops::remotes((any::<u16>(), 0..8u8).prop_map(move |(raw, which)| {
        let run = |command| Remote::Run(At::In(raw), command);
        match which {
            0 => run(Command::InsertText("z".into())),
            1 => run(Command::InsertText("ש".into())),
            2 => run(Command::SplitBlock),
            3 => run(Command::DeleteBackward(Granularity::Grapheme)),
            4 => run(Command::InsertHorizontalRule),
            5 => run(Command::AddRowAfter),
            6 => run(Command::SetBlockType(heading())),
            _ => Remote::Edit(Edit::Relabel {
                text: format!("Bo {raw}"),
            }),
        }
    }))
}

fn op() -> impl Strategy<Value = Step> {
    let point = (0u16..450, 0u16..900);
    prop_oneof![
        5 => (0..TEXTS.len() as u8).prop_map(Step::Type),
        6 => (0..KEYS.len() as u8).prop_map(Step::Key),
        3 => (0u16..450, 0u16..900, 1u8..4, any::<bool>())
            .prop_map(|(x, y, count, shift)| Step::Click { x, y, count, shift }),
        2 => (point.clone(), point).prop_map(|(from, to)| Step::Drag { from, to }),
        2 => (
            prop::collection::vec(0..COMPOSED.len() as u8, 1..4),
            prop::option::weighted(0.4, remote()),
            0..3u8,
        )
            .prop_map(|(updates, peer, finish)| Step::Compose { updates, peer, finish }),
        1 => (0..PASTES.len() as u8).prop_map(Step::Paste),
        2 => remote().prop_map(Step::Merge),
        6 => (0..COMMANDS as u8, any::<u16>()).prop_map(|(c, raw)| Step::Engine(command(c, raw))),
        1 => (ops::composing(&COMPOSED, 1..3), any::<bool>()).prop_map(|(updates, cancel)| {
            let finish = if cancel { Finish::Cancel } else { Finish::End };
            Step::Engine(Op::Compose { updates, finish })
        }),
        1 => remote().prop_map(|edits| Step::Engine(Op::Merge(edits))),
        2 => (any::<u16>(), 0..DIRECT as u8).prop_map(|(raw, which)| Step::Direct(raw, which)),
        1 => remote().prop_map(Step::DirectMerge),
        3 => (0..WIDTHS.len() as u8, -300i16..300)
            .prop_map(|(width, scroll)| Step::Frame { width, scroll }),
        2 => Just(Step::Sync),
        1 => Just(Step::Check),
    ]
}

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema_with_atoms(&[MENTION]));
    config
}

fn start() -> Document {
    let mut d = testing::fresh_with_schema(schema_with_atoms(&[MENTION]));
    d.insert(1, "intro text here").unwrap();
    d.insert_atom(7, MENTION, &Payload::new().with("text", "Ann"))
        .unwrap();
    let blocks = [
        (BlockType::ordered(0), "first item"),
        (BlockType::ordered(1), "nested one"),
        (BlockType::ordered(1), "nested two"),
        (BlockType::ordered(0), "second item"),
        (BlockType::bullet(0), "a bullet"),
        (BlockType::bullet(1), "nested bullet"),
        (BlockType::heading(2).unwrap(), "A heading"),
        (BlockType::Paragraph, HEBREW),
        (BlockType::Paragraph, MIXED),
        (BlockType::Blockquote, "quoted words"),
        (BlockType::CodeBlock, "let x = 1;"),
    ];
    for (block_type, text) in blocks {
        let end = d.len();
        d.split_block(end, block_type).unwrap();
        let end = d.len();
        d.insert(end, text).unwrap();
    }
    let id = d.insert_table(d.len(), 2, 2).unwrap();
    let map = d.table(&id).unwrap();
    for (n, cell) in map.grid_cells().iter().enumerate() {
        let at = d.block(cell.blocks[0]).unwrap().text_range().end;
        d.insert(at, &format!("cell {n}")).unwrap();
    }
    for block in [
        Block::from(BlockType::Paragraph),
        Block::new(builtin::HORIZONTAL_RULE),
        Block::new(builtin::IMAGE).with_attr("src", "x.png"),
        Block::from(BlockType::Paragraph),
    ] {
        let end = d.len();
        d.split_block(end, block).unwrap();
    }
    let end = d.len();
    d.insert(end, ARABIC).unwrap();
    assert!(d.validate().is_empty(), "{:?}", d.validate());
    let mut d = testing::without_history(&mut d);
    d.take_changes();
    d
}

const COMMANDS: usize = 31;

fn command(n: u8, raw: u16) -> Op {
    let at = At::In(raw);
    let text = TEXTS[raw as usize % TEXTS.len()];
    Op::Run(match n as usize % COMMANDS {
        0 => Command::InsertText(text.into()),
        1 => Command::DeleteBackward(Granularity::Grapheme),
        2 => Command::DeleteForward(Granularity::Word),
        3 => Command::SplitBlock,
        4 => return Op::MoveTo { at, extend: false },
        5 => return Op::MoveTo { at, extend: true },
        6 => Command::SelectAll,
        7 => Command::ToggleFormat(Mark::flag(builtin::BOLD)),
        8 => Command::ToggleList(builtin::ORDERED_ITEM.into()),
        9 => Command::ToggleList(builtin::BULLET_ITEM.into()),
        10 => Command::SetBlockType(Block::from(BlockType::heading(1).unwrap())),
        11 => Command::SetBlockType(Block::from(BlockType::Paragraph)),
        12 => Command::IndentListItem,
        13 => Command::OutdentListItem,
        14 => Command::Lift,
        15 => Command::InsertHorizontalRule,
        16 => Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        },
        17 => Command::AddRowAfter,
        18 => Command::AddColumnBefore,
        19 => Command::DeleteRow,
        20 => Command::MergeCells,
        21 => Command::DeleteTable,
        22 => Command::Undo,
        23 => Command::Redo,
        24 => Command::InsertLineBreak,
        25 => Command::JoinUp,
        26 => Command::SetListNumbering(ListNumbering::Continue),
        27 => Command::SetListNumbering(ListNumbering::StartAt(u32::from(raw % 7))),
        28 => Command::SetListNumbering(ListNumbering::Counted),
        29 => Command::SetListMarker(
            [None, Some(ListMarker::UpperRoman), Some(ListMarker::Square)][raw as usize % 3],
        ),
        _ => return ops::html(PASTES[raw as usize % PASTES.len()]),
    })
}

const DIRECT: usize = 5;

fn direct(ed: &mut Editor, raw: u16, which: u8) {
    let doc = ed.document_mut();
    let block = raw as usize % doc.block_count();
    let info = doc.block(block).expect("a block");
    let at = info.range.start + 1 + raw as usize % info.range.len();
    let _ = match which as usize % DIRECT {
        0 => doc.insert(at, TEXTS[raw as usize % TEXTS.len()]),
        1 => doc.split_block(at, BlockType::Paragraph),
        2 => {
            let types = [
                BlockType::Paragraph,
                BlockType::ordered(0),
                BlockType::bullet(1),
                BlockType::Blockquote,
            ];
            doc.set_block_type(block, types[raw as usize % types.len()].clone())
        }
        3 => {
            let end = (at + 1 + raw as usize % 4).min(doc.len());
            doc.delete(at.min(end)..end)
        }
        _ => match doc.atoms().first() {
            Some(atom) => {
                let id = atom.id.clone();
                doc.set_atom_meta(&id, "text", "Ann Smith")
            }
            None => Ok(()),
        },
    };
    let _ = ed.resync();
}

#[derive(Default)]
struct Board {
    text: Option<String>,
    html: Option<String>,
    token: Option<String>,
}

impl Pasteboard for Board {
    fn read_text(&mut self) -> Option<String> {
        self.text.clone()
    }
    fn read_html(&mut self) -> Option<String> {
        self.html.clone()
    }
    fn read_token(&mut self) -> Option<String> {
        self.token.clone()
    }
    fn write_text(&mut self, text: &str, token: Option<&str>) {
        self.text = Some(text.to_owned());
        self.html = None;
        self.token = token.map(str::to_owned);
    }
    fn write_html(&mut self, html: &str) {
        self.html = Some(html.to_owned());
    }
}

struct Rig {
    session: Session,
    layout: DocumentLayout,
    core: FrontEnd,
    shaper: Box<dyn Shaper>,
    clock: ManualClock,
    board: Board,
    size: (f32, f32),
}

impl Rig {
    fn new(doc: Document, shaper: Box<dyn Shaper>, width: f32) -> Rig {
        let mut typography = typography();
        typography.first_line_indent = 18.0;
        let (editor, layout, mut core) = FrontEnd::open(doc, config(), typography);
        let clock = ManualClock::new(10_000);
        core.set_clock(clock.clone());
        core.set_reduced_motion(true);
        core.frame_state_mut().set_overscan(0.0);
        core.controller_mut().set_origin(Some((0.0, 0.0)));
        Rig {
            session: Session::new(editor, Whole::Unchecked),
            layout,
            core,
            shaper,
            clock,
            board: Board::default(),
            size: (width, 300.0),
        }
    }

    fn frame(&mut self) -> Prepared {
        let Rig {
            session: Session { ed: editor, .. },
            layout,
            core,
            shaper,
            size,
            ..
        } = self;
        core.bind(editor, layout).prepare(shaper.as_ref(), *size)
    }

    fn key(&mut self, key: &str) {
        let key = Keystroke::parse(key).expect("a key the suite wrote");
        let Rig {
            session: Session { ed: editor, .. },
            layout,
            core,
            shaper,
            board,
            ..
        } = self;
        core.bind(editor, layout)
            .key_down(&key, shaper.as_ref(), board);
    }

    fn pointer(&mut self, input: PointerInput) {
        let Rig {
            session: Session { ed: editor, .. },
            layout,
            core,
            shaper,
            board,
            ..
        } = self;
        core.bind(editor, layout)
            .pointer(input, shaper.as_ref(), board);
    }

    fn type_text(&mut self, text: &str) {
        self.core
            .bind(&mut self.session.ed, &mut self.layout)
            .insert_from_input(None, text);
    }

    fn mark(&mut self, text: &str) {
        self.core
            .bind(&mut self.session.ed, &mut self.layout)
            .replace_and_mark(None, text, None);
    }

    fn accept(&mut self) {
        self.core
            .bind(&mut self.session.ed, &mut self.layout)
            .accept_marked_text();
    }

    fn paste(&mut self, html: &str) {
        let Rig {
            session: Session { ed: editor, .. },
            layout,
            core,
            shaper,
            ..
        } = self;
        let payload = PastePayload {
            text: "fallback".into(),
            html: Some(html.into()),
            token: None,
        };
        core.bind(editor, layout).paste(payload, shaper.as_ref());
    }

    fn peer_edits(&mut self, edits: &[Remote]) -> bool {
        let Session { ed, peer, .. } = &mut self.session;
        if let Some(peer) = peer {
            let _ = ops::remote_edits(peer, ed, edits);
        }
        peer.is_some()
    }

    fn merge(&mut self, edits: &[Remote]) -> bool {
        let edited = self.peer_edits(edits);
        let Session { ed, peer, .. } = &mut self.session;
        if let Some(peer) = peer {
            let _ = self.core.bind(ed, &mut self.layout).merge(peer);
            let _ = peer.merge(ed.document_mut());
        }
        edited
    }
}

fn describe(l: &BlockLayout) -> String {
    format!(
        "{:?} {:?} chars {} {:?} runs {:?} decorations {:?} background {:?} atoms {:?} \
         rows {:?} marker {:?} text at ({}, {}) {} wide, {} x {}, metrics {} {}",
        l.block,
        l.text,
        l.char_count,
        l.style,
        l.runs,
        l.decorations,
        l.background,
        l.atoms,
        l.fragments,
        l.marker.as_ref().map(|m| &m.text),
        l.text_x,
        l.text_y,
        l.text_width,
        l.width,
        l.height,
        l.ascent,
        l.descent,
    )
}

fn finite(r: &Rect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
}

fn check(rig: &mut Rig, everything: bool) -> Result<(), String> {
    let doc = rig.session.ed.document();
    let shaper = rig.shaper.as_ref();
    let layout = &mut rig.layout;
    let mut fresh = DocumentLayout::new(layout.typography().clone());
    fresh.set_width(layout.width());
    fresh.set_theme(*layout.theme());
    fresh.set_scale(layout.scale());
    fresh.sync(doc);
    let count = doc.block_count();
    if layout.block_count() != count {
        return Err(format!(
            "the layout has {} blocks, the document {count}",
            layout.block_count()
        ));
    }
    for b in 0..count {
        let start = doc.block(b).expect("a block").range.start;
        if layout.block_start(b) != start {
            return Err(format!(
                "block {b} starts at {} in the layout and at {start} in the document",
                layout.block_start(b)
            ));
        }
    }
    for b in 0..count {
        if !everything && layout.block_layout(b).is_none() {
            continue;
        }
        let got = describe(&layout.ensure_block(doc, b, shaper));
        let want = describe(&fresh.ensure_block(doc, b, shaper));
        if got != want {
            return Err(format!(
                "block {b} is laid out as\n  {got}\nand from scratch as\n  {want}"
            ));
        }
    }
    if everything {
        layout.layout_all(doc, shaper);
        fresh.layout_all(doc, shaper);
        for b in 0..count {
            let (got, want) = (layout.block_place(b), fresh.block_place(b));
            let (got_h, want_h) = (layout.block_height(b), fresh.block_height(b));
            if (got.x - want.x).abs() > SLACK
                || (got.y - want.y).abs() > SLACK
                || (got.width - want.width).abs() > SLACK
                || (got_h - want_h).abs() > SLACK
            {
                return Err(format!(
                    "block {b} is placed at {got:?}, {got_h} tall, and from scratch at \
                     {want:?}, {want_h} tall"
                ));
            }
            if layout.cell_position(b) != fresh.cell_position(b) {
                return Err(format!(
                    "block {b} is in cell {:?}, and from scratch in {:?}",
                    layout.cell_position(b),
                    fresh.cell_position(b)
                ));
            }
        }
        let (got, want) = (layout.total_height(), fresh.total_height());
        if (got - want).abs() > SLACK {
            return Err(format!(
                "the document is {got} tall, and {want} from scratch"
            ));
        }
        geometry::rows_tile(layout, doc, shaper)?;
        geometry::carets_round_trip(layout, doc, shaper)?;
    }
    let selection = rig.session.ed.selection();
    let affinity = rig.core.edit_state().affinity;
    layout.rects_for_range(doc, selection.range(), shaper);
    if let Selection::Text { head, .. } = selection {
        layout.bounds_for_caret(doc, head, affinity, shaper);
    }
    let rects = layout.rects_for_range(doc, selection.range(), shaper);
    let caret = match selection {
        Selection::Text { head, .. } => Some(geometry::caret_round_trip(
            layout, doc, head, affinity, shaper,
        )?),
        _ => None,
    };
    let right_to_left = |c: char| ('\u{590}'..='\u{8ff}').contains(&c);
    let left_to_right = !doc
        .block_text(doc.block_at(selection.head().saturating_sub(1)).index)
        .is_some_and(|text| text.chars().any(right_to_left));
    let off_the_left = |caret: &Rect| left_to_right && caret.x < -SLACK;
    if let Some(caret) = caret.filter(|caret| caret.height <= 0.0 || off_the_left(caret)) {
        return Err(format!("the caret of {selection:?} is drawn as {caret:?}"));
    }
    let total = layout.total_height();
    for rect in caret.iter().chain(&rects) {
        if !finite(rect) || rect.width < -SLACK || rect.y < -SLACK || rect.bottom() > total + SLACK
        {
            return Err(format!(
                "the selection {selection:?} is drawn with {rect:?} in a document {total} tall"
            ));
        }
    }
    Ok(())
}

fn selection_inside(rig: &Rig) -> Result<(), String> {
    let selection = rig.session.ed.selection();
    let len = rig.session.ed.document().len();
    let first = usize::from(matches!(selection, Selection::Text { .. }));
    let inside = |end: usize| (first..=len).contains(&end);
    if inside(selection.anchor()) && inside(selection.head()) {
        return Ok(());
    }
    Err(format!(
        "the selection {selection:?} ends outside the {len} positions"
    ))
}

fn check_frame(rig: &mut Rig, prepared: &Prepared) -> Result<(), String> {
    let total = rig.layout.total_height();
    let rise = rig.layout.typography().gap_cursor.rise;
    let decorations = &prepared.decorations;
    let rects = decorations
        .selection
        .iter()
        .chain(&decorations.composition)
        .chain(&decorations.caret)
        .map(|rect| (rect, 0.0))
        .chain(decorations.gap_cursor.iter().map(|rect| (rect, rise)));
    for (rect, above) in rects {
        if !finite(rect) || rect.y < -above - SLACK || rect.bottom() > total + SLACK {
            return Err(format!(
                "the frame drew {rect:?} in a document {total} tall"
            ));
        }
    }
    Ok(())
}

fn step(rig: &mut Rig, step: &Step, now: u64) -> Result<(), String> {
    let synced = match step {
        Step::Type(k) => {
            rig.type_text(TEXTS[*k as usize % TEXTS.len()]);
            true
        }
        Step::Key(k) => {
            rig.key(KEYS[*k as usize % KEYS.len()]);
            true
        }
        Step::Click { x, y, count, shift } => {
            let mut down = PointerInput::down((*x as f32, *y as f32));
            down.click_count = *count as usize;
            down.modifiers.shift = *shift;
            rig.pointer(down);
            rig.pointer(PointerInput::up((*x as f32, *y as f32)));
            true
        }
        Step::Drag { from, to } => {
            let from = (from.0 as f32, from.1 as f32);
            let to = (to.0 as f32, to.1 as f32);
            rig.pointer(PointerInput::down(from));
            rig.pointer(PointerInput::moved(to, true));
            rig.pointer(PointerInput::up(to));
            true
        }
        Step::Compose {
            updates,
            peer,
            finish,
        } => {
            for (k, u) in updates.iter().enumerate() {
                rig.mark(COMPOSED[*u as usize % COMPOSED.len()]);
                if k == 0
                    && let Some(edits) = peer
                {
                    rig.merge(edits);
                }
            }
            match finish % 3 {
                0 => rig.accept(),
                1 => rig.type_text("日本"),
                _ => {
                    rig.mark("");
                    rig.accept();
                }
            }
            true
        }
        Step::Paste(k) => {
            rig.paste(PASTES[*k as usize % PASTES.len()]);
            true
        }
        Step::Merge(edits) => rig.merge(edits),
        Step::Engine(op) => {
            let session = &mut rig.session;
            session.ed.set_time_ms(now);
            let composing = matches!(op, Op::Compose { .. });
            if !composing || matches!(session.ed.selection(), Selection::Text { .. }) {
                let _ = session.apply(op);
            }
            false
        }
        Step::Direct(raw, which) => {
            direct(&mut rig.session.ed, *raw, *which);
            false
        }
        Step::DirectMerge(edits) => {
            rig.peer_edits(edits);
            let Session { ed, peer, .. } = &mut rig.session;
            if let Some(peer) = peer {
                let _ = ed.document_mut().merge(peer);
                let _ = ed.resync();
                let _ = peer.merge(ed.document_mut());
            }
            false
        }
        Step::Frame { width, scroll } => {
            rig.size.0 = WIDTHS[*width as usize % WIDTHS.len()];
            rig.core.frame_state_mut().scroll_by(*scroll as f32);
            let prepared = rig.frame();
            check_frame(rig, &prepared)?;
            true
        }
        Step::Sync => {
            rig.layout.sync(rig.session.ed.document());
            true
        }
        Step::Check => {
            rig.layout.sync(rig.session.ed.document());
            return check(rig, true);
        }
    };
    if synced {
        check(rig, false)?;
    }
    Ok(())
}

fn run(steps: &[Step], visual: bool, width: u8) -> Result<(), String> {
    let shaper: Box<dyn Shaper> = if visual {
        Box::new(VisualOrderShaper::new(10.0))
    } else {
        Box::new(MonoShaper { advance: 10.0 })
    };
    let mut rig = Rig::new(start(), shaper, WIDTHS[width as usize % WIDTHS.len()]);
    let first = rig.frame();
    check_frame(&mut rig, &first)?;
    check(&mut rig, false)?;
    for (i, op) in steps.iter().enumerate() {
        rig.clock.advance(5_000);
        let now = 10_000 + 5_000 * (i as u64 + 1);
        props::caught(|| {
            step(&mut rig, op, now)?;
            selection_inside(&rig)
        })
        .map_err(|e| format!("step {i} {op:?}: {e}"))?;
    }
    props::caught(|| {
        let prepared = rig.frame();
        check_frame(&mut rig, &prepared)?;
        check(&mut rig, true)
    })
    .map_err(|e| format!("the last frame: {e}"))
}

proptest! {
    #![proptest_config(ProptestConfig {
        max_shrink_iters: 400,
        ..props::config(64)
    })]

    #[test]
    fn edits_through_every_path_keep_the_layout_the_one_built_from_scratch(
        ops in prop::collection::vec(op(), 1..32),
        visual in any::<bool>(),
        width in 0..WIDTHS.len() as u8,
    ) {
        let result = props::within_deadline(move || run(&ops, visual, width));
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }
}

#[test]
fn sessions_it_once_failed_on_keep_the_layout_the_one_built_from_scratch() {
    let table = Command::InsertTable {
        rows: 2,
        cols: 2,
        header_row: false,
    };
    let wide = Step::Frame {
        width: 2,
        scroll: 0,
    };
    let narrow = Step::Frame {
        width: 0,
        scroll: 0,
    };
    let across = |from: (u16, u16), to: (u16, u16)| Step::Drag { from, to };
    let click = Step::Click {
        x: 65,
        y: 578,
        count: 1,
        shift: false,
    };
    let compose = Step::Compose {
        updates: vec![0],
        peer: None,
        finish: 0,
    };
    let ordered = Command::ToggleList(builtin::ORDERED_ITEM.into());
    let sessions: [(Vec<Step>, bool); 4] = [
        (
            vec![
                Step::Paste(0),
                Step::Engine(command(4, 27997)),
                Step::Paste(3),
                Step::Key(20),
            ],
            false,
        ),
        (
            vec![
                wide,
                Step::Engine(Op::Run(table)),
                across((0, 0), (200, 0)),
                Step::Type(5),
                Step::Type(9),
            ],
            true,
        ),
        (
            vec![
                Step::Direct(2227, 0),
                Step::Check,
                click,
                Step::Type(5),
                compose,
            ],
            true,
        ),
        (
            vec![
                narrow,
                across((65, 498), (0, 498)),
                Step::Engine(Op::Run(ordered)),
                Step::Type(5),
            ],
            true,
        ),
    ];
    let failed: Vec<String> = sessions
        .iter()
        .filter_map(|(steps, visual)| run(steps, *visual, 0).err())
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
