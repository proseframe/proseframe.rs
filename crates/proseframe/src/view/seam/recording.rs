use std::ops::Range as StdRange;

use crate::view::layout::{BlockLayout, Rect};
use crate::view::seam::{ClipContent, ClipKinds, Clipboard, Glyphs, PartKey, Surface};
use crate::view::theme::{Color, Theme};

/// One thing a frame drew, in paint order: what a recording surface
/// writes instead of pixels, for a test that reads a frame headless
/// (`EditorView::draw_with` on GPUI, `TestHost::draw`).
///
/// Every coordinate is in the space the frame was drawn in: document
/// space moved by the area's origin.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    /// A filled rectangle, bordered when `border_width` is not zero.
    Rect {
        /// Where, in document space.
        rect: Rect,
        /// Corner radius.
        radius: f32,
        /// The fill.
        fill: Color,
        /// Border width; 0 for none.
        border_width: f32,
        /// The border's color.
        border: Color,
    },
    /// A label centered in a rectangle.
    Label {
        /// The rectangle it is centered in.
        rect: Rect,
        /// The text.
        text: String,
        /// The family.
        family: String,
        /// The size in pixels.
        size: f32,
        /// The ink.
        color: Color,
    },
    /// A stroked polyline.
    Polyline {
        /// Its points, in document space.
        points: Vec<(f32, f32)>,
        /// The stroke's width.
        width: f32,
        /// The ink.
        color: Color,
    },
    /// A block's glyphs.
    Text {
        /// The block's index in the document.
        block: usize,
        /// Document-space top-left of its first row.
        origin: (f32, f32),
        /// How opaque it was drawn ([`crate::extension::Painter::opacity`]): 1 but in a node
        /// the presentation dims ([`crate::view::presentation`]).
        opacity: f32,
        /// The inks its glyphs are drawn in, as every front end resolves
        /// them ([`crate::extension::shaper::StyledRun::ink`] over the runs
        /// the block was shaped from): `(character range in the block's
        /// laid-out text, ink)`, in order, with neighbors of the same ink
        /// merged. A shaper that draws no glyphs (the monospace one) still
        /// draws a block's text here, so this is where a test sees the color
        /// an extension gave text ([`crate::extension::TextColors`]).
        inks: Vec<(StdRange<usize>, Color)>,
    },
    /// The shadow some of a block's glyphs cast.
    Shadow {
        /// The block's index in the document.
        block: usize,
        /// The bytes of the block's text whose glyphs cast it.
        bytes: StdRange<usize>,
        /// How far right of and below its glyph each shadow is drawn.
        offset: (f32, f32),
        /// Its color.
        color: Color,
    },
    /// A block's list marker.
    Marker {
        /// The block's index in the document.
        block: usize,
    },
    /// What follows, up to the matching [`Drawn::ClipEnd`], is clipped to
    /// `rect` ([`crate::adapter::front_end::paint::Hooks::clip`]): a part of a line
    /// clamp's ([`crate::view::fit::LineClamp`]).
    Clip {
        /// What may be drawn on, document space.
        rect: Rect,
        /// The opacity the clip was drawn at
        /// ([`crate::extension::Painter::opacity`]).
        opacity: f32,
    },
    /// The end of a [`Drawn::Clip`].
    ClipEnd,
    /// One glyph painted on its own while text moves after a change of
    /// what is hidden ([`crate::adapter::front_end::paint::Hooks::paint_glyphs`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    Glyph {
        /// The block's index in the document.
        block: usize,
        /// Its character's byte in the block's text.
        byte: usize,
        /// Its origin, document space.
        at: (f32, f32),
        /// Its opacity.
        opacity: f32,
    },
}

impl Drawn {
    /// The rectangle of a filled rectangle or a label.
    pub fn rect(&self) -> Option<Rect> {
        match self {
            Drawn::Rect { rect, .. } | Drawn::Label { rect, .. } => Some(*rect),
            _ => None,
        }
    }

    /// The fill of a rectangle.
    pub fn fill(&self) -> Option<Color> {
        match self {
            Drawn::Rect { fill, .. } => Some(*fill),
            _ => None,
        }
    }

    /// The ink of a stroked polyline.
    pub fn stroke(&self) -> Option<Color> {
        match self {
            Drawn::Polyline { color, .. } => Some(*color),
            _ => None,
        }
    }

