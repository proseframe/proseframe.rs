use crate::engine::common::editors::document_of;
use crate::engine::proptest_config as props;
use crate::harness::*;
use crate::support::schema_with_annotations;

use std::collections::{BTreeMap, HashSet};

use proptest::prelude::*;
use proseframe::engine::{
    Boundary, Case, Command, Editor, Granularity, NodeRef, Platform, Selection, SurfaceConfig,
};
use proseframe::model::{
    Annotated, Annotation, AttrKind, AttrSpec, Block, BlockSpec, BlockType, Cursor, Document, Mark,
    Range, Schema, Span, builtin, testing,
};

const COMMENT: &str = "comment";
const DIVIDER: &str = "divider";
const NAME: &str = "name";
const HELLO: [&str; 2] = ["hello world", "second line"];

fn schema() -> Schema {
    let mut schema = schema_with_annotations(&[COMMENT]);
    schema
        .add_block(BlockSpec::atom(DIVIDER).attr(AttrSpec::new(NAME, AttrKind::Str)))
        .unwrap();
    schema
}

fn team(blocks: &[&str], peers: usize) -> Vec<Editor> {
    team_of(blocks, peers, false)
}

fn team_of(blocks: &[&str], peers: usize, divided: bool) -> Vec<Editor> {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.annotations.insert(COMMENT.to_owned());
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema());
    let blocks: Vec<_> = blocks
        .iter()
        .map(|text| (Block::from(BlockType::Paragraph), *text))
        .collect();
    let mut base = document_of(schema(), &blocks);
    if divided {
        let at = base.block(0).unwrap().text_range().end;
        base.split_block(at, Block::new(DIVIDER).with_attr(NAME, "one"))
            .unwrap();
        assert_eq!(base.validate(), vec![]);
    }
    (0..peers)
        .map(|_| Editor::with_document(base.fork().unwrap(), config.clone()))
        .collect()
}

