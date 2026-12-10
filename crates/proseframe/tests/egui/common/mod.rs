#![allow(unreachable_pub)]
#![allow(dead_code)]

use proseframe::document::{Profile, Session};
use proseframe::egui::EditorWidget;
use proseframe::egui::fonts;
use proseframe::egui::shaper::EguiShaper;
use proseframe::engine::{Editor, Platform, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::Document;
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

#[allow(unused_imports)]
pub use proseframe_cosmic::documents::{marks_document, table_document};

pub const PIXELS_PER_POINT: f32 = 2.0;

pub(crate) use crate::support::Same;

pub type Handle = proseframe::Document<Same>;

pub fn handle(document: Document, config: SurfaceConfig) -> Handle {
    let profile = Profile::new("egui", document.schema().clone(), config);
    let same = Same::as_in(&document);
    Handle::adopt(same, document, profile, Session::new("egui"))
        .expect("a document under a handle of its own store and schema")
}

pub fn timed_handle(document: Document, config: SurfaceConfig, clock: &ManualClock) -> Handle {
    let profile = Profile::new("egui", document.schema().clone(), config);
    let same = Same::as_in(&document);
    let session = Session::new("egui").with_clock(clock.clone());
    Handle::adopt(same, document, profile, session)
        .expect("a document under a handle of its own store and schema")
}

pub fn mounted(
    document: Document,
    config: SurfaceConfig,
    ctx: &egui::Context,
) -> (Handle, EditorWidget) {
    let doc = handle(document, config);
    let widget = EditorWidget::new(doc.clone(), ctx);
    (doc, widget)
}

pub fn model<R>(doc: &Handle, f: impl FnOnce(&Document) -> R) -> R {
    doc.with_editor(|editor| f(editor.document()))
        .expect("the document is not busy")
}

pub fn engine<R>(doc: &Handle, f: impl FnOnce(&mut Editor) -> R) -> R {
    doc.with_editor(f).expect("the document is not busy")
}

pub fn context() -> egui::Context {
    context_at(PIXELS_PER_POINT)
}

pub fn context_at(pixels_per_point: f32) -> egui::Context {
    let ctx = egui::Context::default();
    fonts::install(&ctx);
    ctx.set_pixels_per_point(pixels_per_point);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(
            fonts::ensure(ui.ctx()),
            "the four reading cuts are in the first pass's fonts"
        );
    });
    output.textures_delta.clear();
    ctx
}

pub fn primary() -> egui::Modifiers {
    let mac = Platform::current().is_mac();
    egui::Modifiers {
        mac_cmd: mac,
        ctrl: !mac,
        command: true,
        ..egui::Modifiers::NONE
    }
}

pub fn shaper() -> EguiShaper {
    EguiShaper::new(context(), fonts::typography())
}

pub fn typography() -> Typography {
    fonts::typography()
}

#[cfg(feature = "automerge")]
pub fn article() -> Document {
    let path = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../fixtures/documents/article.automerge");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Document::load(&bytes).expect("the fixture is an automerge document")
}

pub const SIZE: [f32; 2] = [900.0, 760.0];

pub struct Driver {
    pub ctx: egui::Context,
    pub doc: Handle,
    pub widget: EditorWidget,
    pub clock: ManualClock,
    time: f64,
    pub tree: Option<egui::accesskit::TreeUpdate>,
    pub ime: Option<egui::output::IMEOutput>,
    pub changed: bool,
    pub shapes: Vec<egui::epaint::ClippedShape>,
}

impl Driver {
    pub fn new(document: Document) -> Driver {
        Driver::start(document, false)
    }

    pub fn with_accesskit(document: Document) -> Driver {
        Driver::start(document, true)
    }

    fn start(document: Document, accesskit: bool) -> Driver {
        let ctx = context();
        if accesskit {
            ctx.enable_accesskit();
        }
        let (doc, mut widget) = mounted(document, SurfaceConfig::rich_text(), &ctx);
        let clock = ManualClock::new(0);
        widget.front_end_mut().set_clock(clock.clone());
        let mut driver = Driver {
            ctx,
            doc,
            widget,
            clock,
            time: 1.0,
            tree: None,
            ime: None,
            changed: false,
            shapes: Vec::new(),
        };
        driver.pass(Vec::new());
        driver.pass(Vec::new());
        driver
    }

    pub fn pass(&mut self, events: Vec<egui::Event>) {
        self.pass_sized(events, SIZE);
    }

    pub fn pass_sized(&mut self, events: Vec<egui::Event>, size: [f32; 2]) {
        self.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(size[0], size[1]),
            )),
            time: Some(self.time),
            events,
            ..egui::RawInput::default()
        };
        let ctx = self.ctx.clone();
        let widget = &mut self.widget;
        let mut changed = false;
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            changed = widget.show_in(ui, rect).changed();
        });
        self.changed = changed;
        output.textures_delta.clear();
        self.tree = output.platform_output.accesskit_update.clone();
        self.ime = output.platform_output.ime;
        self.shapes = output.shapes.clone();
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    }

    pub fn ime(&mut self, events: Vec<egui::ImeEvent>) {
        self.pass(events.into_iter().map(egui::Event::Ime).collect());
    }

    pub fn model<R>(&self, f: impl FnOnce(&Document) -> R) -> R {
        model(&self.doc, f)
    }

    pub fn engine<R>(&self, f: impl FnOnce(&mut Editor) -> R) -> R {
        engine(&self.doc, f)
    }

    pub fn text(&self) -> String {
        self.model(|doc| doc.text())
    }

    pub fn block_text(&self, index: usize) -> String {
        self.model(|doc| doc.block_text(index).unwrap_or_default())
    }

    pub fn marked(&self) -> Option<String> {
        self.engine(|editor| {
            let range = editor.composition_range()?;
            Some(editor.document().text_range(range))
        })
    }

    pub fn selected(&self) -> String {
        self.engine(|editor| editor.document().text_range(editor.selection().range()))
    }
}

pub fn layout_for(doc: &Document, width: f32) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(width);
    layout.sync(doc);
    layout
}
