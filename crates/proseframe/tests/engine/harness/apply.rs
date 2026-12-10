#![allow(unreachable_pub)]

use std::collections::BTreeSet;

use proseframe::engine::{
    CellSelection, Command, Editor, Keystroke, Outcome, Platform, Rejection, Selection,
    SurfaceConfig,
};
use proseframe::model::Span;
use proseframe::model::{Document, Mark};

use super::builder::{Built, StartSelection};
use super::notation::{first_difference, malformed, render, render_cells, shape};

#[derive(Clone, Debug)]
pub enum Act {
    Command(Command),
    Key(String),
    Seq(Vec<Act>),
    Clock(u64),
    Remote(Remote),
}

#[derive(Clone, Debug)]
pub enum Remote {
    Insert(usize, String),
    Delete(usize, usize),
    Replace(usize, usize, String),
    Split(usize),
}

impl From<Command> for Act {
    fn from(c: Command) -> Act {
        Act::Command(c)
    }
}

pub fn key(s: &str) -> Act {
    Act::Key(s.to_owned())
}

pub fn clock(ms: u64) -> Act {
    Act::Clock(ms)
}

pub fn seq<const N: usize>(acts: [Act; N]) -> Act {
    Act::Seq(acts.into())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Refused(Rejection),
    Silent,
    Changed,
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub kind: &'static str,
    pub actual: String,
    pub expected: String,
    pub report: String,
}

pub type Verdict = Result<(), Failure>;

#[derive(Clone, PartialEq)]
struct Snapshot {
    spans: Vec<Span>,
    selection: Selection,
    cells: Option<CellSelection>,
    stored: Option<BTreeSet<Mark>>,
}

impl Snapshot {
    fn of(ed: &Editor) -> Snapshot {
        Snapshot {
            spans: ed.document().spans(),
            selection: ed.selection(),
            cells: ed.cell_selection().cloned(),
            stored: ed.stored_marks().cloned(),
        }
    }
}

pub struct Ran {
    pub editor: Editor,
    pub effect: Effect,
    pub malformed: Vec<String>,
    start: String,
    act: String,
}

pub fn editor_for(start: &Built) -> Editor {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&proseframe::model::Schema::builtin());
    let mut ed = Editor::with_document(start.document(), config);
    match start.start_selection() {
        StartSelection::Text(s) => ed.set_selection(s).expect("selection"),
        StartSelection::Cells { anchor, head } => {
            let out = ed.execute(Command::SelectCells { anchor, head });
            assert!(
                matches!(out, Ok(Outcome::Applied(_))) && ed.cell_selection().is_some(),
                "the start document's cell selection was refused: {out:?}"
            );
        }
    }
    ed
}

pub fn perform(ed: &mut Editor, act: &Act) -> Result<Option<Rejection>, String> {
    let outcome = match act {
        Act::Command(c) => ed.execute(c.clone()),
        Act::Key(k) => {
            let stroke = Keystroke::parse_for(k, Platform::Mac).map_err(|e| e.to_string())?;
            ed.handle_key(&stroke)
        }
        Act::Clock(ms) => {
            ed.set_time_ms(*ms);
            return Ok(None);
        }
        Act::Remote(edit) => {
            let mut other = ed.document_mut().fork().unwrap();
            let done = match edit {
                Remote::Insert(pos, text) => other.insert(*pos, text),
                Remote::Delete(from, to) => other.delete(*from..*to),
                Remote::Replace(from, to, text) => other.replace(*from..*to, text),
                Remote::Split(pos) => other.split_block(
                    *pos,
                    proseframe::model::Block::new(proseframe::model::builtin::PARAGRAPH),
                ),
            };
            done.map_err(|e| format!("the other replica: {e:?}"))?;
            ed.merge(&mut other)
        }
        Act::Seq(acts) => {
            for a in acts {
                if let Some(r) = perform(ed, a)? {
                    return Ok(Some(r));
                }
            }
            return Ok(None);
        }
    };
    match outcome.map_err(|e| format!("{e:?}"))? {
        Outcome::Rejected(r) => Ok(Some(r)),
        Outcome::Applied(_) => Ok(None),
        Outcome::Forward(c) => Err(format!("passed on: {c:?}")),
    }
}

pub fn run(start: &Built, act: impl Into<Act>) -> Result<Ran, Failure> {
    unrepresentable(start)?;
    run_on(editor_for(start), act.into())
}

pub fn run_on(editor: Editor, act: Act) -> Result<Ran, Failure> {
    let label = format!("{act:?}");
    run_with(editor, label, |ed| perform(ed, &act))
}