#[derive(Clone, Debug)]
enum Edit {
    Type { at: u16, text: &'static str },
    Delete { at: u16, len: u8 },
    Split { at: u16 },
    Join { block: u16 },
    Bold { at: u16, len: u8 },
    Heading { at: u16 },
    Numbered { at: u16 },
    Comment { at: u16, len: u8 },
    Recase { at: u16, len: u8, case: Case },
    Move { block: u16, to: u16 },
    Undo,
    Redo,
}

fn edit() -> impl Strategy<Value = Edit> {
    let at = any::<u16>;
    let len = || 1..6u8;
    prop_oneof![
        5 => (at(), prop::sample::select(vec!["z", "zz", " "]))
            .prop_map(|(at, text)| Edit::Type { at, text }),
        3 => (at(), len()).prop_map(|(at, len)| Edit::Delete { at, len }),
        2 => at().prop_map(|at| Edit::Split { at }),
        2 => at().prop_map(|block| Edit::Join { block }),
        2 => (at(), len()).prop_map(|(at, len)| Edit::Bold { at, len }),
        1 => at().prop_map(|at| Edit::Heading { at }),
        1 => at().prop_map(|at| Edit::Numbered { at }),
        2 => (at(), len()).prop_map(|(at, len)| Edit::Comment { at, len }),
        2 => (at(), len(), prop::sample::select(vec![Case::Upper, Case::Lower, Case::Title]))
            .prop_map(|(at, len, case)| Edit::Recase { at, len, case }),
        1 => (at(), at()).prop_map(|(block, to)| Edit::Move { block, to }),
        3 => Just(Edit::Undo),
        2 => Just(Edit::Redo),
    ]
}

fn edits(most: usize, left_out: fn(&Edit) -> bool) -> impl Strategy<Value = Vec<Edit>> {
    prop::collection::vec(
        edit().prop_filter("left out", move |e| !left_out(e)),
        1..most,
    )
}

fn select(ed: &mut Editor, at: u16, len: u8) -> Result<(), String> {
    let end = ed.document().len();
    let from = 1 + at as usize % end;
    for (pos, extend) in [(from, false), ((from + len as usize).min(end), len > 0)] {
        ed.execute(Command::MoveTo { pos, extend })
            .map_err(|e| format!("moving to {pos}: {e}"))?;
    }
    Ok(())
}

fn act(ed: &mut Editor, edit: &Edit) -> Result<(), String> {
    let count = ed.document().blocks().count();
    let start = |ed: &Editor, block: u16| {
        let block = ed.document().block(block as usize % count).unwrap();
        block.range.start
    };
    let command = match *edit {
        Edit::Type { at, text } => {
            select(ed, at, 0)?;
            Command::InsertText(text.into())
        }
        Edit::Delete { at, len } => {
            select(ed, at, len)?;
            Command::DeleteBackward(Granularity::Grapheme)
        }
        Edit::Split { at } => {
            select(ed, at, 0)?;
            Command::SplitBlock
        }
        Edit::Join { block } => {
            let pos = start(ed, block) + 1;
            ed.execute(Command::MoveTo { pos, extend: false })
                .map_err(|e| format!("moving to {pos}: {e}"))?;
            Command::DeleteBackward(Granularity::Grapheme)
        }
        Edit::Bold { at, len } => {
            select(ed, at, len)?;
            Command::ToggleFormat(Mark::flag(builtin::BOLD))
        }
        Edit::Heading { at } => {
            select(ed, at, 0)?;
            Command::SetBlockType(Block::new(builtin::HEADING).with_attr("level", 2i64))
        }
        Edit::Numbered { at } => {
            select(ed, at, 0)?;
            Command::ToggleList(builtin::ORDERED_ITEM.into())
        }
        Edit::Comment { at, len } => {
            select(ed, at, len)?;
            Command::Annotate {
                range: None,
                annotation: Annotation::of_kind(COMMENT).with("body", "note"),
            }
        }
        Edit::Recase { at, len, case } => {
            select(ed, at, len)?;
            Command::TransformCase(case)
        }
        Edit::Move { block, to } => Command::MoveNode {
            node: NodeRef::block(start(ed, block)),
            to: Boundary::new(to as usize % (count + 1), 0),
        },
        Edit::Undo => Command::Undo,
        Edit::Redo => Command::Redo,
    };
    ed.execute(command)
        .map_err(|e| format!("{edit:?} failed: {e}"))?;
    whole(ed).map_err(|e| format!("after {edit:?}: {e}"))
}

fn whole(ed: &Editor) -> Result<(), String> {
    let doc = ed.document();
    let malformed = doc.validate();
    if !malformed.is_empty() {
        return Err(format!("malformed: {malformed:?}\n{}", render(doc, None)));
    }
    doc.verify_cache().map_err(|e| format!("cache: {e}"))?;
    if doc.spans() != doc.spans_uncached().map_err(|e| e.to_string())? {
        return Err("the span cache disagrees with the store".into());
    }
    if doc.annotations() != doc.annotations_uncached().map_err(|e| e.to_string())? {
        return Err("the annotation cache disagrees with the store".into());
    }
    let (range, len) = (ed.range(), doc.len());
    let on_a_node = matches!(ed.selection(), Selection::Node { .. });
    if (range.start < 1 && !on_a_node) || range.end > len {
        return Err(format!("selection {range:?} outside 1..={len}"));
    }
    Ok(())
}

fn pull(team: &mut [Editor], into: usize, from: usize) -> Result<bool, String> {
    let (low, high) = team.split_at_mut(into.max(from));
    let (into, from) = if into < from {
        (&mut low[into], &mut high[0])
    } else {
        (&mut high[0], &mut low[from])
    };
    let before = into.document().spans();
    into.merge(from.document_mut())
        .map_err(|e| format!("merge: {e}"))?;
    whole(into).map_err(|e| format!("after a merge: {e}"))?;
    Ok(into.document().spans() != before)
}

fn sync(team: &mut [Editor]) -> Result<(), String> {
    let pairs = |team: &[Editor]| {
        let n = team.len();
        (0..n).flat_map(move |a| (0..n).filter(move |b| *b != a).map(move |b| (a, b)))
    };
    for (into, from) in pairs(team).chain(pairs(team)) {
        pull(team, into, from)?;
    }
    for (into, from) in pairs(team) {
        if pull(team, into, from)? {
            return Err(format!("merging {from} into {into} again changed it"));
        }
    }
    let first = team[0].document();
    for other in &team[1..] {
        let other = other.document();
        if first.spans() != other.spans() || first.annotations() != other.annotations() {
            return Err(format!(
                "the replicas did not converge:\n{}\n{}",
                render(first, None),
                render(other, None)
            ));
        }
    }
    Ok(())
}

fn letters_of(text: &str, alphabet: &str) -> String {
    text.chars().filter(|c| alphabet.contains(*c)).collect()
}

type Letters = BTreeMap<char, i64>;

fn letters_in(text: &str) -> Letters {
    let mut out = Letters::new();
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        *out.entry(c.to_ascii_lowercase()).or_default() += 1;
    }
    out
}

