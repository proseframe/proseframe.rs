#![allow(unreachable_pub)]

use std::fmt;

use proseframe::model::{AttrValue, Block, Mark, MarkSpec, ObjectValue, Payload, Schema, builtin};

use proseframe::engine::Editor;
use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::command::{
    Case, Command, CommandArgs, Direction, Granularity, MoveUnit, Outcome, TextUnit,
};
use proseframe::engine::config::SurfaceConfig;
use proseframe::engine::keymap::{Keystroke, Platform};

use super::render::Render;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Type(String),
    Key(Keystroke),
    Cmd(String),
    Move { pos: usize, extend: bool },
    Clock(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeystrokeScriptStep {
    pub line: usize,
    pub action: Action,
    pub expected: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeystrokeScript {
    pub blocks: Option<Vec<String>>,
    pub disabled: Vec<String>,
    pub annotations: Vec<String>,
    pub platform: Platform,
    pub atom_families: Vec<String>,
    pub steps: Vec<KeystrokeScriptStep>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeystrokeScriptError {
    Parse {
        line: usize,
        message: String,
    },
    Mismatch {
        line: usize,
        action: String,
        expected: String,
        actual: String,
    },
}

impl fmt::Display for KeystrokeScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeystrokeScriptError::Parse { line, message } => write!(f, "line {line}: {message}"),
            KeystrokeScriptError::Mismatch {
                line,
                action,
                expected,
                actual,
            } => write!(
                f,
                "line {line} ({action}): rendering differs\n--- expected\n{expected}\n--- actual\n{actual}\n---"
            ),
        }
    }
}

impl std::error::Error for KeystrokeScriptError {}

impl KeystrokeScript {
    pub fn parse(text: &str) -> Result<KeystrokeScript, KeystrokeScriptError> {
        let mut t = KeystrokeScript {
            blocks: None,
            disabled: Vec::new(),
            annotations: Vec::new(),
            platform: Platform::Mac,
            atom_families: Vec::new(),
            steps: Vec::new(),
        };
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let trimmed = raw.trim_end();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let err = |message: String| KeystrokeScriptError::Parse { line, message };
            if trimmed.starts_with('=') {
                let raw = raw.strip_suffix('\r').unwrap_or(raw);
                let rest = raw.strip_prefix('=').unwrap_or(raw);
                let expected = rest.strip_prefix(' ').unwrap_or(rest).to_owned();
                match t.steps.last_mut() {
                    Some(step) => step.expected.get_or_insert_with(Vec::new).push(expected),
                    None => return Err(err("expected line before any step".into())),
                }
                continue;
            }
            let Some((directive, arg)) = trimmed.split_once(':') else {
                return Err(err(format!("unrecognized line: {trimmed}")));
            };
            let arg = arg.strip_prefix(' ').unwrap_or(arg);
            let action = match directive {
                "blocks" => {
                    if !t.steps.is_empty() {
                        return Err(err("blocks must come before the steps".into()));
                    }
                    let schema = t.schema();
                    let mut names = Vec::new();
                    for name in arg.split_whitespace() {
                        if schema.block(name).is_none() {
                            return Err(err(format!("unknown block type {name}")));
                        }
                        names.push(name.to_owned());
                    }
                    t.blocks = Some(names);
                    continue;
                }
                "disable" => {
                    if !t.steps.is_empty() {
                        return Err(err("disable must come before the steps".into()));
                    }
                    for switch in arg.split_whitespace() {
                        match switch {
                            "input-rules" | "formatting" | "atoms" | "tables" => {
                                t.disabled.push(switch.to_owned())
                            }
                            other => return Err(err(format!("unknown switch {other}"))),
                        }
                    }
                    continue;
                }
                "annotations" => {
                    if !t.steps.is_empty() {
                        return Err(err("annotations must come before the steps".into()));
                    }
                    let kinds = SurfaceConfig::every_annotation_of(&t.schema());
                    for kind in arg.split_whitespace() {
                        if !kinds.contains(kind) {
                            return Err(err(format!("{kind} is not an annotation kind")));
                        }
                        t.annotations.push(kind.to_owned());
                    }
                    continue;
                }
                "atoms" => {
                    if !t.steps.is_empty() {
                        return Err(err("atoms must come before the steps".into()));
                    }
                    let mut schema = t.schema();
                    for family in arg.split_whitespace() {
                        if schema.mark(family).is_some() {
                            return Err(err(format!(
                                "atom family {family} is already a mark of the built-in schema"
                            )));
                        }
                        if let Err(e) = schema.add_mark(MarkSpec::flag(family).atomic()) {
                            return Err(err(format!("bad atom family {family}: {e}")));
                        }
                        t.atom_families.push(family.to_owned());
                    }
                    continue;
                }
                "platform" => {
                    t.platform = match arg.trim() {
                        "mac" => Platform::Mac,
                        "windows" => Platform::Windows,
                        "linux" => Platform::Linux,
                        other => return Err(err(format!("unknown platform {other}"))),
                    };
                    continue;
                }
                "type" => Action::Type(arg.to_owned()),
                "key" => Action::Key(
                    Keystroke::parse_for(arg.trim(), t.platform).map_err(|e| err(e.to_string()))?,
                ),
                "cmd" => Action::Cmd(arg.to_owned()),
                "move" => {
                    let mut parts = arg.split_whitespace();
                    let pos = parts
                        .next()
                        .and_then(|p| p.parse().ok())
                        .ok_or_else(|| err("move needs a position".into()))?;
                    let extend = match parts.next() {
                        None => false,
                        Some("extend") => true,
                        Some(other) => return Err(err(format!("unexpected {other}"))),
                    };
                    Action::Move { pos, extend }
                }
                "clock" => Action::Clock(
                    arg.trim()
                        .parse()
                        .map_err(|_| err("clock needs milliseconds".into()))?,
                ),
                other => return Err(err(format!("unknown directive {other}"))),
            };
            t.steps.push(KeystrokeScriptStep {
                line,
                action,
                expected: None,
            });
        }
        Ok(t)
    }

    pub fn schema(&self) -> Schema {
        let mut schema = Schema::builtin();
        for family in &self.atom_families {
            schema
                .add_mark(MarkSpec::flag(family.as_str()).atomic())
                .expect("`parse` refused a family this would reject");
        }
        schema
    }

    pub fn config(&self) -> SurfaceConfig {
        let off = |switch: &str| self.disabled.iter().any(|s| s == switch);
        let blocks = match &self.blocks {
            Some(names) => names.iter().cloned().collect(),
            None => SurfaceConfig::every_block_of(&self.schema()),
        };
        SurfaceConfig::rich_text_for(self.platform)
            .blocks(blocks)
            .input_rules(!off("input-rules"))
            .formatting(!off("formatting"))
            .atoms(!off("atoms"))
            .tables(!off("tables"))
            .annotations(self.annotations.iter().cloned())
    }
}

