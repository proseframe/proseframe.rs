//! Suggested changes (tracked changes): edits recorded as proposals that
//! someone accepts or rejects later, instead of edits made at once.

use std::collections::{BTreeMap, HashSet};

use crate::engine::command::{Command, CommandArgs, CommandStep, Direction, MoveUnit};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;
use crate::model::letter_lists::LetterList;
use crate::model::{
    AttrKind, AttrSpec, AttrValue, Document, Expansion, Mark, MarkSpec, Range, Result, Schema,
    SchemaError,
};
use crate::store::{Cursor, ElementId, Side};

/// The mark on text a suggestion inserts.
pub const INSERTION: &str = "insertion";
/// The mark on text a suggestion deletes (kept until it is decided).
pub const DELETION: &str = "deletion";
/// The mark on text whose formatting a suggestion changed.
pub const FORMAT_CHANGE: &str = "format-change";
/// The one attribute of the three marks: the suggestion's id.
pub const ID_ATTR: &str = "id";

crate::model::pub_for_internals_item! {
    pub const PLUGIN: &str = "suggest-changes";
}
pub(crate) const INSERT_COMMAND: &str = "suggest.insert";
pub(crate) const DELETE_COMMAND: &str = "suggest.delete";
pub(crate) const FORMAT_COMMAND: &str = "suggest.format";
pub(crate) const ACCEPT_COMMAND: &str = "suggest.accept";
pub(crate) const REJECT_COMMAND: &str = "suggest.reject";

const AUTHOR_KEY: &str = "author";
const TIME_KEY: &str = "time";
const FORMAT_MARK_KEY: &str = "format";
const FORMAT_ON_KEY: &str = "on";
const DELETED_KEY: &str = "deleted";
const INSERTED_KEY: &str = "inserted";
const EVERY_KEY: &str = "everyLetter";
const OBJECT_PREFIX: &str = "suggestion.";

/// The side object holding what suggestion `id` says about itself.
pub fn object_name(id: &str) -> String {
    format!("{OBJECT_PREFIX}{id}")
}

/// Declare the three marks on `schema`. None of them grows over text
/// typed at its edge: the plugin decides what each new character is.
///
/// # Errors
///
/// The schema's error when a mark of one of these names is already there.
pub fn add_marks(schema: &mut Schema) -> std::result::Result<(), SchemaError> {
    for name in [INSERTION, DELETION, FORMAT_CHANGE] {
        schema.add_mark(mark_spec(name))?;
    }
    Ok(())
}

pub(crate) fn mark_spec(name: &str) -> MarkSpec {
    let mut spec = MarkSpec::with_attr(name, AttrSpec::new(ID_ATTR, AttrKind::Str))
        .expansion(Expansion::None)
        .inclusive(false);
    let list = PartKind::of_mark(name).and_then(record_key);
    spec.letters_in = list.map(|list| LetterList {
        id_attr: ID_ATTR,
        object_prefix: OBJECT_PREFIX,
        list,
        names_every_letter: EVERY_KEY,
    });
    spec
}

/// What kind of change one part of a suggestion is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PartKind {
    /// Text it inserts.
    Insertion,
    /// Text it deletes.
    Deletion,
    /// Text whose formatting it changed.
    Format,
}

impl PartKind {
    /// The mark that records it.
    pub fn mark_name(self) -> &'static str {
        match self {
            PartKind::Insertion => INSERTION,
            PartKind::Deletion => DELETION,
            PartKind::Format => FORMAT_CHANGE,
        }
    }

    pub(crate) fn of_mark(name: &str) -> Option<PartKind> {
        match name {
            INSERTION => Some(PartKind::Insertion),
            DELETION => Some(PartKind::Deletion),
            FORMAT_CHANGE => Some(PartKind::Format),
            _ => None,
        }
    }
}

/// One contiguous run of a suggestion's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// What it is.
    pub kind: PartKind,
    /// The text it covers, in the document as it stands.
    pub range: Range,
}