fn count(of: &Letters, c: char) -> i64 {
    of.get(&c).copied().unwrap_or(0)
}

fn difference(from: &Letters, to: &Letters) -> (Letters, Letters) {
    let (mut added, mut removed) = (Letters::new(), Letters::new());
    for c in from.keys().chain(to.keys()) {
        let more = count(to, *c) - count(from, *c);
        if more > 0 {
            added.insert(*c, more);
        } else if more < 0 {
            removed.insert(*c, -more);
        }
    }
    (added, removed)
}

type Divider = (String, Cursor, usize);

fn dividers(doc: &Document) -> Vec<Divider> {
    doc.blocks()
        .filter(|b| b.block.type_name == DIVIDER)
        .map(|b| {
            let name = b.block.str_attr(NAME).unwrap_or_default().to_owned();
            (name, doc.cursor_at(b.range.start).unwrap(), b.index)
        })
        .collect()
}

fn a_divider_written_anew(before: &[Divider], after: &[Divider]) -> Option<String> {
    let held = |of: &[Divider], name: &str| of.iter().filter(|(n, _, _)| n == name).count();
    after.iter().find_map(|(name, marker, index)| {
        let kept = before.iter().any(|(n, m, _)| n == name && m == marker);
        let more = held(after, name) > held(before, name);
        (more || (!kept && *index > 0)).then(|| format!("{name} at block {index}"))
    })
}

type Reading = (Vec<Span>, Vec<Annotated>);

struct Seen {
    letters: Letters,
    paragraphs: Vec<String>,
    reading: Reading,
    undo: usize,
    redo: usize,
    dividers: Vec<Divider>,
}

impl Seen {
    fn of(doc: &Document) -> Seen {
        let mut paragraphs: Vec<String> = (0..doc.block_count())
            .map(|i| doc.block_text(i).unwrap_or_default())
            .collect();
        paragraphs.sort();
        Seen {
            letters: letters_in(&doc.text()),
            paragraphs,
            reading: (doc.spans(), doc.annotations()),
            undo: doc.undo_depth(),
            redo: doc.redo_depth(),
            dividers: dividers(doc),
        }
    }
}

struct Entry {
    added: Letters,
    removed: Letters,
    before: Reading,
    after: Reading,
    merges: usize,
}

#[derive(Default)]
struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    merges: usize,
}

impl History {
    fn made(&mut self, edit: &Edit, before: Seen, after: Seen) -> Result<(), String> {
        let (added, removed) = difference(&before.letters, &after.letters);
        let typed = match edit {
            Edit::Type { text, .. } => letters_in(text),
            _ => Letters::new(),
        };
        if !added.is_empty() && added != typed {
            return Err(format!("{edit:?} wrote letters nobody typed: {added:?}"));
        }
        if !removed.is_empty() && !matches!(edit, Edit::Delete { .. } | Edit::Join { .. }) {
            return Err(format!("{edit:?} lost letters: {removed:?}"));
        }
        if matches!(edit, Edit::Move { .. }) {
            if before.paragraphs != after.paragraphs {
                return Err(format!(
                    "{edit:?} took letters from one paragraph to another:\n  {:?}\n  {:?}",
                    before.paragraphs, after.paragraphs
                ));
            }
        } else if let Some(divider) = a_divider_written_anew(&before.dividers, &after.dividers) {
            return Err(format!("{edit:?} wrote a divider anew: {divider}"));
        }
        if after.redo == 0 {
            self.redo.clear();
        }
        if after.undo == before.undo + 1 {
            self.undo.push(Entry {
                added,
                removed,
                before: before.reading,
                after: after.reading,
                merges: self.merges,
            });
        } else if after.undo != before.undo {
            return Err(format!(
                "{edit:?} took the undo depth from {} to {}",
                before.undo, after.undo
            ));
        } else if after.reading != before.reading {
            let Some(joined) = self.undo.last_mut() else {
                return Err(format!(
                    "{edit:?} changed the document and made no undo entry"
                ));
            };
            for (into, more) in [(&mut joined.added, added), (&mut joined.removed, removed)] {
                for (c, n) in more {
                    *into.entry(c).or_default() += n;
                }
            }
            joined.after = after.reading;
        }
        Ok(())
    }

