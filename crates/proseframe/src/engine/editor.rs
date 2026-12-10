//! The editor: a document plus selection, stored marks, composition state
//! and surface configuration, driven by [`Command`]s.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use crate::model::{
    Change, Cursor, Document, Expansion, Mark, PositionedBlock, Range, Result, TextRun, TokenRole,
};

use crate::engine::command::{
    Access, Applied, Command, CommandArgs, CommandEffects, CommandSpec, CommandStep, Effect,
    Outcome, RolledBack, Writes,
};
use crate::engine::composition::KeptSelection;
use crate::engine::config::{Rejection, SurfaceConfig};
use crate::engine::hidden::{Hidden, HiddenText, Hiding};
use crate::engine::html::{AtomCodecs, InstanceCodec};
use crate::engine::input_rules::InputRules;
use crate::engine::keymap::Keystroke;
use crate::engine::plugin::{
    EnginePlugin, Followed, Installed, PluginError, PluginResult, Request,
};
use crate::engine::selection::{Collapse, Selection};

#[derive(Clone, Debug)]
pub(crate) struct Composition {
    pub(crate) range: Range,
    before: Cursor,
    after: Cursor,
    letters: Vec<Cursor>,
    pub(crate) marks: BTreeSet<Mark>,
    text: String,
    formatting: BTreeSet<Mark>,
}

pub(crate) type DrawnEnd = (bool, Cursor, String);

/// The editing engine for one document on one surface. See the crate docs
/// for the state model.
pub struct Editor {
    pub(crate) doc: Document,
    pub(crate) selection: Selection,
    pub(crate) stored_marks: Option<BTreeSet<Mark>>,
    pub(crate) composition: Option<Composition>,
    pub(crate) config: SurfaceConfig,
    pub(crate) now_ms: u64,
    pub(crate) last_input_rule: Option<crate::engine::input_rules::InputRuleUndo>,
    pub(crate) commit_may_join: Option<(usize, usize)>,
    pub(crate) composition_undo_start: Option<usize>,
    pub(crate) composition_restore: Option<KeptSelection>,
    pub(crate) ends_before_edit: Option<Vec<DrawnEnd>>,
    pub(crate) custom: HashMap<String, Rc<CustomCommand>>,
    pub(crate) plugins: Vec<Installed>,
    pub(crate) input_rules: InputRules,
    pub(crate) atom_codecs: AtomCodecs,
    pub(crate) depth: usize,
    pub(crate) nested_changes: Vec<Change>,
    pub(crate) placing_later: bool,
    pub(crate) near: std::cell::RefCell<Option<Vec<std::ops::Range<usize>>>>,
    pub(crate) dry_run: bool,
    pub(crate) hiding: Rc<Hiding>,
    pub(crate) bound: Option<crate::engine::binding::Binding>,
    pub(crate) drawn_stored: bool,
    pub(crate) access: Access,
    pub(crate) specs: HashMap<String, CommandSpec>,
    pub(crate) asking: std::cell::Cell<bool>,
    pub(crate) composition_since: Option<crate::model::ChangeMark>,
    pub(crate) author: String,
}

pub(crate) type CustomCommand = dyn Fn(&mut Editor, &CommandArgs) -> Result<CommandStep>;

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor")
            .field("surface", &self.config.name)
            .field("selection", &self.selection)
            .field("stored_marks", &self.stored_marks)
            .field("composition", &self.composition.as_ref().map(|c| c.range))
            .field("document", &self.doc)
            .finish()
    }
}

impl Editor {
    /// An editor over a fresh, empty document on the Automerge store.
    /// Only with the `automerge` feature; without it, build the document
    /// on a store and hand it to
    /// [`Editor::with_document`] (`Editor::with_document(Document::in_memory(),
    /// config)`).
    #[cfg(feature = "automerge")]
    pub fn new(config: SurfaceConfig) -> Editor {
        Editor::with_document(Document::new(), config)
    }

    /// An editor over an existing document. The caret starts at position 1
    /// (the start of the root block), or at the document's recorded
    /// selection if it has one.
    ///
    /// The document's undo history is kept, and **closed**
    /// ([`Document::close_history`]): the first change made here starts
    /// an entry of its own rather than joining the last edit that built
    /// the document, however near it lands. A ProseMirror editor over a
    /// document starts with a history of its own; this is the part of that
    /// the kept history needs.
    pub fn with_document(doc: Document, config: SurfaceConfig) -> Editor {
        let mut editor = Editor {
            doc,
            selection: Selection::caret(1),
            stored_marks: None,
            composition: None,
            config,
            now_ms: 0,
            author: String::new(),
            last_input_rule: None,
            commit_may_join: None,
            composition_undo_start: None,
            composition_restore: None,
            ends_before_edit: None,
            custom: HashMap::new(),
            plugins: Vec::new(),
            input_rules: InputRules::defaults(),
            atom_codecs: AtomCodecs::none(),
            depth: 0,
            nested_changes: Vec::new(),
            placing_later: false,
            near: std::cell::RefCell::new(None),
            dry_run: false,
            hiding: Rc::new(Hiding::new()),
            bound: None,
            drawn_stored: false,
            access: Access::Writable,
            specs: HashMap::new(),
            asking: std::cell::Cell::new(false),
            composition_since: None,
        };
        editor.selection = match editor.doc.recorded_selection() {
            Some(record) => editor.selection_from_record(record),
            None => editor.resolve_selection(Selection::caret(1)),
        };
        editor.sync_doc_selection();
        editor.doc.take_changes();
        editor.doc.close_history();
        editor
    }

    /// Hide what `provider` answers, registered under `name`
    /// ([`crate::engine::hidden`]): replaces what was registered under the
    /// name, in its place, or goes after everything already registered.
    /// Answers what it replaced.
    ///
    /// A caret or a selection end that is now inside hidden text moves to
    /// its edge. The layout showing this editor takes the change in at its
    /// next sync, as one change.
    pub fn set_hidden_text(
        &mut self,
        name: impl Into<String>,
        provider: Rc<dyn HiddenText>,
    ) -> Option<Rc<dyn HiddenText>> {
        let previous = self.hiding.set(name.into(), provider);
        self.unhide_selection();
        previous
    }

    /// Stop hiding what is registered under `name`.
    pub fn remove_hidden_text(&mut self, name: &str) -> Option<Rc<dyn HiddenText>> {
        let previous = self.hiding.remove(name);
        if previous.is_some() {
            self.unhide_selection();
        }
        previous
    }

    /// The providers' answers changed for a reason of the application's
    /// own (a layer switched off, a section folded): every provider is
    /// asked again, a selection now inside hidden text moves to its edge,
    /// and the layout takes the new answer in at its next sync, as one
    /// change. A change to the document needs no call: the providers are
    /// asked again after every one.
    pub fn rehide(&mut self) {
        if self.hiding.is_active() {
            self.hiding.changed();
            self.unhide_selection();
        }
    }

    /// What is hidden in the document as it stands
    /// ([`crate::engine::hidden::Hidden`]): empty unless a provider is
    /// installed.
    pub fn hidden(&self) -> Rc<Hidden> {
        match self.near.borrow().as_deref() {
            Some(near) => self.hiding.resolve_first(&self.doc, near),
            None => self.hiding.resolve(&self.doc),
        }
    }

    /// The providers and their last answer, as the layout shares them
    /// (`crate::extension::layout::DocumentLayout::set_hiding`).
    pub fn hiding(&self) -> &Rc<Hiding> {
        &self.hiding
    }

    /// Draw what `provider` answers, registered under `name`
    /// ([`crate::engine::drawn`]): replaces what was registered under the
    /// name, in its place, or goes after everything already registered.
    /// Answers what it replaced. The layout showing this editor takes the
    /// change in at its next sync.
    pub fn set_drawn_text(
        &mut self,
        name: impl Into<String>,
        provider: Rc<dyn crate::engine::drawn::DrawnText>,
    ) -> Option<Rc<dyn crate::engine::drawn::DrawnText>> {
        let previous = self.hiding.set_drawn(name.into(), provider);
        self.redraw_selection();
        previous
    }

    /// Stop drawing what is registered under `name`.
    pub fn remove_drawn_text(
        &mut self,
        name: &str,
    ) -> Option<Rc<dyn crate::engine::drawn::DrawnText>> {
        let previous = self.hiding.remove_drawn(name);
        if previous.is_some() {
            self.redraw_selection();
        }
        previous
    }

    /// The drawn-text providers' answers changed for a reason of the
    /// application's own (a style switched, a library edited): every
    /// provider is asked again, and the layout takes the new answer in at
    /// its next sync. A change to the document needs no call: the
    /// providers are asked again after every one.
    pub fn redraw(&mut self) {
        if self.hiding.draws() {
            self.hiding.redrawn();
            self.redraw_selection();
        }
    }

    /// What is drawn in the document as it stands
    /// ([`crate::engine::drawn::Drawn`]): empty unless a provider is
    /// installed or a preview set.
    pub fn drawn(&self) -> Rc<crate::engine::drawn::Drawn> {
        match self.near.borrow().as_deref() {
            Some(near) => self.hiding.drawn_first(&self.doc, near),
            None => self.hiding.drawn(&self.doc),
        }
    }

