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

crate::model::pub_for_internals_item! {
    /// What a plugin does with a command it is shown before it runs. The
    /// first plugin, in registration order, that answers anything but
    /// [`Interception::Pass`] decides; later plugins are not asked.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Interception {
        /// Not this plugin's business.
        Pass,
        /// Run this command instead. The replacement is *not* shown to the
        /// plugins after this one, and is what
        /// [`EnginePlugin::after_command`] is told about.
        Replace(Command),
        /// Refuse it: [`crate::engine::Editor::execute`] answers
        /// `Outcome::Rejected` and the document is untouched.
        /// [`Rejection::Plugin`] carries a reason of the plugin's own words.
        Reject(Rejection),
    }
}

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

crate::model::pub_for_internals_item! {
    /// The engine's own rules on one editor
    /// ([`crate::engine::Editor::add_plugin`]), open to suites that drive
    /// the engine (`internals`). An application's rules are a [`crate::Plugin`] on
    /// the document. Every method has a do-nothing default.
    pub trait EnginePlugin: Any {
        /// A name, unique among the editor's plugins: what
        /// [`crate::engine::Editor::remove_plugin`] takes and what a duplicate
        /// [`crate::engine::Editor::add_plugin`] is refused for.
        fn name(&self) -> &str;

        /// Register everything the plugin owns on the editor: its command
        /// handlers, its input rules, its keymap layer. Called by
        /// [`crate::engine::Editor::add_plugin`] **before** the plugin joins the
        /// list, so it cannot find itself among the installed plugins yet;
        /// anything it registers can.
        ///
        /// Returning `Err` leaves the plugin uninstalled, so a name clash is
        /// reported to the caller rather than half-applied: `add_plugin`
        /// calls [`Self::uninstall`] on a failed install, so whatever the
        /// plugin registered before the failure comes back off. It is
        /// therefore called with a plugin that is only *part* way installed,
        /// and must tolerate that — the editor's own removals do (they answer
        /// whether the name was there rather than failing).
        ///
        /// # Errors
        ///
        /// A [`PluginError`] when a name it registers is taken; the plugin is then not installed.
        fn install(&mut self, _editor: &mut Editor) -> PluginResult<()> {
            Ok(())
        }

        /// Take all of that back off. Called by
        /// [`crate::engine::Editor::remove_plugin`] once the plugin has left the
        /// list, and by [`crate::engine::Editor::add_plugin`] when [`Self::install`]
        /// fails part way. The five seams are separate registries — commands,
        /// input rules, keymap layers, atom codecs and the plugin list itself —
        /// and nothing else unwinds them, so a plugin that registers in [`Self::install`]
        /// and does not undo it here leaves its commands and rules behind.
        fn uninstall(&mut self, _editor: &mut Editor) {}

        /// Before a command runs. See [`Interception`].
        fn before_command(&mut self, _cmd: &Command, _editor: &Editor) -> Interception {
            Interception::Pass
        }

        /// After it ran. `ran` is the command that actually ran and
        /// `requested` the one the caller asked for — the same command
        /// unless an earlier plugin answered [`Interception::Replace`], which
        /// a plugin watching for a keystroke needs to see even when someone
        /// else turned it into something different.
        ///
        /// A command the *engine* refused reaches this hook, with
        /// `Outcome::Rejected` — a plugin that mirrors document state wants
        /// to know a `Lift` was answered `NothingToLift`. A command a plugin
        /// refused in [`Self::before_command`] does not: it never ran, and
        /// the plugin that refused it already knows. A command that failed
        /// with `Err` does not either.
        fn after_command(
            &mut self,
            _ran: &Command,
            _requested: &Command,
            _outcome: &Outcome,
            _editor: &Editor,
        ) {
        }

        /// The payload [`crate::engine::Command::Copy`] or [`crate::engine::Command::Cut`] is
        /// about to hand back, for the plugin to rewrite in place: the
        /// structured [`Fragment`], the HTML other applications read, and the
        /// plain text. Every plugin sees it, in registration order.
        ///
        /// This is where a plugin stamps what only it understands — a
        /// citation's source, an atom's metadata — onto the fragment and,
        /// after re-serializing with
        /// `crate::engine::to_html_with``(blocks, editor.document().schema(),
        /// editor.atom_codecs())`, onto the HTML, so a paste somewhere else
        /// can restore it. **Not** `crate::engine::to_html`, which knows no codecs
        /// and would write every atom back as the default `<span
        /// data-atom>`, undoing whatever spelling the application registered.
        ///
        /// [`crate::engine::Editor::copy_selection`] is the raw producer and does
        /// **not** run these hooks; the `Copy` and `Cut` commands do.
        ///
        /// [`Fragment`]: crate::model::Fragment
        fn on_copy(&mut self, _payload: &mut ClipboardPayload, _editor: &Editor) {}

        /// An incoming payload, before [`crate::engine::Command::Paste`] chooses
        /// between its fragment, its HTML and its plain text. Every plugin
        /// sees it, in registration order.
        ///
        /// A plugin strips here what its own [`Self::on_copy`] added (the
        /// model refuses an attribute the schema does not declare, so a
        /// stamped fragment has to be cleaned before it is inserted), rewrites
        /// or drops marks from foreign HTML, or — since it runs *before* the
        /// preference order — decodes the HTML itself and sets `fragment`,
        /// which is how an application overrides that order.
        fn on_paste(&mut self, _payload: &mut ClipboardPayload, _editor: &Editor) {}

        /// Where an input method's composition about to open at a caret goes
        /// ([`crate::engine::Editor::begin_composition`]): a plugin whose
        /// [`Self::before_command`] moves [`crate::engine::Command::InsertText`]
        /// typed at the caret somewhere else says where the composed text goes
        /// too, so an accented letter or a word from an input method lands
        /// where the plain letter does. The first plugin, in registration
        /// order, that answers decides. `None`, the default: at the caret.
        /// Asked for a collapsed text selection only.
        fn composition_at(&mut self, _editor: &Editor) -> Option<CompositionAt> {
            None
        }

        /// Before an input method's composition opens
        /// ([`crate::engine::Editor::begin_composition`] and
        /// [`crate::engine::Editor::resume_composition`]), with the selection it
        /// will replace. `Some` refuses it: the composition does not open,
        /// nothing is written, and the call answers `Outcome::Rejected` with
        /// this reason. The first plugin, in registration order, that refuses
        /// decides. Asked after [`Self::composition_at`] has moved the caret.
        fn before_composition(&mut self, _editor: &Editor) -> Option<Rejection> {
            None
        }

        /// The composition is being committed, by
        /// [`crate::engine::Editor::end_composition`] or by a command arriving
        /// while it is open, and `committed` is the range its text now holds
        /// (empty when it was cleared). A command answered here runs inside the
        /// composition's undo step, before the step closes, as a command a
        /// custom handler runs from inside another: plugins are not shown it.
        ///
        /// Every plugin is asked, in registration order, and their commands
        /// run in that order. When one is refused or fails, the composition is
        /// rolled back whole, as [`crate::engine::Editor::cancel_composition`]
        /// does, and the commit answers that refusal or error
        /// ([`crate::engine::Applied::composition_rolled_back`] when a merge
        /// forced the commit).
        ///
        /// `committed` holds only letters the composition wrote. When another
        /// replica's change ends a composition by putting text between its
        /// letters ([`crate::engine::Editor::merge`]), the hook is asked once
        /// for each unbroken stretch of composed letters left, first to last,
        /// all inside the one undo step; a range is resolved again before
        /// each ask, so a command for one stretch may change the text
        /// around the next. When none is left, it is asked once with an empty
        /// range.
        fn on_composition_commit(&mut self, _committed: Range, _editor: &Editor) -> Option<Command> {
            None
        }

        /// The composition's undo step is closed: `committed` is true when its
        /// text stayed, false when it was cancelled or rolled back. Every
        /// plugin sees it, in registration order.
        fn after_composition(&mut self, _committed: bool, _editor: &Editor) {}
    }
}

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

