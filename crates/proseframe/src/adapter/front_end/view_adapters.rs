use std::collections::HashMap;
use std::rc::Rc;

use crate::adapter::front_end::View;
use crate::engine::{Command, Editor, NodeRef, Outcome};
use crate::model::{Place, PlaceError, TextRange};
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::layout::{DocumentLayout, NodeImage, Rect};
use crate::view::node::{ExposedNode, NodeView};
use crate::view::presentation::Presentation;
use crate::view::shaper::Shaper;
use crate::view::typography::Typography;

impl View {
    #[allow(dead_code, reason = "the egui widget reads it")]
    pub(crate) fn origin(&self) -> (f32, f32) {
        self.seam.origin
    }

    pub(crate) fn typography(&self) -> &Typography {
        self.layout.typography()
    }

    pub(crate) fn front_end(&self) -> &FrontEnd {
        &self.core
    }

    pub(crate) fn front_end_mut(&mut self) -> &mut FrontEnd {
        &mut self.core
    }

    pub(crate) fn layout_mut(&mut self) -> &mut DocumentLayout {
        &mut self.layout
    }

    pub(crate) fn with_bound<R>(&mut self, f: impl FnOnce(&mut Bound<'_>) -> R) -> R {
        self.mount
            .bind(&mut self.core, &mut self.layout, f)
            .expect("a view is reached outside a call on its document")
    }

    pub(crate) fn query<R>(&mut self, f: impl FnOnce(&Editor, &mut DocumentLayout) -> R) -> R {
        self.with_bound(|bound| f(bound.editor, bound.layout))
    }

    pub(crate) fn execute(&mut self, command: Command) -> crate::model::Result<Outcome> {
        self.with_bound(|bound| bound.parts().execute(command))
    }

    pub(crate) fn set_presentation(&mut self, presentation: Presentation) {
        self.with_bound(|bound| bound.set_presentation(presentation));
    }

    pub(crate) fn place_for_point(&mut self, (x, y): (f32, f32), shaper: &dyn Shaper) -> Place {
        self.query(|editor, layout| {
            let doc = editor.document();
            doc.place_at_position(layout.position_for_point(doc, x, y, shaper))
        })
    }

    pub(crate) fn bounds_for_place(&mut self, place: &Place, shaper: &dyn Shaper) -> Option<Rect> {
        self.query(|editor, layout| {
            let doc = editor.document();
            let pos = doc.place_position(place).ok()?;
            Some(layout.bounds_for_position(doc, pos, shaper))
        })
    }

    pub(crate) fn rects_for(&mut self, range: &TextRange, shaper: &dyn Shaper) -> Vec<Rect> {
        self.query(|editor, layout| {
            let doc = editor.document();
            match doc.range_positions(range) {
                Ok(range) => layout.rects_for_range(doc, range, shaper),
                Err(_) => Vec::new(),
            }
        })
    }

    pub(crate) fn reveal(&mut self, range: &TextRange) -> Result<(), PlaceError> {
        let range = self.query(|editor, _| editor.document().range_positions(range))?;
        self.core.reveal.range(range);
        Ok(())
    }

    #[allow(dead_code, reason = "the GPUI adapter and egui with internals read it")]
    pub(crate) fn gap_cursor_rect(&mut self) -> Option<Rect> {
        if !self.core.accepts_input() {
            return None;
        }
        self.with_bound(|bound| bound.core.edit.gap_cursor_rect(bound.editor, bound.layout))
    }

    pub(crate) fn node_room(&mut self, node: NodeRef, shaper: &dyn Shaper) -> Option<f32> {
        self.query(|editor, layout| layout.node_room(editor.document(), node, shaper))
    }

    #[allow(dead_code, reason = "the GPUI adapter and egui with internals read it")]
    pub(crate) fn node_image(&mut self, node: NodeRef, shaper: &dyn Shaper) -> Option<NodeImage> {
        self.query(|editor, layout| layout.node_image(editor.document(), node, shaper))
    }
}

#[cfg(feature = "internals")]
impl View {
    #[allow(dead_code, reason = "the egui widget reads it")]
    pub(crate) fn layout(&self) -> &DocumentLayout {
        &self.layout
    }
}

pub(crate) struct NodeViews<V: ?Sized>(HashMap<String, Rc<V>>);

impl<V: ?Sized> Default for NodeViews<V> {
    fn default() -> Self {
        NodeViews(HashMap::new())
    }
}

impl<V: ?Sized> std::fmt::Debug for NodeViews<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

impl<V: ?Sized> NodeViews<V> {
    pub(crate) fn set(
        &mut self,
        view: &mut View,
        type_name: String,
        hosted: Rc<V>,
        plain: Rc<dyn NodeView>,
    ) -> Option<Rc<V>> {
        view.layout.set_node_view(type_name.clone(), plain);
        self.0.insert(type_name, hosted)
    }

    pub(crate) fn remove(&mut self, view: &mut View, type_name: &str) -> Option<Rc<V>> {
        view.layout.remove_node_view(type_name);
        self.0.remove(type_name)
    }

    pub(crate) fn for_nodes(&self, nodes: &[ExposedNode]) -> Vec<(usize, Rc<V>)> {
        if self.0.is_empty() {
            return Vec::new();
        }
        nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let view = self.0.get(&node.type_name)?;
                let same = std::ptr::addr_eq(Rc::as_ptr(view), Rc::as_ptr(&node.view));
                same.then(|| (index, view.clone()))
            })
            .collect()
    }
}
