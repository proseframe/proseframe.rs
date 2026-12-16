//! Light and dark colors, following the window appearance.
//!
//! The colors are the editor's own [`Color`], straight RGBA with f32
//! components in 0..=1, so nothing here names a UI framework. The
//! conversion to a backend's own color lives at that backend's
//! boundary (GPUI's is `crate::gpui::convert`), and is exact.

/// A color: straight (not premultiplied) RGBA, components in 0..=1.
///
/// The same shape and the same numbers as GPUI's `Rgba`, so painting
/// through the conversion in `crate::gpui::convert` is
/// bit-identical to painting a GPUI color built from the same hex.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Alpha: 0 transparent, 1 opaque.
    pub a: f32,
}

impl Color {
    /// Fully transparent black, for a quad with no fill or no border
    /// (GPUI's `transparent_black`, in these components).
    pub const TRANSPARENT: Color = Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// An opaque color from `0xRRGGBB`.
    pub const fn rgb(hex: u32) -> Color {
        Color {
            r: ((hex >> 16) & 0xff) as f32 / 255.0,
            g: ((hex >> 8) & 0xff) as f32 / 255.0,
            b: (hex & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    /// A color from `0xRRGGBBAA`.
    pub const fn rgba(hex: u32) -> Color {
        Color {
            r: ((hex >> 24) & 0xff) as f32 / 255.0,
            g: ((hex >> 16) & 0xff) as f32 / 255.0,
            b: ((hex >> 8) & 0xff) as f32 / 255.0,
            a: (hex & 0xff) as f32 / 255.0,
        }
    }

    /// This color as `0xRRGGBBAA`, each channel rounded to eight bits and
    /// clamped to `0..=1` first: what [`Color::rgba`] reads back, and how a
    /// layer below the view spells a color (a drawn run's,
    /// [`crate::engine::drawn::DrawnRun::color`]).
    pub fn to_rgba(self) -> u32 {
        u32::from_be_bytes(self.to_rgba8())
    }

    /// This color's channels as eight-bit `[r, g, b, a]`, each clamped to
    /// `0..=1` and rounded: how a front end's own color type spells it.
    pub fn to_rgba8(self) -> [u8; 4] {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 first"
        )]
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [byte(self.r), byte(self.g), byte(self.b), byte(self.a)]
    }
}

/// Which scheme a surface asks for. The editor's own light/dark, so the
/// theme does not depend on a window type; the adapter maps its
/// platform's appearance onto it (`convert::appearance` in
/// `proseframe::gpui`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    /// The light scheme.
    Light,
    /// The dark scheme.
    Dark,
}

/// The view's colors.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Theme {
    /// Dark scheme.
    pub dark: bool,
    /// Page background.
    pub background: Color,
    /// Body text.
    pub text: Color,
    /// List markers and other secondary ink.
    pub muted: Color,
    /// The blockquote bar.
    pub quote_bar: Color,
    /// The selection fill, drawn under the text.
    pub selection: Color,
    /// The caret.
    pub caret: Color,
    /// The underline under IME marked text.
    pub composition_underline: Color,
    /// Underline and strikethrough ink for ordinary text.
    pub decoration: Color,
    /// Link text (and its underline).
    pub link: Color,
    /// Inline code and code block ink.
    pub code: Color,
    /// The quad behind an inline code run.
    pub code_background: Color,
    /// The panel behind a code block.
    pub code_block_background: Color,
    /// The hairline between two table cells and around the table.
    pub table_border: Color,
    /// The wash behind a header cell.
    pub table_header_background: Color,
    /// The fill over a cell selection's rectangle. Drawn in the same
    /// plane as the text selection, over the header wash and under the
    /// text, so a selected header still reads (prosemirror-tables'
    /// `.selectedCell:after`, which is a translucent blue over the cell).
    pub table_cell_selection: Color,
    /// The hairline a column-resize drag paints at the boundary it is
    /// moving.
    pub table_resize_handle: Color,
    /// The box behind an inline atom with no registered renderer.
    pub chip_background: Color,
    /// That box's label.
    pub chip_text: Color,
    /// The hint an empty document shows
    /// ([`crate::extension::layout::DocumentLayout::set_empty_hint`]).
    pub empty_hint: Color,
}