pub struct Runner {
    pub editor: Editor,
    pub clipboard: Option<ClipboardPayload>,
}

impl Runner {
    pub fn run(&mut self, action: &Action) -> Result<String, KeystrokeScriptError> {
        let mut status = Vec::new();
        let mut copied = None;
        let mut note = |outcome: &Outcome| match outcome {
            Outcome::Rejected(r) => status.push(format!("! rejected: {r}")),
            Outcome::Forward(c) => status.push(format!("! passed on: {c:?}")),
            Outcome::Applied(a) => {
                if let Some(p) = &a.clipboard {
                    status.push(format!("! clipboard: {}", p.text.replace('\n', "\\n")));
                    copied = Some(p.clone());
                }
            }
        };
        let result: proseframe::model::Result<()> = (|| {
            match action {
                Action::Type(text) => {
                    for c in text.chars() {
                        let key = if c == ' ' {
                            "space".to_owned()
                        } else {
                            c.to_string()
                        };
                        note(&self.editor.handle_key(&Keystroke::key(&key))?);
                    }
                }
                Action::Key(key) => note(&self.editor.handle_key(key)?),
                Action::Move { pos, extend } => note(&self.editor.execute(Command::MoveTo {
                    pos: *pos,
                    extend: *extend,
                })?),
                Action::Clock(ms) => self.editor.set_time_ms(*ms),
                Action::Cmd(line) => note(&self.run_cmd(line)?),
            }
            Ok(())
        })();
        if let Err(e) = result {
            status.push(format!("! error: {e}"));
        }
        if copied.is_some() {
            self.clipboard = copied;
        }
        let mut out = status;
        out.push(self.editor.render());
        Ok(out.join("\n"))
    }

