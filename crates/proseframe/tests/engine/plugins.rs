use crate::engine::common;
use crate::engine::common::editors::{editor_for, type_str};
use crate::engine::model_common::failing;

use common::render::Render;
use failing::{FailingStore, Switch};

use proseframe::document::{Edit, Error, Plugin, PluginKey, Read, Request};
use proseframe::engine::input_rules::{InputRule, Replacement};
use proseframe::engine::plugin::PluginError;
use proseframe::engine::{
    Case, ClipboardPayload, Command, CommandArgs, CommandStep, Editor, Keystroke, Outcome,
    Platform, Rejection, RolledBack, Selection, SurfaceConfig, to_html,
};
use proseframe::model::{Block, BlockSpec, Document, Mark, ModelError, Schema, builtin, testing};

const HIGHLIGHT: &str = "highlight";

const CALLOUT: &str = "callout";

const ORIGIN: &str = "origin";

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema.add_block(BlockSpec::text(CALLOUT)).unwrap();
    schema
}

fn editor() -> Editor {
    let mut editor = editor_for(schema());
    register(&mut editor);
    editor
        .install(&HIGHLIGHTER, Highlighter::default())
        .expect("a fresh editor has no highlighter");
    editor
}

fn register(editor: &mut Editor) {
    editor
        .register_command("highlight", |ed, args| {
            let mark = Mark::flag(args.str("mark").unwrap_or(HIGHLIGHT));
            let range = ed.range();
            if range.is_empty() {
                return Ok(CommandStep::rejected(Rejection::NothingSelected));
            }
            ed.document_mut().set_mark(range, &mark, true)?;
            Ok(CommandStep::scroll())
        })
        .expect("a fresh editor has no highlight command");
    editor
        .input_rules_mut()
        .add(InputRule::block_prefix("callout", "!", Block::new(CALLOUT)))
        .add(InputRule::text("interrobang", |typed| {
            typed
                .before
                .ends_with("?!")
                .then(|| Replacement::new(2, "\u{203D}"))
        }));
    let keymap = &mut editor.config_mut().keymap;
    keymap.push_layer(Highlighter::LAYER);
    keymap.bind_str("mod-shift-h", highlight());
    keymap.bind_str("mod-e", highlight());
    keymap.unbind_str("mod-\\");
}

fn pause(ed: &mut Editor) {
    let now = ed.time_ms();
    ed.set_time_ms(now + 1_000);
}

#[derive(Default)]
struct Highlighter {
    seen: Vec<String>,
    rewritten: Vec<String>,
}

impl Highlighter {
    const LAYER: &'static str = "highlighter";
}

static HIGHLIGHTER: PluginKey<Highlighter> = PluginKey::new("highlighter");

impl Plugin for Highlighter {
    fn allows(&self, request: &Request<'_>, doc: &Read<'_>) -> Result<(), Rejection> {
        let in_callout = doc
            .block_at(doc.selection().head().saturating_sub(1))
            .block
            .type_name
            == CALLOUT;
        match request.command() {
            Some(Command::SplitBlock) if in_callout => {
                Err(Rejection::Plugin("a callout is one block".into()))
            }
            _ => Ok(()),
        }
    }

    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        let followed = edit.followed();
        if let (Some(requested), Some(ran)) = (
            followed.request.and_then(|r| r.command().cloned()),
            followed.ran,
        ) && requested != *ran
        {
            self.rewritten.push(format!("{requested:?} -> {ran:?}"));
        }
        Ok(())
    }

    fn finished(&mut self, request: &Request<'_>, _outcome: &Outcome, _doc: &Read<'_>) {
        if let Some(command) = request.command() {
            self.seen.push(format!("{command:?}"));
        }
    }

    fn on_copy(&mut self, payload: &mut ClipboardPayload, doc: &Read<'_>) {
        let Some(fragment) = payload.fragment.as_mut() else {
            return;
        };
        let mut stamped = false;
        for block in fragment.blocks.iter_mut() {
            if block.block.type_name == CALLOUT {
                block.block = block.block.clone().with_attr(ORIGIN, "highlighter");
                stamped = true;
            }
        }
        if stamped {
            payload.html = Some(to_html(&fragment.blocks, doc.schema()));
        }
    }

    fn on_paste(&mut self, payload: &mut ClipboardPayload, _doc: &Read<'_>) {
        let Some(fragment) = payload.fragment.as_mut() else {
            return;
        };
        for block in fragment.blocks.iter_mut() {
            block.block.attrs.remove(ORIGIN);
        }
    }
}

fn seen(ed: &Editor) -> &[String] {
    &ed.plugin(&HIGHLIGHTER).unwrap().seen
}

fn forget_seen(ed: &mut Editor) {
    ed.plugin_mut(&HIGHLIGHTER).unwrap().seen.clear();
}

struct BreakInstead;

impl Plugin for BreakInstead {
    fn rewrite(&self, command: &Command, _doc: &Read<'_>) -> Option<Command> {
        match command {
            Command::SplitBlock => Some(Command::InsertLineBreak),
            _ => None,
        }
    }
}

static BREAK_INSTEAD: PluginKey<BreakInstead> = PluginKey::new("break-instead");

fn in_callout(text: &str) -> Editor {
    let mut ed = editor();
    ed.execute(Command::InsertText(text.into())).unwrap();
    ed.execute(Command::SetBlockType(Block::new(CALLOUT)))
        .unwrap();
    ed
}

fn highlight() -> Command {
    Command::Custom {
        name: "highlight".into(),
        args: CommandArgs::new(),
    }
}

