//! Suggested changes as one feature ([`feature`]): the three suggestion
//! marks, the plugin that turns typing into suggestions while suggesting is
//! on, the accept and reject commands, and a built-in look on every front
//! end. What a suggestion is, and what suggesting records, is
//! [`crate::engine::suggest`]'s.
//!
//! The look is on wherever the feature is in the kit, suggesting or not:
//! a pending suggestion shows as one to everyone who opens the document.
//! Insertions are underlined, deletions struck through and formatting
//! changes get a dotted underline, each in its author's ink. An
//! application restyles any of it without painting its own:
//! [`SuggestionsFeature::author_ink`] gives the ink per author, and
//! [`SuggestionsFeature::look`] the look per kind of change, built from
//! that ink.
//!
//! ```
//! use proseframe::document::{Initial, Kit, Memory, Session, suggest};
//! use proseframe::view::look::{Ink, Line, Look, Wash};
//! use proseframe::view::Color;
//! use proseframe::Document;
//!
//! let suggestions = suggest::feature()
//!     .author_ink(|author, _theme| {
//!         if author == "p-17" { Color::rgb(0x1565c0) } else { Color::rgb(0xc2185b) }
//!     })
//!     .look(suggest::INSERTION, |author| {
//!         Look::drawn()
//!             .with_underline(Line::solid(author.clone()).thickness(1.5).offset(2.5))
//!             .with_wash(Wash::new(author.opacity(0.16)).radius(2.0))
//!     });
//! let kit = Kit::rich_text().with(suggestions)?;
//! let doc = Document::create(Memory, kit.profile("notes"), Session::new("p-17"), Initial::new())?;
//! doc.plugin_mut(&suggest::KEY, |s| s.set_suggesting(true))?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use crate::document::{Edit, Error, Feature, Plugin, PluginKey, Read, Request};
use crate::engine::suggest as engine;
use crate::engine::{
    Command, CommandArgs, CommandSpec, Effect, Granularity, Rejection, Selection, Writes,
};
use crate::model::{AttrKind, AttrSpec, AttrValue, Expansion, MarkSpec};
use crate::view::look::{Ink, Inked, Look};
use crate::view::theme::{Color, Theme};

#[cfg(feature = "internals")]
pub use crate::engine::suggest::suggestion;
pub use crate::engine::suggest::{
    DELETION, FORMAT_CHANGE, ID_ATTR, INSERTION, PartKind, Suggestion, suggestions,
};

pub(crate) const FEATURE: &str = "suggestions";

/// The key the suggesting plugin is installed under: switch suggesting on
/// and off through it ([`crate::Document::plugin_mut`]).
pub static KEY: PluginKey<Suggesting> = PluginKey::new(engine::PLUGIN);

pub(crate) type AuthorInk = dyn Fn(&str, &Theme) -> Color;

type MakeLook = Rc<dyn Fn(Ink) -> Look>;

/// The suggestions feature, before it goes in a kit ([`feature`]).
#[derive(Clone)]
pub struct SuggestionsFeature {
    author_ink: Rc<AuthorInk>,
    kinds: Vec<(String, MakeLook)>,
}

impl fmt::Debug for SuggestionsFeature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SuggestionsFeature")
            .field(
                "kinds",
                &self.kinds.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// Suggested changes, with the built-in look: insertions underlined,
/// deletions struck through, formatting changes with a dotted underline,
/// each in its author's ink. Suggesting starts off.
pub fn feature() -> SuggestionsFeature {
    SuggestionsFeature {
        author_ink: Rc::new(default_author_ink),
        kinds: vec![
            (INSERTION.to_owned(), Rc::new(Look::underline)),
            (DELETION.to_owned(), Rc::new(Look::strike)),
            (FORMAT_CHANGE.to_owned(), Rc::new(Look::dotted_underline)),
        ],
    }
}

impl SuggestionsFeature {
    /// Draw each author's suggestions in the ink `ink` answers for their
    /// id. The default picks one of a few hues from the id.
    #[must_use]
    pub fn author_ink(
        mut self,
        ink: impl Fn(&str, &Theme) -> Color + 'static,
    ) -> SuggestionsFeature {
        self.author_ink = Rc::new(ink);
        self
    }

    /// How suggestions of `kind` look: [`INSERTION`], [`DELETION`],
    /// [`FORMAT_CHANGE`], or a kind of the application's own. `make` gets
    /// the author's ink and builds the look from it, so one look serves
    /// every author.
    ///
    /// A kind that is not built in is added: a mark of that name carrying
    /// a suggestion's id ([`ID_ATTR`]), drawn as `make` says. It is the
    /// place for a kind of change an extension records itself; the engine
    /// does not accept or reject it.
    #[must_use]
    pub fn look(
        mut self,
        kind: impl Into<String>,
        make: impl Fn(Ink) -> Look + 'static,
    ) -> SuggestionsFeature {
        let kind = kind.into();
        let make: MakeLook = Rc::new(make);
        match self.kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, look)) => *look = make,
            None => self.kinds.push((kind, make)),
        }
        self
    }
}

