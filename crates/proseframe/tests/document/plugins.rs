use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proseframe::document::testing::{Chosen, Compose};
use proseframe::document::{
    Edit, EditOptions, Error, Feature, Initial, Kit, Notice, Plugin, PluginKey, Read, Request,
};
use proseframe::engine::{
    Command, CommandArgs, CommandSpec, CommandStep, Direction, Effect, Outcome, Placed, Rejection,
    Writes,
};
use proseframe::model::{Block, Fragment, Mark, ModelError, Schema, builtin};
use proseframe::{Document, engine::Selection};

use super::{handle, paragraphs_of, profile, session, texts, type_text, undo};

struct Starred {
    composed: Rc<RefCell<Vec<String>>>,
}

impl Plugin for Starred {
    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        if let Some(range) = edit.followed().committed {
            self.composed
                .borrow_mut()
                .push(edit.read().text_of(&range)?);
        }
        edit.insert(&edit.read().end(), "*")?;
        Ok(())
    }
}

static STARRED: PluginKey<Starred> = PluginKey::new("test.starred");

fn starred(paragraphs: &[&str]) -> (Document<Chosen>, Rc<RefCell<Vec<String>>>) {
    let (doc, _clock) = handle(paragraphs);
    let composed = Rc::new(RefCell::new(Vec::new()));
    doc.add_plugin(
        &STARRED,
        Starred {
            composed: composed.clone(),
        },
    )
    .unwrap();
    (doc, composed)
}

