use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::document::{Edit, Error, Read};
use crate::engine::plugin::{CompositionAt, Followed, Hooks, PluginResult, Request};
use crate::engine::{
    ClipboardPayload, Command, CommandArgs, CommandSpec, Editor, Effect, Outcome, Rejection,
};
use crate::model::{ChangeMark, ModelError};

/// A name a [`Plugin`] is installed under, typed with the plugin, so the
/// plugin's state comes back as its own type
/// ([`crate::Document::plugin`]).
///
/// ```
/// use proseframe::document::{Plugin, PluginKey};
///
/// struct WordCount {
///     words: usize,
/// }
///
/// impl Plugin for WordCount {}
///
/// static WORDS: PluginKey<WordCount> = PluginKey::new("example.words");
/// # let _ = &WORDS;
/// ```
pub struct PluginKey<P> {
    name: &'static str,
    _plugin: PhantomData<fn() -> P>,
}

impl<P> PluginKey<P> {
    /// A key with this name. Names are unique among a document's plugins.
    pub const fn new(name: &'static str) -> PluginKey<P> {
        PluginKey {
            name,
            _plugin: PhantomData,
        }
    }

    /// The key's name.
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<P> fmt::Debug for PluginKey<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PluginKey").field(&self.name).finish()
    }
}

/// An application's rules on one document ([`crate::Document::add_plugin`]).
/// Every method has a do-nothing default; implement the ones the
/// application needs. See [`crate::engine::plugin`] for the order they
/// are asked in.
pub trait Plugin: Any {
    /// May `request` happen here? `Err` refuses it: the command answers
    /// [`Outcome::Rejected`] with this reason, a composition does not
    /// open, and [`crate::Document::can`] answers `false`. Every plugin is
    /// asked before any plugin's [`Self::rewrite`]. It only reads, and a
    /// toolbar asks it for every button it shows.
    ///
    /// # Errors
    ///
    /// The refusal, in the plugin's words ([`Rejection::Plugin`]) or the
    /// engine's.
    fn allows(
        &self,
        _request: &Request<'_>,
        _doc: &Read<'_>,
    ) -> std::result::Result<(), Rejection> {
        Ok(())
    }

    /// Run another command instead of `command`. The first plugin, in the
    /// document's order, that answers `Some` decides, and later plugins
    /// are not asked. [`crate::Document::can`] follows the rewrite: it
    /// answers for the command this answers. Plugins are not asked about
    /// the rewritten command again.
    fn rewrite(&self, _command: &Command, _doc: &Read<'_>) -> Option<Command> {
        None
    }

    /// The request is about to run: note what the plugin needs from the
    /// document as it stands, such as the words about to be replaced.
    /// Asked once every plugin allowed it and the rewrite is settled.
    ///
    /// It is asked before the drawn runs the request reaches are stored
    /// ([`DrawnText::materialize_in`](crate::engine::drawn::DrawnText::materialize_in)),
    /// and storing one can write past the selection: a run shown in place
    /// of stored letters and stored with the edit can take out a letter the
    /// selection did not hold. So the selection's length here is not what
    /// the request will replace; [`Self::after_edit`] sees what it did.
    fn before_edit(&mut self, _request: &Request<'_>, _doc: &Read<'_>) {}

    /// The request ran and applied. Write a follow-up through `edit`: its
    /// writes join the request's Undo entry, so one Undo takes back both,
    /// and it reads the document as the request left it
    /// ([`Edit::followed`]). Not asked after Undo and Redo, whose step is
    /// the history's, or after a command that was refused.
    ///
    /// Where the request is held to moving (a command whose effect is
    /// [`crate::engine::Effect::Moves`], or a read-only document), a write here is
    /// rolled back with the request and the request is refused.
    ///
    /// # Errors
    ///
    /// An error rolls back the whole step, the request's writes and every
    /// plugin's follow-up, and the request answers it.
    fn after_edit(&mut self, _edit: &mut Edit<'_>) -> std::result::Result<(), Error> {
        Ok(())
    }

