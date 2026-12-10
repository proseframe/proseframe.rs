use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Context, Entity};

use crate::engine::Command;
use crate::engine::binding::{Binding, TextBinding};
use crate::model::{AttrRef, ChangeMark};

use crate::gpui::view::{EditorEvent, EditorView};

struct Shared {
    binding: TextBinding,
    outer_mark: ChangeMark,
}

impl EditorView {
    /// Make this view a window onto the field `attr` of `outer`'s
    /// document ([`crate::adapter::front_end::binding`]): its editor is bound
    /// ([`crate::engine::Editor::bind`]) and shows the field now; what is
    /// typed here goes to `outer` as [`Command::EditTextAttr`], an input
    /// method's composition one undo entry there; Undo and Redo here run
    /// on `outer` ([`EditorEvent::ForwardUndo`]); and an outer change to
    /// the field (an undo there, a peer's edit, a move of its node) comes
    /// in with the caret kept.
    ///
    /// Host this view in the node's frame with
    /// [`crate::extension::nested_editor`], which keeps its keys and presses
    /// from the outer view. The binding lasts while both views do.
    #[cfg(feature = "internals")]
    pub fn bind_text(&mut self, outer: &Entity<EditorView>, attr: AttrRef, cx: &mut Context<Self>) {
        self.with_engine(|editor| {
            if !editor.is_bound() {
                editor.bind(Binding::forwarding());
            }
        });
        let binding = TextBinding::new(attr);
        let (synced, outer_mark) = {
            let outer = outer.read(cx);
            outer.read_engine(|outer| {
                let synced = self.with_engine(|inner| binding.sync(outer, inner));
                (synced, outer.document().change_mark())
            })
        };
        if let Err(error) = synced {
            cx.emit(EditorEvent::Failed(Rc::new(error)));
        }
        cx.notify();
        let shared = Rc::new(RefCell::new(Shared {
            binding,
            outer_mark,
        }));

        let incoming = shared.clone();
        cx.subscribe(
            outer,
            move |inner: &mut EditorView, outer: Entity<EditorView>, event: &EditorEvent, cx| {
                if !matches!(event, EditorEvent::Changed) {
                    return;
                }
                let mut shared = incoming.borrow_mut();
                let synced = outer.read(cx).read_engine(|outer| {
                    let document = outer.document();
                    let changes = document.changes_since(shared.outer_mark).map(<[_]>::to_vec);
                    shared.outer_mark = document.change_mark();
                    inner.with_engine(|inner| match changes {
                        Some(changes) => shared
                            .binding
                            .after_outer(&changes, outer, inner)
                            .map(|_| ()),
                        None => shared.binding.sync(outer, inner).map(|_| ()),
                    })
                });
                if let Err(error) = synced {
                    cx.emit(EditorEvent::Failed(Rc::new(error)));
                }
                cx.notify();
            },
        )
        .detach();

        let outgoing = shared;
        let this = cx.entity();
        outer.update(cx, |_, cx| {
            cx.subscribe(
                &this,
                move |outer: &mut EditorView,
                      inner: Entity<EditorView>,
                      event: &EditorEvent,
                      cx| {
                    let command = match event {
                        EditorEvent::Changed => None,
                        EditorEvent::ForwardUndo => Some(Command::Undo),
                        EditorEvent::ForwardRedo => Some(Command::Redo),
                        _ => return,
                    };
                    let mut shared = outgoing.borrow_mut();
                    inner.update(cx, |inner, cx| {
                        let forwarded = inner.with_engine(|inner| {
                            outer.with_engine(|outer| match command {
                                None => shared.binding.forward(inner, outer).map(|_| ()),
                                Some(command) => shared
                                    .binding
                                    .forward_history(command, inner, outer)
                                    .map(|_| ()),
                            })
                        });
                        if let Err(error) = forwarded {
                            cx.emit(EditorEvent::Failed(Rc::new(error)));
                        }
                        cx.notify();
                    });
                    cx.notify();
                },
            )
            .detach();
        });
    }
}
