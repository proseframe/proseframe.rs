use crate::engine::common;
use crate::engine::common::editors::{editor_for, type_str};
use crate::support::schema_with_atoms;

use common::render::Render;

use std::rc::Rc;

use proseframe::document::{Plugin, PluginKey, Read, Request};
use proseframe::engine::html::{AtomCodecs, AtomElement, InstanceCodec};
use proseframe::engine::{
    ClipboardPayload, Command, CommandArgs, CommandStep, Editor, Keystroke, Outcome, Platform,
    from_html_with,
};
use proseframe::model::{Fragment, FragmentAtom, FragmentBlock, FragmentRun, Payload};

const CITATION: &str = "citation";

const KEY: &str = "key";

const LAYER: &str = "citations";
const COMMAND: &str = "insert-citation";

#[derive(Default)]
struct Citations {
    entries: Vec<(String, String)>,
    seen: Vec<String>,
}

impl Citations {
    fn with(entries: &[(&str, &str)]) -> Citations {
        Citations {
            entries: entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            seen: Vec::new(),
        }
    }

    fn text_for(&self, key: &str) -> String {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("[{key}]"))
    }

    fn atom_for(&self, key: &str) -> FragmentAtom {
        FragmentAtom::new(
            CITATION,
            Payload::new()
                .with("text", self.text_for(key))
                .with(KEY, key),
        )
    }
}

static CITATIONS: PluginKey<Citations> = PluginKey::new("citations");

fn register(editor: &mut Editor) {
    editor
        .register_command(COMMAND, |ed, args: &CommandArgs| {
            let key = args.str(KEY).unwrap_or_default().to_owned();
            let text = ed
                .plugin(&CITATIONS)
                .map(|p| p.text_for(&key))
                .unwrap_or_else(|| key.clone());
            let step = ed.execute(Command::InsertAtom {
                family: CITATION.into(),
                meta: Payload::new().with("text", text).with(KEY, key),
            })?;
            Ok(match step {
                Outcome::Applied(_) | Outcome::Forward(_) => CommandStep::scroll(),
                Outcome::Rejected(r) => CommandStep::rejected(r),
            })
        })
        .expect("a fresh editor has no citation command");
    editor.register_atom_codec(CITATION, Rc::new(CiteCodec));
    let keymap = &mut editor.config_mut().keymap;
    keymap.push_layer(LAYER);
    keymap.bind_str(
        "mod-shift-c",
        Command::Custom {
            name: COMMAND.into(),
            args: CommandArgs::new().with(KEY, "ford21"),
        },
    );
}

impl Plugin for Citations {
    fn on_paste(&mut self, payload: &mut ClipboardPayload, doc: &Read<'_>) {
        if payload.fragment.is_some() || payload.text.is_empty() {
            return;
        }
        if !payload.text.contains("[@") {
            return;
        }
        let mut blocks = Vec::new();
        for line in payload.text.split('\n') {
            let mut runs: Vec<FragmentRun> = Vec::new();
            let mut rest = line;
            while let Some(at) = rest.find("[@") {
                let (before, tail) = rest.split_at(at);
                let Some(end) = tail.find(']') else {
                    break;
                };
                let key = &tail[2..end];
                if !before.is_empty() {
                    runs.push(FragmentRun::new(before, Default::default()));
                }
                runs.push(FragmentRun::atom(self.atom_for(key), Default::default()));
                rest = &tail[end + 1..];
            }
            if !rest.is_empty() {
                runs.push(FragmentRun::new(rest, Default::default()));
            }
            blocks.push(FragmentBlock {
                block: proseframe::model::Block::new(doc.schema().default_block().name.as_str()),
                runs,
            });
        }
        payload.fragment = Some(Fragment {
            source: doc.id(),
            blocks,
            annotations: Vec::new(),
            containers: Vec::new(),
            closed: false,
        });
    }

    fn finished(&mut self, request: &Request<'_>, _outcome: &Outcome, _doc: &Read<'_>) {
        if let Some(Command::Custom { name, .. }) = request.command() {
            self.seen.push(name.clone());
        }
    }
}

struct CiteCodec;

impl InstanceCodec for CiteCodec {
    fn to_html(&self, atom: &FragmentAtom) -> Option<AtomElement> {
        Some(
            AtomElement::new("cite")
                .attr("data-key", atom.meta.str(KEY).unwrap_or(""))
                .text(atom.fallback_text()),
        )
    }

    fn claims(&self, tag: &str, _attrs: &[(String, String)]) -> bool {
        tag == "cite"
    }

    fn parse_html(
        &self,
        _tag: &str,
        attrs: &[(String, String)],
        text: &str,
    ) -> Option<FragmentAtom> {
        let key = attrs
            .iter()
            .find(|(k, _)| k == "data-key")
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        Some(FragmentAtom::new(
            CITATION,
            Payload::new().with("text", text).with(KEY, key),
        ))
    }
}

