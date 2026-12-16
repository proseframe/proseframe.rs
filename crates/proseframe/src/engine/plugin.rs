//! Plugins: an application's rules layered on the command loop.
//!
//! The shape is the view's `Extension` (`proseframe::view`): one trait
//! with default no-op methods, an ordered list per document, no
//! registration tables of string keys.
//!
//! # What a plugin is asked
//!
//! A [`Plugin`] is asked, in this order, about every command and every
//! input method's composition (a [`Request`]):
//!
//! 1. [`Plugin::allows`]: may this happen here? It only reads, so
//!    [`crate::Document::can`] asks it too, and a button for a refused
//!    edit looks disabled. Every plugin is asked before any plugin
//!    rewrites, so the order of plugins does not decide whether a refusal
//!    counts.
//! 2. [`Plugin::rewrite`]: run something else instead? It only reads too,
//!    so `can` follows the rewrite. The first plugin that answers wins.
//! 3. [`Plugin::before_edit`]: note what the edit is about to change.
//! 4. The command runs.
//! 5. [`Plugin::after_edit`]: write a follow-up through the same writer
//!    [`crate::Document::edit`] hands code ([`crate::document::Edit`]).
//!    The writes join the command's Undo entry, so one Undo takes back
//!    both; an error rolls the whole step back.
//! 6. [`Plugin::finished`]: the outcome, whatever it was.
//!
//! A composition is asked [`Plugin::allows`] as typing when it opens, and
//! [`Plugin::before_edit`] before it writes anything. When it is
//! committed, [`Plugin::after_edit`] gets the range its text holds
//! ([`crate::document::FollowUp::committed`]), inside the composition's Undo
//! entry. [`Plugin::finished`] follows once it is committed or canceled.
//!
//! A plugin is installed on the document under a [`PluginKey`]
//! ([`crate::Document::add_plugin`]), and the key reaches its state again
//! ([`crate::Document::plugin`], [`crate::Document::plugin_mut`]).
//!
//! Plugins are not run on a teammate's change: Automerge or Yrs combines
//! it. A command run from inside another, or from a plugin's
//! [`Plugin::after_edit`], is not asked again.
//!
//! # What a plugin is not asked about
//!
//! A plugin is asked about every command: one run from code, a key the
//! keymap binds, a typed character, a paste. It is **not** asked about
//! these, which move the selection or change the document without a
//! command:
//!
//! | path | what changes |
//! |---|---|
//! | a drag selection, and the range an input method replaces or corrects | the selection |
//! | a view extension's `set_selection` | the selection |
//! | a teammate's change | the document, merged by Automerge or Yrs |
//!
//! The text an input method marks while composing, before the commit, is
//! not shown to plugins either: it is the input method's and it changes on
//! every key.
//!
//! A plugin that must not be bypassed by these paths can watch
//! [`Plugin::finished`] and the document's changes
//! ([`crate::Document::observe`]), and repair rather than veto.
//!
//! [`Plugin`]: crate::document::Plugin
//! [`Plugin::after_edit`]: crate::document::Plugin::after_edit
//! [`Plugin::allows`]: crate::document::Plugin::allows
//! [`Plugin::before_edit`]: crate::document::Plugin::before_edit
//! [`Plugin::finished`]: crate::document::Plugin::finished
//! [`Plugin::rewrite`]: crate::document::Plugin::rewrite
//! [`PluginKey`]: crate::document::PluginKey

use std::any::Any;
use std::fmt;

use crate::engine::clipboard::ClipboardPayload;
use crate::engine::command::{Applied, Command, Effect, Outcome, Writes};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::model::{ChangeMark, Range, Result};

/// Why a plugin or a command handler could not be registered. Never a
/// user's doing: two plugins claiming one name is a programming error, so
/// it is reported rather than silently overwriting.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginError {
    /// A plugin with this name is already installed.
    PluginNameTaken(String),
    /// A command is already registered under this name.
    CommandNameTaken(String),
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::PluginNameTaken(name) => {
                write!(f, "a plugin named {name} is already installed")
            }
            PluginError::CommandNameTaken(name) => {
                write!(f, "a command named {name} is already registered")
            }
        }
    }
}