impl From<SuggestionsFeature> for Feature {
    fn from(built: SuggestionsFeature) -> Feature {
        let mut feature = Feature::new(FEATURE);
        for (kind, make) in &built.kinds {
            let spec = MarkSpec::with_attr(kind.clone(), AttrSpec::new(ID_ATTR, AttrKind::Str))
                .expansion(Expansion::None)
                .inclusive(false);
            let look = make(author_ink(built.author_ink.clone())).when(recorded);
            feature = feature.mark(spec, look);
        }
        let text = Effect::Writes(Writes::Text);
        feature
            .engine_command(
                CommandSpec::new(engine::INSERT_COMMAND)
                    .effect(text)
                    .decide(|read, _| matches!(read.selection(), Selection::Text { .. })),
                engine::suggest_insert,
            )
            .engine_command(
                CommandSpec::new(engine::DELETE_COMMAND)
                    .effect(text)
                    .decide(|read, _| matches!(read.selection(), Selection::Text { .. })),
                engine::suggest_delete,
            )
            .engine_command(
                CommandSpec::new(engine::FORMAT_COMMAND)
                    .effect(Effect::Writes(Writes::Formatting))
                    .decide(|read, _| {
                        matches!(read.selection(), sel @ Selection::Text { .. } if !sel.is_collapsed())
                    }),
                engine::suggest_format,
            )
            .engine_command(
                CommandSpec::new(engine::ACCEPT_COMMAND)
                    .effect(text)
                    .decide(decidable),
                |ed, args| engine::decide(ed, args, true),
            )
            .engine_command(
                CommandSpec::new(engine::REJECT_COMMAND)
                    .effect(text)
                    .decide(decidable),
                |ed, args| engine::decide(ed, args, false),
            )
            .plugin(&KEY, Suggesting::new)
    }
}

fn decidable(read: &Read<'_>, args: &CommandArgs) -> bool {
    match args.str("id") {
        Some(id) => engine::suggestion(read, id).is_some(),
        None => !engine::suggestions(read).is_empty(),
    }
}

fn recorded(inked: &Inked<'_>) -> bool {
    inked
        .mark()
        .and_then(|mark| mark.str_attr(ID_ATTR))
        .is_some_and(|id| inked.document().has_object(&engine::object_name(id)))
}

fn author_ink(ink: Rc<AuthorInk>) -> Ink {
    Ink::of(move |inked| {
        let author = inked
            .mark()
            .and_then(|mark| mark.str_attr(ID_ATTR))
            .and_then(|id| engine::author_of(inked.document(), id))
            .unwrap_or_default();
        ink(&author, inked.theme())
    })
}

const AUTHOR_HUES: [(u32, u32); 6] = [
    (0x1565c0, 0x90caf9),
    (0xc2185b, 0xf48fb1),
    (0x2e7d32, 0xa5d6a7),
    (0x6a1b9a, 0xce93d8),
    (0xb26a00, 0xffcc80),
    (0x00796b, 0x80cbc4),
];

fn default_author_ink(author: &str, theme: &Theme) -> Color {
    if author.is_empty() {
        return theme.decoration;
    }
    let hash = author.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    let (light, dark) = AUTHOR_HUES[hash as usize % AUTHOR_HUES.len()];
    Color::rgb(if theme.dark { dark } else { light })
}

/// The command that accepts suggestion `id` (`None`: every one), as one
/// Undo step.
pub fn accept(id: Option<&str>) -> Command {
    engine::accept_command(id)
}

/// The command that rejects suggestion `id` (`None`: every one), as one
/// Undo step.
pub fn reject(id: Option<&str>) -> Command {
    engine::reject_command(id)
}

