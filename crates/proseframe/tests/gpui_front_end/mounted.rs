use gpui::Context;
use proseframe::document::{Profile, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::gpui::EditorView;
use proseframe::model::Document;
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

pub(crate) use crate::support::Same;

pub(crate) type Handle = proseframe::Document<Same>;

pub(crate) fn handle(document: Document, config: SurfaceConfig, clock: &ManualClock) -> Handle {
    let profile = Profile::new("gpui-front-end", document.schema().clone(), config);
    let session = Session::new("gpui-front-end").with_clock(clock.clone());
    let same = Same::as_in(&document);
    Handle::adopt(same, document, profile, session)
        .expect("a document under a handle of its own store and schema")
}

pub(crate) fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = 20.0;
    t.block_gap = 10.0;
    t.padding = 20.0;
    t
}

pub(crate) fn view(
    doc: &Handle,
    typography: Typography,
    cx: &mut Context<EditorView>,
) -> EditorView {
    let mut view = EditorView::new(doc.clone(), cx);
    view.style_mut().set_typography(typography);
    view
}

pub(crate) fn model<R>(doc: &Handle, f: impl FnOnce(&Document) -> R) -> R {
    doc.with_editor(|editor| f(editor.document()))
        .expect("the document is not busy")
}