pub fn run_with(
    mut editor: Editor,
    label: String,
    perform: impl FnOnce(&mut Editor) -> Result<Option<Rejection>, String>,
) -> Result<Ran, Failure> {
    let start_text = render_cells(
        editor.document(),
        Some(editor.selection()),
        editor.cell_selection(),
    );
    let before = Snapshot::of(&editor);
    let malformed_before = malformed(editor.document());
    let refused = perform(&mut editor).map_err(|e| {
        let mut after = malformed(editor.document());
        after.retain(|m| !malformed_before.contains(m));
        let left = if !after.is_empty() {
            let got = render(editor.document(), None);
            format!("; MALFORMED ({}): {got}", after.join("; "))
        } else if Snapshot::of(&editor) == before {
            "; nothing changed".to_owned()
        } else {
            let got = render(editor.document(), None);
            format!("; and it left a change behind: {got}")
        };
        Failure {
            kind: if after.is_empty() {
                "error"
            } else {
                "malformed"
            },
            actual: format!("error: {e}{left}"),
            expected: "the command runs".into(),
            report: format!("  start:    {start_text}\n  command:  {label}\n  error:    {e}{left}"),
        }
    })?;
    let effect = match refused {
        Some(r) => Effect::Refused(r),
        None if Snapshot::of(&editor) == before => Effect::Silent,
        None => Effect::Changed,
    };
    let mut malformed = malformed(editor.document());
    malformed.retain(|m| !malformed_before.contains(m));
    malformed.extend(dangling_selection(&editor));
    Ok(Ran {
        editor,
        effect,
        malformed,
        start: start_text,
        act: label,
    })
}

fn dangling_selection(ed: &Editor) -> Vec<String> {
    let mut out = Vec::new();
    let (sel, len) = (ed.selection(), ed.document().len());
    match &sel {
        Selection::Text { anchor, head, .. } => {
            if *anchor < 1 || *head < 1 || *anchor > len || *head > len {
                out.push(format!("the selection {sel:?} is outside 1..={len}"));
            }
        }
        Selection::Node {
            pos,
            level: Some(level),
            end,
        } => {
            let doc = ed.document();
            let container = doc.container_at(*pos, *level);
            if container.is_none_or(|c| c.range.start != *pos || c.range.end != *end) {
                out.push(format!("the node selection {sel:?} names no container"));
            }
        }
        Selection::Node { pos, .. } => {
            let doc = ed.document();
            let atom = *pos < len
                && if doc.is_block(*pos) {
                    let block = doc.block_at(*pos);
                    doc.schema()
                        .block(&block.block.type_name)
                        .is_some_and(|spec| spec.content == proseframe::model::BlockContent::Atom)
                } else {
                    doc.is_atom_at(*pos)
                };
            if !atom {
                out.push(format!("the node selection {sel:?} names no atom"));
            }
        }
        Selection::Cells(_) | Selection::All { .. } => {}
        Selection::Gap { .. } => {
            if ed.gap_cursor_context().is_none() {
                out.push(format!(
                    "the gap cursor {sel:?} stands where no gap is valid"
                ));
            }
        }
    }
    if let Some(cells) = ed.cell_selection() {
        let map = ed.document().table(&cells.table);
        let held = |c| map.as_ref().is_some_and(|m| m.cell(c).is_some());
        if !held(&cells.anchor) || !held(&cells.head) {
            out.push("the cell selection names a cell that is no longer in the table".into());
        }
    }
    out
}

pub fn unrepresentable(built: &Built) -> Verdict {
    if built.problems.is_empty() {
        return Ok(());
    }
    let why = built.problems.join("; ");
    Err(Failure {
        kind: "unrepresentable",
        actual: why.clone(),
        expected: "a document the flat model can hold".into(),
        report: format!("  not representable: {why}\n  port this case with not_portable!(..)"),
    })
}

impl Ran {
    pub fn then(self, act: impl Into<Act>) -> Result<Ran, Failure> {
        run_on(self.editor, act.into())
    }

    pub fn expect_selecting(&self, start: &Built, expected: Option<&Built>) -> Verdict {
        let target = expected.unwrap_or(start);
        unrepresentable(target)?;
        assert!(
            ["a", "cursor", "anchor", "node"]
                .iter()
                .any(|t| target.has_tag(t)),
            "expect_selecting: the expected document must say where the selection is"
        );
        let wanted = editor_for(target);
        let show =
            |ed: &Editor| render_cells(ed.document(), Some(ed.selection()), ed.cell_selection());
        let want = show(&wanted);
        self.well_formed(&want)?;
        let got = show(&self.editor);
        let doc_ok = shape(self.editor.document()) == shape(wanted.document());
        if doc_ok && got == want {
            return Ok(());
        }
        if let Some((kind, actual)) = self.did_nothing() {
            return Err(self.fail(kind, want, actual));
        }
        let kind = if doc_ok { "selection" } else { "document" };
        Err(self.fail(kind, want, got))
    }

