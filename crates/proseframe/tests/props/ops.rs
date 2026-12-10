use super::edits::{self, Edit};
use super::whole;

use proptest::prelude::*;
use proseframe::engine::{ClipboardPayload, Command, Editor, Outcome, TextUnit};
use proseframe::model::{Change, Document, testing};

#[derive(Clone, Debug)]
pub(crate) enum At {
    In(u16),
    Past(u16),
    Cell(u16),
}

#[derive(Clone, Debug)]
pub(crate) enum Finish {
    End,
    Cancel,
    ClearThenResume,
}

#[derive(Clone, Debug)]
pub(crate) enum Remote {
    Run(At, Command),
    Edit(Edit),
}

#[derive(Clone, Debug)]
pub(crate) enum Op {
    Run(Command),
    MoveTo {
        at: At,
        extend: bool,
    },
    SelectUnit {
        pos: u16,
        unit: TextUnit,
    },
    SelectCells(u16, u16),
    Paste,
    RemoveAnnotation {
        kind: Option<&'static str>,
        which: u8,
    },
    RemoveAtom(u8),
    Compose {
        updates: Vec<(String, usize)>,
        finish: Finish,
    },
    Merge(Vec<Remote>),
}

#[allow(clippy::large_enum_variant)]
pub(crate) enum Done {
    Nothing,
    Ran {
        history: bool,
        outcome: Outcome,
    },
    Composed {
        changes: Vec<Change>,
        cancelled: bool,
    },
    Merged(Vec<Change>),
}

pub(crate) fn run(command: Command) -> Just<Op> {
    Just(Op::Run(command))
}

pub(crate) fn one_of(commands: Vec<Command>) -> impl Strategy<Value = Op> {
    prop::sample::select(commands).prop_map(Op::Run)
}

pub(crate) fn typed(text: &str) -> Op {
    Op::Run(Command::InsertText(text.into()))
}

pub(crate) fn html(html: &str) -> Op {
    Op::Run(Command::Paste(ClipboardPayload {
        text: "fallback".into(),
        fragment: None,
        html: Some(html.into()),
    }))
}

pub(crate) fn moves() -> impl Strategy<Value = Op> {
    (any::<u16>(), any::<bool>()).prop_map(|(pos, extend)| Op::MoveTo {
        at: At::In(pos),
        extend,
    })
}

pub(crate) fn into_cell(raw: u16) -> Op {
    Op::MoveTo {
        at: At::Cell(raw),
        extend: false,
    }
}

pub(crate) fn composing(
    texts: &'static [&'static str],
    updates: std::ops::Range<usize>,
) -> impl Strategy<Value = Vec<(String, usize)>> {
    prop::collection::vec(prop::sample::select(texts), updates).prop_map(|texts| {
        let caret = |(k, text): (usize, &str)| (text.to_owned(), k % (text.chars().count() + 1));
        texts.into_iter().enumerate().map(caret).collect()
    })
}

pub(crate) fn remotes(remote: impl Strategy<Value = Remote>) -> impl Strategy<Value = Vec<Remote>> {
    prop::collection::vec(remote, 1..4)
}

pub(crate) fn grids(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    for id in doc.tables() {
        let Some(map) = doc.table(&id) else { continue };
        out.push(format!("{id} {}x{}", map.height(), map.width()));
        for row in 0..map.height() {
            for col in 0..map.width() {
                let cell = map.cell_at(row, col).expect("in the grid");
                out.push(format!("{} {:?} {}", cell.cell, cell.rect, cell.phantom));
            }
        }
    }
    out
}

fn position(doc: &Document, at: &At) -> Option<usize> {
    let len = doc.len();
    match *at {
        At::In(raw) => Some(edits::pos_in(len, raw as usize)),
        At::Past(raw) => (len >= 2).then(|| 2 + raw as usize % (len - 1)),
        At::Cell(raw) => {
            let map = doc.table(&doc.tables().into_iter().next()?)?;
            let cells: Vec<_> = map
                .grid_cells()
                .into_iter()
                .filter(|c| !c.phantom)
                .collect();
            let cell = cells.get(raw as usize % cells.len().max(1))?;
            Some(doc.block(*cell.blocks.first()?)?.range.start + 1)
        }
    }
}