fn editor() -> Editor {
    let mut editor = editor_for(schema_with_atoms(&[CITATION]));
    register(&mut editor);
    editor
        .install(
            &CITATIONS,
            Citations::with(&[("ford21", "(Ford 2021)"), ("katz19", "(Katz 2019)")]),
        )
        .expect("a fresh editor has no citations plugin");
    editor
}

#[test]
fn the_key_binding_inserts_a_citation_and_one_undo_takes_it_back() {
    let mut ed = editor();
    type_str(&mut ed, "As shown we agree.");
    ed.execute(Command::MoveTo {
        pos: 9,
        extend: false,
    })
    .unwrap();

    let outcome = ed
        .handle_key(&Keystroke::parse_for("mod-shift-c", Platform::Mac).unwrap())
        .unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
    assert_eq!(ed.render(), "As shown⟦citation:(Ford 2021)⟧| we agree.");
    let atoms = ed.document().atoms();
    assert_eq!(atoms.len(), 1);
    assert_eq!(atoms[0].meta.str(KEY), Some("ford21"));

    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "As shown| we agree.");
    assert!(ed.document().atoms().is_empty());
    ed.execute(Command::Redo).unwrap();
    assert_eq!(ed.render(), "As shown⟦citation:(Ford 2021)⟧| we agree.");

    let plugin = ed.plugin(&CITATIONS).unwrap();
    assert_eq!(plugin.seen, vec![COMMAND.to_owned()]);
}

#[test]
fn a_citation_survives_copy_and_paste_with_a_fresh_id() {
    let mut ed = editor();
    type_str(&mut ed, "ab");
    ed.execute(Command::MoveTo {
        pos: 2,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Custom {
        name: COMMAND.into(),
        args: CommandArgs::new().with(KEY, "katz19"),
    })
    .unwrap();
    let first = ed.document().atoms()[0].id.clone();

    ed.execute(Command::SelectAll).unwrap();
    let payload = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .unwrap();
    assert_eq!(
        payload.html.as_deref(),
        Some(r#"<p data-proseframe="">a<cite data-key="katz19">(Katz 2019)</cite>b</p>"#)
    );

    let end = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(payload)).unwrap();
    let atoms = ed.document().atoms();
    assert_eq!(atoms.len(), 2);
    assert!(atoms.iter().all(|a| a.meta.str(KEY) == Some("katz19")));
    assert!(
        atoms.iter().filter(|a| a.id == first).count() == 1,
        "the paste minted a fresh id"
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().atoms().len(), 1);
}

#[test]
fn the_codec_round_trips_and_reads_a_foreign_cite() {
    let mut ed = editor();
    type_str(&mut ed, "x");
    ed.execute(Command::Custom {
        name: COMMAND.into(),
        args: CommandArgs::new().with(KEY, "ford21"),
    })
    .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let html = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .unwrap()
        .html
        .clone()
        .unwrap();

    let mut codecs = AtomCodecs::none();
    codecs.set(CITATION, Rc::new(CiteCodec));
    let blocks = from_html_with(&html, ed.document().schema(), &codecs).blocks;
    let atom = blocks[0].runs.iter().find_map(|r| r.atom.as_ref()).unwrap();
    assert_eq!(atom.meta.str(KEY), Some("ford21"));
    assert_eq!(atom.meta.text(), Some("(Ford 2021)"));

    let blocks = from_html_with(
        "<p>See <cite data-key='smith20'>Smith 2020</cite> on this.</p>",
        ed.document().schema(),
        &codecs,
    )
    .blocks;
    assert_eq!(blocks[0].plain_text(), "See Smith 2020 on this.");
    let atom = blocks[0].runs.iter().find_map(|r| r.atom.as_ref()).unwrap();
    assert_eq!(atom.meta.str(KEY), Some("smith20"));
}

#[test]
fn the_paste_hook_turns_bracket_at_key_text_into_citations() {
    let mut ed = editor();
    ed.execute(Command::Paste(ClipboardPayload::plain(
        "As [@ford21] argued, and see [@katz19] too.",
    )))
    .unwrap();
    assert_eq!(
        ed.render(),
        "As ⟦citation:(Ford 2021)⟧ argued, and see ⟦citation:(Katz 2019)⟧ too.|"
    );
    let atoms = ed.document().atoms();
    assert_eq!(atoms.len(), 2);
    let keys: Vec<&str> = atoms.iter().filter_map(|a| a.meta.str(KEY)).collect();
    assert_eq!(keys, vec!["ford21", "katz19"]);

    ed.execute(Command::Undo).unwrap();
    assert!(ed.document().atoms().is_empty());
    assert_eq!(ed.render(), "|");
}