    fn fail(&self, kind: &'static str, expected: String, actual: String) -> Failure {
        let report = format!(
            "  start:    {}\n  command:  {}\n  expected: {expected}\n  actual:   {actual}\n            {}",
            self.start,
            self.act,
            first_difference(&expected, &actual),
        );
        Failure {
            kind,
            actual,
            expected,
            report,
        }
    }

    pub fn well_formed(&self, expected: &str) -> Verdict {
        if self.malformed.is_empty() {
            return Ok(());
        }
        let got = render(self.editor.document(), None);
        let actual = format!("MALFORMED ({}): {got}", self.malformed.join("; "));
        Err(self.fail("malformed", expected.to_owned(), actual))
    }

    fn did_nothing(&self) -> Option<(&'static str, String)> {
        match &self.effect {
            Effect::Refused(r) => Some(("refused", format!("refused: {r}"))),
            Effect::Silent => Some(("no-effect", "applied, nothing changed".into())),
            Effect::Changed => None,
        }
    }

    pub fn expect(&self, start: &Built, expected: Option<&Built>) -> Verdict {
        let target = expected.unwrap_or(start);
        unrepresentable(target)?;
        let want_doc: Document = target.document();
        let want_sel = expected.filter(|e| e.has_tag("a")).map(|e| e.selection());
        let want = render(&want_doc, want_sel.clone());
        self.well_formed(&want)?;
        let doc_ok = shape(self.editor.document()) == shape(&want_doc);
        let sel_ok = want_sel
            .as_ref()
            .is_none_or(|s| *s == self.editor.selection());
        if doc_ok && sel_ok {
            return Ok(());
        }
        if let Some((kind, actual)) = self.did_nothing() {
            return Err(self.fail(kind, want, actual));
        }
        let shown = want_sel.as_ref().map(|_| self.editor.selection());
        let mut got = render(self.editor.document(), shown);
        if got == want {
            got = format!("{:?}", shape(self.editor.document()));
        }
        let kind = if doc_ok { "selection" } else { "document" };
        Err(self.fail(kind, want, got))
    }

    pub fn check(&self, ok: bool, what: &str, actual: impl std::fmt::Debug) -> Verdict {
        if ok {
            return Ok(());
        }
        Err(self.fail("check", what.to_owned(), format!("{actual:?}")))
    }
}

pub fn apply(start: Built, act: impl Into<Act>, expected: impl Into<Option<Built>>) -> Verdict {
    run(&start, act)?.expect(&start, expected.into().as_ref())
}

pub fn apply_selecting(
    start: Built,
    act: impl Into<Act>,
    expected: impl Into<Option<Built>>,
) -> Verdict {
    run(&start, act)?.expect_selecting(&start, expected.into().as_ref())
}

pub fn apply_refused(start: Built, act: impl Into<Act>) -> Verdict {
    let ran = run(&start, act)?;
    let expected = "refused, nothing changed".to_owned();
    ran.well_formed(&expected)?;
    match &ran.effect {
        Effect::Refused(_) => Ok(()),
        Effect::Silent => Err(ran.fail("no-effect", expected, "applied, nothing changed".into())),
        Effect::Changed => {
            let got = render(ran.editor.document(), Some(ran.editor.selection()));
            Err(ran.fail("changed", expected, got))
        }
    }
}

pub fn apply_changes(start: Built, act: impl Into<Act>) -> Verdict {
    let ran = run(&start, act)?;
    ran.well_formed("something changes")?;
    match ran.did_nothing() {
        Some((kind, actual)) => Err(ran.fail(kind, "something changes".into(), actual)),
        None => Ok(()),
    }
}

pub fn same_document(actual: &Built, expected: &Built) -> Verdict {
    unrepresentable(actual)?;
    unrepresentable(expected)?;
    let (got, want) = (actual.document(), expected.document());
    if shape(&got) == shape(&want) {
        return Ok(());
    }
    let (got, want) = (render(&got, None), render(&want, None));
    Err(Failure {
        kind: "document",
        report: format!(
            "  expected: {want}\n  actual:   {got}\n            {}",
            first_difference(&want, &got)
        ),
        actual: got,
        expected: want,
    })
}

pub fn check(ok: bool, what: &str, actual: impl std::fmt::Debug) -> Verdict {
    if ok {
        return Ok(());
    }
    Err(Failure {
        kind: "check",
        actual: format!("{actual:?}"),
        expected: what.to_owned(),
        report: format!("  expected: {what}\n  actual:   {actual:?}"),
    })
}