impl std::error::Error for PluginError {}

/// What a registration answers: `Ok` or the name that was taken.
pub type PluginResult<T> = std::result::Result<T, PluginError>;

/// Where [`crate::document::Plugin::composition_at`] sends a composition.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompositionAt {
    /// The caret position the composition starts at.
    pub pos: usize,
    /// Text typed there first, in the composition's undo step: what the
    /// plugin's typing rule types with a key there (a space its drawn text
    /// shows and the stored text needs). Empty for none.
    pub lead: String,
}

impl CompositionAt {
    /// Compose at `pos`, with nothing typed first.
    pub fn at(pos: usize) -> CompositionAt {
        CompositionAt {
            pos,
            lead: String::new(),
        }
    }

    /// Type `lead` at the position first.
    #[must_use]
    pub fn with_lead(mut self, lead: impl Into<String>) -> CompositionAt {
        self.lead = lead.into();
        self
    }
}

/// What a [`crate::document::Plugin`] is asked about: a command, or an input method's
/// composition.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Request<'a> {
    /// A command, as the caller asked for it: a key, a button or
    /// [`crate::Document::execute`].
    Command(&'a Command),
    /// An input method's composition: asked as typing.
    Composition,
}

impl Request<'_> {
    /// What the request does to the document: a composition writes text;
    /// a command does what [`Command::effect`] says. A
    /// [`Command::Custom`] command's registered effect is
    /// [`crate::document::Read::effect`]'s answer.
    pub fn effect(&self) -> Effect {
        match self {
            Request::Command(command) => command.effect(),
            Request::Composition => Effect::Writes(Writes::Text),
        }
    }

    /// The command asked for; `None` for a composition.
    pub fn command(&self) -> Option<&Command> {
        match self {
            Request::Command(command) => Some(command),
            Request::Composition => None,
        }
    }
}

pub(crate) trait Hooks {
    fn allows(&self, request: &Request<'_>, editor: &Editor) -> std::result::Result<(), Rejection>;
    fn rewrite(&self, command: &Command, editor: &Editor) -> Option<Command>;
    fn before_edit(&mut self, request: &Request<'_>, editor: &Editor);
    fn after_edit(
        &mut self,
        editor: &mut Editor,
        followed: Followed<'_>,
        since: ChangeMark,
    ) -> Result<()>;
    fn finished(&mut self, request: &Request<'_>, outcome: &Outcome, editor: &Editor);
    fn on_copy(&mut self, payload: &mut ClipboardPayload, editor: &Editor);
    fn on_paste(&mut self, payload: &mut ClipboardPayload, editor: &Editor);
    fn composition_at(&self, editor: &Editor) -> Option<CompositionAt>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

#[derive(Clone, Copy)]
pub(crate) struct Followed<'a> {
    pub(crate) request: Request<'a>,
    pub(crate) ran: Option<&'a Command>,
    pub(crate) committed: Option<Range>,
}

pub(crate) struct Installed {
    name: &'static str,
    hooks: Box<dyn Hooks>,
}

impl Installed {
    pub(crate) fn name(&self) -> &str {
        self.name
    }
}

impl Editor {
    pub(crate) fn install_hooks(
        &mut self,
        name: &'static str,
        hooks: Box<dyn Hooks>,
    ) -> PluginResult<()> {
        if self.plugins.iter().any(|p| p.name == name) {
            return Err(PluginError::PluginNameTaken(name.to_owned()));
        }
        self.plugins.push(Installed { name, hooks });
        Ok(())
    }

    pub(crate) fn take_hooks(&mut self, name: &str) -> Option<Box<dyn Any>> {
        let i = self.plugins.iter().position(|p| p.name == name)?;
        Some(self.plugins.remove(i).hooks.into_any())
    }

    pub(crate) fn hooks(&self, name: &str) -> Option<&dyn Any> {
        self.plugins
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.hooks.as_any())
    }

    pub(crate) fn hooks_mut(&mut self, name: &str) -> Option<&mut dyn Any> {
        self.plugins
            .iter_mut()
            .find(|p| p.name == name)
            .map(|p| p.hooks.as_any_mut())
    }

    fn with_plugins<T>(&mut self, f: impl FnOnce(&mut [Installed], &mut Editor) -> T) -> T {
        let mut plugins = std::mem::take(&mut self.plugins);
        let out = f(&mut plugins, self);
        plugins.append(&mut self.plugins);
        self.plugins = plugins;
        out
    }

    pub(crate) fn allowed(&self, request: &Request<'_>) -> std::result::Result<(), Rejection> {
        for plugin in &self.plugins {
            plugin.hooks.allows(request, self)?;
        }
        Ok(())
    }

    pub(crate) fn rewritten(&self, command: &Command) -> Option<Command> {
        self.plugins
            .iter()
            .find_map(|plugin| plugin.hooks.rewrite(command, self))
    }

    pub(crate) fn intercept(&mut self, cmd: Command) -> std::result::Result<Command, Rejection> {
        self.allowed(&Request::Command(&cmd))?;
        Ok(self.rewritten(&cmd).unwrap_or(cmd))
    }

    pub(crate) fn before_edit(&mut self, request: &Request<'_>) {
        if self.plugins.is_empty() {
            return;
        }
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut() {
                plugin.hooks.before_edit(request, editor);
            }
        });
    }