/// A formatting change: which mark, and whether it was applied or removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatChange {
    /// The mark's name (`bold`).
    pub mark: String,
    /// True when the suggestion applied it, false when it removed it.
    pub on: bool,
}

/// One suggestion as the document holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// Its id: the marks' attribute.
    pub id: String,
    /// Who made it, when its side object says.
    pub author: Option<String>,
    /// When it was made, in the application's clock (milliseconds), when
    /// its side object says.
    pub time: Option<i64>,
    /// Its runs of text, in document order.
    pub parts: Vec<Part>,
    /// A formatting change's details.
    pub format: Option<FormatChange>,
}

impl Suggestion {
    /// Where it starts.
    pub fn start(&self) -> usize {
        self.parts.first().map_or(0, |p| p.range.start)
    }

    /// Where it ends.
    pub fn end(&self) -> usize {
        self.parts.last().map_or(0, |p| p.range.end)
    }

    /// Its parts of one kind.
    pub fn parts_of(&self, kind: PartKind) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(move |p| p.kind == kind)
    }

    /// Whether it has a part of this kind.
    pub fn has(&self, kind: PartKind) -> bool {
        self.parts.iter().any(|p| p.kind == kind)
    }

    /// The application's own field `key` on this suggestion, as
    /// `proseframe::document::suggest::set_field` wrote it in `doc`.
    pub fn field(&self, doc: &Document, key: &str) -> Option<AttrValue> {
        match doc.object_get(&[&object_name(&self.id), key])? {
            crate::model::ObjectValue::Scalar(value) => Some(value),
            _ => None,
        }
    }
}

/// Every suggestion in `doc`, in the order of where each starts.
pub fn suggestions(doc: &Document) -> Vec<Suggestion> {
    let mut order: Vec<String> = Vec::new();
    let mut parts: BTreeMap<String, Vec<Part>> = BTreeMap::new();
    let mut orphans: HashSet<String> = HashSet::new();
    for block in doc.blocks() {
        let Some(runs) = doc.block_runs(block.index) else {
            continue;
        };
        let mut pos = block.range.start + 1;
        for run in runs.iter() {
            let len = run.len();
            for mark in &run.formatting {
                let Some(kind) = PartKind::of_mark(&mark.name) else {
                    continue;
                };
                let Some(id) = mark.str_attr(ID_ATTR) else {
                    continue;
                };
                if orphans.contains(id) {
                    continue;
                }
                if !parts.contains_key(id) && !is_recorded(doc, id) {
                    orphans.insert(id.to_owned());
                    continue;
                }
                let list = parts.entry(id.to_owned()).or_insert_with(|| {
                    order.push(id.to_owned());
                    Vec::new()
                });
                let range = Range::new(pos, pos + len);
                match list.iter_mut().rev().find(|p| p.kind == kind) {
                    Some(last) if last.range.end == pos => last.range.end = pos + len,
                    _ => list.push(Part { kind, range }),
                }
            }
            pos += len;
        }
    }
    order
        .into_iter()
        .map(|id| {
            let mut parts = parts.remove(&id).unwrap_or_default();
            parts.sort_by_key(|p| (p.range.start, p.kind));
            read(doc, id, parts)
        })
        .collect()
}

crate::model::pub_for_internals_item! {
    pub fn suggestion(doc: &Document, id: &str) -> Option<Suggestion> {
        suggestions(doc).into_iter().find(|s| s.id == id)
    }
}

fn read(doc: &Document, id: String, parts: Vec<Part>) -> Suggestion {
    let name = object_name(&id);
    let str_of = |key: &str| {
        doc.object_get(&[&name, key])
            .and_then(|v| v.as_str().map(str::to_owned))
    };
    let author = str_of(AUTHOR_KEY);
    let time = doc.object_get(&[&name, TIME_KEY]).and_then(|v| v.as_int());
    let format = str_of(FORMAT_MARK_KEY).map(|mark| FormatChange {
        mark,
        on: doc
            .object_get(&[&name, FORMAT_ON_KEY])
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
    });
    Suggestion {
        id,
        author,
        time,
        parts,
        format,
    }
}

