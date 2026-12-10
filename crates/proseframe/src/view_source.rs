use crate::document::Error;
use crate::document::mount::Mount;
use crate::engine::Editor;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::layout::DocumentLayout;

#[derive(Debug)]
pub(crate) enum Source {
    Shared(Mount),
}

impl Source {
    pub(crate) fn bind<R>(
        &mut self,
        core: &mut FrontEnd,
        layout: &mut DocumentLayout,
        f: impl FnOnce(&mut Bound<'_>) -> R,
    ) -> Result<R, Error> {
        match self {
            Source::Shared(mount) => mount.bind(core, layout, f),
        }
    }

    pub(crate) fn read<R>(&self, f: impl FnOnce(&Editor) -> R) -> Result<R, Error> {
        match self {
            Source::Shared(mount) => mount.read_editor(f),
        }
    }

    pub(crate) fn mount(&self) -> Option<&Mount> {
        match self {
            Source::Shared(mount) => Some(mount),
        }
    }
}