    /// Whether this is a block's glyphs.
    pub fn is_text(&self) -> bool {
        matches!(self, Drawn::Text { .. })
    }

    /// The inks of a block's glyphs ([`Drawn::Text`]).
    pub fn inks(&self) -> Option<&[(StdRange<usize>, Color)]> {
        match self {
            Drawn::Text { inks, .. } => Some(inks),
            _ => None,
        }
    }
}

#[allow(
    dead_code,
    reason = "a recording front end is built with internals or GPUI"
)]
pub(crate) fn text_inks(layout: &BlockLayout, theme: &Theme) -> Vec<(StdRange<usize>, Color)> {
    let mut inks: Vec<(StdRange<usize>, Color)> = Vec::new();
    let (mut byte, mut char) = (0usize, 0usize);
    for run in &layout.runs {
        let end = (byte + run.len).min(layout.text.len());
        let chars = layout.text.get(byte..end).unwrap_or("").chars().count();
        let ink = run.ink(run.code || layout.style.mono, theme.text, theme.marks());
        match inks.last_mut() {
            Some((range, last)) if *last == ink && range.end == char => range.end += chars,
            _ if chars > 0 => inks.push((char..char + chars, ink)),
            _ => {}
        }
        byte = end;
        char += chars;
    }
    inks
}

#[allow(
    dead_code,
    reason = "a recording front end is built with internals or GPUI"
)]
pub(crate) struct Recording {
    log: Vec<Drawn>,
    opacity: f32,
    theme: Theme,
}

#[allow(
    dead_code,
    reason = "a recording front end is built with internals or GPUI"
)]
impl Recording {
    pub(crate) fn new(theme: Theme) -> Recording {
        Recording {
            log: Vec::new(),
            opacity: 1.0,
            theme,
        }
    }

    pub(crate) fn into_log(self) -> Vec<Drawn> {
        self.log
    }
}

impl Surface for Recording {
    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.fill_bordered_rect(rect, radius, color, 0.0, Color::TRANSPARENT);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        self.log.push(Drawn::Rect {
            rect,
            radius,
            fill,
            border_width,
            border,
        });
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        self.log.push(Drawn::Polyline {
            points: points.to_vec(),
            width,
            color,
        });
    }

    fn draw_glyphs(&mut self, glyphs: Glyphs<'_>) {
        match glyphs {
            Glyphs::Text(text) => self.log.push(Drawn::Text {
                block: text.block,
                origin: text.origin,
                opacity: self.opacity,
                inks: text_inks(text.layout(), &self.theme),
            }),
            Glyphs::Shadow { text, shadow } => self.log.push(Drawn::Shadow {
                block: text.block,
                bytes: shadow.bytes.clone(),
                offset: shadow.offset,
                color: shadow.color,
            }),
            Glyphs::Marker { block, .. } => self.log.push(Drawn::Marker { block }),
            Glyphs::Label(label) => self.log.push(Drawn::Label {
                rect: label.bounds,
                text: label.text.to_owned(),
                family: label.family.to_owned(),
                size: label.size,
                color: label.color,
            }),
            #[cfg(feature = "reflow")]
            Glyphs::Moving { glyphs, .. } => {
                for g in glyphs {
                    self.log.push(Drawn::Glyph {
                        block: g.block,
                        byte: g.byte_index,
                        at: (g.x, g.y),
                        opacity: g.opacity,
                    });
                }
            }
        }
    }

    fn clip(&mut self, rect: Rect, paint: &mut dyn FnMut(&mut dyn Surface)) {
        self.log.push(Drawn::Clip {
            rect,
            opacity: self.opacity,
        });
        paint(self);
        self.log.push(Drawn::ClipEnd);
    }

    fn part(&mut self, _: PartKey, paint: &mut dyn FnMut(&mut dyn Surface)) {
        paint(self);
    }

    fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity;
    }
}

#[derive(Default)]
#[allow(
    dead_code,
    reason = "a recording front end is built with internals or GPUI"
)]
pub(crate) struct Written {
    pub(crate) text: Option<String>,
}

impl Clipboard for Written {
    fn read(&mut self, _kinds: ClipKinds) -> ClipContent {
        ClipContent::default()
    }

    fn write(&mut self, content: &ClipContent) {
        self.text.clone_from(&content.text);
    }
}
