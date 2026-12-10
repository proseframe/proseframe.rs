use crate::adapter::front_end::View;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::layout::DocumentLayout;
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
        self.source
            .bind(&mut self.core, &mut self.layout, f)
            .expect("a view is reached outside a call on its document")
    }
}

#[cfg(feature = "internals")]
impl View {
    #[allow(dead_code, reason = "the egui widget reads it")]
    pub(crate) fn layout(&self) -> &DocumentLayout {
        &self.layout
    }
}