    fn reversed(&mut self, undo: bool, before: &Seen, after: &Seen) -> Result<(), String> {
        let what = if undo { "undo" } else { "redo" };
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(entry) = (from.len() > (if undo { after.undo } else { after.redo }))
            .then(|| from.pop())
            .flatten()
        else {
            return if after.reading == before.reading {
                Ok(())
            } else {
                Err(format!("{what} took no entry and changed the document"))
            };
        };
        let (may_remove, may_add) = if undo {
            (&entry.added, &entry.removed)
        } else {
            (&entry.removed, &entry.added)
        };
        let mut wrong = None;
        for c in before.letters.keys().chain(after.letters.keys()) {
            let (was, now) = (count(&before.letters, *c), count(&after.letters, *c));
            if now < was - count(may_remove, *c) {
                wrong = Some(format!("{what} lost {c:?}: {was} before, {now} after"));
            }
            if now > was + count(may_add, *c) {
                wrong = Some(format!("{what} doubled {c:?}: {was} before, {now} after"));
            }
        }
        let exact = if undo { &entry.before } else { &entry.after };
        if wrong.is_none() && entry.merges == self.merges && &after.reading != exact {
            wrong = Some(format!(
                "with no teammate's change since, {what} is not exact:\n  {:?}\n  {:?}",
                exact.0, after.reading.0
            ));
        }
        to.push(entry);
        wrong.map_or(Ok(()), Err)
    }

    fn holds(&self, doc: &Document) -> Result<(), String> {
        let (held, made) = (
            (doc.undo_depth(), doc.redo_depth()),
            (self.undo.len(), self.redo.len()),
        );
        if held != made {
            return Err(format!(
                "the history holds {held:?} entries (undo, redo) and the edits made {made:?}"
            ));
        }
        Ok(())
    }
}

fn act_keeping_letters(ed: &mut Editor, history: &mut History, edit: &Edit) -> Result<(), String> {
    let before = Seen::of(ed.document());
    act(ed, edit)?;
    let after = Seen::of(ed.document());
    match edit {
        Edit::Undo | Edit::Redo => {
            history.reversed(matches!(edit, Edit::Undo), &before, &after)?;
        }
        _ => history.made(edit, before, after)?,
    }
    history.holds(ed.document())
}

fn run(steps: &[(u8, u8, Option<Edit>)]) -> Result<(), String> {
    let mut team = team_of(&HELLO, 3, true);
    let mut histories: Vec<History> = (0..3).map(|_| History::default()).collect();
    let held = |team: &[Editor]| -> HashSet<(String, Cursor)> {
        let all = team.iter().flat_map(|ed| dividers(ed.document()));
        all.map(|(name, marker, _)| (name, marker)).collect()
    };
    let mut dividers_held = held(&team);
    for (n, (who, with, step)) in steps.iter().enumerate() {
        let (who, with) = (*who as usize % 3, *with as usize % 3);
        match step {
            Some(edit) => act_keeping_letters(&mut team[who], &mut histories[who], edit),
            None if who == with => Ok(()),
            None => {
                histories[who].merges += 1;
                pull(&mut team, who, with).and_then(|_| {
                    let doc = team[who].document();
                    match dividers(doc).into_iter().find(|(name, marker, _)| {
                        !dividers_held.contains(&(name.clone(), marker.clone()))
                    }) {
                        Some((name, _, index)) => Err(format!(
                            "a merge wrote a divider anew: {name} at block {index}"
                        )),
                        None => histories[who].holds(doc),
                    }
                })
            }
        }
        .map_err(|e| format!("step {n} on replica {who}: {e}"))?;
        dividers_held.extend(held(&team));
    }
    sync(&mut team)
}