    pub(crate) fn after_edit(&mut self, followed: Followed<'_>, since: ChangeMark) -> Result<()> {
        if self.plugins.is_empty() {
            return Ok(());
        }
        self.sync_doc_selection();
        let mark = self.doc.change_mark();
        let out = self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut() {
                plugin.hooks.after_edit(editor, followed, since)?;
            }
            Ok(())
        });
        if self.doc.change_mark() != mark {
            self.follow_recorded_selection();
        }
        out
    }

    pub(crate) fn finished(&mut self, request: &Request<'_>, outcome: &Outcome) {
        if self.plugins.is_empty() {
            return;
        }
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut() {
                plugin.hooks.finished(request, outcome, editor);
            }
        });
    }

    pub(crate) fn plugin_composition_at(&self) -> Option<CompositionAt> {
        self.plugins
            .iter()
            .find_map(|plugin| plugin.hooks.composition_at(self))
    }

    pub(crate) fn plugin_composition_commit(&mut self, committed: Range) -> Result<()> {
        self.doc.begin_command();
        let since = self
            .composition_since
            .unwrap_or_else(|| self.doc.change_mark());
        let ran = self.after_edit(
            Followed {
                request: Request::Composition,
                ran: None,
                committed: Some(committed),
            },
            since,
        );
        self.doc.end_command();
        ran
    }

    pub(crate) fn plugin_after_composition(&mut self, ended: Option<Rejection>) {
        self.composition_since = None;
        let outcome = match ended {
            None => Outcome::Applied(Applied::default()),
            Some(reason) => Outcome::Rejected(reason),
        };
        self.finished(&Request::Composition, &outcome);
    }

    pub(crate) fn transform_copy(&mut self, payload: &mut ClipboardPayload) {
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut() {
                plugin.hooks.on_copy(payload, editor);
            }
        });
    }

    pub(crate) fn transform_paste(&mut self, payload: &mut ClipboardPayload) {
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut() {
                plugin.hooks.on_paste(payload, editor);
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod counted {
    use std::cell::Cell;

    thread_local! {
        pub(crate) static RUNS: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn ran() {
        RUNS.with(|n| n.set(n.get() + 1));
    }
}

#[cfg(not(test))]
pub(crate) mod counted {
    pub(crate) fn ran() {}
}
