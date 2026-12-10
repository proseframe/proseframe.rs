use std::cell::RefCell;
use std::collections::HashMap;

use crate::view::fonts::FontDescriptor;
use crate::view::glyphs::row_glyphs_at;
use crate::view::layout::BlockLayout;
use crate::view::shaper::{GlyphDetail, Shaper};

type Key = (usize, u32, u32, u32, u32);

#[derive(Debug, Default)]
pub(crate) struct CrossingCache {
    faces: RefCell<Vec<FontDescriptor>>,
    crossings: RefCell<HashMap<Key, Option<(f32, f32)>>>,
}

impl CrossingCache {
    pub(crate) fn clear(&self) {
        self.faces.borrow_mut().clear();
        self.crossings.borrow_mut().clear();
    }

    fn face_index(&self, font: &FontDescriptor) -> usize {
        let mut faces = self.faces.borrow_mut();
        if let Some(i) = faces.iter().position(|f| f == font) {
            return i;
        }
        faces.push(font.clone());
        faces.len() - 1
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Crossings<'a> {
    shaper: &'a dyn Shaper,
    cache: &'a CrossingCache,
}

impl std::fmt::Debug for Crossings<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crossings").finish_non_exhaustive()
    }
}

impl<'a> Crossings<'a> {
    pub(crate) fn new(shaper: &'a dyn Shaper, cache: &'a CrossingCache) -> Option<Crossings<'a>> {
        (cfg!(feature = "skip-ink") && shaper.glyph_detail() == GlyphDetail::Identified)
            .then_some(Crossings { shaper, cache })
    }

    pub(crate) fn gaps(
        &self,
        layout: &BlockLayout,
        (left, top): (f32, f32),
        row: usize,
        (band_top, band_bottom): (f32, f32),
        (x0, x1): (f32, f32),
        gap: f32,
    ) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for glyph in row_glyphs_at(layout, left, top, row) {
            if glyph.is_emoji
                || glyph.x < x0 - 2.0 * glyph.font_size
                || glyph.x > x1 + glyph.font_size
            {
                continue;
            }
            let Some(face) = layout.fonts.iter().find(|f| f.id == glyph.font) else {
                continue;
            };
            let band = (band_top - glyph.y, band_bottom - glyph.y);
            if let Some((a, b)) = self.crossing(&face.font, glyph.glyph.0, glyph.font_size, band) {
                out.push((glyph.x + a - gap, glyph.x + b + gap));
            }
        }
        out
    }

    fn crossing(
        &self,
        font: &FontDescriptor,
        glyph: u32,
        size: f32,
        band: (f32, f32),
    ) -> Option<(f32, f32)> {
        let key = (
            self.cache.face_index(font),
            glyph,
            size.to_bits(),
            band.0.to_bits(),
            band.1.to_bits(),
        );
        if let Some(found) = self.cache.crossings.borrow().get(&key) {
            return *found;
        }
        let found = self
            .shaper
            .face(font)
            .and_then(|face| outline::crossing(&face, font, glyph, size, band));
        self.cache.crossings.borrow_mut().insert(key, found);
        found
    }
}

#[cfg(not(feature = "skip-ink"))]
mod outline {
    use crate::view::fonts::{FaceMatch, FontDescriptor};

    pub(super) fn crossing(
        _: &FaceMatch,
        _: &FontDescriptor,
        _: u32,
        _: f32,
        _: (f32, f32),
    ) -> Option<(f32, f32)> {
        None
    }
}