    /// The request is over: `outcome` is what it answered, refusals
    /// included. A composition that was canceled, or rolled back, is
    /// [`Outcome::Rejected`] with [`Rejection::Canceled`] or the refusal
    /// that rolled it back. Not asked when the request failed with an
    /// error.
    fn finished(&mut self, _request: &Request<'_>, _outcome: &Outcome, _doc: &Read<'_>) {}

    /// The payload a copy or a cut is about to hand back, for the plugin to
    /// rewrite in place ([`ClipboardPayload`] says what it holds).
    /// Every plugin sees it, in order.
    fn on_copy(&mut self, _payload: &mut ClipboardPayload, _doc: &Read<'_>) {}

    /// An incoming payload, before a paste chooses between its fragment,
    /// its HTML and its plain text. Every plugin sees it, in order.
    fn on_paste(&mut self, _payload: &mut ClipboardPayload, _doc: &Read<'_>) {}

    /// Where a composition about to open at a collapsed caret goes, for a
    /// plugin whose typing lands somewhere other than the caret. The first
    /// plugin that answers
    /// decides; `None`, the default: at the caret.
    fn composition_at(&self, _doc: &Read<'_>) -> Option<CompositionAt> {
        None
    }
}

pub(super) struct Keyed<P>(pub(super) P);

pub(super) fn model_error(error: Error) -> ModelError {
    match error {
        Error::Model(e) => e,
        other => ModelError::Invariant(other.to_string()),
    }
}

impl<P: Plugin> Hooks for Keyed<P> {
    fn allows(&self, request: &Request<'_>, editor: &Editor) -> Result<(), Rejection> {
        self.0.allows(request, &Read::new(editor))
    }

    fn rewrite(&self, command: &Command, editor: &Editor) -> Option<Command> {
        self.0.rewrite(command, &Read::new(editor))
    }

    fn before_edit(&mut self, request: &Request<'_>, editor: &Editor) {
        self.0.before_edit(request, &Read::new(editor));
    }

    fn after_edit(
        &mut self,
        editor: &mut Editor,
        followed: Followed<'_>,
        since: ChangeMark,
    ) -> crate::model::Result<()> {
        let mut edit = Edit::following(editor, followed, since);
        self.0.after_edit(&mut edit).map_err(model_error)
    }

    fn finished(&mut self, request: &Request<'_>, outcome: &Outcome, editor: &Editor) {
        self.0.finished(request, outcome, &Read::new(editor));
    }

    fn on_copy(&mut self, payload: &mut ClipboardPayload, editor: &Editor) {
        self.0.on_copy(payload, &Read::new(editor));
    }

    fn on_paste(&mut self, payload: &mut ClipboardPayload, editor: &Editor) {
        self.0.on_paste(payload, &Read::new(editor));
    }

    fn composition_at(&self, editor: &Editor) -> Option<CompositionAt> {
        self.0.composition_at(&Read::new(editor))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

impl Editor {
    /// Install `plugin` under `key`, after the plugins already installed.
    ///
    /// # Errors
    ///
    /// [`crate::engine::plugin::PluginError::PluginNameTaken`] when a
    /// plugin of that name is installed.
    pub fn install<P: Plugin>(&mut self, key: &PluginKey<P>, plugin: P) -> PluginResult<()> {
        self.install_hooks(key.name, Box::new(Keyed(plugin)))
    }

    /// Take the plugin installed under `key` off, and hand it back.
    pub fn uninstall<P: Plugin>(&mut self, key: &PluginKey<P>) -> Option<P> {
        self.hooks(key.name)?.downcast_ref::<Keyed<P>>()?;
        let taken = self.take_hooks(key.name)?;
        taken.downcast::<Keyed<P>>().ok().map(|keyed| keyed.0)
    }

    /// The plugin installed under `key`.
    pub fn plugin<P: Plugin>(&self, key: &PluginKey<P>) -> Option<&P> {
        self.hooks(key.name)?
            .downcast_ref::<Keyed<P>>()
            .map(|keyed| &keyed.0)
    }

    /// The plugin installed under `key`, mutably.
    pub fn plugin_mut<P: Plugin>(&mut self, key: &PluginKey<P>) -> Option<&mut P> {
        self.hooks_mut(key.name)?
            .downcast_mut::<Keyed<P>>()
            .map(|keyed| &mut keyed.0)
    }
}

impl Request<'_> {
    /// Whether the request, run at the selection now, would write to the
    /// document, without running it: what a plugin that holds a command
    /// to moving asks in [`Plugin::allows`]. A composition and a
    /// [`crate::engine::Effect::Writes`] command write, and so does a step
    /// through history; a [`crate::engine::Effect::Moves`] command does
    /// not. A [`crate::engine::Effect::MovesOrWrites`] command is answered
    /// for the selection as it stands: Down at the end of a code block
    /// that ends the document writes a paragraph after it, and at the end
    /// of one with a block after it moves there. A custom command
    /// registered as one is taken to write.
    pub fn would_write(&self, doc: &Read<'_>) -> bool {
        let Request::Command(command) = self else {
            return true;
        };
        match doc.effect(command) {
            Effect::Moves => false,
            Effect::History | Effect::Writes(_) => true,
            Effect::MovesOrWrites(_) => match command {
                Command::Custom { .. } => true,
                other => doc.editor.writes_here(other),
            },
        }
    }
}

impl CommandSpec {
    /// Answer [`crate::Document::can`] for this command with `decide`,
    /// rather than by running it on a copy of the document. It is asked
    /// after the plugins and the document's access: a `can` it asks in
    /// turn asks no plugin.
    #[must_use]
    pub fn decide(self, decide: impl Fn(&Read<'_>, &CommandArgs) -> bool + 'static) -> CommandSpec {
        self.with_decision(Rc::new(move |editor: &Editor, args: &CommandArgs| {
            decide(&Read::new(editor), args)
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::{Plugin, PluginKey};
    use crate::document::testing::Chosen;
    use crate::document::{Document, Edit, Error, Initial, Profile, Read, Session};
    use crate::engine::plugin::Request;
    use crate::engine::plugin::counted::RUNS;
    use crate::engine::{Command, Outcome, Rejection, SurfaceConfig};

    struct Busy {
        calls: Rc<Cell<usize>>,
    }

    impl Busy {
        fn call(&self) {
            self.calls.set(self.calls.get() + 1);
        }
    }

    impl Plugin for Busy {
        fn allows(&self, _: &Request<'_>, _: &Read<'_>) -> Result<(), Rejection> {
            self.call();
            Ok(())
        }

        fn rewrite(&self, _: &Command, _: &Read<'_>) -> Option<Command> {
            self.call();
            None
        }

        fn before_edit(&mut self, _: &Request<'_>, _: &Read<'_>) {
            self.call();
        }

        fn after_edit(&mut self, edit: &mut Edit<'_>) -> Result<(), Error> {
            self.call();
            edit.insert(&edit.read().end(), "*").map(drop)
        }

        fn finished(&mut self, _: &Request<'_>, _: &Outcome, _: &Read<'_>) {
            self.call();
        }
    }

    const KEYS: [PluginKey<Busy>; 3] = [
        PluginKey::new("test.first"),
        PluginKey::new("test.second"),
        PluginKey::new("test.third"),
    ];

    #[test]
    fn a_typed_key_runs_its_command_once_and_asks_each_plugin_at_most_five_times() {
        let profile = Profile::new(
            "notes",
            crate::model::Schema::builtin(),
            SurfaceConfig::rich_text(),
        );
        let doc = Document::create(Chosen, profile, Session::new("p-17"), Initial::new()).unwrap();
        let calls: Vec<Rc<Cell<usize>>> = KEYS.iter().map(|_| Rc::default()).collect();
        for (key, calls) in KEYS.iter().zip(&calls) {
            let calls = calls.clone();
            doc.add_plugin(key, Busy { calls }).unwrap();
        }
        RUNS.with(|n| n.set(0));
        assert!(
            doc.execute(Command::InsertText("a".into()))
                .unwrap()
                .is_applied()
        );
        assert_eq!(RUNS.with(Cell::get), 1);
        assert!(calls.iter().all(|calls| calls.get() == 5));
    }
}