#[test]
fn a_custom_command_is_one_undo_entry_with_the_built_ins_treatment() {
    let mut ed = editor();
    ed.execute(Command::InsertText("hello there".into()))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let outcome = ed.execute(highlight()).unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
    assert!(outcome.document_changed(), "the mark reached the document");
    let applied = match &outcome {
        proseframe::engine::Outcome::Applied(a) => a,
        other => panic!("{other:?}"),
    };
    assert_eq!(applied.scroll_to, Some(ed.selection().head()));
    assert!(ed.render().contains("{highlight=true}"), "{}", ed.render());

    ed.execute(Command::Undo).unwrap();
    assert!(!ed.render().contains("highlight"), "{}", ed.render());
}

#[test]
fn a_custom_command_may_reject_and_change_nothing() {
    let mut ed = editor();
    ed.execute(Command::InsertText("hello".into())).unwrap();
    let before = ed.render();
    let outcome = ed.execute(highlight()).unwrap();
    assert_eq!(outcome.rejection(), Some(&Rejection::NothingSelected));
    assert_eq!(ed.render(), before);
}

#[test]
fn an_unregistered_name_is_a_rejection_not_an_error() {
    let mut ed = editor();
    let outcome = ed
        .execute(Command::Custom {
            name: "nope".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert_eq!(
        outcome.rejection(),
        Some(&Rejection::UnknownCommand("nope".into()))
    );
}

#[test]
fn a_failing_handler_rolls_its_whole_group_back() {
    let mut ed = editor();
    ed.register_command("half-done", |ed, _| {
        let pos = ed.selection().head();
        ed.document_mut().insert(pos, "abc")?;
        ed.document_mut().insert(usize::MAX, "x")?;
        Ok(CommandStep::done())
    })
    .unwrap();
    ed.execute(Command::InsertText("keep".into())).unwrap();
    let before = ed.render();
    let err = ed.execute(Command::Custom {
        name: "half-done".into(),
        args: CommandArgs::new(),
    });
    assert!(err.is_err(), "{err:?}");
    assert_eq!(ed.render(), before);
}

#[test]
fn a_handler_that_leaves_its_own_group_open_leaves_no_group_open() {
    let mut ed = editor();
    type_str(&mut ed, "hello");
    pause(&mut ed);
    for (name, refuse) in [("refuse-in-group", true), ("finish-in-group", false)] {
        ed.register_command(name, move |ed, _| {
            ed.document_mut().begin_undo_group();
            ed.document_mut().insert(1, "a")?;
            Ok(if refuse {
                CommandStep::Rejected(Rejection::NotThisHandler)
            } else {
                CommandStep::done()
            })
        })
        .unwrap();
    }
    let out = ed.execute(custom("refuse-in-group")).unwrap();
    assert!(!out.is_applied());
    assert_eq!(ed.document().undo_group_depth(), 0);
    assert_eq!(ed.document().block_text(0).unwrap(), "hello");

    assert!(ed.execute(custom("finish-in-group")).unwrap().is_applied());
    assert_eq!(ed.document().undo_group_depth(), 0);
    assert_eq!(ed.document().block_text(0).unwrap(), "ahello");
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert_eq!(ed.document().block_text(0).unwrap(), "hello");
}

fn on_a_failing_store() -> (Editor, Switch) {
    let (store, switch) = FailingStore::new(testing::fresh_store());
    let doc = Document::with_store(Box::new(store), Schema::builtin()).unwrap();
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text());
    type_str(&mut ed, "hello");
    (ed, switch)
}

fn custom(name: &str) -> Command {
    Command::Custom {
        name: name.into(),
        args: CommandArgs::new(),
    }
}

#[test]
fn a_refused_command_whose_rollback_fails_once_leaves_no_group_open() {
    let (mut ed, switch) = on_a_failing_store();
    ed.register_command("bold-then-refuse", |ed, _| {
        ed.document_mut()
            .set_mark(1..3, &Mark::flag(builtin::BOLD), true)?;
        Ok(CommandStep::Rejected(Rejection::NotThisHandler))
    })
    .unwrap();
    let before = ed.render();
    switch.fail_mark_after(1);
    let out = ed.execute(custom("bold-then-refuse"));
    assert!(out.is_err(), "{out:?}");
    assert!(!ed.document().in_undo_group());
    assert_eq!(ed.render(), before, "the engine's level took it all back");
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert_eq!(ed.document().block_text(0).unwrap(), "");
}

#[test]
#[ignore = "run in a child process by execute_returns_when_the_rollback_keeps_failing"]
fn execute_returns_when_the_rollback_keeps_failing_body() {
    let (mut ed, switch) = on_a_failing_store();
    let down = switch.clone();
    ed.register_command("bold-then-fail", move |ed, _| {
        ed.document_mut()
            .set_mark(1..3, &Mark::flag(builtin::BOLD), true)?;
        down.refuse_marks(true);
        Err(ModelError::Invariant("the handler failed".into()))
    })
    .unwrap();
    let out = ed.execute(custom("bold-then-fail"));
    assert!(matches!(out, Err(ModelError::Store(_))), "{out:?}");
    assert!(!ed.document().in_undo_group());
    switch.refuse_marks(false);
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert!(ed.document().marks_at(1).is_empty(), "the bold is gone");
    assert_eq!(ed.document().block_text(0).unwrap(), "hello");
}

#[test]
fn execute_returns_when_the_rollback_keeps_failing() {
    common::isolated::run_ignored_test(
        module_path!(),
        "execute_returns_when_the_rollback_keeps_failing_body",
    )
    .unwrap();
}

#[test]
fn a_handler_may_execute_built_in_commands_and_their_changes_are_reported() {
    let mut ed = editor();
    ed.register_command("shout", |ed, _| {
        let start = ed.selection().head();
        ed.execute(Command::InsertText("hi".into()))?;
        let end = ed.selection().head();
        ed.set_selection(Selection::new(start, end))?;
        ed.execute(Command::TransformCase(Case::Upper))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::InsertText("a ".into())).unwrap();
    pause(&mut ed);
    let outcome = ed
        .execute(Command::Custom {
            name: "shout".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert!(outcome.changes().len() >= 2, "{:?}", outcome.changes());
    assert_eq!(ed.render(), "a ⟨HI⟩");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "a |");
}

#[test]
fn arguments_reach_the_handler() {
    let mut ed = editor();
    ed.execute(Command::InsertText("word".into())).unwrap();
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::Custom {
        name: "highlight".into(),
        args: CommandArgs::new().with("mark", "flagged"),
    })
    .unwrap();
    assert!(ed.render().contains("{flagged=true}"), "{}", ed.render());
}

#[test]
fn a_custom_command_can_be_bound_to_a_key() {
    let mut ed = editor();
    ed.execute(Command::InsertText("bound".into())).unwrap();
    ed.execute(Command::SelectAll).unwrap();
    ed.handle_key(&Keystroke::parse_for("mod-shift-h", Platform::Mac).unwrap())
        .unwrap();
    assert!(ed.render().contains("{highlight=true}"), "{}", ed.render());
}

#[test]
fn an_interceptor_refuses_enter_inside_a_custom_block() {
    let mut ed = in_callout("note this");
    let outcome = ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(
        outcome.rejection(),
        Some(&Rejection::Plugin("a callout is one block".into()))
    );
    assert_eq!(ed.document().blocks().count(), 1);
    let mut ed = editor();
    ed.execute(Command::InsertText("plain".into())).unwrap();
    assert!(ed.execute(Command::SplitBlock).unwrap().is_applied());
    assert_eq!(ed.document().blocks().count(), 2);
}

#[test]
fn a_command_a_plugin_refused_still_reaches_the_finished_hook() {
    let mut ed = in_callout("note");
    forget_seen(&mut ed);
    let outcome = ed.execute(Command::SplitBlock).unwrap();
    assert!(outcome.rejection().is_some(), "{outcome:?}");
    ed.execute(Command::SelectAll).unwrap();
    assert_eq!(seen(&ed), ["SplitBlock", "SelectAll"]);
}

#[test]
fn a_command_the_engine_refused_does_reach_the_finished_hook() {
    let mut ed = editor();
    ed.execute(Command::InsertText("top level".into())).unwrap();
    forget_seen(&mut ed);
    let outcome = ed.execute(Command::Lift).unwrap();
    assert!(outcome.rejection().is_some(), "{outcome:?}");
    assert_eq!(seen(&ed), ["Lift"]);
}

#[test]
fn a_refusal_wins_over_a_rewrite_and_a_follow_up_sees_both_what_was_asked_and_what_ran() {
    let mut ed = in_callout("note");
    ed.install(&BREAK_INSTEAD, BreakInstead).unwrap();
    assert!(
        ed.execute(Command::SplitBlock)
            .unwrap()
            .rejection()
            .is_some()
    );
    assert!(!ed.document().text().contains('\n'));

    let mut ed = editor();
    ed.install(&BREAK_INSTEAD, BreakInstead).unwrap();
    ed.execute(Command::InsertText("plain".into())).unwrap();
    assert!(ed.execute(Command::SplitBlock).unwrap().is_applied());
    assert_eq!(ed.document().blocks().count(), 1);
    assert_eq!(
        ed.plugin(&HIGHLIGHTER).unwrap().rewritten,
        ["SplitBlock -> InsertLineBreak"],
        "the follow-up is told both what was asked for and what ran"
    );
}

#[test]
fn hooks_are_skipped_for_a_command_a_handler_executes() {
    let mut ed = in_callout("note");
    ed.register_command("split-anyway", |ed, _| {
        ed.execute(Command::SplitBlock)?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    let outcome = ed
        .execute(Command::Custom {
            name: "split-anyway".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(ed.document().blocks().count(), 2);
    assert_eq!(seen(&ed).len(), 3, "{:?}", seen(&ed));
}

#[test]
fn the_built_in_table_is_a_registration_set() {
    let ed = editor();
    let names = ed.input_rules().names();
    assert_eq!(names[0], "strike");
    assert!(names.contains(&"bold-star"), "{names:?}");
    assert!(names.contains(&"horizontal-rule"), "{names:?}");
    assert!(!names.contains(&"en-dash"), "{names:?}");
    assert_eq!(names[names.len() - 2], "callout");
    assert_eq!(names[names.len() - 1], "interrobang");
}

#[test]
fn the_typography_rules_are_a_registration_set_of_their_own() {
    let mut ed = editor();
    type_str(&mut ed, "a--b");
    assert_eq!(ed.render(), "a--b|");

    let mut ed = editor();
    ed.input_rules_mut().add_typography();
    type_str(&mut ed, "a--b");
    assert_eq!(ed.render(), "a\u{2013}b|");
    assert!(ed.input_rules_mut().remove("en-dash").is_some());
    let mut ed = editor();
    ed.input_rules_mut().add_typography();
    ed.input_rules_mut().remove("en-dash");
    type_str(&mut ed, "a--b");
    assert_eq!(ed.render(), "a--b|");
    let mut ed = editor();
    ed.input_rules_mut().add_typography();
    ed.input_rules_mut().remove("en-dash");
    type_str(&mut ed, "a---b");
    assert_eq!(ed.render(), "a\u{2014}b|");
}

#[test]
fn a_registered_rule_groups_as_the_built_ins_do_and_the_next_backspace_takes_it_back() {
    let mut ed = editor();
    type_str(&mut ed, "! ");
    assert_eq!(ed.render(), "[callout] |");
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(ed.render(), "! |");

    let mut ed = editor();
    type_str(&mut ed, "! ");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "|");
    let mut ed = editor();
    type_str(&mut ed, "!");
    pause(&mut ed);
    type_str(&mut ed, " ");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "!|");
}

#[test]
fn a_registered_text_rule_replaces_as_it_is_typed() {
    let mut ed = editor();
    type_str(&mut ed, "what?!");
    assert_eq!(ed.render(), "what\u{203D}|");
}

#[test]
fn registered_rules_obey_the_surfaces_switch_and_the_block_specs() {
    let schema = schema();
    let config = SurfaceConfig::rich_text_for(Platform::Mac)
        .blocks(SurfaceConfig::every_block_of(&schema))
        .input_rules(false);
    let mut ed = Editor::with_document(testing::fresh_with_schema(schema), config);
    register(&mut ed);
    type_str(&mut ed, "! note");
    assert_eq!(ed.render(), "! note|");

    let mut ed = editor();
    ed.execute(Command::SetBlockType(Block::new(
        proseframe::model::builtin::CODE_BLOCK,
    )))
    .unwrap();
    type_str(&mut ed, "! what?!");
    assert_eq!(ed.render(), "``` ! what?!|");
}

fn copy_all(ed: &mut Editor) -> ClipboardPayload {
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .expect("a payload")
}

#[test]
fn a_copy_transformer_stamps_the_fragment_and_the_html() {
    let mut ed = in_callout("cited");
    let payload = copy_all(&mut ed);
    let fragment = payload.fragment.as_ref().expect("a fragment");
    assert_eq!(
        fragment.blocks[0].block.str_attr(ORIGIN),
        Some("highlighter")
    );
    assert!(
        payload
            .html
            .as_deref()
            .unwrap()
            .contains("data-attr-origin"),
        "{:?}",
        payload.html
    );
    assert!(
        ed.copy_selection().unwrap().fragment.unwrap().blocks[0]
            .block
            .str_attr(ORIGIN)
            .is_none()
    );
}

#[test]
fn a_paste_transformer_strips_what_copy_added() {
    let mut source = in_callout("cited");
    let payload = copy_all(&mut source);
    let mut target = editor();
    target.execute(Command::Paste(payload)).unwrap();
    let blocks: Vec<Block> = target.document().blocks().map(|b| b.block).collect();
    assert!(
        blocks.iter().all(|b| b.str_attr(ORIGIN).is_none()),
        "{blocks:?}"
    );
    assert_eq!(target.render(), "[callout] cited|");
}

#[test]
fn without_the_paste_hook_the_stamp_the_schema_never_declared_is_dropped() {
    let mut source = in_callout("cited");
    let payload = copy_all(&mut source);
    let mut target = editor();
    target.uninstall(&HIGHLIGHTER).expect("the plugin");
    target.execute(Command::Paste(payload)).unwrap();
    let blocks: Vec<Block> = target.document().blocks().map(|b| b.block).collect();
    assert!(
        blocks.iter().all(|b| b.str_attr(ORIGIN).is_none()),
        "{blocks:?}"
    );
    assert_eq!(target.render(), "[callout] cited|");
}

#[test]
fn a_paste_hook_may_override_the_preference_order() {
    struct HtmlWins;
    impl Plugin for HtmlWins {
        fn on_paste(&mut self, payload: &mut ClipboardPayload, doc: &Read<'_>) {
            let (Some(fragment), Some(html)) = (payload.fragment.as_mut(), payload.html.as_deref())
            else {
                return;
            };
            let blocks = proseframe::engine::from_html(html, doc.schema()).blocks;
            if !blocks.is_empty() {
                fragment.blocks = blocks;
            }
        }
    }
    static HTML_WINS: PluginKey<HtmlWins> = PluginKey::new("html-wins");

    let mut source = editor();
    source
        .execute(Command::InsertText("from the fragment".into()))
        .unwrap();
    let mut payload = copy_all(&mut source);
    payload.html = Some("<p><strong>from the html</strong></p>".into());

    let mut plain = editor();
    plain.execute(Command::Paste(payload.clone())).unwrap();
    assert_eq!(plain.render(), "from the fragment|");

    let mut overridden = editor();
    overridden.install(&HTML_WINS, HtmlWins).unwrap();
    overridden.execute(Command::Paste(payload)).unwrap();
    assert_eq!(overridden.render(), "**from the html**|");
}

fn key(ed: &mut Editor, keystroke: &str) -> proseframe::engine::Outcome {
    ed.handle_key(&Keystroke::parse_for(keystroke, Platform::Mac).unwrap())
        .unwrap()
}

#[test]
fn a_layer_rebinds_a_default_and_popping_it_puts_the_default_back() {
    let mut ed = editor();
    assert_eq!(
        ed.config().keymap.layer_names(),
        vec!["defaults", "highlighter"]
    );
    ed.execute(Command::InsertText("layered".into())).unwrap();
    ed.execute(Command::SelectAll).unwrap();

    key(&mut ed, "mod-b");
    assert!(ed.render().contains("**"), "{}", ed.render());

    key(&mut ed, "mod-e");
    assert!(ed.render().contains("{highlight=true}"), "{}", ed.render());
    assert!(!ed.render().contains('`'), "{}", ed.render());

    let cleared = key(&mut ed, "mod-\\");
    assert!(
        matches!(cleared.rejection(), Some(Rejection::Unbound(_))),
        "{cleared:?}"
    );

    ed.config_mut().keymap.pop_layer();
    assert_eq!(ed.config().keymap.layer_names(), vec!["defaults"]);
    key(&mut ed, "mod-e");
    assert!(ed.render().contains('`'), "{}", ed.render());
    assert!(key(&mut ed, "mod-\\").is_applied());
}

#[test]
fn a_nested_rejection_rolls_back_only_itself() {
    let mut ed = editor();
    ed.register_command("refuse", |_ed, _| {
        Ok(CommandStep::rejected(Rejection::NothingSelected))
    })
    .unwrap();
    ed.register_command("three-parts", |ed, _| {
        ed.execute(Command::InsertText("first ".into()))?;
        let refused = ed.execute(Command::Custom {
            name: "refuse".into(),
            args: CommandArgs::new(),
        })?;
        assert!(refused.rejection().is_some());
        ed.execute(Command::InsertText("second".into()))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::InsertText("x ".into())).unwrap();
    pause(&mut ed);
    let outcome = ed
        .execute(Command::Custom {
            name: "three-parts".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(ed.render(), "x first second|");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "x |");
}

#[test]
fn a_nested_error_rolls_back_only_itself() {
    let mut ed = editor();
    ed.register_command("boom", |ed, _| {
        ed.document_mut().insert(usize::MAX, "x")?;
        Ok(CommandStep::done())
    })
    .unwrap();
    ed.register_command("survives", |ed, _| {
        ed.execute(Command::InsertText("first ".into()))?;
        let _ = ed.execute(Command::Custom {
            name: "boom".into(),
            args: CommandArgs::new(),
        });
        ed.execute(Command::InsertText("second".into()))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::InsertText("x ".into())).unwrap();
    pause(&mut ed);
    ed.execute(Command::Custom {
        name: "survives".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    assert_eq!(ed.render(), "x first second|");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "x |");
}

#[test]
fn a_built_in_failing_inside_a_group_rolls_back_only_its_own_group() {
    let mut ed = editor();
    ed.register_command("grouped-failure", |ed, _| {
        ed.execute(Command::InsertText("first ".into()))?;
        let start = ed.selection().head();
        let failed: proseframe::model::Result<()> = ed.grouped(|ed| {
            ed.document_mut().insert(start, "half")?;
            ed.document_mut().insert(usize::MAX, "x")?;
            Ok(())
        });
        assert!(failed.is_err());
        ed.execute(Command::InsertText("second".into()))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::InsertText("x ".into())).unwrap();
    ed.execute(Command::Custom {
        name: "grouped-failure".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    assert_eq!(ed.render(), "x first second|");
}
#[test]
fn a_custom_command_groups_with_the_typing_it_touches_by_time() {
    let mut ed = editor();
    ed.register_command("insert-d", |ed, _| {
        ed.execute(Command::InsertText("d".into()))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    type_str(&mut ed, "ab");
    ed.execute(Command::Custom {
        name: "insert-d".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    type_str(&mut ed, "e");
    assert_eq!(ed.render(), "abde|");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "|", "one step: every change touched the last");

    let mut ed = editor();
    ed.register_command("insert-d", |ed, _| {
        ed.execute(Command::InsertText("d".into()))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    type_str(&mut ed, "ab");
    pause(&mut ed);
    ed.execute(Command::Custom {
        name: "insert-d".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    pause(&mut ed);
    type_str(&mut ed, "e");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "abd|", "the typing goes on its own");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "ab|", "then the command");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "|");
}

#[test]
fn a_nested_refusal_with_no_other_work_leaves_no_undo_entry() {
    let mut ed = editor();
    ed.register_command("insert-then-refuse", |ed, _| {
        let at = ed.selection().head();
        ed.document_mut().insert(at, "d")?;
        Ok(CommandStep::rejected(Rejection::NothingSelected))
    })
    .unwrap();
    ed.register_command("only-the-nested-one", |ed, _| {
        let refused = ed.execute(Command::Custom {
            name: "insert-then-refuse".into(),
            args: CommandArgs::new(),
        })?;
        assert!(refused.rejection().is_some(), "{refused:?}");
        Ok(CommandStep::scroll())
    })
    .unwrap();
    type_str(&mut ed, "ab");
    let depth = ed.document().undo_depth();

    let outcome = ed
        .execute(Command::Custom {
            name: "only-the-nested-one".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(ed.render(), "ab|");
    assert_eq!(
        ed.document().undo_depth(),
        depth,
        "the emptied group left no entry behind"
    );

    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "|");
}

#[test]
fn a_nested_rejection_keeps_the_change_records_before_it() {
    let mut ed = editor();
    ed.register_command("insert-then-refuse", |ed, _| {
        ed.execute(Command::InsertText("abc".into()))?;
        let refused = ed.execute(Command::Lift)?;
        assert!(refused.rejection().is_some(), "{refused:?}");
        Ok(CommandStep::scroll())
    })
    .unwrap();
    let outcome = ed
        .execute(Command::Custom {
            name: "insert-then-refuse".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert!(
        !outcome.changes().is_empty(),
        "the view must still be told the block changed: {outcome:?}"
    );
    assert_eq!(ed.render(), "abc|");
}

#[test]
fn a_nested_outcome_does_not_re_report_its_siblings_records() {
    let mut ed = editor();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorder = seen.clone();
    ed.register_command("two-inserts", move |ed, _| {
        let a = ed.execute(Command::InsertText("aaa".into()))?;
        let b = ed.execute(Command::InsertText("bbb".into()))?;
        recorder
            .borrow_mut()
            .extend([a.changes().len(), b.changes().len()]);
        Ok(CommandStep::scroll())
    })
    .unwrap();
    let outcome = ed
        .execute(Command::Custom {
            name: "two-inserts".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert_eq!(*seen.borrow(), vec![1, 1], "each reports only its own");
    assert_eq!(outcome.changes().len(), 2, "the outermost reports both");
}

#[test]
fn a_handlers_own_inserts_never_fire_an_input_rule() {
    let mut ed = editor();
    ed.register_command("bullet-text", |ed, _| {
        for c in "- item".chars() {
            ed.execute(Command::InsertText(c.to_string()))?;
        }
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::Custom {
        name: "bullet-text".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    assert_eq!(ed.render(), "- item|");
    assert_eq!(
        ed.document().block(0).unwrap().block.type_name,
        proseframe::model::builtin::PARAGRAPH
    );
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(ed.render(), "- ite|");
}

#[test]
fn a_handler_that_wants_a_rules_effect_executes_the_command() {
    let mut ed = editor();
    ed.register_command("bulleted", |ed, _| {
        ed.execute(Command::ToggleList(
            proseframe::model::builtin::BULLET_ITEM.to_owned(),
        ))?;
        ed.execute(Command::InsertText("item".into()))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::Custom {
        name: "bulleted".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    assert_eq!(ed.render(), "- item|");
    assert_eq!(
        ed.document().block(0).unwrap().block.type_name,
        proseframe::model::builtin::BULLET_ITEM
    );
}

struct RefuseTyping;

impl Plugin for RefuseTyping {
    fn allows(&self, request: &Request<'_>, _doc: &Read<'_>) -> Result<(), Rejection> {
        match request.command() {
            Some(Command::InsertText(_)) => Err(Rejection::Plugin("no typing".into())),
            _ => Ok(()),
        }
    }
}

static REFUSE_TYPING: PluginKey<RefuseTyping> = PluginKey::new("refuse-typing");

#[test]
fn a_plugin_refusal_still_commits_a_composition_first() {
    let mut ed = editor();
    ed.install(&REFUSE_TYPING, RefuseTyping).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ka", 2).unwrap();
    assert!(ed.is_composing());

    let outcome = ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(
        outcome.rejection(),
        Some(&Rejection::Plugin("no typing".into()))
    );
    assert!(!ed.is_composing(), "the composition was committed first");
    assert_eq!(ed.render(), "ka|");
}

#[test]
fn a_plugin_refusal_ends_an_input_rules_grace_period() {
    let mut ed = editor();
    type_str(&mut ed, "- ");
    assert_eq!(
        ed.document().block(0).unwrap().block.type_name,
        proseframe::model::builtin::BULLET_ITEM
    );
    ed.install(&REFUSE_TYPING, RefuseTyping).unwrap();
    assert!(
        ed.execute(Command::InsertText("x".into()))
            .unwrap()
            .rejection()
            .is_some()
    );
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(ed.document().block_text(0).unwrap_or_default(), "");
    assert_eq!(
        ed.document().block(0).unwrap().block.type_name,
        proseframe::model::builtin::PARAGRAPH
    );
}

#[test]
fn undo_from_inside_a_handler_fails_the_whole_command() {
    let mut ed = editor();
    ed.register_command("undo-inside", |ed, _| {
        ed.execute(Command::InsertText("more".into()))?;
        ed.execute(Command::Undo)?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::InsertText("kept".into())).unwrap();
    let err = ed.execute(Command::Custom {
        name: "undo-inside".into(),
        args: CommandArgs::new(),
    });
    assert!(err.is_err(), "{err:?}");
    assert_eq!(ed.render(), "kept|", "the whole custom command rolled back");
}

#[test]
fn arguments_may_be_scalars_lists_or_nested_maps() {
    use proseframe::engine::ArgValue;

    let args = CommandArgs::new()
        .with("source", "doi:10.1000/182")
        .with("page", 41_i64)
        .with("primary", true)
        .with(
            "authors",
            vec![ArgValue::from("Ochs"), ArgValue::from("Capps")],
        )
        .with("locator", CommandArgs::new().with("page", 41_i64));

    assert_eq!(args.str("source"), Some("doi:10.1000/182"));
    assert_eq!(args.int("page"), Some(41));
    assert_eq!(args.bool("primary"), Some(true));
    let authors = args.list("authors").expect("a list");
    assert_eq!(authors.len(), 2);
    assert_eq!(authors[1].as_str(), Some("Capps"));
    assert_eq!(args.map("locator").and_then(|m| m.int("page")), Some(41));
    assert_eq!(args.list("source"), None);
    assert_eq!(args.str("authors"), None);

    assert_eq!(args.clone(), args);
    assert!(format!("{args:?}").contains("Capps"));
    assert_eq!(
        args.to_string(),
        "authors=[Ochs,Capps] locator={page=41} page=41 primary=true source=doi:10.1000/182"
    );
}

#[test]
fn a_handler_reads_a_nested_argument() {
    use proseframe::engine::ArgValue;

    let mut ed = editor();
    ed.register_command("join-authors", |ed, args| {
        let names: Vec<&str> = args
            .list("authors")
            .unwrap_or(&[])
            .iter()
            .filter_map(ArgValue::as_str)
            .collect();
        let pos = ed.selection().head();
        ed.document_mut().insert(pos, &names.join(" and "))?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::Custom {
        name: "join-authors".into(),
        args: CommandArgs::new().with(
            "authors",
            vec![ArgValue::from("Ochs"), ArgValue::from("Capps")],
        ),
    })
    .unwrap();
    assert_eq!(ed.render(), "|Ochs and Capps");
}

#[test]
fn two_plugins_cannot_claim_one_name() {
    let mut ed = editor();
    let err = ed.install(&HIGHLIGHTER, Highlighter::default());
    assert_eq!(
        err,
        Err(PluginError::PluginNameTaken("highlighter".into())),
        "a duplicate name is refused, not silently added"
    );
    assert_eq!(ed.plugin_names(), vec!["highlighter"]);
}

#[test]
fn two_handlers_cannot_claim_one_command_name() {
    let mut ed = editor();
    let err = ed.register_command("highlight", |_ed, _| Ok(CommandStep::done()));
    assert_eq!(
        err,
        Err(PluginError::CommandNameTaken("highlight".into())),
        "the first plugin's handler is not replaced behind its back"
    );
    assert!(ed.replace_command("highlight", |_ed, _| Ok(CommandStep::done())));
    assert!(!ed.replace_command("brand-new", |_ed, _| Ok(CommandStep::done())));
}

#[test]
fn a_handler_reaches_its_plugins_state() {
    let mut ed = editor();
    ed.register_command("how-many", |ed, _| {
        let seen = ed.plugin(&HIGHLIGHTER).map(|p| p.seen.len()).unwrap_or(0);
        let pos = ed.selection().head();
        ed.document_mut().insert(pos, &seen.to_string())?;
        Ok(CommandStep::scroll())
    })
    .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::Custom {
        name: "how-many".into(),
        args: CommandArgs::new(),
    })
    .unwrap();
    assert_eq!(ed.render(), "⟨2⟩");
}

#[test]
fn a_plugin_moves_a_composition_where_its_typing_goes() {
    use proseframe::engine::CompositionAt;

    struct Front;
    impl Plugin for Front {
        fn composition_at(&self, doc: &Read<'_>) -> Option<CompositionAt> {
            (doc.selection().head() == 3).then(|| CompositionAt::at(1).with_lead(">"))
        }
    }
    static FRONT: PluginKey<Front> = PluginKey::new("front");
    let open = || {
        let mut doc = testing::fresh();
        doc.insert(1, "abcd").unwrap();
        let mut ed = Editor::with_document(
            testing::without_history(&mut doc),
            SurfaceConfig::rich_text(),
        );
        ed.install(&FRONT, Front).unwrap();
        ed
    };
    let text = |ed: &Editor| ed.document().block_text(0).unwrap();
    let mut ed = open();
    ed.set_selection(Selection::caret(3)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("e", 1).unwrap();
    ed.update_composition("é", 1).unwrap();
    ed.end_composition().unwrap();
    assert_eq!(text(&ed), ">éabcd");
    assert_eq!(ed.selection(), Selection::caret(3));
    ed.execute(Command::Undo).unwrap();
    assert_eq!(text(&ed), "abcd", "one undo step");
    let mut ed = open();
    ed.set_selection(Selection::caret(3)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("e", 1).unwrap();
    ed.cancel_composition().unwrap();
    assert_eq!(text(&ed), "abcd");
    assert_eq!(ed.selection(), Selection::caret(3));
    let mut ed = open();
    ed.set_selection(Selection::caret(2)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("é", 1).unwrap();
    ed.end_composition().unwrap();
    assert_eq!(text(&ed), "aébcd");
    let mut ed = open();
    ed.set_selection(Selection::new(3, 4)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("é", 1).unwrap();
    ed.end_composition().unwrap();
    assert_eq!(text(&ed), "abéd");
}

#[derive(Default)]
struct Composed {
    refuse_open: bool,
    fail_commit: bool,
    split_commit: bool,
    committed: Option<proseframe::model::Range>,
    closed: Vec<bool>,
}

impl Plugin for Composed {
    fn allows(&self, request: &Request<'_>, _doc: &Read<'_>) -> Result<(), Rejection> {
        if self.refuse_open && matches!(request, Request::Composition) {
            return Err(Rejection::Plugin("no composing".into()));
        }
        Ok(())
    }

    fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
        let Some(range) = edit.followed().committed else {
            return Ok(());
        };
        let read = edit.read();
        let start = read.position_of(range.start())?;
        let end = read.position_of(range.end())?;
        self.committed = Some(proseframe::model::Range::new(start, end));
        if self.fail_commit {
            return Err(Error::Model(ModelError::Invariant("commit failed".into())));
        }
        let upper = edit.read().text_of(&range)?.to_uppercase();
        let written = edit.replace(&range, &upper)?;
        if self.split_commit {
            edit.split(written.end(), Block::new(builtin::PARAGRAPH))?;
        }
        Ok(())
    }

    fn finished(&mut self, request: &Request<'_>, outcome: &Outcome, _doc: &Read<'_>) {
        if matches!(request, Request::Composition) {
            self.closed.push(outcome.is_applied());
        }
    }
}

static COMPOSED: PluginKey<Composed> = PluginKey::new("composed");

fn closed(ed: &Editor) -> &[bool] {
    &ed.plugin(&COMPOSED).unwrap().closed
}

fn composing(rules: Composed) -> Editor {
    let mut doc = testing::fresh();
    doc.insert(1, "cafe").unwrap();
    let mut ed = Editor::with_document(
        testing::without_history(&mut doc),
        SurfaceConfig::rich_text(),
    );
    ed.install(&COMPOSED, rules).unwrap();
    ed
}

#[test]
fn a_plugin_applies_its_rules_to_composed_text_in_the_compositions_undo_step() {
    let text = |ed: &Editor| ed.document().block_text(0).unwrap();
    let mut ed = composing(Composed::default());
    ed.set_selection(Selection::new(4, 5)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("\u{b4}", 1).unwrap();
    ed.update_composition("é", 1).unwrap();
    let out = ed.end_composition().unwrap();
    assert!(matches!(out, Outcome::Applied(_)), "{out:?}");
    assert_eq!(text(&ed), "cafÉ");
    assert_eq!(ed.plugin(&COMPOSED).unwrap().committed, Some((4..5).into()));
    assert_eq!(closed(&ed), [true]);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(
        text(&ed),
        "cafe",
        "one undo takes back the text and the rules"
    );
    ed.set_selection(Selection::caret(1)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ka", 2).unwrap();
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(
        text(&ed),
        "KAxcafe",
        "a command arriving commits it through the rules"
    );
}

#[test]
fn a_composition_committed_after_a_merge_gives_a_plugin_only_the_composed_text() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut ed = composing(Composed::default());
    let mut other = ed.document_mut().fork().unwrap();
    other.insert(1, "x").unwrap();
    ed.set_selection(Selection::caret(1)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ka", 2).unwrap();
    ed.merge(&mut other).unwrap();
    assert!(ed.is_composing());
    assert!(ed.end_composition().unwrap().is_applied());
    let text = ed.document().block_text(0).unwrap();
    assert!(text == "xKAcafe" || text == "KAxcafe", "{text}");

    let mut ed = composing(Composed::default());
    ed.set_selection(Selection::caret(1)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ka", 2).unwrap();
    let mut other = ed.document_mut().fork().unwrap();
    other.insert(2, "x").unwrap();
    ed.merge(&mut other).unwrap();
    assert!(!ed.is_composing());
    assert_eq!(ed.document().block_text(0).unwrap(), "KxAcafe");
    assert_eq!(closed(&ed), [true]);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(
        ed.document().block_text(0).unwrap(),
        "xcafe",
        "one undo takes back only the composed text"
    );
}

type TakeIn = fn(&mut Editor, &mut Document) -> Outcome;

#[test]
fn a_commit_a_peers_change_forces_is_in_the_outcome_or_reported_when_refused() {
    if !testing::skip_unless_merge() {
        return;
    }
    let paths: [(&str, TakeIn); 2] = [
        ("merge", |ed, peer| ed.merge(peer).unwrap()),
        ("resync", |ed, peer| {
            ed.document_mut().merge(peer).unwrap();
            ed.resync().unwrap()
        }),
    ];
    let interrupted = |rules: Composed, take_in: TakeIn| {
        let mut ed = composing(rules);
        ed.set_selection(Selection::caret(3)).unwrap();
        ed.begin_composition().unwrap();
        ed.update_composition("ka", 2).unwrap();
        let mut peer = ed.document_mut().fork().unwrap();
        peer.delete(proseframe::model::Range::new(3, 4)).unwrap();
        peer.insert(1, "zz").unwrap();
        let outcome = take_in(&mut ed, &mut peer);
        assert!(!ed.is_composing());
        (ed, outcome)
    };
    let failing = || Composed {
        fail_commit: true,
        ..Composed::default()
    };
    let why = RolledBack::Failed(ModelError::Invariant("commit failed".into()).to_string());
    for (path, take_in) in paths {
        let (ed, outcome) = interrupted(failing(), take_in);
        assert_eq!(outcome.composition_rolled_back(), Some(&why), "{path}");
        assert_eq!(ed.document().block_text(0).unwrap(), "zzcafe", "{path}");
        assert_eq!(ed.selection(), Selection::caret(5), "{path}");
        assert_eq!(closed(&ed), [false]);
        let split = Composed {
            split_commit: true,
            ..Composed::default()
        };
        let (ed, outcome) = interrupted(split, take_in);
        assert_eq!(outcome.composition_rolled_back(), None, "{path}");
        assert_eq!(ed.document().block_text(0).unwrap(), "zzcaA", "{path}");
        assert_eq!(ed.document().block_text(1).unwrap(), "fe", "{path}");
        assert!(
            outcome
                .changes()
                .iter()
                .any(|change| change.structure_changed),
            "{path}: {:?}",
            outcome.changes()
        );
        assert_eq!(closed(&ed), [true]);
    }
}

#[test]
fn a_plugin_refuses_a_composition_and_a_failed_follow_up_rolls_its_commit_back_whole() {
    let text = |ed: &Editor| ed.document().block_text(0).unwrap();
    let mut ed = composing(Composed {
        refuse_open: true,
        ..Composed::default()
    });
    ed.set_selection(Selection::new(2, 4)).unwrap();
    let out = ed.begin_composition().unwrap();
    assert_eq!(
        out.rejection(),
        Some(&Rejection::Plugin("no composing".into()))
    );
    assert!(!ed.is_composing());
    assert_eq!(
        (text(&ed), ed.selection()),
        ("cafe".into(), Selection::new(2, 4))
    );
    let mut ed = composing(Composed {
        fail_commit: true,
        ..Composed::default()
    });
    ed.set_selection(Selection::new(2, 4)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("ow", 2).unwrap();
    let out = ed.end_composition();
    assert!(
        matches!(&out, Err(ModelError::Invariant(why)) if why == "commit failed"),
        "{out:?}"
    );
    assert!(!ed.is_composing());
    assert_eq!(
        (text(&ed), ed.selection()),
        ("cafe".into(), Selection::new(2, 4))
    );
    assert_eq!(closed(&ed), [false]);
    assert!(
        !ed.execute(Command::Undo).unwrap().is_applied(),
        "nothing left to undo"
    );
}

#[test]
fn a_commit_a_bound_sync_forces_is_in_the_outcome_or_reported_when_refused() {
    use proseframe::adapter::front_end::binding::{Binding, SyncHint};
    let interrupted = |rules: Composed| {
        let mut ed = composing(rules);
        ed.bind(Binding::forwarding());
        ed.set_selection(Selection::caret(3)).unwrap();
        ed.begin_composition().unwrap();
        ed.update_composition("ka", 2).unwrap();
        let value = ed.bound_value().replace("ka", "kz");
        let outcome = ed.sync_from(&value, SyncHint::Remote).unwrap();
        assert!(!ed.is_composing());
        (ed, outcome)
    };
    let (ed, outcome) = interrupted(Composed {
        fail_commit: true,
        ..Composed::default()
    });
    assert_eq!(
        outcome.composition_rolled_back(),
        Some(&RolledBack::Failed(
            ModelError::Invariant("commit failed".into()).to_string()
        ))
    );
    assert_eq!(closed(&ed), [false]);
    let split = Composed {
        split_commit: true,
        ..Composed::default()
    };
    let (ed, outcome) = interrupted(split);
    assert_eq!(outcome.composition_rolled_back(), None);
    assert!(
        outcome.changes().iter().any(|c| c.structure_changed),
        "{:?}",
        outcome.changes()
    );
    assert_eq!(closed(&ed), [true]);
}