fn command(ed: &Editor, op: &Op, clipboard: &Option<ClipboardPayload>) -> Option<Command> {
    let doc = ed.document();
    Some(match op {
        Op::Run(command) => command.clone(),
        Op::MoveTo { at, extend } => Command::MoveTo {
            pos: position(doc, at)?,
            extend: *extend,
        },
        Op::SelectUnit { pos, unit } => Command::SelectUnit {
            pos: position(doc, &At::In(*pos))?,
            unit: *unit,
        },
        Op::SelectCells(anchor, head) => Command::SelectCells {
            anchor: position(doc, &At::Cell(*anchor))?,
            head: position(doc, &At::Cell(*head))?,
        },
        Op::Paste => Command::Paste(clipboard.clone()?),
        Op::RemoveAnnotation { kind, which } => {
            let ids: Vec<_> = doc
                .annotations()
                .into_iter()
                .filter(|a| kind.is_none_or(|kind| a.kind() == kind))
                .map(|a| a.id)
                .collect();
            Command::RemoveAnnotation(ids.get(*which as usize % ids.len().max(1))?.clone())
        }
        Op::RemoveAtom(which) => {
            let atoms = doc.atoms();
            Command::RemoveAtom(atoms.get(*which as usize % atoms.len().max(1))?.id.clone())
        }
        Op::Compose { .. } | Op::Merge(_) => return None,
    })
}

