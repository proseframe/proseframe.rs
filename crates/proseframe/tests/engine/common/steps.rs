use proseframe::engine::{
    Case, ClipboardPayload, Command, Direction, Editor, Granularity, Keystroke, MoveUnit, Outcome,
    Platform,
};
use proseframe::model::{Mark, builtin};

pub fn step(ed: &mut Editor, step: &str) -> Outcome {
    let number = |s: &str| s.parse::<usize>().expect("a position");
    let command = if let Some(text) = step.strip_prefix("type:") {
        Command::InsertText(text.to_owned())
    } else if let Some(text) = step.strip_prefix("paste:") {
        Command::Paste(ClipboardPayload::plain(text))
    } else if let Some(pos) = step.strip_prefix("caret:") {
        Command::MoveTo {
            pos: number(pos),
            extend: false,
        }
    } else if let Some(pos) = step.strip_prefix("extend:") {
        Command::MoveTo {
            pos: number(pos),
            extend: true,
        }
    } else if let Some(pos) = step.strip_prefix("node:") {
        Command::SelectNode {
            pos: number(pos),
            level: None,
        }
    } else if let Some(key) = step.strip_prefix("key:") {
        let stroke = Keystroke::parse_for(key, Platform::Mac).expect("a keystroke");
        return ed.handle_key(&stroke).expect("the key runs");
    } else {
        match step {
            "pause" => {
                let now = ed.time_ms();
                ed.set_time_ms(now + 1_000);
                return Outcome::Applied(Default::default());
            }
            "compose:X" => {
                ed.begin_composition().unwrap();
                ed.update_composition("X", 1).unwrap();
                return ed.end_composition().unwrap();
            }
            "undo" => Command::Undo,
            "redo" => Command::Redo,
            "enter" => Command::SplitBlock,
            "break" => Command::InsertLineBreak,
            "backspace" => Command::DeleteBackward(Granularity::Grapheme),
            "delete" => Command::DeleteForward(Granularity::Grapheme),
            "delete-word" => Command::DeleteForward(Granularity::Word),
            "left" | "right" | "word-right" => Command::MoveBy {
                unit: if step == "word-right" {
                    MoveUnit::Word
                } else {
                    MoveUnit::Grapheme
                },
                direction: if step == "left" {
                    Direction::Backward
                } else {
                    Direction::Forward
                },
                extend: false,
            },
            "select-all" => Command::SelectAll,
            "copy" => Command::Copy,
            "cut" => Command::Cut,
            "bold" => Command::ToggleFormat(Mark::flag(builtin::BOLD)),
            "upper" => Command::TransformCase(Case::Upper),
            "rule" => Command::InsertHorizontalRule,
            other => panic!("no step {other:?}"),
        }
    };
    ed.execute(command)
        .unwrap_or_else(|e| panic!("{step}: {e}"))
}

pub fn steps(ed: &mut Editor, all: &str) -> Vec<Outcome> {
    all.split_whitespace().map(|s| step(ed, s)).collect()
}