/// Who made suggestion `id`, from its side object.
pub fn author_of(doc: &Document, id: &str) -> Option<String> {
    doc.object_get(&[&object_name(id), AUTHOR_KEY])
        .and_then(|v| v.as_str().map(str::to_owned))
}

fn is_recorded(doc: &Document, id: &str) -> bool {
    doc.has_object(&object_name(id))
}

fn recorded_id_at(doc: &Document, pos: usize, kind: PartKind) -> Option<String> {
    id_at(doc, pos, kind).filter(|id| is_recorded(doc, id))
}

pub(crate) fn id_at(doc: &Document, pos: usize, kind: PartKind) -> Option<String> {
    if pos >= doc.len() || doc.is_block(pos) {
        return None;
    }
    doc.marks_at(pos)
        .into_iter()
        .find(|m| m.name == kind.mark_name())
        .and_then(|m| m.str_attr(ID_ATTR).map(str::to_owned))
}

/// Write suggestion `id`'s side object when it has none yet.
///
/// # Errors
///
/// The store's error.
pub fn record(doc: &mut Document, id: &str, author: &str, time: i64) -> Result<()> {
    let name = object_name(id);
    if doc.has_object(&name) {
        return Ok(());
    }
    doc.create_object(&name)?;
    doc.object_put(&[&name, AUTHOR_KEY], author)?;
    doc.object_put(&[&name, TIME_KEY], AttrValue::Int(time))?;
    doc.object_put_list(&[&name, DELETED_KEY])?;
    doc.object_put_list(&[&name, INSERTED_KEY])?;
    let kept = |mark| {
        let spec = doc.schema().mark(mark);
        spec.is_some_and(|spec| spec.letters_in.is_some())
    };
    if kept(DELETION) && kept(INSERTION) {
        doc.object_put(&[&name, EVERY_KEY], true)?;
    }
    Ok(())
}

fn record_key(kind: PartKind) -> Option<&'static str> {
    match kind {
        PartKind::Deletion => Some(DELETED_KEY),
        PartKind::Insertion => Some(INSERTED_KEY),
        PartKind::Format => None,
    }
}

fn element_id(doc: &Document, pos: usize) -> Option<ElementId> {
    match doc.cursor_at(pos) {
        Ok(Cursor::At(id, _)) => Some(id),
        _ => None,
    }
}

fn note_marked(doc: &mut Document, id: &str, kind: PartKind, range: Range) -> Result<()> {
    let Some(key) = record_key(kind) else {
        return Ok(());
    };
    let name = object_name(id);
    let path = [name.as_str(), key];
    if doc.list_len(&path).is_none() {
        return Ok(());
    }
    for pos in range.start..range.end {
        if let Some(element) = element_id(doc, pos) {
            doc.list_push(&path, element.as_str())?;
        }
    }
    Ok(())
}

fn listed(doc: &Document, id: &str, kind: PartKind) -> Option<HashSet<String>> {
    let key = record_key(kind)?;
    let items = doc.list(&[&object_name(id), key])?;
    Some(
        items
            .iter()
            .filter_map(AttrValue::as_str)
            .map(|element| {
                match doc.cursor_now(&Cursor::At(ElementId::from(element), Side::After)) {
                    Cursor::At(current, _) => current.as_str().to_owned(),
                    _ => element.to_owned(),
                }
            })
            .collect(),
    )
}

fn mark(kind: PartKind, id: &str) -> Mark {
    Mark::with_attr(kind.mark_name(), ID_ATTR, id)
}