pub(crate) fn remote_edits(
    peer: &mut Document,
    like: &Editor,
    edits: &[Remote],
) -> Result<(), String> {
    let mut first = Ok(());
    let mut keep = |result: Result<(), String>| {
        if first.is_ok() {
            first = result;
        }
    };
    if edits.iter().all(|edit| matches!(edit, Remote::Edit(_))) {
        for edit in edits {
            if let Remote::Edit(edit) = edit {
                keep(
                    edits::apply(peer, 'z', edit).map_err(|e| format!("the peer's {edit:?}: {e}")),
                );
            }
        }
        return first;
    }
    let doc = std::mem::replace(peer, testing::fresh());
    let mut ed = Editor::with_document(doc, like.config().clone());
    for edit in edits {
        let what = |e| format!("the peer's {edit:?}: {e}");
        match edit {
            Remote::Edit(edit) => {
                keep(edits::apply(ed.document_mut(), 'z', edit).map_err(what));
                keep(ed.resync().map(|_| ()).map_err(what));
            }
            Remote::Run(at, command) => {
                let Some(pos) = position(ed.document(), at) else {
                    continue;
                };
                let caret = ed.execute(Command::MoveTo { pos, extend: false });
                keep(caret.map(|_| ()).map_err(what));
                keep(ed.execute(command.clone()).map(|_| ()).map_err(what));
            }
        }
    }
    *peer = ed.into_document();
    first
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Whole {
    Always,
    BarringTablesMergesTore,
    Unchecked,
}

pub(crate) struct Session {
    pub(crate) ed: Editor,
    pub(crate) peer: Option<Document>,
    pub(crate) merged: bool,
    whole: Whole,
    rule: fn(&Document) -> Result<(), String>,
    clipboard: Option<ClipboardPayload>,
    clock: u64,
}

impl Session {
    pub(crate) fn new(mut ed: Editor, whole: Whole) -> Session {
        let peer = testing::capabilities()
            .merge
            .then(|| ed.document_mut().fork().unwrap());
        Session {
            ed,
            peer,
            merged: false,
            whole,
            rule: |_| Ok(()),
            clipboard: None,
            clock: 10_000,
        }
    }

    pub(crate) fn also_holding(mut self, rule: fn(&Document) -> Result<(), String>) -> Session {
        self.rule = rule;
        self
    }

    pub(crate) fn tick(&mut self) {
        self.clock += 5_000;
        self.ed.set_time_ms(self.clock);
    }

    pub(crate) fn whole(&self) -> Result<(), String> {
        match self.whole {
            Whole::Unchecked => return Ok(()),
            Whole::Always => whole::editor(&self.ed, false)?,
            Whole::BarringTablesMergesTore => whole::editor(&self.ed, self.merged)?,
        }
        (self.rule)(self.ed.document())
    }

    pub(crate) fn undo_then_redo<T: PartialEq + std::fmt::Debug>(
        &mut self,
        depth: usize,
        was: &T,
        state: impl Fn(&Document) -> T,
    ) -> Result<usize, String> {
        let after = state(self.ed.document());
        let mut undone = 0;
        while self.ed.document().undo_depth() > depth {
            self.history(Command::Undo, undone)?;
            undone += 1;
        }
        let now = state(self.ed.document());
        if now != *was {
            return Err(format!(
                "undoing {undone} steps does not give back what was there:\n  was {was:?}\n  now {now:?}"
            ));
        }
        for k in 0..undone {
            self.history(Command::Redo, k)?;
        }
        let now = state(self.ed.document());
        if now != after {
            return Err(format!(
                "redoing {undone} steps does not give back what followed:\n  was {after:?}\n  now {now:?}"
            ));
        }
        Ok(undone)
    }

    fn history(&mut self, command: Command, k: usize) -> Result<(), String> {
        let what = format!("{command:?} {k}");
        let out = self.ed.execute(command);
        let out = out.map_err(|e| format!("{what}: {e}"))?;
        if !out.is_applied() {
            return Err(format!("{what} was refused: {out:?}"));
        }
        self.whole().map_err(|e| format!("{what}: {e}"))
    }

    pub(crate) fn apply(&mut self, op: &Op) -> Result<Done, String> {
        match op {
            Op::Merge(edits) => self.meet(edits),
            Op::Compose { updates, finish } => self.compose(updates, finish),
            _ => {
                let Some(command) = command(&self.ed, op, &self.clipboard) else {
                    return Ok(Done::Nothing);
                };
                let history = matches!(command, Command::Undo | Command::Redo);
                let outcome = self
                    .ed
                    .execute(command.clone())
                    .map_err(|e| format!("{command:?} failed: {e}"))?;
                if let Outcome::Applied(applied) = &outcome
                    && let Some(copied) = &applied.clipboard
                {
                    self.clipboard = Some(copied.clone());
                }
                Ok(Done::Ran { history, outcome })
            }
        }
    }

    pub(crate) fn step(&mut self, op: &Op) -> Result<Done, String> {
        self.tick();
        let done = self.apply(op)?;
        self.whole()?;
        Ok(done)
    }

    pub(crate) fn meet(&mut self, edits: &[Remote]) -> Result<Done, String> {
        let Some(peer) = self.peer.as_mut() else {
            return Ok(Done::Nothing);
        };
        let edited = remote_edits(peer, &self.ed, edits);
        if self.whole != Whole::Unchecked {
            edited?;
        }
        let outcome = self.ed.merge(peer).map_err(|e| format!("merge: {e}"))?;
        peer.merge(self.ed.document_mut())
            .map_err(|e| format!("merge back: {e}"))?;
        self.merged = true;
        if self.ed.document().spans() != peer.spans() {
            return Err("the replicas did not converge".into());
        }
        if grids(self.ed.document()) != grids(peer) {
            return Err("the replicas' grids did not converge".into());
        }
        Ok(Done::Merged(outcome.changes().to_vec()))
    }

    fn compose(&mut self, updates: &[(String, usize)], finish: &Finish) -> Result<Done, String> {
        let mut changes = Vec::new();
        let mut step = |session: &Session, what: &str, out: proseframe::model::Result<Outcome>| {
            let out = out.map_err(|e| format!("{what}: {e}"))?;
            changes.extend(out.changes().iter().cloned());
            session.whole().map_err(|e| format!("{what}: {e}"))?;
            Ok::<bool, String>(out.is_applied())
        };
        let out = self.ed.begin_composition();
        if !step(self, "begin", out)? {
            return Ok(Done::Nothing);
        }
        for (text, caret) in updates {
            let out = self.ed.update_composition(text, *caret);
            step(self, "update", out)?;
            let composed = self.ed.composition_range().map(|r| r.len());
            if self.whole != Whole::Unchecked && composed != Some(text.chars().count()) {
                return Err(format!("the composition is not the {text:?} it was given"));
            }
        }
        let ends: &[(&str, usize, &str)] = match finish {
            Finish::End => &[("end", 0, "")],
            Finish::Cancel => &[("cancel", 0, "")],
            Finish::ClearThenResume => &[
                ("update", 0, ""),
                ("end", 0, ""),
                ("resume", 0, ""),
                ("update", 1, "z"),
                ("end", 0, ""),
            ],
        };
        for &(what, caret, text) in ends {
            let out = match what {
                "end" => self.ed.end_composition(),
                "cancel" => self.ed.cancel_composition(),
                "resume" => self.ed.resume_composition(),
                _ => self.ed.update_composition(text, caret),
            };
            step(self, what, out)?;
        }
        if self.whole != Whole::Unchecked && self.ed.is_composing() {
            return Err("the composition did not end".into());
        }
        Ok(Done::Composed {
            changes,
            cancelled: matches!(finish, Finish::Cancel),
        })
    }
}
