use std::rc::Rc;

use proseframe::engine::drawn::{
    DrawnEdit, DrawnRun, DrawnSpan, DrawnText, Materialized, Materializing, TextEnd,
};
use proseframe::engine::{ClipboardPayload, Command};
use proseframe::model::{Contents, Mark, Range, testing};
use proseframe::view::test_host::TestHost;

const ENTRY: &str = "Desmond. Evicted. Crown.";
const SEE: &str = "See ";
const AT: usize = 5;

fn italic() -> Mark {
    Mark::flag("italic")
}

struct Entry;

impl DrawnText for Entry {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        if doc.block_text(0).unwrap_or_default() == SEE {
            vec![
                DrawnRun::new(AT, ENTRY)
                    .with_spans([DrawnSpan::new(9, []), DrawnSpan::new(8, [italic()])]),
            ]
        } else {
            Vec::new()
        }
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        _edit: &DrawnEdit,
    ) -> proseframe::model::Result<Materialized> {
        doc.store(run)
    }
}

fn host() -> TestHost {
    let mut doc = testing::fresh();
    doc.set_history_enabled(false);
    doc.insert(1, SEE).unwrap();
    doc.take_changes();
    doc.set_history_enabled(true);
    let mut host = TestHost::new(doc);
    host.size = (600.0 + 2.0 * TestHost::typography().padding, 400.0);
    host.editor.set_drawn_text("entry", Rc::new(Entry));
    host.prepare();
    host
}

fn styled(host: &mut TestHost) -> Vec<(String, bool)> {
    host.prepare();
    let layout = host.layout.block_layout(0).unwrap().clone();
    let mut byte = 0;
    let mut out = Vec::new();
    for run in &layout.runs {
        out.push((layout.text[byte..byte + run.len].to_owned(), run.italic));
        byte += run.len;
    }
    out
}

#[test]
fn a_runs_spans_are_laid_out_in_their_marks() {
    let mut host = host();
    assert_eq!(
        styled(&mut host),
        vec![
            (SEE.to_owned(), false),
            ("Desmond. ".to_owned(), false),
            ("Evicted.".to_owned(), true),
            (" Crown.".to_owned(), false),
        ]
    );
}

#[test]
fn a_stored_run_keeps_each_spans_marks() {
    let mut host = host();
    host.editor
        .execute(Command::MoveToEnd {
            end: TextEnd::new(AT, ENTRY.chars().count()),
            extend: false,
        })
        .unwrap();
    host.editor
        .execute(Command::InsertText("!".into()))
        .unwrap();
    let doc = host.editor.document();
    assert_eq!(doc.block_text(0).unwrap(), format!("{SEE}{ENTRY}!"));
    let italic_at: Vec<bool> = (0..ENTRY.chars().count())
        .map(|i| doc.marks_at(AT + i).contains(&italic()))
        .collect();
    let want: Vec<bool> = (0..ENTRY.chars().count())
        .map(|i| (9..17).contains(&i))
        .collect();
    assert_eq!(italic_at, want);
    host.editor.execute(Command::Undo).unwrap();
    assert_eq!(host.editor.document().block_text(0).unwrap(), SEE);
    assert_eq!(host.editor.drawn().runs().len(), 1);
}

#[test]
fn a_copy_writes_each_span_in_its_marks_and_a_cut_run_keeps_them() {
    let mut host = host();
    host.select(1, 1);
    host.editor
        .execute(Command::MoveToEnd {
            end: TextEnd::new(AT, ENTRY.chars().count()),
            extend: true,
        })
        .unwrap();
    let copy = |host: &mut TestHost| -> ClipboardPayload {
        let outcome = host.editor.execute(Command::Copy).unwrap();
        outcome.clipboard().cloned().expect("a copy")
    };
    let payload = copy(&mut host);
    assert_eq!(payload.text, format!("{SEE}{ENTRY}"));
    let html = payload.html.clone().unwrap();
    assert!(html.contains("<em"), "{html}");
    assert!(
        html.contains("Evicted.</span></em>") || html.contains("Evicted.</em>"),
        "{html}"
    );
    assert!(
        !html.contains("<em>Desmond") && !html.contains("Crown.</em>"),
        "{html}"
    );

    let run = host.editor.drawn().runs()[0].clone();
    let cut = run.cut(12, run.len());
    assert_eq!(cut.text, "cted. Crown.");
    assert_eq!(
        cut.mark_pieces()
            .iter()
            .map(|(r, m)| (r.clone(), m.contains(&italic())))
            .collect::<Vec<_>>(),
        vec![(0..5, true), (5..12, false)]
    );
    let _ = Range::new(AT, AT);
}
