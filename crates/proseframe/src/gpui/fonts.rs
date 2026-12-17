//! The GPUI half of the font story: the text system's own names, and font
//! files handed to it through `TextSystem::add_fonts`.

use std::borrow::Cow;
use std::sync::RwLock;

use gpui::{App, Font, FontStyle, FontWeight};

use crate::view::typography::Typography;

/// The platform's UI font, and GPUI's spelling of it: the text system's
/// own name for the system font, which `gpui::font` maps to the
/// platform's UI family (SF on macOS, Segoe on Windows).
pub const SYSTEM_FAMILY: &str = ".SystemUIFont";

/// The monospace family code is set in when the view takes its fonts from
/// the element it is placed in: one every installation of the platform
/// has. GPUI has no name for "the platform's monospace" the way it has
/// [`SYSTEM_FAMILY`], so this names it per platform.
#[cfg(target_os = "macos")]
pub const PLATFORM_MONO_FAMILY: &str = "Menlo";
#[cfg(target_os = "windows")]
pub const PLATFORM_MONO_FAMILY: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const PLATFORM_MONO_FAMILY: &str = "DejaVu Sans Mono";

/// Hand font files (OTF or TTF bytes) to the text system. The host
/// application's hook for shipping its own families; pair it with a
/// `font_family` on an element around the view, or with
/// `Typography::with_family`.
///
/// # Errors
///
/// The text system's refusal, in its own words, when a file is not a font it reads.
pub fn register_fonts(cx: &App, fonts: Vec<Cow<'static, [u8]>>) -> Result<(), String> {
    registered::remember(&fonts);
    cx.text_system()
        .add_fonts(fonts)
        .map_err(|err| format!("add_fonts failed: {err}"))
}

/// Whether the text system knows a family by this name.
pub fn family_available(cx: &App, family: &str) -> bool {
    cx.text_system()
        .all_font_names()
        .iter()
        .any(|name| name == family)
}

/// What the GPUI front end builds a font for: a run of text, a list
/// marker, the line metrics of a face. The [`FontBuilder`] is handed this
/// beside the font the front end built.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct FontRequest<'a> {
    /// The typography in force: the families, the reading family's weights
    /// ([`Typography::weight`], [`Typography::bold_weight`]) and its axis
    /// settings ([`Typography::variations`]).
    pub typography: &'a Typography,
    /// Set in the mono family (code), not the reading family.
    pub mono: bool,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
}

/// The host's last word on every GPUI font the front end builds
/// ([`set_font_builder`]): given what the font is for and the font as the
/// front end built it (family, weight, style), the font to shape with.
pub type FontBuilder = fn(&FontRequest<'_>, Font) -> Font;

static FONT_BUILDER: RwLock<Option<FontBuilder>> = RwLock::new(None);

#[cfg(feature = "skip-ink")]
mod registered {
    use std::borrow::Cow;
    use std::sync::{Arc, RwLock};

    use skrifa::{MetadataProvider, string::StringId};

    use crate::view::fonts::{FaceMatch, FontDescriptor, FontRegistry, FontWeight};

    type Face = (String, f32, bool, Arc<[u8]>);

    static REGISTERED: RwLock<Vec<Face>> = RwLock::new(Vec::new());

    pub(super) fn remember(fonts: &[Cow<'static, [u8]>]) {
        let mut registered = REGISTERED
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for bytes in fonts {
            let Ok(font) = skrifa::FontRef::new(bytes) else {
                continue;
            };
            let name = |id| {
                font.localized_strings(id)
                    .english_or_first()
                    .map(|name| name.chars().collect::<String>())
            };
            let Some(family) =
                name(StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(StringId::FAMILY_NAME))
            else {
                continue;
            };
            let attributes = font.attributes();
            let italic = attributes.style != skrifa::attribute::Style::Normal;
            let weight = attributes.weight.value();
            if registered
                .iter()
                .any(|(f, w, i, _)| *f == family && *w == weight && *i == italic)
            {
                continue;
            }
            registered.push((family, weight, italic, Arc::from(&bytes[..])));
        }
    }

    pub(super) fn face(font: &FontDescriptor) -> Option<FaceMatch> {
        let registered = REGISTERED
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut registry = FontRegistry::new();
        for (family, weight, italic, bytes) in registered
            .iter()
            .filter(|(family, ..)| family.eq_ignore_ascii_case(&font.family))
        {
            registry.add(family.clone(), FontWeight(*weight), *italic, bytes.clone());
        }
        registry.find(font)
    }
}

#[cfg(not(feature = "skip-ink"))]
mod registered {
    use std::borrow::Cow;

    use crate::view::fonts::{FaceMatch, FontDescriptor};

    pub(super) fn remember(_: &[Cow<'static, [u8]>]) {}

    pub(super) fn face(_: &FontDescriptor) -> Option<FaceMatch> {
        None
    }
}

pub(crate) fn registered_face(
    font: &crate::view::fonts::FontDescriptor,
) -> Option<crate::view::fonts::FaceMatch> {
    registered::face(font)
}

/// Install the host's [`FontBuilder`], which every font the GPUI front end
/// builds from a typography passes through, in every editor; `None`
/// takes it away. Answers the builder it replaced.
///
/// ```ignore
/// proseframe::gpui::fonts::set_font_builder(Some(|request, font| {
///     let axes = request.typography.variations.iter().filter(|_| !request.mono);
///     font.variations(gpui::FontVariations::new(
///         axes.filter_map(|axis| Some((axis.tag_str()?.to_owned(), axis.value))),
///     ))
/// }));
/// ```
pub fn set_font_builder(builder: Option<FontBuilder>) -> Option<FontBuilder> {
    let mut slot = FONT_BUILDER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::replace(&mut *slot, builder)
}

pub(crate) fn text_font(typography: &Typography, mono: bool, bold: bool, italic: bool) -> Font {
    let mut font = if mono {
        let mut font = gpui::font(typography.mono_family.clone());
        if bold {
            font.weight = FontWeight::BOLD;
        }
        font
    } else {
        match (&typography.bold_family, bold) {
            (Some(bold_family), true) => gpui::font(bold_family.clone()),
            (None, true) => {
                let mut font = gpui::font(typography.family.clone());
                font.weight = FontWeight(typography.bold_weight);
                font
            }
            (_, false) => {
                let mut font = gpui::font(typography.family.clone());
                font.weight = FontWeight(typography.weight);
                font
            }
        }
    };
    if italic {
        font.style = FontStyle::Italic;
    }
    let builder = *FONT_BUILDER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match builder {
        Some(builder) => builder(
            &FontRequest {
                typography,
                mono,
                bold,
                italic,
            },
            font,
        ),
        None => font,
    }
}
