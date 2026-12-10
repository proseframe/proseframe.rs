use crate::engine::Command;
use crate::engine::binding::Binding;
use crate::model::{AttrRef, ChangeMark, Result};

use crate::egui::EditorWidget;

/// One widget made a window onto the field `attr` of another widget's
/// document ([`crate::adapter::front_end::binding`]), kept in step by the host calling
/// [`TextBinding::update`] once per pass, after both widgets' `ui`:
///
/// ```ignore
/// outer.ui(ui);
/// inner.ui(ui); // in the node's frame (`EguiNodeView::ui`)
/// binding.update(&mut outer, &mut inner)?;
/// ```
///
/// What was typed in the inner widget goes to the outer one as
/// [`Command::EditTextAttr`], an input method's composition one undo entry
/// there; its Undo and Redo, which it passes on
/// ([`crate::adapter::front_end::FrontEnd::take_forwarded`]), run on the
/// outer one; and an outer change to the field (an undo there, a peer's
/// edit, a move of its node) comes in with the caret kept.
#[derive(Debug)]
pub struct TextBinding {
    binding: crate::engine::binding::TextBinding,
    outer_mark: Option<ChangeMark>,
}

impl TextBinding {
    /// A binding to the field `attr` of the outer widget's document.
    pub fn new(attr: AttrRef) -> TextBinding {
        TextBinding {
            binding: crate::engine::binding::TextBinding::new(attr),
            outer_mark: None,
        }
    }

    /// The field.
    pub fn attr(&self) -> &AttrRef {
        self.binding.attr()
    }

    /// Keep the two widgets in step, once per pass after both have drawn:
    /// the inner widget's editor is bound on the first call
    /// ([`crate::engine::Editor::bind`]); what it did this pass goes to the
    /// outer widget, its forwarded Undo and Redo run there, and outer
    /// changes to the field come in. Each widget shows what changed on its
    /// next pass.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error.
    pub fn update(&mut self, outer: &mut EditorWidget, inner: &mut EditorWidget) -> Result<()> {
        inner.with_engine(|inner| {
            if !inner.is_bound() {
                inner.bind(Binding::forwarding());
            }
        });
        let forwarded: Vec<Command> = inner.take_forwarded();
        let binding = &mut self.binding;
        inner.with_engine(|inner| {
            outer.with_engine(|outer| {
                if forwarded.is_empty() {
                    binding.forward(inner, outer)?;
                }
                for command in forwarded {
                    binding.forward_history(command, inner, outer)?;
                }
                Ok::<_, crate::model::ModelError>(())
            })
        })?;
        let mark = self.outer_mark;
        let (changes, now) = outer.read_engine(|outer| {
            let document = outer.document();
            let changes = mark
                .and_then(|mark| document.changes_since(mark))
                .map(<[_]>::to_vec);
            (changes, document.change_mark())
        });
        outer.read_engine(|outer| {
            inner.with_engine(|inner| match changes {
                Some(changes) => binding.after_outer(&changes, outer, inner).map(|_| ()),
                None => binding.sync(outer, inner).map(|_| ()),
            })
        })?;
        self.outer_mark = Some(now);
        Ok(())
    }
}