pub(crate) enum Installed {
    Plugin {
        name: &'static str,
        plugin: Box<dyn Hooks>,
    },
    Legacy(Box<dyn EnginePlugin>),
}

impl Installed {
    pub(crate) fn name(&self) -> &str {
        match self {
            Installed::Plugin { name, .. } => name,
            Installed::Legacy(plugin) => plugin.name(),
        }
    }

    fn plugin(&self) -> Option<&dyn Hooks> {
        match self {
            Installed::Plugin { plugin, .. } => Some(plugin.as_ref()),
            Installed::Legacy(_) => None,
        }
    }

    fn plugin_mut(&mut self) -> Option<&mut dyn Hooks> {
        match self {
            Installed::Plugin { plugin, .. } => Some(plugin.as_mut()),
            Installed::Legacy(_) => None,
        }
    }

    pub(crate) fn legacy(&self) -> Option<&dyn EnginePlugin> {
        match self {
            Installed::Legacy(plugin) => Some(plugin.as_ref()),
            Installed::Plugin { .. } => None,
        }
    }

    pub(crate) fn legacy_mut(&mut self) -> Option<&mut dyn EnginePlugin> {
        match self {
            Installed::Legacy(plugin) => Some(plugin.as_mut()),
            Installed::Plugin { .. } => None,
        }
    }