impl Theme {
    /// The plain light scheme: black on white, neutral grays, the
    /// platform's standard selection blue. A fallback, not a look; a host
    /// supplies its own.
    pub fn light() -> Theme {
        Theme {
            dark: false,
            background: Color::rgb(0xffffff),
            text: Color::rgb(0x000000),
            muted: Color::rgb(0x666666),
            quote_bar: Color::rgb(0xcccccc),
            selection: Color::rgb(0xb3d7ff),
            caret: Color::rgb(0x000000),
            composition_underline: Color::rgb(0x000000),
            decoration: Color::rgb(0x000000),
            link: Color::rgb(0x0000ee),
            code: Color::rgb(0x000000),
            code_background: Color::rgba(0x0000000f),
            code_block_background: Color::rgb(0xf5f5f5),
            table_border: Color::rgb(0xcccccc),
            table_header_background: Color::rgb(0xf5f5f5),
            table_cell_selection: Color::rgba(0xb3d7ff80),
            table_resize_handle: Color::rgb(0x007aff),
            chip_background: Color::rgba(0x0000000f),
            chip_text: Color::rgb(0x000000),
            empty_hint: Color::rgb(0x767676),
        }
    }

    /// The plain dark scheme: the light one inverted, white on black.
    pub fn dark() -> Theme {
        Theme {
            dark: true,
            background: Color::rgb(0x000000),
            text: Color::rgb(0xffffff),
            muted: Color::rgb(0x999999),
            quote_bar: Color::rgb(0x444444),
            selection: Color::rgb(0x3f638b),
            caret: Color::rgb(0xffffff),
            composition_underline: Color::rgb(0xffffff),
            decoration: Color::rgb(0xffffff),
            link: Color::rgb(0x9999ff),
            code: Color::rgb(0xffffff),
            code_background: Color::rgba(0xffffff1a),
            code_block_background: Color::rgb(0x111111),
            table_border: Color::rgb(0x444444),
            table_header_background: Color::rgb(0x111111),
            table_cell_selection: Color::rgba(0x3f638b80),
            table_resize_handle: Color::rgb(0x0a84ff),
            chip_background: Color::rgba(0xffffff1a),
            chip_text: Color::rgb(0xffffff),
            empty_hint: Color::rgb(0x8c8c8c),
        }
    }

    /// The colors a mark bakes into a shaped run.
    pub fn marks(&self) -> MarkColors {
        MarkColors {
            link: self.link,
            code: self.code,
            decoration: self.decoration,
        }
    }

    /// The scheme for an [`Appearance`]. An adapter whose platform has
    /// more than two appearances folds them onto these two first (GPUI's
    /// vibrant variants count as their base scheme: see
    /// `crate::gpui::convert`).
    pub fn for_appearance(appearance: Appearance) -> Theme {
        match appearance {
            Appearance::Light => Theme::light(),
            Appearance::Dark => Theme::dark(),
        }
    }
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::light()
    }
}

/// The colors only marks use, handed to the shaper with the text
/// ([`crate::adapter::front_end::shaper::ShapeRequest::marks`]) so they are baked into the
/// runs like the base ink beside them
/// ([`crate::adapter::front_end::shaper::ShapeRequest::ink`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct MarkColors {
    /// Link text and its underline.
    pub link: Color,
    /// Inline code and code block text.
    pub code: Color,
    /// Underline and strikethrough on ordinary text.
    pub decoration: Color,
}

impl Default for MarkColors {
    fn default() -> MarkColors {
        Theme::light().marks()
    }
}