#[test]
fn a_plugins_follow_up_write_goes_back_with_the_command_in_one_undo() {
    let (doc, _) = starred(&["ab"]);
    type_text(&doc, "x");
    assert_eq!(texts(&doc), ["abx*"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
    assert!(!doc.can(&Command::Undo).unwrap());
}

#[test]
fn composed_text_reaches_after_edit_like_typed_text_inside_the_compositions_undo() {
    let (doc, composed) = starred(&["ab"]);
    doc.edit(EditOptions::maintenance("Select"), |w| {
        w.select(Selection::caret(2))
    })
    .unwrap();
    for step in [
        Compose::Begin,
        Compose::Update {
            text: "n",
            caret: 1,
        },
        Compose::Update {
            text: "ni",
            caret: 2,
        },
        Compose::End,
    ] {
        assert!(doc.compose(step).unwrap().is_applied(), "{step:?}");
    }
    assert_eq!(*composed.borrow(), ["ni"]);
    assert_eq!(texts(&doc), ["anib*"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
}

struct Failing;

impl Plugin for Failing {
    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        edit.insert(&edit.read().end(), "!")?;
        Err(Error::Model(ModelError::Invariant("no follow-up".into())))
    }
}

static FAILING: PluginKey<Failing> = PluginKey::new("test.failing");

#[test]
fn an_error_in_a_follow_up_rolls_back_the_whole_step() {
    let (doc, _clock) = handle(&["ab"]);
    doc.add_plugin(&FAILING, Failing).unwrap();
    assert!(doc.execute(Command::InsertText("x".into())).is_err());
    assert_eq!(texts(&doc), ["ab"]);
    assert!(!doc.can(&Command::Undo).unwrap());
}

struct NoBold;

impl Plugin for NoBold {
    fn allows(&self, request: &Request<'_>, _doc: &Read<'_>) -> Result<(), Rejection> {
        match request {
            Request::Command(Command::ToggleFormat(mark)) if mark.name == "bold" => {
                Err(Rejection::Plugin("no bold here".into()))
            }
            _ => Ok(()),
        }
    }
}

static NO_BOLD: PluginKey<NoBold> = PluginKey::new("test.no-bold");

struct Rewrite {
    from: Command,
    to: Command,
}

impl Plugin for Rewrite {
    fn rewrite(&self, command: &Command, _doc: &Read<'_>) -> Option<Command> {
        (*command == self.from).then(|| self.to.clone())
    }
}

static REWRITE: PluginKey<Rewrite> = PluginKey::new("test.rewrite");

fn bold() -> Command {
    Command::ToggleFormat(Mark::flag("bold"))
}

#[test]
fn a_plugins_refusal_makes_can_false_whatever_rewrites_before_it() {
    let (doc, _clock) = handle(&["ab"]);
    assert!(doc.can(&bold()).unwrap());
    let italic = Command::ToggleFormat(Mark::flag("italic"));
    doc.add_plugin(
        &REWRITE,
        Rewrite {
            from: bold(),
            to: italic,
        },
    )
    .unwrap();
    doc.add_plugin(&NO_BOLD, NoBold).unwrap();
    assert!(!doc.can(&bold()).unwrap());
    assert_eq!(
        doc.execute(bold()).unwrap(),
        Outcome::Rejected(Rejection::Plugin("no bold here".into()))
    );
}

#[test]
fn a_rewritten_commands_can_follows_its_rewrite() {
    let (doc, _clock) = handle(&["ab"]);
    doc.add_plugin(
        &REWRITE,
        Rewrite {
            from: bold(),
            to: Command::Undo,
        },
    )
    .unwrap();
    assert!(!doc.can(&bold()).unwrap());
    assert_eq!(
        doc.execute(bold()).unwrap(),
        Outcome::Rejected(Rejection::NothingToUndo)
    );

    let open = Rc::new(Cell::new(false));
    let decides = open.clone();
    let spec = CommandSpec::new("test.stamp")
        .effect(Effect::Writes(Writes::Text))
        .decide(move |_, _| decides.get());
    doc.add_feature(Feature::new("stamp").command(spec, |_, _| Ok(CommandStep::done())))
        .unwrap();
    doc.plugin_mut(&REWRITE, |rewrite| {
        rewrite.to = Command::Custom {
            name: "test.stamp".into(),
            args: Default::default(),
        }
    })
    .unwrap();
    assert!(!doc.can(&bold()).unwrap());
    open.set(true);
    assert!(doc.can(&bold()).unwrap());
}

#[test]
fn a_change_through_plugin_mut_wakes_the_views() {
    let (doc, _clock) = handle(&["ab"]);
    doc.add_plugin(
        &REWRITE,
        Rewrite {
            from: bold(),
            to: Command::Undo,
        },
    )
    .unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _subscription = doc.observe({
        let seen = seen.clone();
        move |notice| seen.borrow_mut().push(notice.clone())
    });
    doc.plugin_mut(&REWRITE, |rewrite| rewrite.to = Command::Redo)
        .unwrap();
    assert!(matches!(seen.borrow()[..], [Notice::Plugin { .. }]));
    assert_eq!(
        doc.plugin(&REWRITE, |rewrite| rewrite.to.clone()).unwrap(),
        Some(Command::Redo)
    );
}

#[test]
fn a_joining_edit_goes_back_with_the_entry_before_it_in_one_undo() {
    let (doc, _clock) = handle(&["ab"]);
    type_text(&doc, "x");
    doc.edit(EditOptions::joining("Settle the citation"), |edit| {
        edit.execute(Command::InsertText("y".into()))
    })
    .unwrap();
    assert_eq!(texts(&doc), ["abxy"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
    assert!(!doc.can(&Command::Undo).unwrap());
}

struct TypingOnly;

impl Plugin for TypingOnly {
    fn allows(&self, request: &Request<'_>, doc: &Read<'_>) -> Result<(), Rejection> {
        let held = request
            .command()
            .is_some_and(|command| matches!(doc.effect(command), Effect::MovesOrWrites(_)));
        if held && request.would_write(doc) {
            return Err(Rejection::Plugin("typing only".into()));
        }
        Ok(())
    }
}

static TYPING_ONLY: PluginKey<TypingOnly> = PluginKey::new("test.typing-only");

#[test]
fn a_plugin_holds_a_command_to_moving_by_asking_whether_it_would_write_here() {
    let content = Fragment::build(|f| {
        f.paragraph().text("intro");
        f.block(Block::new(builtin::CODE_BLOCK)).text("let x = 1");
        f.block(Block::new(builtin::CODE_BLOCK)).text("y");
    });
    let initial = Initial::new().content(content);
    let doc = Document::create(Chosen, profile(Schema::builtin()), session().0, initial).unwrap();
    doc.add_plugin(&TYPING_ONLY, TypingOnly).unwrap();
    let down = Command::CodeBlockArrow {
        direction: Direction::Forward,
    };
    let at = |pos: usize| {
        doc.edit(EditOptions::maintenance("Put the caret"), |w| {
            w.select(Selection::caret(pos))
        })
        .unwrap();
    };

    at(16);
    assert!(doc.can(&down).unwrap());
    at(18);
    assert!(!doc.can(&down).unwrap());
    assert_eq!(
        doc.execute(down).unwrap(),
        Outcome::Rejected(Rejection::Plugin("typing only".into()))
    );
    assert_eq!(texts(&doc), ["intro", "let x = 1", "y"]);
    type_text(&doc, "z");
    assert_eq!(texts(&doc), ["intro", "let x = 1", "yz"]);
}

struct Closing;

impl Plugin for Closing {
    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        if edit.followed().ran == Some(&Command::InsertText("(".into())) {
            edit.execute(Command::InsertText(")".into()))?;
        }
        Ok(())
    }
}

static CLOSING: PluginKey<Closing> = PluginKey::new("test.closing");

#[test]
fn a_command_run_by_an_edit_a_follow_up_or_a_features_command_goes_back_with_it_in_one_undo() {
    let (doc, _clock) = handle(&["ab"]);
    doc.add_plugin(&CLOSING, Closing).unwrap();
    type_text(&doc, "(");
    assert_eq!(texts(&doc), ["ab()"]);
    doc.edit(EditOptions::undoable("Open a note"), |edit| {
        edit.execute(Placed::MoveTo {
            place: edit.read().start(),
            extend: false,
        })?;
        edit.execute(Command::InsertText("(".into()))
    })
    .unwrap();
    assert_eq!(texts(&doc), ["()ab()"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab()"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);

    let close = CommandSpec::new("test.close").effect(Effect::Writes(Writes::Text));
    let closing = Feature::new("closing").command(close, |edit, _| {
        edit.execute(Command::InsertText(")".into()))?;
        Ok(CommandStep::done())
    });
    let profile = Kit::rich_text().with(closing).unwrap().profile("notes");
    let initial = Initial::new().content(paragraphs_of(&["ab"]));
    let doc = Document::create(Chosen, profile, session().0, initial).unwrap();
    let custom = Command::Custom {
        name: "test.close".into(),
        args: CommandArgs::new(),
    };
    assert!(doc.execute(custom).unwrap().is_applied());
    assert_eq!(texts(&doc), ["ab)"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ab"]);
    assert!(!doc.can(&Command::Undo).unwrap());
}

struct CiteCodec;

impl proseframe::engine::InstanceCodec for CiteCodec {
    fn to_html(
        &self,
        atom: &proseframe::model::FragmentAtom,
    ) -> Option<proseframe::engine::AtomElement> {
        Some(proseframe::engine::AtomElement::new("cite").text(atom.fallback_text()))
    }
}

struct Signed;

impl Plugin for Signed {
    fn on_copy(&mut self, payload: &mut proseframe::engine::ClipboardPayload, doc: &Read<'_>) {
        let Some(fragment) = payload.fragment.as_mut() else {
            return;
        };
        if let Some(block) = fragment.blocks.last_mut() {
            block.runs.push(proseframe::model::FragmentRun::new(
                " signed",
                std::collections::BTreeSet::new(),
            ));
        }
        let schema = doc.schema();
        payload.html = Some(proseframe::engine::html::to_html_fragment(
            fragment,
            schema,
            doc.atom_codecs(),
        ));
        payload.text = fragment.plain_text_with(schema, doc.atom_codecs());
    }
}

static SIGNED: PluginKey<Signed> = PluginKey::new("test.signed");

#[test]
fn a_plugin_that_rewrites_a_copy_writes_its_atoms_in_the_codecs_the_features_registered() {
    let citing = Feature::new("citing")
        .mark(
            proseframe::model::MarkSpec::atom("cite"),
            proseframe::document::Look::plain(),
        )
        .codec("cite", CiteCodec)
        .plugin(&SIGNED, || Signed);
    let profile = Kit::rich_text().with(citing).unwrap().profile("notes");
    let initial = Initial::new().content(paragraphs_of(&["ab"]));
    let doc = Document::create(Chosen, profile, session().0, initial).unwrap();
    doc.edit(EditOptions::undoable("Cite"), |edit| {
        let at = edit.read().end();
        edit.insert_atom(
            &at,
            "cite",
            &proseframe::model::Payload::new().with("text", "Small 2004"),
        )?;
        Ok::<_, Error>(())
    })
    .unwrap();
    assert!(doc.execute(Command::SelectAll).unwrap().is_applied());
    let copied = doc.execute(Command::Copy).unwrap();
    let clipboard = copied.clipboard().unwrap();
    let html = clipboard.html.as_deref().unwrap();
    assert!(html.contains("<cite>Small 2004</cite>"), "{html}");
    assert!(html.contains("signed"), "{html}");
    assert!(clipboard.text.ends_with(" signed"), "{}", clipboard.text);
}

struct Noted;

impl Plugin for Noted {
    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        let typed = ["fog", "fo", "f"].iter().find_map(|t| edit.read().find(t));
        match typed {
            Some(words) => edit.save_range("note", &words),
            None => Ok(()),
        }
    }
}

static NOTED: PluginKey<Noted> = PluginKey::new("test.noted");

#[test]
fn undo_puts_a_range_saved_again_by_a_follow_up_back_on_the_words_typing_replaced() {
    let selections = [
        "the bell rang over",
        "the bell rang",
        "bell rang over",
        "bell",
    ];
    let typings: [&[&str]; 2] = [&["fog"], &["f", "o", "g"]];
    for (replaced, typed) in selections.iter().flat_map(|s| typings.map(|t| (*s, t))) {
        let (doc, _clock) = handle(&["It started slowly, then the bell rang over the water."]);
        doc.add_plugin(&NOTED, Noted).unwrap();
        let saved = || {
            doc.read(|r| {
                r.saved_range("note")
                    .map(|words| r.text_of(&words).unwrap())
            })
            .unwrap()
        };
        doc.edit(EditOptions::maintenance("Note"), |w| {
            let words = w.read().find("bell rang").unwrap();
            w.save_range("note", &words)?;
            let gone = w.read().find(replaced).unwrap();
            let start = w.read().position_of(gone.start())?;
            w.select(Selection::new(start, start + replaced.len()))
        })
        .unwrap();
        for letters in typed {
            type_text(&doc, letters);
        }
        assert_eq!(saved().as_deref(), Some("fog"), "{replaced:?} {typed:?}");
        for round in 0..3 {
            let case = format!("{replaced:?} {typed:?}, round {round}");
            assert!(undo(&doc), "{case}");
            assert_eq!(saved().as_deref(), Some("bell rang"), "{case}: undone");
            assert!(doc.execute(Command::Redo).unwrap().is_applied(), "{case}");
            assert_eq!(saved().as_deref(), Some("fog"), "{case}: redone");
        }
    }
}