    pub(crate) fn hidden_around(&self, from: usize, to: usize) -> Rc<Hidden> {
        if self.near.borrow().is_some() {
            return self.hidden();
        }
        match self.blocks_around(from, to) {
            Some(near) => self
                .hiding
                .resolve_first(&self.doc, std::slice::from_ref(&near)),
            None => self.hidden(),
        }
    }

    pub(crate) fn drawn_around(&self, from: usize, to: usize) -> Rc<crate::engine::drawn::Drawn> {
        if self.near.borrow().is_some() {
            return self.drawn();
        }
        match self.blocks_around(from, to) {
            Some(near) => self
                .hiding
                .drawn_first(&self.doc, std::slice::from_ref(&near)),
            None => self.drawn(),
        }
    }

    pub(crate) fn drawn_spanned(&self, selection: &Selection) -> Rc<crate::engine::drawn::Drawn> {
        if self.near.borrow().is_some() {
            return self.drawn();
        }
        match self.blocks_spanned(selection) {
            Some(near) => self
                .hiding
                .drawn_first(&self.doc, std::slice::from_ref(&near)),
            None => self.drawn(),
        }
    }

    /// Draw `preview` where it says, replacing the preview there was;
    /// `None` takes it away ([`crate::engine::drawn`], "A preview"). It
    /// is not text: the selection, the document, its history and every
    /// provider's answer stay as they are, and the layout showing this
    /// editor lays out again only the blocks the preview left and entered,
    /// at its next sync. So a host replaces it as often as what it
    /// previews changes, every keystroke.
    ///
    /// The preview follows the text from here on: an edit or a merge
    /// before it moves it. A position that is no caret position of a
    /// textblock's text, or is inside hidden text, draws nothing.
    pub fn set_drawn_preview(&mut self, preview: Option<crate::engine::drawn::DrawnPreview>) {
        self.hiding.set_drawn_preview(&self.doc, preview);
    }

    /// The preview where it is drawn now ([`Self::set_drawn_preview`]):
    /// its position followed through the edits since, its offset at most
    /// the run there. `None` when none is set or it draws nothing.
    pub fn drawn_preview(&self) -> Option<crate::engine::drawn::DrawnPreview> {
        self.drawn().preview().cloned()
    }

    /// The text selection's two ends, `(anchor, head)`, each a position
    /// and its offset into the run drawn there
    /// ([`crate::engine::drawn::TextEnd`]): 0 before a run, its length
    /// after it, anything between among its characters.
    /// [`Selection::text_ends`] of the selection; for any selection that
    /// is not a text selection, the positions [`Selection::anchor`] and
    /// [`Selection::head`] at offset 0.
    pub fn selection_ends(&self) -> (crate::engine::drawn::TextEnd, crate::engine::drawn::TextEnd) {
        self.selection.text_ends()
    }

    fn redraw_selection(&mut self) {
        let selection = self.resolve_selection(self.selection.clone());
        if selection != self.selection {
            self.selection = selection;
            self.sync_doc_selection();
        }
    }

    fn unhide_selection(&mut self) {
        let selection = self.resolve_selection(self.selection.clone());
        if selection != self.selection {
            self.selection = selection;
            self.stored_marks = None;
            self.sync_doc_selection();
        }
    }

    crate::model::pub_for_internals_item! {
        /// Install a plugin: [`EnginePlugin::install`] runs first, so the
        /// plugin can register its commands, input rules and keymap layer,
        /// and then it joins the list. Plugins are consulted in the order
        /// they were added; see [`crate::engine::plugin`] for the hooks and the
        /// borrow rules.
        ///
        /// Refused with [`PluginError::PluginNameTaken`] when a plugin of
        /// that name is already installed, and with whatever `install`
        /// returned when that fails; either way nothing is added, and a
        /// failed `install` has [`EnginePlugin::uninstall`] run on it so
        /// whatever it managed to register first comes back off.
        ///
        /// # Errors
        ///
        /// [`PluginError::PluginNameTaken`], and
        /// whatever the plugin's [`EnginePlugin::install`] answers.
        pub fn add_plugin(&mut self, plugin: Box<dyn EnginePlugin>) -> PluginResult<()> {
            let mut plugin = plugin;
            if self.plugins.iter().any(|p| p.name() == plugin.name()) {
                return Err(PluginError::PluginNameTaken(plugin.name().to_owned()));
            }
            if let Err(e) = plugin.install(self) {
                plugin.uninstall(self);
                return Err(e);
            }
            self.plugins.push(Installed::Legacy(plugin));
            Ok(())
        }
    }

    crate::model::pub_for_internals_item! {
        /// Remove the first plugin with this name, call
        /// [`EnginePlugin::uninstall`] on it, and hand it back.
        pub fn remove_plugin(&mut self, name: &str) -> Option<Box<dyn EnginePlugin>> {
            let i = self
                .plugins
                .iter()
                .position(|p| p.legacy().is_some_and(|p| p.name() == name))?;
            let Installed::Legacy(mut plugin) = self.plugins.remove(i) else {
                unreachable!("the position is a legacy plugin's")
            };
            plugin.uninstall(self);
            Some(plugin)
        }
    }

    /// The installed plugins' names, in order.
    pub fn plugin_names(&self) -> Vec<&str> {
        self.plugins.iter().map(Installed::name).collect()
    }

    /// The input rules this editor runs. Starts as
    /// [`InputRules::defaults`]; `SurfaceConfig::input_rules` still says
    /// whether they run at all.
    pub fn input_rules(&self) -> &InputRules {
        &self.input_rules
    }

    /// The input rules, to add, remove or reorder
    /// ([`crate::engine::input_rules::InputRule`]).
    ///
    /// They live on the editor rather than in [`SurfaceConfig`] because a
    /// rule is behavior, not data: the config stays `Clone + Debug` and
    /// serializable, and two surfaces can share a config while running
    /// different rules.
    pub fn input_rules_mut(&mut self) -> &mut InputRules {
        &mut self.input_rules
    }

    /// Register the HTML codec for an inline atom **family**: every atom
    /// of that family is written as the codec's element instead of the
    /// default `<span data-atom>`, and elements the codec claims are read
    /// back as atoms of it. Answers the codec it replaced.
    ///
    /// This is the seam a citation plugin uses to emit `<cite data-key>`
    /// and to read a reference manager's `<cite>` off the pasteboard; see
    /// [`crate::engine::html::InstanceCodec`].
    pub fn register_atom_codec(
        &mut self,
        family: impl Into<String>,
        codec: Rc<dyn InstanceCodec>,
    ) -> Option<Rc<dyn InstanceCodec>> {
        self.atom_codecs.set(family, codec)
    }

    /// Forget a family's codec.
    pub fn unregister_atom_codec(&mut self, family: &str) -> Option<Rc<dyn InstanceCodec>> {
        self.atom_codecs.remove(family)
    }

    /// The atom codecs registered on this editor.
    pub fn atom_codecs(&self) -> &AtomCodecs {
        &self.atom_codecs
    }

    fn held_to_moving(&self, effect: Effect) -> Option<Rejection> {
        match effect {
            Effect::Moves => Some(Rejection::NotAMove),
            Effect::MovesOrWrites(_) if self.access == Access::ReadOnly => {
                Some(Rejection::ReadOnly)
            }
            Effect::MovesOrWrites(_) | Effect::History | Effect::Writes(_) => None,
        }
    }

    pub(crate) fn writes_here(&self, cmd: &Command) -> bool {
        match cmd {
            Command::MoveBy {
                unit: crate::engine::MoveUnit::Grapheme,
                direction: crate::engine::Direction::Forward,
                extend: false,
            } => self.mark_to_exit().is_some(),
            Command::CodeBlockArrow { direction } => self.code_block_arrow_writes(*direction),
            _ => false,
        }
    }