    fn run_cmd(&mut self, line: &str) -> proseframe::model::Result<Outcome> {
        let (cmd, rest) = match parse_cmd(line, &self.editor, self.clipboard.as_ref()) {
            Ok(CmdOrCompose::Cmd(c)) => (Some(c), None),
            Ok(CmdOrCompose::Compose(c)) => (None, Some(c)),
            Err(message) => {
                return Err(proseframe::model::ModelError::Invariant(format!(
                    "keystroke script: {message}"
                )));
            }
        };
        if let Some(cmd) = cmd {
            return self.editor.execute(cmd);
        }
        match rest.expect("one of the two") {
            ComposeAction::Begin => self.editor.begin_composition(),
            ComposeAction::Update { caret, text } => self.editor.update_composition(&text, caret),
            ComposeAction::End => self.editor.end_composition(),
            ComposeAction::Cancel => self.editor.cancel_composition(),
        }
    }

    pub fn run_all(
        &mut self,
        script: &KeystrokeScript,
        mut observe: impl FnMut(&KeystrokeScriptStep, &str),
    ) -> Result<(), KeystrokeScriptError> {
        for step in &script.steps {
            let rendering = self.run(&step.action)?;
            observe(step, &rendering);
            if let Some(expected) = &step.expected {
                let expected = expected.join("\n");
                if expected != rendering {
                    return Err(KeystrokeScriptError::Mismatch {
                        line: step.line,
                        action: describe(&step.action),
                        expected,
                        actual: rendering,
                    });
                }
            }
        }
        Ok(())
    }
}

pub fn describe(action: &Action) -> String {
    match action {
        Action::Type(t) => format!("type: {t}"),
        Action::Key(k) => format!("key: {k}"),
        Action::Cmd(c) => format!("cmd: {c}"),
        Action::Move { pos, extend } => {
            format!("move: {pos}{}", if *extend { " extend" } else { "" })
        }
        Action::Clock(ms) => format!("clock: {ms}"),
    }
}

enum ComposeAction {
    Begin,
    Update { caret: usize, text: String },
    End,
    Cancel,
}

enum CmdOrCompose {
    Cmd(Command),
    Compose(ComposeAction),
}

