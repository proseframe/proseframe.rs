use std::fmt;
use std::rc::Rc;
use std::time::Instant;

use crate::document::{Backend, Document, Error, Feature, Notice, Read, Subscription};
use crate::engine::Editor;
use crate::store::ChangeKind;
use crate::view::clock::Clock;
use crate::view::front_end::{Bound, FrontEnd, PickedParts};
use crate::view::layout::DocumentLayout;
use crate::view::typography::Typography;

trait Mounted {
    fn bind(&self, binding: u64, f: &mut dyn FnMut(&mut Editor, bool)) -> Result<(), Error>;
    fn read(&self, f: &mut dyn FnMut(&Editor)) -> Result<(), Error>;
    fn observe(&self, f: Box<dyn FnMut(&Notice)>) -> Subscription;
    fn generation(&self) -> u64;
    fn new_binding(&self) -> u64;
    fn clock(&self) -> Rc<dyn Clock>;
    fn features_changed(&self) -> u64;
    fn features(&self) -> Vec<(u64, Rc<Feature>)>;
}

impl<B: Backend> Mounted for Document<B> {
    fn bind(&self, binding: u64, f: &mut dyn FnMut(&mut Editor, bool)) -> Result<(), Error> {
        let shared = &*self.shared;
        let elsewhere = shared.composer.get().is_some_and(|id| id != binding);
        let reason = shared.profile.typing_reason();
        let composing = self.run(ChangeKind::Input, reason, |editor| {
            f(editor, elsewhere);
            editor.is_composing()
        })?;
        if composing && shared.composer.get().is_none() {
            shared.composer.set(Some(binding));
        }
        Ok(())
    }

    fn read(&self, f: &mut dyn FnMut(&Editor)) -> Result<(), Error> {
        let editor = self.shared.editor.try_borrow().map_err(|_| Error::Busy)?;
        f(&editor);
        Ok(())
    }

    fn observe(&self, f: Box<dyn FnMut(&Notice)>) -> Subscription {
        Document::observe(self, f)
    }

    fn generation(&self) -> u64 {
        Document::generation(self)
    }

    fn new_binding(&self) -> u64 {
        let next = self.shared.bindings.get() + 1;
        self.shared.bindings.set(next);
        next
    }

    fn clock(&self) -> Rc<dyn Clock> {
        self.shared.session.clock()
    }

    fn features_changed(&self) -> u64 {
        self.shared.features_changed.get()
    }

    fn features(&self) -> Vec<(u64, Rc<Feature>)> {
        self.placed_features()
    }
}

/// A front end's hold on a shared document ([`crate::Document`]): one
/// view of it among any number.
///
/// Every view of a document shares its selection, its Undo and its
/// composition. Each keeps its own layout and [`FrontEnd`], so each can be
/// at its own width, scroll and theme. A front end keeps a `Mount` beside
/// them and borrows the document for one call at a time ([`Mount::bind`]),
/// never across a callback of its toolkit.
///
/// A change made anywhere (by this view, another view or code holding the
/// document) reaches each view through [`Mount::observe`]. A front end
/// subscribes once, when it mounts, and asks its toolkit for a frame from
/// there. The observer runs after the change, with nothing borrowed, on the
/// document's thread, but it may run inside the front end's own event
/// handling: it schedules the frame rather than drawing or calling back
/// into the view (GPUI's `EditorView` spawns a task, egui's
/// `EditorWidget` asks its `Context` for a repaint). [`Mount::generation`]
/// lets the front end skip a frame its last one already shows.
///
/// The composition belongs to the view that opened it. A frame of another
/// view leaves it open, even a view that takes no input, and input that
/// arrives at another view commits it first.
pub struct Mount {
    doc: Rc<dyn Mounted>,
    binding: u64,
}

impl fmt::Debug for Mount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mount")
            .field("binding", &self.binding)
            .field("generation", &self.doc.generation())
            .finish_non_exhaustive()
    }
}

struct SessionClock(Rc<dyn Clock>);

impl Clock for SessionClock {
    fn now_ms(&self) -> u64 {
        self.0.now_ms()
    }

    fn now(&self) -> Instant {
        self.0.now()
    }
}

impl Mount {
    /// A new view's hold on `doc`. Each mount is a view of its own: the
    /// composition knows which one opened it.
    pub fn new<B: Backend>(doc: &Document<B>) -> Mount {
        let doc: Rc<dyn Mounted> = Rc::new(doc.clone());
        let binding = doc.new_binding();
        Mount { doc, binding }
    }

    /// The layout and front-end state of a new view of the document, in
    /// `typography`: in step with the document as it stands, and timed by
    /// its session's clock ([`crate::document::Session::clock`]), which
    /// also stamps every change the view makes.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when called from inside a call on the
    /// document.
    pub fn open(&self, typography: Typography) -> Result<(DocumentLayout, FrontEnd), Error> {
        let mut layout = DocumentLayout::new(typography);
        let core = self.read_editor(|editor| {
            layout.set_hiding(Some(editor.hiding().clone()));
            layout.sync(editor.document());
            FrontEnd::new(editor, &layout)
        })?;
        let mut core = core;
        core.time_by_session(Box::new(SessionClock(self.doc.clock())));
        self.pick_up_features(&mut core, &mut layout);
        Ok((layout, core))
    }