    /// Register a named handler, callable as
    /// `Command::Custom { name, args }` and bindable to a key.
    ///
    /// Refused with [`PluginError::CommandNameTaken`] when the name is
    /// already registered: two plugins fighting over one name is a
    /// programming error, and silently replacing the other one's handler
    /// is the worst way to find out. [`Self::replace_command`] takes a
    /// name over deliberately.
    ///
    /// The handler runs inside the engine's own dispatch, so it gets
    /// exactly what a built-in gets: one undo entry (rolled back whole if
    /// it returns `Err` or [`CommandStep::Rejected`]), a legal selection
    /// afterwards, and its changes drained into the caller's [`Outcome`].
    /// It may call [`Editor::execute`] for built-in commands; those
    /// nested calls skip the plugin hooks and fold their changes into the
    /// outer outcome (see the crate README, "Re-entrancy").
    ///
    /// ```
    /// # #[cfg(feature = "automerge")] {
    /// # use proseframe::engine::{Command, CommandArgs, CommandStep, Editor, SurfaceConfig};
    /// # use proseframe::model::{Mark, Range};
    /// let mut editor = Editor::new(SurfaceConfig::rich_text());
    /// editor.register_command("wrap", |ed, args| {
    ///     let name = args.str("mark").unwrap_or("highlight").to_owned();
    ///     let range = ed.range();
    ///     ed.document_mut().set_mark(range, &Mark::flag(&name), true)?;
    ///     Ok(CommandStep::scroll())
    /// }).unwrap();
    /// let cmd = Command::Custom {
    ///     name: "wrap".into(),
    ///     args: CommandArgs::new().with("mark", "highlight"),
    /// };
    /// # let _ = cmd;
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`PluginError::CommandNameTaken`] when
    /// the name is already registered.
    pub fn register_command(
        &mut self,
        name: impl Into<String>,
        handler: impl Fn(&mut Editor, &CommandArgs) -> Result<CommandStep> + 'static,
    ) -> PluginResult<()> {
        let name = name.into();
        if self.custom.contains_key(&name) {
            return Err(PluginError::CommandNameTaken(name));
        }
        self.custom.insert(name, Rc::new(handler));
        Ok(())
    }

    /// [`Self::register_command`], saying what the command does
    /// ([`Self::effect`]). A command registered without one is a
    /// [`Writes::Content`] write, so a read-only document refuses it.
    ///
    /// # Errors
    ///
    /// [`PluginError::CommandNameTaken`] when the name is already
    /// registered.
    pub fn register_command_with_effect(
        &mut self,
        name: impl Into<String>,
        effect: Effect,
        handler: impl Fn(&mut Editor, &CommandArgs) -> Result<CommandStep> + 'static,
    ) -> PluginResult<()> {
        self.register(CommandSpec::new(name).effect(effect), handler)
    }

    /// Register a handler under its spec's name, with the spec's effect
    /// and, when it has one, the decision [`Self::can`] answers it by.
    ///
    /// # Errors
    ///
    /// [`PluginError::CommandNameTaken`] when the name is already
    /// registered.
    pub fn register(
        &mut self,
        spec: CommandSpec,
        handler: impl Fn(&mut Editor, &CommandArgs) -> Result<CommandStep> + 'static,
    ) -> PluginResult<()> {
        let name = spec.name().to_owned();
        self.register_command(name.clone(), handler)?;
        self.specs.insert(name, spec);
        Ok(())
    }

    /// What `command` does to the document: [`Command::effect`], and for a
    /// [`Command::Custom`] command the effect it was registered with.
    pub fn effect(&self, command: &Command) -> Effect {
        match command {
            Command::Custom { name, .. } => self
                .specs
                .get(name)
                .map_or(Effect::Writes(Writes::Content), CommandSpec::effect),
            _ => command.effect(),
        }
    }

    /// Whether the document may be written ([`Access`]).
    pub fn access(&self) -> Access {
        self.access
    }

    /// Make the document writable or read-only from the next command on.
    /// Made read-only, a composition in progress is canceled: its composed
    /// text is gone.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, canceling the composition.
    pub fn set_access(&mut self, access: Access) -> Result<Outcome> {
        let outcome = if access == Access::ReadOnly && self.composition.is_some() {
            self.cancel_composition()?
        } else {
            self.applied(
                self.selection.clone(),
                CommandEffects::default(),
                Vec::new(),
            )
        };
        self.access = access;
        Ok(outcome)
    }

    /// Register a handler, taking the name over from whatever held it.
    /// Returns whether there was one. What [`Self::register_command`]
    /// used to do, spelled out. The command's effect is a
    /// [`Writes::Content`] write again.
    pub fn replace_command(
        &mut self,
        name: impl Into<String>,
        handler: impl Fn(&mut Editor, &CommandArgs) -> Result<CommandStep> + 'static,
    ) -> bool {
        let name = name.into();
        self.specs.remove(&name);
        self.custom.insert(name, Rc::new(handler)).is_some()
    }

    /// Forget a registered handler.
    pub fn unregister_command(&mut self, name: &str) -> bool {
        self.specs.remove(name);
        self.custom.remove(name).is_some()
    }

    /// True when a handler is registered under this name.
    pub fn has_command(&self, name: &str) -> bool {
        self.custom.contains_key(name)
    }

    /// The registered handler names, sorted.
    pub fn command_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.custom.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// The document.
    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// The document, mutably. After editing it directly, call
    /// [`Self::resync`] so the selection follows its text and is legal
    /// again.
    pub fn document_mut(&mut self) -> &mut Document {
        if self.depth == 0 && self.ends_before_edit.is_none() {
            self.ends_before_edit = Some(self.ends_among_drawn());
        }
        &mut self.doc
    }

    /// Take the document out of the editor. A composition in progress is
    /// committed first, as the next command would commit it, so the
    /// document never comes out inside the composition's undo group.
    pub fn into_document(mut self) -> Document {
        let _ = self.commit_composition();
        self.doc
    }

    /// The selection: which kind, and where ([`Selection`]).
    pub fn selection(&self) -> Selection {
        self.selection.clone()
    }

    /// The surface configuration.
    pub fn config(&self) -> &SurfaceConfig {
        &self.config
    }

    /// The surface configuration, mutably (for example to swap the keymap).
    pub fn config_mut(&mut self) -> &mut SurfaceConfig {
        &mut self.config
    }

    /// The stored marks, if the user toggled formatting on a collapsed
    /// selection: what the next typed text will carry.
    pub fn stored_marks(&self) -> Option<&BTreeSet<Mark>> {
        self.stored_marks.as_ref()
    }

    /// Every mark [`Editor::is_mark_active`] answers `true` for, with its
    /// attributes: what a toolbar shows as pressed.
    ///
    /// At a caret this is the stored marks if any, else the marks at the
    /// caret (`Editor::marks_at_caret`) -- which is also exactly what
    /// the next typed character carries, because TipTap's
    /// `isMarkActive` at an empty selection and `Transaction.insertText`
    /// read the same `state.storedMarks || $from.marks()`. Over a range
    /// it is the marks that cover the whole of the selected text, by
    /// the length-weighted rule of `isMarkActive`
    /// (`core/src/helpers/isMarkActive.ts`), which is the rule
    /// [`crate::engine::Command::ToggleFormat`] decides by: a mark in this set
    /// is one the toggle would **remove**.
    ///
    /// Before fix 16 this read the marks at the selection's head alone,
    /// so over half-bold text with the head in the bold half it said
    /// bold while the toggle was about to add it.
    pub fn active_marks(&self) -> BTreeSet<Mark> {
        self.active_mark_set()
    }

    /// True while a command runs on the scratch copy [`Editor::can`]
    /// makes to answer whether it would apply: ProseMirror's command
    /// called without `dispatch`, TipTap's `CommandProps.dispatch`
    /// being `undefined` inside `editor.can()`.
    ///
    /// Nothing a command does here reaches the real editor, so the
    /// built-in commands never ask. It is for a [`Command::Custom`]
    /// handler with effects **outside** the editor it is handed -- a
    /// network call, a dialog, a counter in the application -- which
    /// should answer whether it would apply and return before having
    /// them, exactly as a ProseMirror command returns `true` before
    /// building its transaction when `dispatch` is missing.
    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// The model's clock, in milliseconds: the time of the next change for
    /// undo grouping (`tr.time`: a change more than the group delay after
    /// the last one starts a new undo entry). The app should keep it at
    /// wall-clock time.
    pub fn set_time_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        self.doc.set_time_ms(now_ms);
    }

    /// The clock.
    pub fn time_ms(&self) -> u64 {
        self.now_ms
    }

    /// Set the selection: `tr.setSelection`. Clears stored marks, as the
    /// reference's does. Whatever kind is given goes through
    /// `Editor::resolve_selection`, so a text end inside a block atom
    /// or off the document becomes the nearest text position, a node
    /// selection with no atom at its position becomes the nearest
    /// selection, and so on; the selection the editor holds is always
    /// one the reference could hold.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn set_selection(&mut self, selection: Selection) -> Result<()> {
        self.move_selection(selection);
        self.sync_doc_selection();
        Ok(())
    }

    /// Collapse the selection to its head.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn collapse(&mut self) -> Result<()> {
        self.set_selection(self.selection.collapsed(Collapse::ToHead))
    }

    /// True when the selection is a caret.
    pub fn is_collapsed(&self) -> bool {
        self.selection.is_collapsed()
    }

    /// The selected positions, `start..end`.
    pub fn range(&self) -> Range {
        self.selection.range()
    }

    /// Bring the selection and composition up to date after the document
    /// was changed behind the engine's back (through
    /// [`Self::document_mut`]): changes taken in with
    /// [`Document::merge_saved`] or [`Document::attach_merged`], or edits
    /// made on the document directly.
    ///
    /// The selection is resolved from the cursors the document recorded
    /// for it, as [`Self::merge`] resolves it, so it stays on the
    /// characters it was on wherever the change moved them, and a
    /// composition in progress is kept or committed as [`Self::merge`]
    /// says. Only a selection the document holds no cursors for is
    /// clamped into the document as it stands. A host that sets the
    /// selection itself after its edit sets it as before.
    ///
    /// The outcome's changes include what a commit this call forced ran
    /// ([`Applied::composition_rolled_back`] says when the commit was
    /// refused or failed instead).
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn resync(&mut self) -> Result<Outcome> {
        let before = self.selection.clone();
        let among = self.ends_before_edit.take().unwrap_or_default();
        self.follow_recorded_selection();
        self.follow_stored_runs(among);
        self.finish_taking_in(before)
    }

    pub(crate) fn follow_recorded_selection(&mut self) {
        self.selection = match self.doc.recorded_selection() {
            Some(record) => self.selection_from_record(record),
            None => self.map_selection(self.selection.clone()),
        };
    }

    pub(crate) fn write_undoable<T>(
        &mut self,
        edit: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<T> {
        if self.composition.is_some() {
            self.commit_composition()?;
            self.nested_changes.clear();
        }
        self.prepare_write();
        self.doc.close_history();
        let out = self.grouped(edit);
        self.doc.close_history();
        self.settle_write(out)
    }

    pub(crate) fn write_joining<T>(
        &mut self,
        edit: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<T> {
        if self.composition.is_some() {
            self.commit_composition()?;
            self.nested_changes.clear();
        }
        if !self.doc.reopen_undo_group() {
            return self.write_undoable(edit);
        }
        self.prepare_write();
        let out = match edit(self) {
            Ok(value) => {
                self.doc.end_undo_group();
                Ok(value)
            }
            Err(e) => match self.doc.cancel_undo_group() {
                Ok(_) => Err(e),
                Err(undone) => Err(undone),
            },
        };
        self.doc.close_history();
        self.settle_write(out)
    }

    pub(crate) fn write_unrecorded<T>(
        &mut self,
        edit: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<T> {
        self.prepare_write();
        let only_a_composition = self.composition.is_some() && self.doc.undo_group_depth() == 1;
        let was = self.doc.begin_unrecorded(only_a_composition);
        let out = edit(self);
        self.doc.end_unrecorded(was);
        self.settle_write(out)
    }

    pub(crate) fn write_with_no_undo_entry<T>(
        &mut self,
        edit: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<T> {
        self.prepare_write();
        let only_a_composition = self.composition.is_some() && self.doc.undo_group_depth() == 1;
        let was = self.doc.begin_unrecorded(only_a_composition);
        self.doc.begin_unrecorded_log();
        let out = match edit(self) {
            Err(e) => Err(self.doc.roll_back_unrecorded_log(e)),
            ok => ok,
        };
        self.doc.end_unrecorded_log();
        self.doc.end_unrecorded(was);
        self.settle_write(out)
    }

    fn prepare_write(&mut self) {
        if self.ends_before_edit.is_none() {
            self.ends_before_edit = Some(self.ends_among_drawn());
        }
    }

    fn settle_write<T>(&mut self, out: Result<T>) -> Result<T> {
        let resynced = self.resync();
        self.nested_changes.clear();
        let out = out?;
        resynced?;
        Ok(out)
    }

    /// Merge another replica's changes and re-resolve the selection (and any
    /// composition in progress) from their cursors.
    ///
    /// # Errors
    ///
    /// [`ModelError::DocumentMismatch`](crate::model::ModelError::DocumentMismatch) for a document
    /// that is not a replica of this one, and the store's error.
    ///
    /// An end among a drawn run's characters stays at the same character
    /// when the peer stored the run where it was drawn
    /// ([`crate::engine::drawn`], "Materializing"): `k` characters into the
    /// run becomes `k` characters into the stored text, not its end.
    ///
    /// A composition in progress stays open through a change that leaves
    /// its composed characters as they were, wherever else the change
    /// falls, even beside them in the same run. A change that removes,
    /// rewrites or reformats a composed character, or puts text between
    /// two of them, commits the composition as it stands, as ProseMirror
    /// ends a composition on any change to its text node. The outcome's
    /// changes include what that commit's plugin commands wrote
    /// ([`crate::engine::plugin::EnginePlugin::on_composition_commit`]).
    /// When one of them is refused or fails, the composition is rolled
    /// back and [`Applied::composition_rolled_back`] says why; the merge
    /// itself stays taken in.
    pub fn merge(&mut self, other: &mut Document) -> Result<Outcome> {
        self.take_in(|doc| (Some(()), doc.merge(other))).1
    }

    pub(crate) fn take_in<T>(
        &mut self,
        take: impl FnOnce(&mut Document) -> (Option<T>, Result<()>),
    ) -> (Option<T>, Result<Outcome>) {
        let before = self.selection.clone();
        let among = self.ends_among_drawn();
        self.ends_before_edit = None;
        let (taken, merged) = take(&mut self.doc);
        self.selection = match self.doc.recorded_selection() {
            Some(record) => self.selection_from_record(record),
            None => self.resolve_selection(self.selection.clone()),
        };
        self.follow_stored_runs(among);
        if let Err(refused) = merged {
            if self.refresh_composition().is_err() {
                self.composition = None;
                self.composition_undo_start = None;
                self.composition_restore = None;
            }
            return (taken, Err(refused));
        }
        (taken, self.finish_taking_in(before))
    }

    pub(crate) fn finish_taking_in(&mut self, before: Selection) -> Result<Outcome> {
        self.refresh_composition()?;
        self.sync_doc_selection();
        let mut changes = self.doc.take_changes();
        let nested = self.nested_changes.len();
        let rolled_back = self.end_composition_if_its_letters_changed();
        changes.extend(self.nested_changes.drain(nested..));
        changes.extend(self.doc.take_changes());
        let mut outcome = self.applied(before, CommandEffects::default(), changes);
        if let Outcome::Applied(applied) = &mut outcome {
            applied.composition_rolled_back = rolled_back.map(Box::new);
        }
        Ok(outcome)
    }

    fn ends_among_drawn(&self) -> Vec<DrawnEnd> {
        let Selection::Text { .. } = self.selection else {
            return Vec::new();
        };
        let ends = [self.selection.anchor_end(), self.selection.head_end()];
        if ends.iter().all(|end| end.inner == 0) || !self.hiding.draws() {
            return Vec::new();
        }
        let drawn = self.drawn();
        let mut out = Vec::new();
        for (is_anchor, end) in [
            (true, self.selection.anchor_end()),
            (false, self.selection.head_end()),
        ] {
            let Some(run) = drawn.at(end.pos).filter(|_| end.inner > 0) else {
                continue;
            };
            let Ok(before) = self.doc.cursor_at(end.pos - 1) else {
                continue;
            };
            out.push((
                is_anchor,
                before,
                run.text.chars().take(end.inner).collect(),
            ));
        }
        out
    }

    fn follow_stored_runs(&mut self, among: Vec<DrawnEnd>) {
        if among.is_empty() {
            return;
        }
        let Selection::Text { .. } = self.selection else {
            return;
        };
        let drawn = self.drawn();
        let (mut anchor, mut head) = (self.selection.anchor_end(), self.selection.head_end());
        for (is_anchor, before, prefix) in among {
            let end = if is_anchor { anchor } else { head };
            let k = prefix.chars().count();
            if drawn.len_at(end.pos) >= k {
                continue;
            }
            let Ok(gap) = self.doc.position(&before).map(|p| p + 1) else {
                continue;
            };
            if gap + k > self.doc.len() || self.doc.text_range(Range::new(gap, gap + k)) != prefix {
                continue;
            }
            let moved = crate::engine::drawn::TextEnd::at(gap + k);
            if is_anchor {
                anchor = moved;
            } else {
                head = moved;
            }
        }
        let selection = Selection::ends(anchor, head);
        if selection != self.selection {
            self.selection = self.resolve_selection(selection);
        }
    }

    pub(crate) fn end_composition_if_its_letters_changed(&mut self) -> Option<RolledBack> {
        let c = self.composition.as_ref()?;
        if self.composed_letters_hold(c) && !self.hidden().intersects(c.range) {
            return None;
        }
        match self.commit_composition() {
            Ok(None) => None,
            Ok(Some(refused)) => Some(RolledBack::Refused(refused)),
            Err(e) => Some(RolledBack::Failed(e.to_string())),
        }
    }

    fn composed_letters_hold(&self, c: &Composition) -> bool {
        let range = c.range;
        if range.is_empty() {
            return c.text.is_empty();
        }
        range.len() == c.text.chars().count()
            && self.doc.text_range(range) == c.text
            && self
                .clipped_runs(range)
                .iter()
                .all(|(_, run)| run.formatting == c.formatting)
    }

    /// Look the keystroke up in the keymap and execute its command; an
    /// unbound printable key inserts its text.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]); a refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn handle_key(&mut self, key: &Keystroke) -> Result<Outcome> {
        match self.command_for_key(key) {
            Some(cmd) => self.execute(cmd),
            None => Ok(Outcome::Rejected(Rejection::Unbound(key.clone()))),
        }
    }

    pub(crate) fn command_for_key(&self, key: &Keystroke) -> Option<Command> {
        self.table_binding(key)
            .or_else(|| self.config.keymap.lookup(key).cloned())
            .or_else(|| key.printable().map(Command::InsertText))
    }

    fn table_binding(&self, key: &Keystroke) -> Option<Command> {
        if self.table_at_caret().is_none() && self.cell_selection().is_none() {
            return None;
        }
        let tab = self.config.keymap.lookup(key);
        match tab {
            Some(Command::IndentListItem | Command::IndentListItemOrInsertTab) => {
                Some(Command::GoToNextCell)
            }
            Some(Command::Lift) if key.key == "tab" => Some(Command::GoToPreviousCell),
            _ => None,
        }
    }

    pub(crate) fn resolve_placed(
        &self,
        placed: &crate::engine::command::Placed,
    ) -> Result<Command> {
        use crate::engine::command::Placed;
        let doc = &self.doc;
        Ok(match placed {
            Placed::DeleteVisibleText(range) => {
                Command::DeleteVisibleText(doc.range_positions(range)?)
            }
            Placed::Annotate { range, annotation } => Command::Annotate {
                range: range.as_ref().map(|r| doc.range_positions(r)).transpose()?,
                annotation: annotation.clone(),
            },
            Placed::MoveTo { place, extend } => Command::MoveTo {
                pos: doc.place_position(place)?,
                extend: *extend,
            },
            Placed::SelectNode { place, level } => {
                let index = doc.place_index(place)?;
                let marker = doc.cache.block_start(index);
                let whole = level.is_some() || doc.cache.is_atom(index, doc.schema());
                Command::SelectNode {
                    pos: if whole {
                        marker
                    } else {
                        marker + 1 + place.offset()
                    },
                    level: *level,
                }
            }
            Placed::SelectUnit { place, unit } => Command::SelectUnit {
                pos: doc.place_position(place)?,
                unit: *unit,
            },
        })
    }

    /// Execute a command. A composition in progress is committed first.
    /// The selection is legal afterwards whatever happened; a model error
    /// rolls back any half-done multi-step command.
    ///
    /// Plugins ([`crate::engine::plugin`]) see the command after any composition
    /// has been committed and before anything else happens, in
    /// registration order, and may replace or refuse it; then they see
    /// the outcome. Both hooks are skipped for a command a custom
    /// handler executes from inside another command, so replacement
    /// cannot recurse.
    ///
    /// [`Command::Undo`] and [`Command::Redo`] are **not** available to a
    /// handler: the model refuses to undo while an undo group is open, so
    /// a nested one fails the whole custom command with
    /// `ModelError::Invariant`. A handler that wants to take its own work
    /// back returns [`CommandStep::Rejected`] or an error and lets the
    /// engine roll the group back.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]); a refused command is
    /// `Ok(Outcome::Rejected(..))`.
    pub fn execute(&mut self, cmd: Command) -> Result<Outcome> {
        if self.depth > 0 {
            return self.execute_step(cmd);
        }
        self.doc.begin_command();
        let outcome = self.execute_step(cmd);
        self.doc.end_command();
        outcome
    }

    fn execute_step(&mut self, cmd: Command) -> Result<Outcome> {
        let cmd = match cmd {
            Command::Placed(placed) => self.resolve_placed(&placed)?,
            Command::IndentListItemOrInsertTab => self.indent_or_tab(),
            cmd => cmd,
        };
        let top = self.depth == 0;
        if top && self.access.refuses(self.effect(&cmd)) {
            self.last_input_rule = None;
            return Ok(Outcome::Rejected(Rejection::ReadOnly));
        }
        let mut changes = Vec::new();
        if self.composition.is_some() {
            self.commit_composition()?;
            changes.append(&mut self.nested_changes);
            changes.extend(self.doc.take_changes());
        }
        if top {
            self.normalize_selection();
        }
        let before = self.selection.clone();
        let groups_before = self.doc.undo_group_depth();
        self.depth += 1;
        let hooks = self.depth == 1 && !self.plugins.is_empty();
        let requested = hooks.then(|| cmd.clone());
        let cmd = if hooks {
            match self.intercept(cmd) {
                Ok(cmd) => cmd,
                Err(reason) => {
                    self.last_input_rule = None;
                    self.depth -= 1;
                    self.settle_selection();
                    self.sync_doc_selection();
                    changes.extend(self.doc.take_changes());
                    self.fold_changes(changes);
                    let outcome = Outcome::Rejected(reason);
                    if let Some(requested) = &requested {
                        self.finished(&Request::Command(requested), &outcome);
                    }
                    return Ok(outcome);
                }
            }
        } else {
            cmd
        };
        let hold = if top {
            let effect = self.effect(&cmd);
            let held = self.held_to_moving(effect);
            let refused = if self.access.refuses(effect) {
                Some(Rejection::ReadOnly)
            } else {
                held.as_ref()
                    .filter(|_| {
                        matches!(effect, Effect::History | Effect::Writes(_))
                            || self.writes_here(&cmd)
                    })
                    .cloned()
            };
            if let Some(reason) = refused {
                self.last_input_rule = None;
                self.depth -= 1;
                self.settle_selection();
                self.sync_doc_selection();
                changes.extend(self.doc.take_changes());
                self.fold_changes(changes);
                let outcome = Outcome::Rejected(reason);
                if let Some(requested) = requested {
                    self.announce(&cmd, &requested, &outcome);
                }
                return Ok(outcome);
            }
            held
        } else {
            None
        };
        if self.bound.is_some() && self.depth == 1 {
            let passed = matches!(cmd, Command::Undo | Command::Redo);
            if passed || self.bound_refuses(&cmd) {
                self.last_input_rule = None;
                self.depth -= 1;
                self.settle_selection();
                self.sync_doc_selection();
                changes.extend(self.doc.take_changes());
                self.fold_changes(changes);
                let outcome = if passed {
                    Outcome::Forward(cmd)
                } else {
                    Outcome::Rejected(Rejection::FormattingDisabled)
                };
                if let (Some(ran), Some(requested)) = (outcome.forwarded().cloned(), requested) {
                    self.announce(&ran, &requested, &outcome);
                }
                return Ok(outcome);
            }
        }
        if let Some(requested) = &requested {
            self.before_edit(&Request::Command(requested));
        }
        let announced = hooks.then(|| cmd.clone());
        let transaction = self.depth == 1 && !matches!(cmd, Command::Undo | Command::Redo);
        let since = self.doc.change_mark();
        if transaction {
            self.doc.begin_undo_group();
        }
        let runs_before = if transaction {
            self.instance_runs_before()
        } else {
            None
        };
        let held = self.held_container();
        if transaction {
            let _ = self.doc.take_inline_splits();
        }
        let kept = hold
            .as_ref()
            .map(|_| (self.doc.change_mark(), self.stored_marks.clone()));
        let placing_later = self.placing_later;
        self.placing_later |= transaction;
        let ran = self.run(cmd).and_then(|step| {
            if let (Some(before), CommandStep::Done(_)) = (&runs_before, &step) {
                self.separate_cut_runs(before)?;
            }
            if transaction && matches!(step, CommandStep::Done(_)) {
                self.separate_cut_inline()?;
            }
            if let (true, CommandStep::Done(_), Some(requested)) =
                (transaction, &step, requested.as_ref())
            {
                let followed = Followed {
                    request: Request::Command(requested),
                    ran: announced.as_ref(),
                    committed: None,
                };
                self.after_edit(followed, since)?;
            }
            Ok(step)
        });
        self.placing_later = placing_later;
        if let (Some(reason), Some((mark, stored)), Ok(_)) = (&hold, &kept, &ran)
            && self.doc.change_mark() != *mark
        {
            let reason = reason.clone();
            self.stored_marks = stored.clone();
            self.depth -= 1;
            let undone = self.doc.cancel_groups_to(groups_before);
            self.selection = before;
            self.settle_selection();
            self.sync_doc_selection();
            changes.extend(self.doc.take_changes());
            self.fold_changes(changes);
            undone?;
            let outcome = Outcome::Rejected(reason);
            if let (Some(ran), Some(requested)) = (announced, requested) {
                self.announce(&ran, &requested, &outcome);
            }
            return Ok(outcome);
        }
        let step = match ran {
            Ok(step) => step,
            Err(e) => {
                self.depth -= 1;
                let e = self.doc.roll_back_to(groups_before, e);
                let rejection = match e {
                    crate::model::ModelError::InlineContent { family, id } => {
                        Rejection::InlineContent { family, id }
                    }
                    crate::model::ModelError::InlineSplit { family, id } => {
                        Rejection::InlineSplit { family, id }
                    }
                    e => {
                        self.settle_selection();
                        self.sync_doc_selection();
                        changes.extend(self.doc.take_changes());
                        self.fold_changes(changes);
                        return Err(e);
                    }
                };
                self.selection = before;
                self.settle_selection();
                self.sync_doc_selection();
                changes.extend(self.doc.take_changes());
                self.fold_changes(changes);
                let outcome = Outcome::Rejected(rejection);
                if let (Some(ran), Some(requested)) = (announced, requested) {
                    self.announce(&ran, &requested, &outcome);
                }
                return Ok(outcome);
            }
        };
        if transaction {
            self.doc.end_undo_group();
        }
        self.depth -= 1;
        if let Some(held) = held {
            self.follow_held_container(held);
        }
        self.settle_selection();
        self.sync_doc_selection();
        changes.extend(self.doc.take_changes());
        let changes = self.fold_changes(changes);
        let outcome = match step {
            CommandStep::Rejected(r) => Outcome::Rejected(r),
            CommandStep::Done(fx) => self.applied(before, fx, changes),
        };
        if let (Some(ran), Some(requested)) = (announced, requested) {
            self.announce(&ran, &requested, &outcome);
        }
        Ok(outcome)
    }

    fn fold_changes(&mut self, mut changes: Vec<Change>) -> Vec<Change> {
        if self.depth > 0 {
            self.nested_changes.extend(changes.iter().cloned());
            return changes;
        }
        let mut nested = std::mem::take(&mut self.nested_changes);
        nested.append(&mut changes);
        nested
    }

    fn applied(&self, before: Selection, fx: CommandEffects, changes: Vec<Change>) -> Outcome {
        Outcome::Applied(Applied {
            changes,
            selection_changed: self.selection != before,
            scroll_to: fx.scroll.then_some(self.selection.head()),
            clipboard: fx.clipboard,
            instance: fx.instance,
            table: fx.table,
            container: fx.container,
            cells_collapsed: fx.cells_collapsed,
            composition_rolled_back: None,
        })
    }

    fn run(&mut self, cmd: Command) -> Result<CommandStep> {
        crate::engine::plugin::counted::ran();
        let rule = self.last_input_rule.take();
        self.commit_may_join = None;
        let cells = (self.selection.cells().is_some()
            && !crate::engine::tables::keeps_cell_selection(&cmd))
        .then(|| (self.selection.clone(), self.stored_marks.clone()))
        .filter(|_| self.collapse_cell_selection());
        if matches!(self.selection, Selection::Gap { .. }) && !acts_on_gap_cursor(&cmd) {
            return Ok(CommandStep::Rejected(Rejection::GapCursor));
        }
        self.drawn_stored = false;
        let reached = match crate::engine::drawn::reach_of(&cmd) {
            Some(kind) => self.drawn_reached(&[kind]),
            None => Vec::new(),
        };
        let mut step = self.materializing(
            reached,
            |ed| ed.dispatch(cmd, rule),
            |step| matches!(step, CommandStep::Done(_)),
            CommandStep::Rejected,
        );
        if let Some((selection, stored)) = cells {
            match &mut step {
                Ok(CommandStep::Done(fx)) => fx.cells_collapsed = true,
                Ok(CommandStep::Rejected(_)) | Err(_) => {
                    self.selection = selection;
                    self.stored_marks = stored;
                }
            }
        }
        step
    }

    fn dispatch(
        &mut self,
        cmd: Command,
        rule: Option<crate::engine::input_rules::InputRuleUndo>,
    ) -> Result<CommandStep> {
        use Command::*;
        match cmd {
            Placed(placed) => {
                let resolved = self.resolve_placed(&placed)?;
                self.dispatch(resolved, rule)
            }
            IndentListItemOrInsertTab => {
                let resolved = self.indent_or_tab();
                self.dispatch(resolved, rule)
            }
            InsertText(text) => self.insert_text(&text),
            DeleteBackward(g) => self.delete_backward(g, rule),
            DeleteForward(g) => self.delete_forward(g),
            DeleteVisibleText(range) => self.delete_visible_text(range),
            InsertLineBreak => self.insert_line_break(),
            InsertHorizontalRule => self.insert_block_node(crate::model::Block::new(
                crate::model::builtin::HORIZONTAL_RULE,
            )),
            SplitBlock => self.split_block(),
            SetBlockType(block) => self.set_block_type(block),
            ToggleBlockType(block) => self.toggle_block_type(block),
            Lift => self.lift(),
            JoinUp => self.join_up(),
            JoinDown => self.join_down(),
            SelectParentBlock => Ok(self.select_parent_block()),
            SelectTextblockStart => Ok(self.select_textblock_side(false)),
            SelectTextblockEnd => Ok(self.select_textblock_side(true)),
            ExitCode => self.exit_code(),
            IndentListItem => self.indent_list_item(),
            OutdentListItem => self.outdent_list_item(),
            ToggleList(item_type) => self.toggle_list(&item_type),
            ToggleFormat(mark) => self.toggle_format(mark),
            ClearFormatting => self.clear_formatting(),
            SetLink { href } => self.set_link(&href),
            UnsetLink => self.unset_link(),
            ToggleLink { href } => self.toggle_link(&href),
            SetAlignment(alignment) => self.set_alignment(alignment),
            SetTextDirection(direction) => self.set_direction(direction),
            SetListNumbering(numbering) => self.set_list_numbering(numbering),
            SetListMarker(marker) => self.set_list_marker(marker),
            TransformCase(case) => self.transform_case(case),
            InsertAtom { family, meta } => self.insert_atom(&family, &meta),
            RemoveAtom(id) => self.remove_atom(&id),
            RepairInline { id, how } => self.repair_inline(&id, how),
            ExitInline { forward } => Ok(self.exit_inline(forward)),
            Annotate { range, annotation } => self.annotate(range, &annotation),
            RemoveAnnotation(id) => self.remove_annotation(&id),
            TableArrow {
                axis,
                direction,
                extend,
                end_of_textblock,
            } => Ok(self
                .table_arrow(axis, direction, extend, end_of_textblock)
                .unwrap_or(CommandStep::Rejected(Rejection::NotInTable))),
            CodeBlockArrow { direction } => Ok(self
                .code_block_arrow(direction)?
                .unwrap_or(CommandStep::Rejected(Rejection::NotThisHandler))),
            GapArrow {
                axis,
                direction,
                extend,
                end_of_textblock,
            } => Ok(if extend {
                CommandStep::Rejected(Rejection::NotThisHandler)
            } else {
                self.gap_arrow(axis, direction, end_of_textblock)
                    .unwrap_or(CommandStep::Rejected(Rejection::NotThisHandler))
            }),
            CaptureArrow {
                axis,
                direction,
                extend,
                end_of_textblock,
            } => {
                let step = if axis == crate::model::tablemap::Axis::Horizontal {
                    self.select_horizontally(direction, extend)
                } else {
                    self.select_vertically(direction, extend, end_of_textblock)
                };
                Ok(step.unwrap_or(CommandStep::Rejected(Rejection::NotThisHandler)))
            }
            MoveTo { pos, extend } => Ok(self.move_to(pos, extend)),
            MoveToEnd { end, extend } => Ok(self.move_to_end(end, extend)),
            SelectNode { pos, level } => Ok(self.select_node(pos, level)),
            ClickGap { boundary } => Ok(self
                .click_gap(boundary)
                .unwrap_or(CommandStep::Rejected(Rejection::NotThisHandler))),
            MoveBy {
                unit,
                direction,
                extend,
            } => self.move_by(unit, direction, extend),
            SelectAll => Ok(self.select_all()),
            SelectUnit { pos, unit } => Ok(self.select_unit(pos, unit)),
            SelectUnitAt { end, unit } => Ok(self.select_unit_at(end, unit)),
            Undo => self.undo(),
            Redo => self.redo(),
            Copy => Ok(self.copy()),
            Cut => self.cut(),
            Paste(payload) => self.paste(&payload),
            InsertTable {
                rows,
                cols,
                header_row,
            } => self.table_command(|ed| ed.insert_table(rows, cols, header_row)),
            AddRowBefore => self.table_command(|ed| ed.add_row(false)),
            AddRowAfter => self.table_command(|ed| ed.add_row(true)),
            AddColumnBefore => self.table_command(|ed| ed.add_column(false)),
            AddColumnAfter => self.table_command(|ed| ed.add_column(true)),
            DeleteRow => self.table_command(Editor::delete_row),
            DeleteColumn => self.table_command(Editor::delete_column),
            DeleteTable => self.table_command(Editor::delete_table),
            MergeCells => self.table_command(Editor::merge_cells),
            SplitCell => self.table_command(Editor::split_cell),
            ToggleHeaderRow => {
                self.table_command(|ed| ed.toggle_header(crate::engine::tables::HeaderScope::Row))
            }
            ToggleHeaderColumn => self
                .table_command(|ed| ed.toggle_header(crate::engine::tables::HeaderScope::Column)),
            ToggleHeaderCell => {
                self.table_command(|ed| ed.toggle_header(crate::engine::tables::HeaderScope::Cell))
            }
            GoToNextCell => self.table_command(|ed| ed.go_to_next_cell(true)),
            GoToPreviousCell => self.table_command(|ed| ed.go_to_next_cell(false)),
            SetCellAttr { key, value } => self.table_command(|ed| ed.set_cell_attr(&key, value)),
            SelectCells { anchor, head } => Ok(self.select_cells(anchor, head)),
            WrapInContainer { name, attrs } => self.wrap_in_container(&name, &attrs),
            SetContainerAttrs { container, attrs } => self.set_container_attrs(&container, &attrs),
            MoveNode { node, to } => self.move_node(node, to),
            MoveNodes { nodes, to } => self.move_nodes(&nodes, to),
            EditTextAttr { attr, splices } => self.edit_text_attr(&attr, &splices),
            Custom { name, args } => self.run_custom(&name, &args),
        }
    }

    fn run_custom(&mut self, name: &str, args: &CommandArgs) -> Result<CommandStep> {
        let Some(handler) = self.custom.get(name).cloned() else {
            return Ok(CommandStep::Rejected(Rejection::UnknownCommand(
                name.to_owned(),
            )));
        };
        let selection = self.selection.clone();
        let stored = self.stored_marks.clone();
        let result = self.grouped_if(
            |ed| handler(ed, args),
            |step| matches!(step, CommandStep::Done(_)),
        );
        self.last_input_rule = None;
        if !matches!(result, Ok(CommandStep::Done(_))) {
            self.selection = selection;
            self.stored_marks = stored;
        }
        result
    }

    pub(crate) fn retype_block(
        &mut self,
        index: usize,
        block: crate::model::Block,
    ) -> Result<bool> {
        let Some(next) = self.retype_verdict(index, block)? else {
            return Ok(false);
        };
        let schema = self.doc.schema();
        let becomes_code = crate::engine::blocks::is_code_like(schema, &next)
            && self
                .doc
                .block(index)
                .is_some_and(|info| !crate::engine::blocks::is_code_like(schema, &info.block));
        self.doc.set_block_type(index, next)?;
        if becomes_code && let Some(info) = self.doc.block(index) {
            self.clear_incompatible(info.text_range())?;
        }
        Ok(true)
    }

    pub(crate) fn retype_verdict(
        &self,
        index: usize,
        block: crate::model::Block,
    ) -> Result<Option<crate::model::Block>> {
        let next = match self.doc.block(index) {
            Some(info) => crate::engine::blocks::retyped(self.doc.schema(), &info.block, block),
            None => block,
        };
        self.doc.validate_block(&next)?;
        if self.doc.set_block_type_orphans(index, &next) {
            return Ok(None);
        }
        let holds_text = self
            .doc
            .block(index)
            .is_some_and(|info| !info.text_range().is_empty());
        let takes_none = self
            .doc
            .schema()
            .block(&next.type_name)
            .is_some_and(|spec| spec.content == crate::model::BlockContent::Atom);
        if holds_text && takes_none {
            return Ok(None);
        }
        Ok(Some(next))
    }

    pub(crate) fn retype_each(
        &mut self,
        indices: &[usize],
        outermost: bool,
        next: impl Fn(&Editor, &PositionedBlock) -> Option<crate::model::Block>,
    ) -> Result<usize> {
        let mut done = 0;
        let mut carried_until = 0;
        for &index in indices {
            if outermost && index < carried_until {
                continue;
            }
            let Some(info) = self.doc.block(index) else {
                continue;
            };
            let Some(wanted) = next(self, &info) else {
                continue;
            };
            let wanted = crate::engine::blocks::retyped(self.doc.schema(), &info.block, wanted);
            if wanted == info.block || self.doc.validate_block(&wanted).is_err() {
                continue;
            }
            let end = self.doc.subtree(index).end;
            if self.retype_block(index, wanted)? {
                done += 1;
                carried_until = end;
            }
        }
        Ok(done)
    }

    pub(crate) fn would_retype_any(
        &self,
        indices: &[usize],
        next: impl Fn(&Editor, &PositionedBlock) -> Option<crate::model::Block>,
    ) -> Result<bool> {
        for &index in indices {
            let Some(info) = self.doc.block(index) else {
                continue;
            };
            let Some(wanted) = next(self, &info) else {
                continue;
            };
            let wanted = crate::engine::blocks::retyped(self.doc.schema(), &info.block, wanted);
            if wanted == info.block || self.doc.validate_block(&wanted).is_err() {
                continue;
            }
            if self.retype_verdict(index, wanted)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn delete_range(&mut self, range: crate::model::Range) -> Result<usize> {
        let (range, pieces) = self.doc.inline_deletion(range)?;
        if pieces.len() != 1 || pieces[0] != range {
            return self.grouped(|ed| {
                for piece in pieces.iter().rev() {
                    ed.delete_plain_range(*piece)?;
                }
                Ok(range.start)
            });
        }
        self.delete_plain_range(range)
    }

    pub(crate) fn deletion_keeps_inline_tokens(&self, range: crate::model::Range) -> Result<bool> {
        if range.is_empty() || !self.doc.schema().has_inlines() {
            return Ok(false);
        }
        let (widened, pieces) = self.doc.inline_deletion(range)?;
        Ok(widened != range || pieces.len() != 1 || pieces[0] != range)
    }

    fn delete_plain_range(&mut self, range: crate::model::Range) -> Result<usize> {
        let touched = self.blocks_touched(range);
        if touched.len() < 2 {
            self.doc.delete(range)?;
            return Ok(range.start);
        }
        let mut tables: Vec<crate::model::TableId> = touched
            .iter()
            .filter_map(|info| info.block.cell_table())
            .map(crate::model::TableId::from_string)
            .collect();
        tables.dedup();
        let joins = self.instances_joined_by(&touched);
        let start_index = touched[0].index;
        self.grouped(|ed| {
            ed.doc.delete(range)?;
            ed.doc.adopt_orphans(range.start)?;
            ed.join_instances(&joins, start_index)?;
            if tables.is_empty() {
                return Ok(range.start);
            }
            let caret = ed.doc.cursor_at(range.start)?;
            for id in &tables {
                if ed.doc.table(id).is_some() {
                    ed.doc.fix_table(id)?;
                }
            }
            Ok(ed.doc.position(&caret).unwrap_or(range.start))
        })
    }

    pub(crate) fn join_instances(
        &mut self,
        joins: &[(String, String)],
        start: usize,
    ) -> Result<()> {
        for (second, first) in joins {
            if let Some(run) = self
                .doc
                .runs_of(second)
                .into_iter()
                .find(|run| run.start == start + 1)
            {
                self.doc.rename_container_run(run, second, first, false)?;
            }
        }
        Ok(())
    }

    pub(crate) fn instances_joined_by(
        &self,
        touched: &[crate::model::PositionedBlock],
    ) -> Vec<(String, String)> {
        let (Some(first), Some(last)) = (touched.first(), touched.last()) else {
            return Vec::new();
        };
        let schema = self.doc.schema();
        let mut joins = Vec::new();
        for (a, b) in first.block.parents.iter().zip(&last.block.parents) {
            if a == b {
                continue;
            }
            match (schema.container_instance(a), schema.container_instance(b)) {
                (Some((x, _)), Some((y, _))) if x == y => joins.push((b.clone(), a.clone())),
                _ => break,
            }
        }
        joins
    }

    pub(crate) fn subtree_stays_owned_without(&self, index: usize) -> bool {
        if self.doc.subtree(index).is_empty() {
            return true;
        }
        let Some(block) = self.doc.block(index).map(|b| b.block) else {
            return true;
        };
        let mut full = block.parents;
        full.push(block.type_name);
        index.checked_sub(1).is_some_and(|i| {
            let before = self.doc.block(i).expect("index > 0").block;
            let mut above = before.parents;
            above.push(before.type_name);
            above.starts_with(&full)
        })
    }

    pub(crate) fn join_at(&mut self, marker: usize) -> Result<bool> {
        let joined = self.doc.block_at(marker);
        let schema = self.doc.schema();
        let into_code = joined
            .index
            .checked_sub(1)
            .and_then(|i| self.doc.block(i))
            .is_some_and(|before| crate::engine::blocks::is_code_like(schema, &before.block))
            && !crate::engine::blocks::is_code_like(schema, &joined.block);
        self.grouped(|ed| {
            if !ed.subtree_stays_owned_without(joined.index) {
                let plain = crate::engine::blocks::default_block(ed.doc.schema())
                    .with_parents(joined.block.parents.clone());
                if !ed.retype_block(joined.index, plain)? {
                    return Ok(false);
                }
            }
            ed.doc.join_block(marker)?;
            if into_code {
                let merged = ed.doc.block_at(marker);
                ed.clear_incompatible(crate::model::Range::new(marker, merged.range.end))?;
            }
            Ok(true)
        })
    }

    pub(crate) fn move_selection(&mut self, selection: Selection) {
        self.selection = self.resolve_selection(selection);
        self.stored_marks = None;
    }

    pub(crate) fn settle_selection(&mut self) {
        self.selection = self.map_selection(self.selection.clone());
    }

    pub(crate) fn sync_doc_selection(&mut self) {
        self.ends_before_edit = None;
        let _ = self.doc.record_selection(self.selection.bookmark());
    }

    /// Run `f` as one undo transaction, rolling back on error.
    ///
    /// Groups nest: a failure inside `f` takes back only what `f` did,
    /// leaving any group already open (a custom command's, say) intact.
    /// A command executed from outside is already inside one of these
    /// ([`Editor::execute`]), so a [`Command::Custom`] handler only needs
    /// its own when part of its work has to succeed or fail together.
    ///
    /// Nothing about the group decides whether its entry stands alone:
    /// like any change it joins the entry before when it comes soon
    /// enough and touches it (`crate::model::undo`).
    ///
    /// When the rollback fails too, what `f` did stays and the
    /// rollback's error is returned in place of `f`'s
    /// (`Document::grouped`).
    ///
    /// # Errors
    ///
    /// Whatever `f` answers; what it did is rolled back first.
    pub fn grouped<T>(&mut self, f: impl FnOnce(&mut Editor) -> Result<T>) -> Result<T> {
        self.grouped_if(f, |_| true)
    }

    pub(crate) fn grouped_if<T>(
        &mut self,
        f: impl FnOnce(&mut Editor) -> Result<T>,
        keep: impl FnOnce(&T) -> bool,
    ) -> Result<T> {
        let depth = self.doc.undo_group_depth();
        self.doc.begin_undo_group();
        match f(self) {
            Ok(value) if keep(&value) => {
                self.doc.end_groups_to(depth);
                Ok(value)
            }
            Ok(value) => {
                self.doc.cancel_groups_to(depth)?;
                Ok(value)
            }
            Err(e) => Err(self.doc.roll_back_to(depth, e)),
        }
    }

    pub(crate) fn caret_block(&self, pos: usize) -> PositionedBlock {
        self.doc.block_at(pos.saturating_sub(1))
    }

    pub(crate) fn blocks_touched(&self, range: Range) -> Vec<PositionedBlock> {
        if self.selection.node_level().is_some()
            && range == self.selection.range()
            && let Some(run) = self.node_selection_blocks()
        {
            return run.filter_map(|i| self.doc.block(i)).collect();
        }
        let first = self.caret_block(range.start).index;
        let last = self.caret_block(range.end.max(range.start)).index;
        (first..=last).filter_map(|i| self.doc.block(i)).collect()
    }

    pub(crate) fn clipped_runs(&self, range: Range) -> Vec<(Range, TextRun)> {
        let mut out = Vec::new();
        if range.is_empty() {
            return out;
        }
        for block in self.blocks_touched(range) {
            let Some(runs) = self.doc.block_runs(block.index) else {
                continue;
            };
            let mut p = block.range.start + 1;
            for run in runs.iter() {
                let n = run.len();
                let r = Range::new(p, p + n);
                if let Some(x) = r.intersection(range) {
                    let text: String = run.text.chars().skip(x.start - p).take(x.len()).collect();
                    out.push((
                        x,
                        TextRun {
                            text,
                            formatting: run.formatting.clone(),
                            instances: run.instances.clone(),
                        },
                    ));
                }
                p += n;
                if p >= range.end {
                    break;
                }
            }
        }
        out
    }

    fn visible_neighbors(&self, pos: usize) -> (Option<BTreeSet<Mark>>, Option<BTreeSet<Mark>>) {
        let hidden = self.hidden_around(pos, pos);
        if hidden.is_empty() {
            return (self.marks_before(pos), self.marks_after(pos));
        }
        let before = (pos == 0 || !hidden.hides(pos - 1))
            .then(|| self.marks_before(pos))
            .flatten();
        let after = (!hidden.hides(pos))
            .then(|| self.marks_after(pos))
            .flatten();
        (before, after)
    }

    pub(crate) fn marks_before(&self, pos: usize) -> Option<BTreeSet<Mark>> {
        (pos > 0 && pos <= self.doc.len() && !self.doc.is_block(pos - 1))
            .then(|| self.doc.marks_at(pos - 1))
    }

    pub(crate) fn marks_after(&self, pos: usize) -> Option<BTreeSet<Mark>> {
        (pos < self.doc.len() && !self.doc.is_block(pos)).then(|| self.doc.marks_at(pos))
    }

    fn only_inclusive(
        &self,
        main: BTreeSet<Mark>,
        other: Option<&BTreeSet<Mark>>,
    ) -> BTreeSet<Mark> {
        let schema = self.doc.schema();
        main.into_iter()
            .filter(|mark| {
                schema.inclusive_for(&mark.name) || other.is_some_and(|other| other.contains(mark))
            })
            .collect()
    }

    pub(crate) fn marks_at_caret(&self, pos: usize) -> BTreeSet<Mark> {
        let (mut before, mut after) = self.visible_neighbors(pos);
        if self.doc.schema().has_inlines() {
            let bounds = |at: usize, role: TokenRole| {
                self.doc
                    .inline_token_at(at)
                    .is_some_and(|token| token.paired && token.role == role)
            };
            if pos > 0 && bounds(pos - 1, TokenRole::Open) {
                before = None;
            }
            if bounds(pos, TokenRole::Close) {
                after = None;
            }
        }
        match (before, after) {
            (Some(before), after) => self.only_inclusive(before, after.as_ref()),
            (None, Some(after)) => self.only_inclusive(after, None),
            (None, None) => BTreeSet::new(),
        }
    }

    pub(crate) fn marks_across(&self, range: Range) -> BTreeSet<Mark> {
        let hidden = self.hidden_around(range.start, range.end);
        let mut start = range.start;
        while let Some(span) = hidden.span_at(start).filter(|_| start < range.end) {
            start = span.end;
        }
        let start = if start < range.end {
            start
        } else {
            range.start
        };
        match self.marks_after(start) {
            Some(after) => self.only_inclusive(after, self.marks_after(range.end).as_ref()),
            None => BTreeSet::new(),
        }
    }

    pub(crate) fn insertion_marks(&self, range: Range) -> BTreeSet<Mark> {
        match &self.stored_marks {
            Some(m) => m.clone(),
            None if range.is_empty() => self.marks_at_caret(range.start),
            None => self.marks_across(range),
        }
    }

    pub(crate) fn expansion_marks(&self, pos: usize) -> BTreeSet<Mark> {
        let mut out = BTreeSet::new();
        let len = self.doc.len();
        if pos == 0 || pos > len {
            return out;
        }
        let before = if self.doc.is_block(pos - 1) {
            BTreeSet::new()
        } else {
            self.doc.marks_at(pos - 1)
        };
        let after = if pos < len && !self.doc.is_block(pos) {
            self.doc.marks_at(pos)
        } else {
            BTreeSet::new()
        };
        for mark in &before {
            let expansion = self.doc.expansion_for(&mark.name);
            if matches!(expansion, Expansion::After | Expansion::Both) {
                out.insert(mark.clone());
            }
        }
        for mark in &after {
            let expansion = self.doc.expansion_for(&mark.name);
            if matches!(expansion, Expansion::Before | Expansion::Both) {
                out.insert(mark.clone());
            }
        }
        out
    }

    pub(crate) fn store_settles_marks_at(&self, pos: usize) -> bool {
        self.marks_before(pos).is_some()
    }

    pub(crate) fn new_composition(
        &self,
        range: Range,
        text: &str,
        marks: BTreeSet<Mark>,
    ) -> Result<Composition> {
        let letters = (range.start..range.end)
            .map(|pos| self.doc.cursor_at(pos))
            .collect::<Result<Vec<_>>>()?;
        Ok(Composition {
            range,
            before: self.doc.cursor_at(range.start - 1)?,
            after: self.doc.cursor_at(range.end)?,
            letters,
            marks,
            text: text.to_owned(),
            formatting: if range.is_empty() {
                BTreeSet::new()
            } else {
                self.doc.marks_at(range.start)
            },
        })
    }

    pub(crate) fn refresh_composition(&mut self) -> Result<()> {
        let Some(c) = &self.composition else {
            return Ok(());
        };
        let after = self.doc.position(&c.after)?.min(self.doc.len());
        let (start, end) = match (c.letters.first(), c.letters.last()) {
            (Some(first), Some(last)) => {
                let start = self.doc.position(first)?.min(after);
                (start, (self.doc.position(last)? + 1).clamp(start, after))
            }
            _ => {
                let start = (self.doc.position(&c.before)? + 1).min(after);
                (start, start)
            }
        };
        self.composition.as_mut().expect("checked").range = Range::new(start, end);
        Ok(())
    }

    pub(crate) fn commit_composition(&mut self) -> Result<Option<Rejection>> {
        let Some(closed) = self.composition.take() else {
            return Ok(None);
        };
        self.composition_undo_start = None;
        let restore = self.composition_restore.take();
        let refused = match self.close_composition_group(&closed) {
            Ok(Ok(_)) => {
                self.plugin_after_composition(None);
                return Ok(None);
            }
            Ok(Err(refused)) => Ok(Some(refused)),
            Err(e) => Err(e),
        };
        self.restore_composition_selection(restore);
        self.sync_doc_selection();
        let ended = match &refused {
            Ok(Some(reason)) => reason.clone(),
            Ok(None) | Err(_) => Rejection::Canceled,
        };
        self.plugin_after_composition(Some(ended));
        refused
    }

    pub(crate) fn commit_composed_letters(
        &mut self,
        closed: &Composition,
    ) -> Result<Option<Rejection>> {
        if self.composed_letters_hold(closed) {
            return self.plugin_composition_commit(closed.range);
        }
        let stretches = self.composed_stretches(closed)?;
        if stretches.is_empty() {
            let at = closed.range.start.min(self.doc.len());
            return self.plugin_composition_commit(Range::new(at, at));
        }
        for stretch in stretches {
            let start = self.doc.position(&stretch[0])?;
            let last = self
                .doc
                .position(stretch.last().expect("a stretch has a letter"))?;
            let committed = Range::new(start, (last + 1).max(start));
            if let Some(refused) = self.plugin_composition_commit(committed)? {
                return Ok(Some(refused));
            }
        }
        Ok(None)
    }

    fn composed_stretches(&self, c: &Composition) -> Result<Vec<Vec<Cursor>>> {
        let len = self.doc.len();
        let mut kept = Vec::new();
        for letter in &c.letters {
            let pos = self.doc.position(letter)?;
            if pos < len && self.doc.cursor_at(pos)? == self.doc.cursor_now(letter) {
                kept.push((pos, letter.clone()));
            }
        }
        kept.sort_by_key(|(pos, _)| *pos);
        let mut stretches: Vec<Vec<Cursor>> = Vec::new();
        let mut last = None;
        for (pos, letter) in kept {
            match stretches.last_mut() {
                Some(stretch) if last == Some(pos - 1) => stretch.push(letter),
                _ => stretches.push(vec![letter]),
            }
            last = Some(pos);
        }
        Ok(stretches)
    }
}

pub(crate) fn acts_on_gap_cursor(cmd: &Command) -> bool {
    use Command::*;
    matches!(
        cmd,
        InsertText(_)
            | DeleteBackward(_)
            | DeleteForward(_)
            | SplitBlock
            | InsertHorizontalRule
            | Paste(_)
            | Copy
            | Cut
            | MoveTo { .. }
            | MoveToEnd { .. }
            | SelectNode { .. }
            | ClickGap { .. }
            | MoveBy { .. }
            | SelectAll
            | SelectUnit { .. }
            | SelectUnitAt { .. }
            | SelectCells { .. }
            | TableArrow { .. }
            | GapArrow { .. }
            | CaptureArrow { .. }
            | Undo
            | Redo
            | Custom { .. }
            | SetContainerAttrs { .. }
            | RepairInline { .. }
            | MoveNode { .. }
            | MoveNodes { .. }
            | EditTextAttr { .. }
    )
}