fn text_pieces(doc: &Document, range: Range) -> Vec<Range> {
    let mut out = Vec::new();
    for block in doc.blocks() {
        let text = block.text_range();
        let start = text.start.max(range.start);
        let end = text.end.min(range.end);
        if start < end {
            out.push(Range::new(start, end));
        }
        if block.range.start >= range.end {
            break;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Kept,
    Removed,
    Marked,
}

fn own_insertions(doc: &Document, range: Range, author: &str) -> HashSet<usize> {
    let mut out = HashSet::new();
    let mut lists: BTreeMap<String, Option<HashSet<String>>> = BTreeMap::new();
    for piece in text_pieces(doc, range) {
        let text = doc.block_at(piece.start).text_range();
        let mut pos = piece.start;
        while pos < piece.end {
            let Some(id) = id_at(doc, pos, PartKind::Insertion)
                .filter(|id| author_of(doc, id).as_deref() == Some(author))
            else {
                pos += 1;
                continue;
            };
            let same = |p: usize| id_at(doc, p, PartKind::Insertion).as_deref() == Some(&id);
            let mut start = pos;
            while start > text.start && same(start - 1) {
                start -= 1;
            }
            let mut end = pos + 1;
            while end < text.end && same(end) {
                end += 1;
            }
            let list = lists
                .entry(id.clone())
                .or_insert_with(|| listed(doc, &id, PartKind::Insertion));
            let every = names_every_letter(doc, &id);
            let own = match list {
                Some(list) => its_own_in_part(doc, Range::new(start, end), list, every),
                None => vec![Range::new(start, end)],
            };
            out.extend(
                own.iter()
                    .flat_map(|r| r.start..r.end)
                    .filter(|p| (piece.start..piece.end).contains(p)),
            );
            pos = end;
        }
    }
    out
}

fn fates(doc: &Document, range: Range, author: &str) -> Vec<(Range, Fate)> {
    let own = own_insertions(doc, range, author);
    let mut out: Vec<(Range, Fate)> = Vec::new();
    for piece in text_pieces(doc, range) {
        for pos in piece.start..piece.end {
            let fate = if recorded_id_at(doc, pos, PartKind::Deletion).is_some() {
                Fate::Kept
            } else if own.contains(&pos) {
                Fate::Removed
            } else {
                Fate::Marked
            };
            match out.last_mut() {
                Some((r, f)) if *f == fate && r.end == pos => r.end = pos + 1,
                _ => out.push((Range::new(pos, pos + 1), fate)),
            }
        }
    }
    out
}

pub(crate) fn mark_deleted(
    doc: &mut Document,
    range: Range,
    author: &str,
    id: &str,
    time: i64,
) -> Result<(usize, String)> {
    let mine = |doc: &Document, pos: usize| {
        id_at(doc, pos, PartKind::Deletion)
            .filter(|id| author_of(doc, id).as_deref() == Some(author))
    };
    let id = (range.start.saturating_sub(1)..=range.end)
        .find_map(|p| mine(doc, p))
        .unwrap_or_else(|| id.to_owned());
    let plan = fates(doc, range, author);
    let mut marked = false;
    for (piece, fate) in &plan {
        if *fate == Fate::Marked {
            doc.set_mark(*piece, &mark(PartKind::Deletion, &id), true)?;
            marked = true;
        }
    }
    if marked {
        record(doc, &id, author, time)?;
        for (piece, fate) in &plan {
            if *fate == Fate::Marked {
                note_marked(doc, &id, PartKind::Deletion, *piece)?;
            }
        }
    }
    let mut removed = 0;
    for (piece, fate) in plan.iter().rev() {
        if *fate == Fate::Removed {
            doc.delete(*piece)?;
            removed += piece.len();
        }
    }
    Ok((removed, id))
}

pub(crate) fn insert_marked(
    doc: &mut Document,
    pos: usize,
    text: &str,
    author: &str,
    id: &str,
    time: i64,
) -> Result<Range> {
    doc.insert(pos, text)?;
    let range = Range::new(pos, pos + text.chars().count());
    clear_marks(doc, range)?;
    doc.set_mark(range, &mark(PartKind::Insertion, id), true)?;
    record(doc, id, author, time)?;
    note_marked(doc, id, PartKind::Insertion, range)?;
    Ok(range)
}

fn clear_marks(doc: &mut Document, range: Range) -> Result<()> {
    for kind in [PartKind::Deletion, PartKind::Format] {
        let ids: Vec<String> = (range.start..range.end)
            .filter_map(|p| id_at(doc, p, kind))
            .collect();
        for id in ids {
            doc.set_mark(range, &mark(kind, &id), false)?;
        }
    }
    Ok(())
}

fn ranges_last_first(doc: &Document, id: &str, kind: PartKind) -> Vec<Range> {
    let mut ranges: Vec<Range> = suggestion(doc, id)
        .map(|s| s.parts_of(kind).map(|p| p.range).collect())
        .unwrap_or_default();
    ranges.reverse();
    ranges
}

fn its_own_ranges_last_first(doc: &Document, id: &str, kind: PartKind) -> Vec<Range> {
    let ranges = ranges_last_first(doc, id, kind);
    let Some(listed) = listed(doc, id, kind) else {
        return ranges;
    };
    let every = names_every_letter(doc, id);
    let mut out = Vec::new();
    for part in ranges {
        out.extend(its_own_in_part(doc, part, &listed, every).into_iter().rev());
    }
    out
}

fn names_every_letter(doc: &Document, id: &str) -> bool {
    doc.object_get(&[&object_name(id), EVERY_KEY])
        .and_then(|every| every.as_bool())
        .unwrap_or(false)
}

fn its_own_in_part(
    doc: &Document,
    part: Range,
    listed: &HashSet<String>,
    every: bool,
) -> Vec<Range> {
    let on_list: Vec<bool> = (part.start..part.end)
        .map(|pos| element_id(doc, pos).is_some_and(|e| listed.contains(e.as_str())))
        .collect();
    let (Some(first), Some(last)) = (
        on_list.iter().position(|&l| l),
        on_list.iter().rposition(|&l| l),
    ) else {
        return if every { Vec::new() } else { vec![part] };
    };
    let mut pieces: Vec<Range> = Vec::new();
    for (i, &l) in on_list.iter().enumerate() {
        if !(l || !every && (i < first || i > last)) {
            continue;
        }
        let pos = part.start + i;
        match pieces.last_mut() {
            Some(piece) if piece.end == pos => piece.end = pos + 1,
            _ => pieces.push(Range::new(pos, pos + 1)),
        }
    }
    pieces
}

fn removal_ranges(doc: &Document, ranges: &[Range]) -> Vec<Range> {
    let mut sorted: Vec<Range> = ranges.to_vec();
    sorted.sort_by_key(|r| r.start);
    let mut merged: Vec<Range> = Vec::new();
    for r in sorted {
        match merged.last_mut() {
            Some(last) if last.end + 1 == r.start && doc.is_block(last.end) => last.end = r.end,
            Some(last) if last.end >= r.start => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    for r in &mut merged {
        let block = doc.block_at(r.start);
        if block.index > 0 && r.start == block.range.start + 1 {
            let last = doc.block_at(r.end.saturating_sub(1).max(r.start));
            if r.end == last.range.end {
                r.start = block.range.start;
            }
        }
    }
    merged.reverse();
    merged
}

fn delete_ranges(doc: &mut Document, ranges: &[Range]) -> Result<()> {
    for r in removal_ranges(doc, ranges) {
        doc.delete(r)?;
    }
    Ok(())
}

fn unmark(doc: &mut Document, id: &str, kind: PartKind) -> Result<()> {
    for r in ranges_last_first(doc, id, kind) {
        doc.set_mark(r, &mark(kind, id), false)?;
    }
    Ok(())
}

fn forget(doc: &mut Document, id: &str) -> Result<()> {
    doc.remove_object(&object_name(id))?;
    Ok(())
}

pub(crate) fn accept(doc: &mut Document, id: &str) -> Result<bool> {
    if suggestion(doc, id).is_none() {
        return Ok(false);
    }
    unmark(doc, id, PartKind::Insertion)?;
    unmark(doc, id, PartKind::Format)?;
    let deleted = its_own_ranges_last_first(doc, id, PartKind::Deletion);
    delete_ranges(doc, &deleted)?;
    unmark(doc, id, PartKind::Deletion)?;
    forget(doc, id)?;
    Ok(true)
}

pub(crate) fn reject(doc: &mut Document, id: &str) -> Result<bool> {
    let Some(found) = suggestion(doc, id) else {
        return Ok(false);
    };
    if let Some(format) = &found.format {
        for r in ranges_last_first(doc, id, PartKind::Format) {
            doc.set_mark(r, &Mark::flag(format.mark.clone()), !format.on)?;
        }
    }
    unmark(doc, id, PartKind::Format)?;
    unmark(doc, id, PartKind::Deletion)?;
    let inserted = its_own_ranges_last_first(doc, id, PartKind::Insertion);
    delete_ranges(doc, &inserted)?;
    unmark(doc, id, PartKind::Insertion)?;
    forget(doc, id)?;
    Ok(true)
}

crate::model::pub_for_internals_item! {
    pub fn accept_all(doc: &mut Document) -> Result<usize> {
        let ids: Vec<String> = suggestions(doc).into_iter().rev().map(|s| s.id).collect();
        for id in &ids {
            accept(doc, id)?;
        }
        Ok(ids.len())
    }
}

crate::model::pub_for_internals_item! {
    pub fn reject_all(doc: &mut Document) -> Result<usize> {
        let ids: Vec<String> = suggestions(doc).into_iter().rev().map(|s| s.id).collect();
        for id in &ids {
            reject(doc, id)?;
        }
        Ok(ids.len())
    }
}

/// The command that accepts suggestion `id` (`None`: all of them), as one
/// undo step.
pub fn accept_command(id: Option<&str>) -> Command {
    decide_command(ACCEPT_COMMAND, id)
}

/// The command that rejects suggestion `id` (`None`: all of them), as one
/// undo step.
pub fn reject_command(id: Option<&str>) -> Command {
    decide_command(REJECT_COMMAND, id)
}

fn decide_command(name: &str, id: Option<&str>) -> Command {
    let args = match id {
        Some(id) => CommandArgs::new().with("id", id),
        None => CommandArgs::new(),
    };
    Command::Custom {
        name: name.into(),
        args,
    }
}

fn who(args: &CommandArgs) -> (String, String, i64) {
    (
        args.str("author").unwrap_or_default().to_owned(),
        args.str("id").unwrap_or_default().to_owned(),
        args.int("time").unwrap_or(0),
    )
}

fn text_selection(ed: &Editor) -> Option<Range> {
    match ed.selection() {
        sel @ Selection::Text { .. } => Some(sel.range()),
        _ => None,
    }
}

pub(crate) fn suggest_insert(ed: &mut Editor, args: &CommandArgs) -> Result<CommandStep> {
    let Some(range) = text_selection(ed) else {
        return Ok(CommandStep::Rejected(Rejection::NotThisHandler));
    };
    let text = args.str("text").unwrap_or_default().to_owned();
    if text.is_empty() {
        return Ok(CommandStep::done());
    }
    let (author, fresh, time) = who(args);
    let doc = ed.document_mut();
    let (at, id) = if range.is_empty() {
        let pos = range.start;
        let own = |doc: &Document, p: usize, kind: PartKind| {
            id_at(doc, p, kind).filter(|id| author_of(doc, id).as_deref() == Some(&author))
        };
        let id = pos
            .checked_sub(1)
            .and_then(|p| own(doc, p, PartKind::Insertion))
            .or_else(|| own(doc, pos, PartKind::Deletion))
            .unwrap_or(fresh);
        (pos, id)
    } else {
        let (removed, id) = mark_deleted(doc, range, &author, &fresh, time)?;
        (range.end - removed, id)
    };
    let inserted = insert_marked(doc, at, &text, &author, &id, time)?;
    ed.set_selection(Selection::caret(inserted.end))?;
    Ok(CommandStep::scroll())
}

pub(crate) fn suggest_delete(ed: &mut Editor, args: &CommandArgs) -> Result<CommandStep> {
    let Some(range) = text_selection(ed) else {
        return Ok(CommandStep::Rejected(Rejection::NotThisHandler));
    };
    let (author, fresh, time) = who(args);
    let backward = args.str("direction") != Some("forward");
    let unit = if args.str("granularity") == Some("word") {
        MoveUnit::Word
    } else {
        MoveUnit::Grapheme
    };
    let target = if range.is_empty() {
        let direction = if backward {
            Direction::Backward
        } else {
            Direction::Forward
        };
        let mut reach = range;
        for _ in 0..10_000 {
            let from = if backward { reach.start } else { reach.end };
            ed.set_selection(Selection::caret(from))?;
            ed.execute(Command::MoveBy {
                unit,
                direction,
                extend: true,
            })?;
            let moved = ed.selection().range();
            if moved.is_empty() {
                break;
            }
            reach = Range::new(reach.start.min(moved.start), reach.end.max(moved.end));
            let doc = ed.document();
            let all_deleted = text_pieces(doc, moved).iter().all(|p| {
                (p.start..p.end).all(|q| recorded_id_at(doc, q, PartKind::Deletion).is_some())
            });
            if !all_deleted {
                break;
            }
        }
        reach
    } else {
        range
    };
    if target.is_empty() {
        ed.set_selection(Selection::caret(range.start))?;
        return Ok(CommandStep::done());
    }
    let doc = ed.document_mut();
    let (removed, _) = mark_deleted(doc, target, &author, &fresh, time)?;
    let caret = if backward {
        target.start
    } else {
        target.end - removed
    };
    ed.set_selection(Selection::caret(caret))?;
    Ok(CommandStep::scroll())
}

pub(crate) fn suggest_format(ed: &mut Editor, args: &CommandArgs) -> Result<CommandStep> {
    let Some(range) = text_selection(ed).filter(|r| !r.is_empty()) else {
        return Ok(CommandStep::Rejected(Rejection::NotThisHandler));
    };
    let (author, id, time) = who(args);
    let name = args.str("mark").unwrap_or_default().to_owned();
    let value = args.str("value").map(str::to_owned);
    let toggled = match &value {
        Some(value) => {
            let key = ed
                .document()
                .schema()
                .mark(&name)
                .and_then(|s| s.attr.as_ref())
                .map(|a| a.key.clone())
                .unwrap_or_default();
            Mark::with_attr(name.clone(), key, value.as_str())
        }
        None => Mark::flag(name.clone()),
    };
    let outcome = ed.execute(Command::ToggleFormat(toggled))?;
    if !outcome.is_applied() {
        return Ok(CommandStep::Rejected(
            outcome
                .rejection()
                .cloned()
                .unwrap_or(Rejection::Plugin("the format did not apply".into())),
        ));
    }
    let doc = ed.document_mut();
    let on = doc.marks_at(range.start).iter().any(|m| m.name == name);
    for piece in text_pieces(doc, range) {
        doc.set_mark(piece, &mark(PartKind::Format, &id), true)?;
    }
    record(doc, &id, &author, time)?;
    let object = object_name(&id);
    doc.object_put(&[&object, FORMAT_MARK_KEY], name.as_str())?;
    doc.object_put(&[&object, FORMAT_ON_KEY], AttrValue::Bool(on))?;
    Ok(CommandStep::done())
}

pub(crate) fn decide(ed: &mut Editor, args: &CommandArgs, accepting: bool) -> Result<CommandStep> {
    let doc = ed.document_mut();
    let changed = match args.str("id") {
        Some(id) => {
            if accepting {
                accept(doc, id)?
            } else {
                reject(doc, id)?
            }
        }
        None => {
            let n = if accepting {
                accept_all(doc)?
            } else {
                reject_all(doc)?
            };
            n > 0
        }
    };
    if !changed {
        return Ok(CommandStep::Rejected(Rejection::Plugin(
            "no such suggestion".into(),
        )));
    }
    let len = ed.document().len();
    let head = ed.selection().head().min(len.saturating_sub(1)).max(1);
    let _ = ed.set_selection(Selection::caret(head));
    Ok(CommandStep::done())
}
