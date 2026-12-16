use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::time::Duration;

use proseframe::adapter::front_end::paint::{self, Scene};
use proseframe::adapter::front_end::{Bound, FrontEnd, Mount};
use proseframe::document::Feature;
use proseframe::extension::frame;
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::Document;
use proseframe::view::theme::Theme;
use tiny_skia::Pixmap;

use crate::documents::{Kept, adopt};
use crate::shaper::CosmicShaper;
use crate::surface::SkiaSurface;

pub struct Surface {
    doc: proseframe::Document<Kept>,
    mount: Mount,
    pub layout: DocumentLayout,
    core: FrontEnd,
    pub shaper: Rc<CosmicShaper>,
    pub size: (f32, f32),
    pub elapsed: Duration,
}

impl Deref for Surface {
    type Target = FrontEnd;

    fn deref(&self) -> &FrontEnd {
        &self.core
    }
}

impl DerefMut for Surface {
    fn deref_mut(&mut self) -> &mut FrontEnd {
        &mut self.core
    }
}

impl Surface {
    pub fn new(
        document: Document,
        shaper: CosmicShaper,
        theme: Theme,
        size: (f32, f32),
    ) -> Surface {
        let doc = adopt(document);
        let mount = Mount::new(&doc);
        let (layout, mut core) = mount
            .open(shaper.typography.clone())
            .expect("no call on the document is running");
        core.set_theme(theme);
        core.set_reduced_motion(true);
        Surface {
            doc,
            mount,
            layout,
            core,
            shaper: Rc::new(shaper),
            size,
            elapsed: Duration::ZERO,
        }
    }

    pub fn bind<R>(&mut self, f: impl FnOnce(&mut Bound<'_>) -> R) -> R {
        self.mount
            .bind(&mut self.core, &mut self.layout, f)
            .expect("no call on the document is running")
    }

    pub fn add_feature(&mut self, feature: Feature) {
        self.doc
            .add_feature(feature)
            .expect("the document's schema has the feature's names");
        self.bind(|_| ());
    }

    pub fn prepare(&mut self) -> frame::Prepared {
        let (shaper, size) = (Rc::clone(&self.shaper), self.size);
        self.bind(|bound| bound.prepare(shaper.as_ref(), size))
    }

    pub fn render(&mut self) -> Pixmap {
        let (shaper, size) = (Rc::clone(&self.shaper), self.size);
        let (prepared, origin) = self.bind(|bound| {
            let prepared = bound.prepare_settled(shaper.as_ref(), size);
            let origin = bound.place((0.0, 0.0), size.0, prepared.viewport);
            (prepared, origin)
        });
        let theme = self.core.theme();
        let mut canvas = SkiaSurface::new(self.size, self.core.scale(), theme, Rc::clone(&shaper));
        let caret_visible = self.core.is_focused() && self.core.blink().phase(self.elapsed);
        let mut parts = self
            .core
            .paint_parts(&self.layout, &prepared.annotations, true);
        parts.caret_visible = caret_visible;
        let scene = Scene {
            frame: prepared.frame,
            origin,
            shaper: shaper.as_ref(),
        };
        paint::draw(&prepared.steps, &prepared.blocks, scene, parts, &mut canvas);
        canvas.finish()
    }

    pub fn write_png(&mut self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let png = self
            .render()
            .encode_png()
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, png)
    }
}