    fn named(&self, wanted: &str) -> Option<&dyn Any> {
        match self {
            Installed::Plugin { name, plugin } if *name == wanted => Some(plugin.as_any()),
            _ => None,
        }
    }

    fn named_mut(&mut self, wanted: &str) -> Option<&mut dyn Any> {
        match self {
            Installed::Plugin { name, plugin } if *name == wanted => Some(plugin.as_any_mut()),
            _ => None,
        }
    }
}

impl Editor {
    pub(crate) fn install_hooks(
        &mut self,
        name: &'static str,
        plugin: Box<dyn Hooks>,
    ) -> PluginResult<()> {
        if self.plugins.iter().any(|p| p.name() == name) {
            return Err(PluginError::PluginNameTaken(name.to_owned()));
        }
        self.plugins.push(Installed::Plugin { name, plugin });
        Ok(())
    }

    pub(crate) fn take_hooks(&mut self, name: &str) -> Option<Box<dyn Any>> {
        let i = self.plugins.iter().position(|p| p.named(name).is_some())?;
        match self.plugins.remove(i) {
            Installed::Plugin { plugin, .. } => Some(plugin.into_any()),
            Installed::Legacy(_) => None,
        }
    }

    pub(crate) fn hooks(&self, name: &str) -> Option<&dyn Any> {
        self.plugins.iter().find_map(|p| p.named(name))
    }

    pub(crate) fn hooks_mut(&mut self, name: &str) -> Option<&mut dyn Any> {
        self.plugins.iter_mut().find_map(|p| p.named_mut(name))
    }

    pub(crate) fn has_new_plugins(&self) -> bool {
        self.plugins.iter().any(|p| p.plugin().is_some())
    }

    fn with_plugins<T>(&mut self, f: impl FnOnce(&mut [Installed], &mut Editor) -> T) -> T {
        let mut plugins = std::mem::take(&mut self.plugins);
        let out = f(&mut plugins, self);
        plugins.append(&mut self.plugins);
        self.plugins = plugins;
        out
    }

    pub(crate) fn allowed(&self, request: &Request<'_>) -> std::result::Result<(), Rejection> {
        for plugin in self.plugins.iter().filter_map(Installed::plugin) {
            plugin.allows(request, self)?;
        }
        Ok(())
    }

    pub(crate) fn rewritten(&self, command: &Command) -> Option<Command> {
        self.plugins
            .iter()
            .filter_map(Installed::plugin)
            .find_map(|plugin| plugin.rewrite(command, self))
    }

    pub(crate) fn intercept(&mut self, cmd: Command) -> std::result::Result<Command, Rejection> {
        self.allowed(&Request::Command(&cmd))?;
        self.with_plugins(|plugins, editor| {
            for installed in plugins.iter_mut() {
                match installed {
                    Installed::Plugin { plugin, .. } => {
                        if let Some(next) = plugin.rewrite(&cmd, editor) {
                            return Ok(next);
                        }
                    }
                    Installed::Legacy(plugin) => match plugin.before_command(&cmd, editor) {
                        Interception::Pass => {}
                        Interception::Replace(next) => return Ok(next),
                        Interception::Reject(reason) => return Err(reason),
                    },
                }
            }
            Ok(cmd)
        })
    }