proptest! {
    #![proptest_config(ProptestConfig { max_shrink_iters: 300, ..props::config(32) })]

    #[test]
    fn teammates_editing_undoing_and_syncing_in_any_order_converge_on_one_whole_document(
        steps in prop::collection::vec((any::<u8>(), any::<u8>(), prop::option::weighted(0.8, edit())), 1..24),
    ) {
        if !testing::skip_unless_merge() {
            return Ok(());
        }
        let result = props::caught(|| run(&steps));
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn a_selection_stays_on_the_letters_a_teammate_left_of_it(
        at in 0..20u16,
        len in 0..12u8,
        edits in edits(
            8,
            |e| matches!(e, Edit::Move { .. } | Edit::Recase { .. } | Edit::Undo | Edit::Redo),
        ),
    ) {
        if !testing::skip_unless_merge() {
            return Ok(());
        }
        let mut team = team(&["abcdefghij", "klmnopqrst"], 2);
        let alphabet = "abcdefghijklmnopqrst";
        select(&mut team[0], at, len).unwrap();
        let chosen = letters_of(&team[0].document().text_range(team[0].range()), alphabet);
        for edit in &edits {
            let acted = act(&mut team[1], edit);
            prop_assert!(acted.is_ok(), "{}", acted.unwrap_err());
        }
        let pulled = pull(&mut team, 0, 1);
        prop_assert!(pulled.is_ok(), "{}", pulled.unwrap_err());
        let doc = team[0].document();
        let left = letters_of(&chosen, &doc.text());
        prop_assert_eq!(
            letters_of(&doc.text_range(team[0].range()), alphabet),
            left,
            "{}",
            render(doc, Some(team[0].selection()))
        );
    }

    #[test]
    fn undo_and_redo_after_a_merge_take_back_and_restore_only_my_own_letters(
        at in any::<u16>(),
        edits in edits(8, |e| matches!(e, Edit::Move { .. })),
    ) {
        if !testing::skip_unless_merge() {
            return Ok(());
        }
        let mut team = team(&HELLO, 3);
        act(&mut team[0], &Edit::Type { at, text: "XY" }).unwrap();
        for edit in &edits {
            let acted = act(&mut team[1], edit);
            prop_assert!(acted.is_ok(), "{}", acted.unwrap_err());
        }
        for (into, from) in [(0, 1), (2, 1)] {
            let pulled = pull(&mut team, into, from);
            prop_assert!(pulled.is_ok(), "{}", pulled.unwrap_err());
        }
        act(&mut team[0], &Edit::Undo).unwrap();
        prop_assert_eq!(
            render(team[0].document(), None),
            render(team[2].document(), None),
            "undo leaves what the teammate alone wrote"
        );
        act(&mut team[0], &Edit::Redo).unwrap();
        prop_assert_eq!(letters_of(&team[0].document().text(), "XY"), "XY");
        let synced = sync(&mut team);
        prop_assert!(synced.is_ok(), "{}", synced.unwrap_err());
    }
}

fn at(ed: &mut Editor, pos: usize, len: usize) {
    for (pos, extend) in [(pos, false), (pos + len, true)] {
        ed.execute(Command::MoveTo { pos, extend }).unwrap();
    }
}

fn typed(ed: &mut Editor, pos: usize, text: &str) {
    at(ed, pos, 0);
    ed.execute(Command::InsertText(text.into())).unwrap();
}

fn settled(team: &mut [Editor]) -> String {
    if let Err(e) = sync(team) {
        panic!("{e}");
    }
    render(team[0].document(), None)
}

#[test]
fn concurrent_marks_block_types_splits_and_joins_merge_into_one_reading() {
    if !testing::skip_unless_merge() {
        return;
    }
    let bold = || Command::ToggleFormat(Mark::flag(builtin::BOLD));
    let heading = || Command::SetBlockType(Block::new(builtin::HEADING).with_attr("level", 2i64));
    let back = || Command::DeleteBackward(Granularity::Grapheme);
    let text = |text: &str| Command::InsertText(text.into());
    type Case = (
        (usize, usize, Command),
        (usize, usize, Command),
        &'static [&'static str],
    );
    let italic = || Command::ToggleFormat(Mark::flag(builtin::ITALIC));
    let cases: Vec<Case> = vec![
        (
            (1, 5, bold()),
            (3, 0, text("X")),
            &[r#"doc(p(strong("heXllo"), " world"), p("second line"))"#],
        ),
        (
            (1, 5, bold()),
            (4, 5, bold()),
            &[r#"doc(p(strong("hello wo"), "rld"), p("second line"))"#],
        ),
        (
            (1, 5, bold()),
            (4, 5, italic()),
            &[r#"doc(p(strong("hel"), strong(em("lo")), em(" wo"), "rld"), p("second line"))"#],
        ),
        (
            (6, 0, Command::SplitBlock),
            (9, 0, text("X")),
            &[r#"doc(p("hello"), p(" woXrld"), p("second line"))"#],
        ),
        (
            (6, 0, Command::SplitBlock),
            (6, 0, Command::SplitBlock),
            &[r#"doc(p("hello"), p(), p(" world"), p("second line"))"#],
        ),
        (
            (6, 0, Command::SplitBlock),
            (3, 0, heading()),
            &[r#"doc(h2("hello"), p(" world"), p("second line"))"#],
        ),
        (
            (13, 0, back()),
            (16, 0, text("X")),
            &[r#"doc(p("hello worldsecXond line"))"#],
        ),
        (
            (13, 0, back()),
            (13, 0, back()),
            &[r#"doc(p("hello worldsecond line"))"#],
        ),
        (
            (13, 0, back()),
            (15, 0, heading()),
            &[r#"doc(p("hello worldsecond line"))"#],
        ),
        (
            (1, 11, back()),
            (3, 4, bold()),
            &[r#"doc(p(), p("second line"))"#],
        ),
        (
            (6, 0, text("X")),
            (6, 0, text("Y")),
            &[
                r#"doc(p("helloXY world"), p("second line"))"#,
                r#"doc(p("helloYX world"), p("second line"))"#,
            ],
        ),
    ];
    for (mine, theirs, readings) in cases {
        let mut team = team(&HELLO, 2);
        for (ed, (pos, len, command)) in team.iter_mut().zip([&mine, &theirs]) {
            at(ed, *pos, *len);
            ed.execute(command.clone()).unwrap();
        }
        let reading = settled(&mut team);
        assert!(
            readings.contains(&reading.as_str()),
            "{mine:?} beside {theirs:?} reads {reading}"
        );
    }
}

#[test]
fn a_caret_and_a_selection_follow_their_letters_through_a_teammates_edits() {
    if !testing::skip_unless_merge() {
        return;
    }
    let back = Command::DeleteBackward(Granularity::Grapheme);
    let cases = [
        ((7, 5), (1, 0, Command::InsertText("XY".into())), (9, 14)),
        ((7, 5), (3, 0, Command::SplitBlock), (8, 13)),
        ((7, 5), (9, 0, Command::InsertText("XY".into())), (7, 14)),
        ((7, 5), (5, 4, back.clone()), (5, 8)),
        ((7, 5), (1, 11, back.clone()), (1, 1)),
        ((14, 0), (13, 0, back), (13, 13)),
    ];
    for ((pos, len), (their_pos, their_len, command), (from, to)) in cases {
        let mut team = team(&HELLO, 2);
        at(&mut team[0], pos, len);
        at(&mut team[1], their_pos, their_len);
        team[1].execute(command.clone()).unwrap();
        pull(&mut team, 0, 1).unwrap();
        assert_eq!(
            team[0].range(),
            Range::new(from, to),
            "{command:?} at {their_pos}: {}",
            render(team[0].document(), Some(team[0].selection()))
        );
    }
}

#[test]
fn a_merge_makes_no_undo_entry_and_undo_then_redo_step_over_a_teammates_typing() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut team = team(&HELLO, 2);
    typed(&mut team[1], 1, "their ");
    pull(&mut team, 0, 1).unwrap();
    assert!(
        !team[0].document().can_undo(),
        "a merge is not mine to undo"
    );
    typed(&mut team[0], 18, "!");
    typed(&mut team[1], 7, "big ");
    assert_eq!(
        settled(&mut team),
        "doc(p(\"their big hello world!\"), p(\"second line\"))"
    );
    team[0].execute(Command::Undo).unwrap();
    assert!(!team[0].document().can_undo());
    assert_eq!(
        settled(&mut team),
        "doc(p(\"their big hello world\"), p(\"second line\"))"
    );
    team[0].execute(Command::Redo).unwrap();
    assert_eq!(
        settled(&mut team),
        "doc(p(\"their big hello world!\"), p(\"second line\"))"
    );
}

#[test]
fn undo_of_a_move_takes_back_with_it_what_a_teammate_typed_into_the_moved_block() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut team = team(&HELLO, 2);
    let moved = team[0]
        .execute(Command::MoveNode {
            node: NodeRef::block(12),
            to: Boundary::new(0, 0),
        })
        .unwrap();
    assert!(moved.is_applied(), "{moved:?}");
    assert_eq!(
        settled(&mut team),
        "doc(p(\"second line\"), p(\"hello world\"))"
    );
    typed(&mut team[1], 7, "!");
    typed(&mut team[1], 1, "the ");
    assert_eq!(
        settled(&mut team),
        "doc(p(\"the second! line\"), p(\"hello world\"))"
    );
    team[0].execute(Command::Undo).unwrap();
    assert_eq!(
        settled(&mut team),
        "doc(p(\"hello world\"), p(\"the second! line\"))"
    );
    team[0].execute(Command::Redo).unwrap();
    assert_eq!(
        settled(&mut team),
        "doc(p(\"the second! line\"), p(\"hello world\"))"
    );
}

#[test]
fn undo_puts_letters_back_beside_a_paragraph_a_teammate_moved_away() {
    if !testing::skip_unless_merge() {
        return;
    }
    let back = || Command::DeleteBackward(Granularity::Grapheme);
    let moved = r#"p("second line"), p("hello world")"#;
    for (pos, len, mine, undone) in [
        (1, 1, back(), r#"p("h"), "#),
        (3, 4, back(), r#"p("llo "), "#),
        (1, 1, Command::InsertText("J".into()), r#"p("h"), "#),
        (13, 3, back(), ""),
    ] {
        let mut team = team(&HELLO, 2);
        at(&mut team[0], pos, len);
        team[0].execute(mine.clone()).unwrap();
        let first = Command::MoveNode {
            node: NodeRef::block(0),
            to: Boundary::new(2, 0),
        };
        assert!(team[1].execute(first).unwrap().is_applied());
        pull(&mut team, 0, 1).unwrap();
        let merged = render(team[0].document(), None);
        team[0].execute(Command::Undo).unwrap();
        whole(&team[0]).unwrap();
        assert_eq!(
            settled(&mut team),
            format!("doc({undone}{moved})"),
            "{pos} {mine:?}"
        );
        team[0].execute(Command::Redo).unwrap();
        assert_eq!(settled(&mut team), merged, "{pos} {mine:?}, redone");
    }
}

#[test]
fn a_comment_on_letters_a_teammate_deleted_keeps_no_mark_and_its_undo_removes_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let comment = |ed: &mut Editor, pos, len| {
        at(ed, pos, len);
        ed.execute(Command::Annotate {
            range: None,
            annotation: Annotation::of_kind(COMMENT).with("body", "note"),
        })
        .unwrap();
    };
    let mut team = team(&HELLO, 2);
    comment(&mut team[0], 1, 5);
    comment(&mut team[0], 7, 5);
    at(&mut team[1], 1, 5);
    team[1]
        .execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    typed(&mut team[1], 4, "X");
    settled(&mut team);
    let ranges = |ed: &Editor| -> Vec<_> {
        let notes = ed.document().annotations();
        let mut ranges: Vec<_> = notes.iter().map(|note| note.range).collect();
        ranges.sort_by_key(|range| range.map(|range| range.start));
        ranges
    };
    assert_eq!(ranges(&team[1]), [None, Some(Range::new(2, 8))]);
    team[0].execute(Command::Undo).unwrap();
    settled(&mut team);
    assert_eq!(ranges(&team[1]), [None]);
    team[0].execute(Command::Undo).unwrap();
    assert_eq!(
        settled(&mut team),
        "doc(p(\" woXrld\"), p(\"second line\"))"
    );
    assert_eq!(ranges(&team[1]), []);
}

#[test]
fn a_composition_stays_open_through_a_teammates_edit_elsewhere_and_commits_when_its_letters_change()
{
    if !testing::skip_unless_merge() {
        return;
    }
    let mut team = team(&HELLO, 2);
    at(&mut team[0], 6, 0);
    assert!(team[0].begin_composition().unwrap().is_applied());
    team[0].update_composition("に", 1).unwrap();
    pull(&mut team, 1, 0).unwrap();
    typed(&mut team[1], 1, "X");
    pull(&mut team, 0, 1).unwrap();
    assert_eq!(team[0].composition_range(), Some(Range::new(7, 8)));
    at(&mut team[1], 7, 1);
    team[1]
        .execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    pull(&mut team, 0, 1).unwrap();
    assert_eq!(team[0].composition_range(), None);
    assert_eq!(
        settled(&mut team),
        "doc(p(\"Xhello world\"), p(\"second line\"))"
    );
}