#[cfg(feature = "skip-ink")]
mod outline {
    use skrifa::instance::{Location, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

    use crate::view::fonts::{FaceMatch, FontDescriptor};

    const SYNTHETIC_ITALIC_SHEAR: f32 = 0.2126;
    const CURVE_STEPS: usize = 8;

    pub(super) fn crossing(
        face: &FaceMatch,
        font: &FontDescriptor,
        glyph: u32,
        size: f32,
        band: (f32, f32),
    ) -> Option<(f32, f32)> {
        let parsed = FontRef::new(&face.face.bytes).ok()?;
        let axes = parsed.axes();
        let mut settings = Vec::new();
        let mut synthetic_bold = face.synthetic_bold;
        let mut synthetic_italic = face.synthetic_italic;
        if let Some(wght) = axes.get_by_tag(Tag::new(b"wght")) {
            settings.push((
                wght.tag(),
                font.weight.0.clamp(wght.min_value(), wght.max_value()),
            ));
            synthetic_bold = font.weight.0 - wght.max_value() >= 200.0;
        }
        if font.italic
            && let Some(ital) = axes.get_by_tag(Tag::new(b"ital"))
        {
            settings.push((ital.tag(), 1.0f32.clamp(ital.min_value(), ital.max_value())));
            synthetic_italic = false;
        }
        let location: Location = axes.location(settings);
        let outline = parsed.outline_glyphs().get(GlyphId::new(glyph))?;
        let mut pen = Crossing {
            band,
            shear: if synthetic_italic {
                SYNTHETIC_ITALIC_SHEAR
            } else {
                0.0
            },
            start: (0.0, 0.0),
            last: (0.0, 0.0),
            extent: None,
        };
        outline
            .draw(DrawSettings::unhinted(Size::new(size), &location), &mut pen)
            .ok()?;
        pen.close();
        let embolden = if synthetic_bold { size / 48.0 } else { 0.0 };
        pen.extent.map(|(a, b)| (a - embolden, b + embolden))
    }

    struct Crossing {
        band: (f32, f32),
        shear: f32,
        start: (f32, f32),
        last: (f32, f32),
        extent: Option<(f32, f32)>,
    }

    impl Crossing {
        fn place(&self, x: f32, y: f32) -> (f32, f32) {
            (x + self.shear * y, -y)
        }

        fn segment(&mut self, to: (f32, f32)) {
            let from = self.last;
            self.last = to;
            let (top, bottom) = self.band;
            let (lo, hi) = if from.1 <= to.1 {
                (from, to)
            } else {
                (to, from)
            };
            if hi.1 < top || lo.1 > bottom {
                return;
            }
            let at = |y: f32| {
                if (hi.1 - lo.1).abs() < f32::EPSILON {
                    lo.0
                } else {
                    lo.0 + (hi.0 - lo.0) * (y - lo.1) / (hi.1 - lo.1)
                }
            };
            let (y0, y1) = (lo.1.max(top), hi.1.min(bottom));
            for x in [at(y0), at(y1)] {
                self.extent = Some(match self.extent {
                    None => (x, x),
                    Some((a, b)) => (a.min(x), b.max(x)),
                });
            }
        }
    }

    impl OutlinePen for Crossing {
        fn move_to(&mut self, x: f32, y: f32) {
            self.close();
            let p = self.place(x, y);
            self.start = p;
            self.last = p;
        }

        fn line_to(&mut self, x: f32, y: f32) {
            let p = self.place(x, y);
            self.segment(p);
        }

        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            let p0 = self.last;
            let c = self.place(cx0, cy0);
            let p1 = self.place(x, y);
            for i in 1..=CURVE_STEPS {
                let t = i as f32 / CURVE_STEPS as f32;
                let u = 1.0 - t;
                self.segment((
                    u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0,
                    u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1,
                ));
            }
        }

        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            let p0 = self.last;
            let c0 = self.place(cx0, cy0);
            let c1 = self.place(cx1, cy1);
            let p1 = self.place(x, y);
            for i in 1..=CURVE_STEPS {
                let t = i as f32 / CURVE_STEPS as f32;
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                self.segment((
                    a * p0.0 + b * c0.0 + c * c1.0 + d * p1.0,
                    a * p0.1 + b * c0.1 + c * c1.1 + d * p1.1,
                ));
            }
        }

        fn close(&mut self) {
            if self.last != self.start {
                let start = self.start;
                self.segment(start);
            }
        }
    }
}