    fn pick_up_features(&self, core: &mut FrontEnd, layout: &mut DocumentLayout) {
        let changed = self.doc.features_changed();
        if core.picked.seen == Some(changed) {
            return;
        }
        let features = self.doc.features();
        core.picked.seen = Some(changed);
        let picked = &mut core.picked;
        picked.owners.resize(core.extensions.len(), None);
        let on: Vec<u64> = features.iter().map(|(serial, _)| *serial).collect();
        for parts in picked
            .parts
            .extract_if(.., |parts| !on.contains(&parts.serial))
        {
            for name in &parts.block_renderers {
                layout.remove_block_renderer(name);
            }
            for name in &parts.inline_renderers {
                layout.remove_inline_renderer(name);
            }
            for name in &parts.inline_views {
                layout.remove_inline_view(name);
            }
            for name in &parts.text_colors {
                layout.remove_text_colors(name);
            }
            for name in &parts.block_parts {
                layout.remove_block_parts(name);
            }
            for kind in &parts.annotations {
                layout.stop_drawing_annotations(kind);
            }
            for name in &parts.mark_looks {
                layout.remove_mark_look(name);
            }
            for kind in &parts.annotation_looks {
                layout.remove_annotation_look(kind);
            }
            for i in (0..picked.owners.len()).rev() {
                if picked.owners[i] == Some(parts.serial) {
                    picked.owners.remove(i);
                    core.extensions.remove(i);
                }
            }
        }
        for (serial, feature) in features {
            if core.picked.parts.iter().any(|parts| parts.serial == serial) {
                continue;
            }
            pick_up_feature(core, layout, serial, &feature);
        }
    }

    /// `f` over the front end's state, its layout and the document joined
    /// for one call, as a [`Bound`]. The layout first takes in what
    /// changed since it last looked. What `f` changes is stamped with the
    /// session's author, clock and the profile's typing reason, and is told
    /// to every observer of the document after `f` returns.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call on the document is
    /// running, or its observers are; `f` did not run.
    pub fn bind<R>(
        &self,
        core: &mut FrontEnd,
        layout: &mut DocumentLayout,
        f: impl FnOnce(&mut Bound<'_>) -> R,
    ) -> Result<R, Error> {
        self.pick_up_features(core, layout);
        let mut f = Some(f);
        let mut out = None;
        self.doc.bind(self.binding, &mut |editor, elsewhere| {
            if let Some(f) = f.take() {
                core.set_composing_elsewhere(elsewhere);
                layout.sync(editor.document());
                out = Some(f(&mut core.bind(editor, layout)));
                core.set_composing_elsewhere(false);
            }
        })?;
        out.ok_or(Error::Busy)
    }

    /// Read the document as it stands ([`crate::Document::read`]).
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] from inside an edit or a command on it.
    pub fn read<R>(&self, f: impl FnOnce(Read<'_>) -> R) -> Result<R, Error> {
        self.read_editor(|editor| f(Read::new(editor)))
    }

    pub(crate) fn read_editor<R>(&self, f: impl FnOnce(&Editor) -> R) -> Result<R, Error> {
        let mut f = Some(f);
        let mut out = None;
        self.doc.read(&mut |editor| {
            if let Some(f) = f.take() {
                out = Some(f(editor));
            }
        })?;
        out.ok_or(Error::Busy)
    }

    /// Call `f` after every call on the document that changed it or moved
    /// its selection, from anywhere, until the subscription is dropped
    /// ([`crate::Document::observe`]).
    pub fn observe(&self, f: impl FnMut(&Notice) + 'static) -> Subscription {
        self.doc.observe(Box::new(f))
    }

    /// How many changes the document has told its observers of
    /// ([`crate::Document::generation`]): a front end whose last frame was
    /// drawn at this generation shows every one.
    pub fn generation(&self) -> u64 {
        self.doc.generation()
    }
}

pub(crate) fn pick_up_feature(
    core: &mut FrontEnd,
    layout: &mut DocumentLayout,
    serial: u64,
    feature: &Feature,
) {
    let picked = &mut core.picked;
    picked.owners.resize(core.extensions.len(), None);
    let view = feature.view_parts();
    let mut parts = PickedParts {
        serial,
        ..PickedParts::default()
    };
    for (name, renderer) in view.block_renderers() {
        layout.set_block_renderer(name.clone(), renderer.clone());
        parts.block_renderers.push(name.clone());
    }
    for (name, renderer) in view.inline_renderers() {
        layout.set_inline_renderer(name.clone(), renderer.clone());
        parts.inline_renderers.push(name.clone());
    }
    for (name, inline) in view.inline_views() {
        layout.set_inline_view(name.clone(), inline.clone());
        parts.inline_views.push(name.clone());
    }
    for (name, colors) in view.text_colors() {
        layout.set_text_colors(name.clone(), colors.clone());
        parts.text_colors.push(name.clone());
    }
    for (name, block_parts) in view.block_parts() {
        layout.set_block_parts(name.clone(), block_parts.clone());
        parts.block_parts.push(name.clone());
    }
    for kind in view.drawn_annotations() {
        layout.draw_annotations(kind);
        parts.annotations.push(kind.to_owned());
    }
    for (name, look) in view.mark_looks() {
        layout.set_mark_look(name, look.clone());
        parts.mark_looks.push(name.to_owned());
    }
    for (kind, look) in view.annotation_looks() {
        layout.set_annotation_look(kind, look.clone());
        parts.annotation_looks.push(kind.to_owned());
    }
    for extension in view.extensions() {
        core.extensions.push(extension);
        picked.owners.push(Some(serial));
    }
    picked.parts.push(parts);
}