fn parse_cmd(
    line: &str,
    editor: &Editor,
    clipboard: Option<&ClipboardPayload>,
) -> Result<CmdOrCompose, String> {
    let line = line.trim();
    let (name, args) = line.split_once(' ').unwrap_or((line, ""));
    let args = args.trim();
    let words: Vec<&str> = args.split_whitespace().collect();
    let word = |i: usize| {
        words
            .get(i)
            .copied()
            .ok_or_else(|| format!("{name}: missing argument"))
    };
    let number = |i: usize| -> Result<usize, String> {
        word(i)?
            .parse()
            .map_err(|_| format!("{name}: bad number {}", words[i]))
    };
    let granularity = |i: usize| match word(i)?.to_ascii_lowercase().as_str() {
        "grapheme" => Ok(Granularity::Grapheme),
        "word" => Ok(Granularity::Word),
        other => Err(format!("{name}: unknown granularity {other}")),
    };
    let extend_at = |i: usize| matches!(words.get(i), Some(&"extend"));
    let cmd = match name.to_ascii_lowercase().as_str() {
        "inserttext" => Command::InsertText(args.to_owned()),
        "deletebackward" => Command::DeleteBackward(granularity(0)?),
        "deleteforward" => Command::DeleteForward(granularity(0)?),
        "splitblock" => Command::SplitBlock,
        "insertlinebreak" => Command::InsertLineBreak,
        "inserthorizontalrule" => Command::InsertHorizontalRule,
        "exitcode" => Command::ExitCode,
        "setblocktype" => Command::SetBlockType(parse_block_type(&words)?),
        "toggleblocktype" => Command::ToggleBlockType(parse_block_type(&words)?),
        "lift" => Command::Lift,
        "joinup" => Command::JoinUp,
        "joindown" => Command::JoinDown,
        "selectparentblock" => Command::SelectParentBlock,
        "selecttextblockstart" => Command::SelectTextblockStart,
        "selecttextblockend" => Command::SelectTextblockEnd,
        "indentlistitem" => Command::IndentListItem,
        "outdentlistitem" => Command::OutdentListItem,
        "togglelist" => Command::ToggleList(parse_list_kind(word(0)?)?),
        "toggleformat" => Command::ToggleFormat(match word(0)?.to_ascii_lowercase().as_str() {
            "bold" => Mark::flag(builtin::BOLD),
            "italic" => Mark::flag(builtin::ITALIC),
            "underline" => Mark::flag(builtin::UNDERLINE),
            "strikethrough" => Mark::flag(builtin::STRIKETHROUGH),
            "code" => Mark::flag(builtin::CODE),
            "link" => Mark::with_attr(builtin::LINK, "href", word(1)?),
            other => return Err(format!("unknown format {other}")),
        }),
        "clearformatting" => Command::ClearFormatting,
        "setlink" => Command::SetLink {
            href: word(0)?.to_owned(),
        },
        "unsetlink" => Command::UnsetLink,
        "togglelink" => Command::ToggleLink {
            href: words.first().copied().unwrap_or("").to_owned(),
        },
        "transformcase" => Command::TransformCase(match word(0)?.to_ascii_lowercase().as_str() {
            "upper" => Case::Upper,
            "lower" => Case::Lower,
            "title" => Case::Title,
            other => return Err(format!("unknown case {other}")),
        }),
        "insertatom" => Command::InsertAtom {
            family: word(0)?.to_owned(),
            meta: parse_meta(&words[1.min(words.len())..]),
        },
        "removeatom" => {
            let family = word(0)?;
            let atom = editor
                .document()
                .atoms()
                .into_iter()
                .find(|a| a.id.family() == family);
            match atom {
                Some(a) => Command::RemoveAtom(a.id),
                None => {
                    Command::RemoveAtom(proseframe::model::InstanceId::from_parts(family, "none"))
                }
            }
        }
        "inserttable" => Command::InsertTable {
            rows: number(0)?,
            cols: number(1)?,
            header_row: words.get(2).map(|w| *w != "false").unwrap_or(true),
        },
        "addrowbefore" => Command::AddRowBefore,
        "addrowafter" => Command::AddRowAfter,
        "addcolumnbefore" => Command::AddColumnBefore,
        "addcolumnafter" => Command::AddColumnAfter,
        "deleterow" => Command::DeleteRow,
        "deletecolumn" => Command::DeleteColumn,
        "deletetable" => Command::DeleteTable,
        "mergecells" => Command::MergeCells,
        "splitcell" => Command::SplitCell,
        "toggleheaderrow" => Command::ToggleHeaderRow,
        "toggleheadercolumn" => Command::ToggleHeaderColumn,
        "toggleheadercell" => Command::ToggleHeaderCell,
        "gotonextcell" => Command::GoToNextCell,
        "gotopreviouscell" => Command::GoToPreviousCell,
        "setcellattr" => Command::SetCellAttr {
            key: word(0)?.to_owned(),
            value: AttrValue::guess(word(1)?),
        },
        "selectcells" => Command::SelectCells {
            anchor: cell_position(editor, word(0)?)?,
            head: cell_position(editor, word(1)?)?,
        },
        "gotocell" => Command::MoveTo {
            pos: cell_position(editor, word(0)?)?,
            extend: false,
        },
        "moveto" => Command::MoveTo {
            pos: number(0)?,
            extend: extend_at(1),
        },
        "selectnode" => Command::SelectNode {
            pos: number(0)?,
            level: None,
        },
        "codeblockarrow" => Command::CodeBlockArrow {
            direction: match word(0)?.to_ascii_lowercase().as_str() {
                "up" => Direction::Backward,
                "down" => Direction::Forward,
                other => return Err(format!("unknown direction {other}")),
            },
        },
        "moveby" => Command::MoveBy {
            unit: match word(0)?.to_ascii_lowercase().as_str() {
                "grapheme" => MoveUnit::Grapheme,
                "word" => MoveUnit::Word,
                "block" => MoveUnit::BlockBoundary,
                "document" => MoveUnit::DocumentBoundary,
                other => return Err(format!("unknown unit {other}")),
            },
            direction: match word(1)?.to_ascii_lowercase().as_str() {
                "forward" => Direction::Forward,
                "backward" => Direction::Backward,
                other => return Err(format!("unknown direction {other}")),
            },
            extend: extend_at(2),
        },
        "selectall" => Command::SelectAll,
        "selectunit" => Command::SelectUnit {
            pos: number(0)?,
            unit: match word(1)?.to_ascii_lowercase().as_str() {
                "word" => TextUnit::Word,
                "block" => TextUnit::Block,
                other => return Err(format!("unknown unit {other}")),
            },
        },
        "undo" => Command::Undo,
        "redo" => Command::Redo,
        "copy" => Command::Copy,
        "cut" => Command::Cut,
        "custom" => Command::Custom {
            name: word(0)?.to_owned(),
            args: parse_args(&words[1.min(words.len())..]),
        },
        "paste" => Command::Paste(clipboard.cloned().unwrap_or_default()),
        "pastetext" => Command::Paste(ClipboardPayload::plain(args.replace("\\n", "\n"))),
        "compose" => {
            return Ok(CmdOrCompose::Compose(match word(0)? {
                "begin" => ComposeAction::Begin,
                "end" => ComposeAction::End,
                "cancel" => ComposeAction::Cancel,
                "update" => {
                    let caret = number(1)?;
                    let text = words.get(2..).map(|w| w.join(" ")).unwrap_or_default();
                    ComposeAction::Update { caret, text }
                }
                other => return Err(format!("unknown compose action {other}")),
            }));
        }
        other => return Err(format!("unknown command {other}")),
    };
    Ok(CmdOrCompose::Cmd(cmd))
}