    pub(crate) fn before_edit(&mut self, request: &Request<'_>) {
        if !self.has_new_plugins() {
            return;
        }
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut().filter_map(Installed::plugin_mut) {
                plugin.before_edit(request, editor);
            }
        });
    }

    pub(crate) fn after_edit(&mut self, followed: Followed<'_>, since: ChangeMark) -> Result<()> {
        if !self.has_new_plugins() {
            return Ok(());
        }
        self.sync_doc_selection();
        let mark = self.doc.change_mark();
        let out = self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut().filter_map(Installed::plugin_mut) {
                plugin.after_edit(editor, followed, since)?;
            }
            Ok(())
        });
        if self.doc.change_mark() != mark {
            self.follow_recorded_selection();
        }
        out
    }

    pub(crate) fn finished(&mut self, request: &Request<'_>, outcome: &Outcome) {
        if !self.has_new_plugins() {
            return;
        }
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut().filter_map(Installed::plugin_mut) {
                plugin.finished(request, outcome, editor);
            }
        });
    }

    pub(crate) fn announce(&mut self, ran: &Command, requested: &Command, outcome: &Outcome) {
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut().filter_map(Installed::legacy_mut) {
                plugin.after_command(ran, requested, outcome, editor);
            }
        });
        self.finished(&Request::Command(requested), outcome);
    }

    pub(crate) fn plugin_composition_at(&mut self) -> Option<CompositionAt> {
        self.with_plugins(|plugins, editor| {
            plugins.iter_mut().find_map(|installed| match installed {
                Installed::Plugin { plugin, .. } => plugin.composition_at(editor),
                Installed::Legacy(plugin) => plugin.composition_at(editor),
            })
        })
    }

    pub(crate) fn plugin_before_composition(&mut self) -> Option<Rejection> {
        if let Err(refused) = self.allowed(&Request::Composition) {
            return Some(refused);
        }
        self.with_plugins(|plugins, editor| {
            plugins
                .iter_mut()
                .filter_map(Installed::legacy_mut)
                .find_map(|plugin| plugin.before_composition(editor))
        })
    }

    pub(crate) fn plugin_composition_commit(
        &mut self,
        committed: Range,
    ) -> Result<Option<Rejection>> {
        self.doc.begin_command();
        let ran = self.plugin_composition_commit_step(committed);
        self.doc.end_command();
        ran
    }

    fn plugin_composition_commit_step(&mut self, committed: Range) -> Result<Option<Rejection>> {
        let commands = self.with_plugins(|plugins, editor| {
            plugins
                .iter_mut()
                .filter_map(Installed::legacy_mut)
                .filter_map(|plugin| plugin.on_composition_commit(committed, editor))
                .collect::<Vec<_>>()
        });
        for command in commands {
            self.depth += 1;
            let ran = self.execute(command);
            self.depth -= 1;
            match ran? {
                Outcome::Rejected(reason) => return Ok(Some(reason)),
                Outcome::Applied(_) | Outcome::Forward(_) => {}
            }
        }
        let since = self
            .composition_since
            .unwrap_or_else(|| self.doc.change_mark());
        self.after_edit(
            Followed {
                request: Request::Composition,
                ran: None,
                committed: Some(committed),
            },
            since,
        )?;
        Ok(None)
    }

    pub(crate) fn plugin_after_composition(&mut self, ended: Option<Rejection>) {
        self.composition_since = None;
        self.with_plugins(|plugins, editor| {
            for plugin in plugins.iter_mut().filter_map(Installed::legacy_mut) {
                plugin.after_composition(ended.is_none(), editor);
            }
        });
        let outcome = match ended {
            None => Outcome::Applied(Applied::default()),
            Some(reason) => Outcome::Rejected(reason),
        };
        self.finished(&Request::Composition, &outcome);
    }

    pub(crate) fn transform_copy(&mut self, payload: &mut ClipboardPayload) {
        self.with_plugins(|plugins, editor| {
            for installed in plugins.iter_mut() {
                match installed {
                    Installed::Plugin { plugin, .. } => plugin.on_copy(payload, editor),
                    Installed::Legacy(plugin) => plugin.on_copy(payload, editor),
                }
            }
        });
    }

    pub(crate) fn transform_paste(&mut self, payload: &mut ClipboardPayload) {
        self.with_plugins(|plugins, editor| {
            for installed in plugins.iter_mut() {
                match installed {
                    Installed::Plugin { plugin, .. } => {
                        plugin.on_paste(payload, editor);
                    }
                    Installed::Legacy(plugin) => plugin.on_paste(payload, editor),
                }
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
