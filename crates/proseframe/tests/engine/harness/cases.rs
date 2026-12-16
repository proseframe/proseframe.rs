#![allow(unreachable_pub)]

use proseframe::engine::{ClipboardPayload, Command, Editor};
use proseframe::model::testing;
use proseframe::model::{Document, Schema};

use super::apply::{Act, editor_for, key, perform};
use super::builder::Built;
use super::notation::{malformed, shown};

pub type Case = (&'static str, &'static str, &'static str);

pub fn editor_at(start: &str) -> Editor {
    editor_for(&Built::from_notation(start))
}

pub fn document_under(start: &str, schema: Schema) -> Document {
    testing::reload_with_schema(&mut Built::from_notation(start).document(), schema)
}

pub fn act_of(k: &str) -> Act {
    match k.strip_prefix("type:") {
        Some(text) => Act::Command(Command::InsertText(text.to_owned())),
        None => match k {
            "undo" => Act::Command(Command::Undo),
            "redo" => Act::Command(Command::Redo),
            _ => key(k),
        },
    }
}

pub fn press(ed: &mut Editor, keys: &str) -> Vec<String> {
    let mut refused = Vec::new();
    for k in keys.split_whitespace() {
        if let Some(why) = perform(ed, &act_of(k)).expect("the key runs") {
            refused.push(format!("{k}: {why}"));
        }
    }
    refused
}

pub fn each_ends_as(cases: &[Case]) {
    each_ends_as_on(cases, editor_at);
}

pub fn each_ends_as_on(cases: &[Case], make: impl Fn(&str) -> Editor) {
    for (start, keys, want) in cases {
        let mut ed = make(start);
        let refused = press(&mut ed, keys);
        assert_eq!(
            shown(&ed),
            *want,
            "{keys} on {start} (refused: {refused:?})"
        );
        assert_eq!(
            malformed(ed.document()),
            Vec::<String>::new(),
            "{keys} on {start}"
        );
    }
}

pub fn copied(start: &str) -> ClipboardPayload {
    let mut ed = editor_at(start);
    let outcome = ed.execute(Command::Copy).unwrap();
    outcome.clipboard().expect("a copy").clone()
}