const OWN_KEYS: [&str; 6] = ["author", "time", "format", "on", "deleted", "inserted"];

/// Write the application's own field `key` on suggestion `id`, inside
/// `edit`: it syncs, merges and undoes with the suggestion, and goes when
/// the suggestion is decided. Read it back with [`Suggestion::field`].
/// Answers whether it was written: not when there is no such suggestion,
/// or when `key` is one the suggestion keeps for itself (its author, time,
/// formatting change and the characters it marked).
///
/// # Errors
///
/// The store's error.
pub fn set_field(
    edit: &mut Edit<'_>,
    id: &str,
    key: &str,
    value: impl Into<AttrValue>,
) -> Result<bool, Error> {
    let name = engine::object_name(id);
    if OWN_KEYS.contains(&key) || !edit.doc().has_object(&name) {
        return Ok(false);
    }
    edit.object(&name).put(&[key], value)?;
    Ok(true)
}

/// The plugin that turns edits into suggestions while suggesting is on.
/// Off when the feature puts it on. Each suggestion is by the session's
/// author ([`crate::document::Session::author`]) and stamped with the
/// session's clock, read when the edit is made.
pub struct Suggesting {
    on: bool,
    next: Cell<u64>,
    salt: String,
}

impl fmt::Debug for Suggesting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Suggesting")
            .field("on", &self.on)
            .finish_non_exhaustive()
    }
}

impl Suggesting {
    fn new() -> Suggesting {
        Suggesting {
            on: false,
            next: Cell::new(0),
            salt: uuid::Uuid::new_v4().simple().to_string()[..8].to_owned(),
        }
    }

    /// Whether edits are recorded as suggestions.
    pub fn is_suggesting(&self) -> bool {
        self.on
    }

    /// Record edits as suggestions (`true`) or make them (`false`).
    pub fn set_suggesting(&mut self, on: bool) {
        self.on = on;
    }

    fn args(&self, read: &Read<'_>) -> CommandArgs {
        let next = self.next.get() + 1;
        self.next.set(next);
        CommandArgs::new()
            .with("author", read.author())
            .with("id", format!("{}-{next}", self.salt).as_str())
            .with(
                "time",
                AttrValue::Int(i64::try_from(read.time_ms()).unwrap_or(i64::MAX)),
            )
    }
}

fn custom(name: &str, args: CommandArgs) -> Option<Command> {
    Some(Command::Custom {
        name: name.into(),
        args,
    })
}

impl Plugin for Suggesting {
    fn allows(&self, request: &Request<'_>, read: &Read<'_>) -> Result<(), Rejection> {
        if !self.on {
            return Ok(());
        }
        match request {
            Request::Command(Command::MoveNode { .. }) => Err(Rejection::Plugin(
                "moving blocks is not suggested yet".into(),
            )),
            Request::Command(Command::Cut)
                if matches!(read.selection(), Selection::Text { .. }) =>
            {
                Err(Rejection::Plugin(
                    "cutting is not suggested yet; copy instead".into(),
                ))
            }
            _ => Ok(()),
        }
    }

    fn rewrite(&self, command: &Command, read: &Read<'_>) -> Option<Command> {
        let selection = read.selection();
        if !self.on || !matches!(selection, Selection::Text { .. }) {
            return None;
        }
        match command {
            Command::InsertText(text) => custom(
                engine::INSERT_COMMAND,
                self.args(read).with("text", text.as_str()),
            ),
            Command::Paste(payload) => custom(
                engine::INSERT_COMMAND,
                self.args(read).with("text", payload.text.as_str()),
            ),
            Command::DeleteBackward(g) | Command::DeleteForward(g) => {
                let direction = if matches!(command, Command::DeleteForward(_)) {
                    "forward"
                } else {
                    "backward"
                };
                let granularity = if *g == Granularity::Word {
                    "word"
                } else {
                    "grapheme"
                };
                custom(
                    engine::DELETE_COMMAND,
                    self.args(read)
                        .with("direction", direction)
                        .with("granularity", granularity),
                )
            }
            Command::ToggleFormat(mark) if !selection.is_collapsed() => {
                let mut args = self.args(read).with("mark", mark.name.as_str());
                if let Some(value) = mark.attrs.values().next().and_then(AttrValue::as_str) {
                    args = args.with("value", value);
                }
                custom(engine::FORMAT_COMMAND, args)
            }
            _ => None,
        }
    }
}