fn parse_args(words: &[&str]) -> CommandArgs {
    let mut args = CommandArgs::new();
    for word in words {
        let Some((key, value)) = word.split_once('=') else {
            continue;
        };
        args = args.with(key, AttrValue::guess(value));
    }
    args
}

fn parse_meta(words: &[&str]) -> Payload {
    let mut meta = Payload::new();
    for word in words {
        let Some((key, value)) = word.split_once('=') else {
            continue;
        };
        meta.insert(key, ObjectValue::Scalar(AttrValue::guess(value)));
    }
    meta
}

fn parse_list_kind(word: &str) -> Result<String, String> {
    match word.to_ascii_lowercase().as_str() {
        "bullet" => Ok(builtin::BULLET_ITEM.to_owned()),
        "ordered" => Ok(builtin::ORDERED_ITEM.to_owned()),
        other => Err(format!("unknown list kind {other}")),
    }
}

fn cell_position(editor: &Editor, slot: &str) -> Result<usize, String> {
    let (row, col) = slot
        .strip_prefix('r')
        .and_then(|rest| rest.split_once('c'))
        .ok_or_else(|| format!("bad cell {slot}, want r<row>c<col>"))?;
    let row: usize = row.parse().map_err(|_| format!("bad row in {slot}"))?;
    let col: usize = col.parse().map_err(|_| format!("bad column in {slot}"))?;
    let Some(table) = editor.table_at_caret() else {
        return Ok(0);
    };
    let doc = editor.document();
    let Some(map) = doc.table(&table) else {
        return Ok(0);
    };
    let Some(index) = map
        .cell_at(row, col)
        .and_then(|c| c.blocks.first().copied())
    else {
        return Ok(0);
    };
    Ok(doc.block(index).map_or(0, |info| info.range.start + 1))
}

fn parse_block_type(words: &[&str]) -> Result<Block, String> {
    let kind = words.first().copied().unwrap_or("");
    let n = |i: usize| -> Result<u8, String> {
        words
            .get(i)
            .and_then(|w| w.parse().ok())
            .ok_or_else(|| format!("{kind} needs a number"))
    };
    let nested = |name: &'static str, depth: u8| {
        Block::new(name).with_parents(std::iter::repeat_n(name, depth as usize))
    };
    Ok(match kind.to_ascii_lowercase().as_str() {
        "paragraph" => Block::new(builtin::PARAGRAPH),
        "heading" => Block::new(builtin::HEADING).with_attr("level", n(1)?),
        "bullet" => nested(builtin::BULLET_ITEM, n(1).unwrap_or(0)),
        "ordered" => nested(builtin::ORDERED_ITEM, n(1).unwrap_or(0)),
        "blockquote" => Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE),
        "code" => Block::new(builtin::CODE_BLOCK),
        "rule" => Block::new(builtin::HORIZONTAL_RULE),
        other => return Err(format!("unknown block type {other}")),
    })
}
