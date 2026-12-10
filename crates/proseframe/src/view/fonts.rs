//! What a font face is, without a window: how heavy it is, the descriptor
//! a shaper records for each id it hands out, and the registry that turns
//! a descriptor back into the bytes an outline is cut from.
//!
//! Handing files to a text system needs that system, so font
//! *registration* belongs to the backend (GPUI's is
//! `crate::gpui::fonts`, whose `register_fonts` / `family_available`
//! `crate::gpui::fonts` re-exports beside these). The GPUI view registers
//! nothing of its own accord: it takes its families from the element it is
//! placed in. egui cannot use the system's fonts, so the egui front end
//! registers the Noto Serif faces this crate ships (`crate::egui::fonts`).
//! The PNG renderer and the tests set text in the Noto faces the defaults
//! below name, from the repository's `fixtures/fonts`, where identical
//! output on every machine matters.
//!
//! A host application that wants its own fonts registers the bytes with
//! its backend and builds a [`Typography`] with
//! [`Typography::with_family`]; the view uses whatever typography it is
//! given.

use std::sync::Arc;

use crate::view::typography::Typography;

/// How heavy a face is, on the usual 100 to 900 scale. The numbers are the
/// CSS ones (and GPUI's), so the nearest-weight search below and the
/// platform's own face selection agree.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct FontWeight(pub f32);

impl Default for FontWeight {
    fn default() -> FontWeight {
        FontWeight::NORMAL
    }
}

impl FontWeight {
    /// Thin (100).
    pub const THIN: FontWeight = FontWeight(100.0);
    /// Extra light (200).
    pub const EXTRA_LIGHT: FontWeight = FontWeight(200.0);
    /// Light (300).
    pub const LIGHT: FontWeight = FontWeight(300.0);
    /// Normal (400).
    pub const NORMAL: FontWeight = FontWeight(400.0);
    /// Medium (500).
    pub const MEDIUM: FontWeight = FontWeight(500.0);
    /// Semibold (600).
    pub const SEMIBOLD: FontWeight = FontWeight(600.0);
    /// Bold (700).
    pub const BOLD: FontWeight = FontWeight(700.0);
    /// Extra bold (800).
    pub const EXTRA_BOLD: FontWeight = FontWeight(800.0);
    /// Black (900), the heaviest.
    pub const BLACK: FontWeight = FontWeight(900.0);
}

/// A font as a request rather than a resolved face: the family by name,
/// how heavy, and whether it slants. What a shaper records for each id it
/// hands out ([`crate::extension::shaper::FontFace`]) and what [`FontRegistry::find`]
/// answers.
///
/// Three fields and no more: an extension that cuts glyph outlines finds
/// the face's bytes by family, weight and slant. The editor's shaper sets
/// no variable-font axis (the one this repo's GPUI fork added to
/// `gpui::Font`); a shaper that does vary a face has to say so here first.
/// The OpenType features a run is set with
/// ([`crate::view::typography::FontFeatures`]) are not here, and need not
/// be: see below.
///
/// # When a shaper first sets a variable axis
///
/// Add `variations: Vec<(tag, f32)>` to this struct in the *same* change.
/// An extension that caches glyph outlines per face keys the cache on
/// what this descriptor says, so without the field two instances of one
/// variable face share a cache entry, and the outlines cut are the
/// default instance's rather than those of the text actually painted.
///
/// OpenType features do not need a field. A feature such as `onum` or a
/// stylistic set substitutes one glyph for another: the glyph id changes,
/// the outline of each glyph id does not, and an outline is cached per
/// glyph id. Nor could the field be filled truly: GPUI on macOS hands back
/// runs of one face that differ only in features under one font id.
/// Letter and word spacing do not either: they move glyphs, whose places
/// an extension reads from the layout each frame
/// ([`crate::adapter::front_end::row_glyphs`]), and leave each glyph's
/// outline as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontDescriptor {
    /// The family name, as the platform reports it.
    pub family: String,
    /// The weight asked for, which need not be a weight any cut has.
    pub weight: FontWeight,
    /// Whether the text slants (italic or oblique).
    pub italic: bool,
}

impl FontDescriptor {
    /// A face of a family at normal weight, upright.
    pub fn new(family: impl Into<String>) -> FontDescriptor {
        FontDescriptor {
            family: family.into(),
            ..FontDescriptor::default()
        }
    }
}

/// A face whose bytes are known: what an extension needs to build glyph
/// outlines from the glyph ids the layout carries.
#[derive(Clone, Debug)]
pub struct RegisteredFace {
    /// Family name, as the text system reports it.
    pub family: String,
    /// The face's weight.
    pub weight: FontWeight,
    /// Whether the face is italic.
    pub italic: bool,
    /// The OTF / TTF bytes.
    pub bytes: Arc<[u8]>,
}

/// The face chosen for a requested [`FontDescriptor`], and whether the
/// platform had
/// to synthesize the requested weight or slant on top of it (there is no
/// bolder or italic cut in the registry, so CoreText emboldens or skews
/// the glyphs it draws; an outline built from the bytes must do the same
/// to match the ink).
#[derive(Clone, Debug)]
pub struct FaceMatch {
    /// The face.
    pub face: RegisteredFace,
    /// The requested weight is at least 200 above the face's.
    pub synthetic_bold: bool,
    /// Italic was requested and the face is upright.
    pub synthetic_italic: bool,
}

/// The faces whose bytes this process handed to the text system, keyed by
/// family, weight and slant, so a [`FontDescriptor`] recorded at shaping
/// time ([`crate::extension::shaper::FontFace`]) can be turned back into bytes.
/// A host that ships its own faces adds them with [`FontRegistry::add`]
/// as it registers them with its backend; nothing fills one otherwise. Platform fonts (the
/// serif fallback, the system font) are not in it: `find` answers `None`
/// and the extension falls back (no outlines for that text).
#[derive(Clone, Debug, Default)]
pub struct FontRegistry {
    faces: Vec<RegisteredFace>,
}

impl FontRegistry {
    /// An empty registry.
    pub fn new() -> FontRegistry {
        FontRegistry::default()
    }

    /// Record a face.
    pub fn add(
        &mut self,
        family: impl Into<String>,
        weight: FontWeight,
        italic: bool,
        bytes: Arc<[u8]>,
    ) {
        self.faces.push(RegisteredFace {
            family: family.into(),
            weight,
            italic,
            bytes,
        });
    }

    /// Every face.
    pub fn faces(&self) -> &[RegisteredFace] {
        &self.faces
    }

    /// The face closest to a requested font: same family (case
    /// insensitive), the requested slant if any cut has it, then the
    /// nearest weight. `None` when the family is not registered.
    pub fn find(&self, font: &FontDescriptor) -> Option<FaceMatch> {
        let italic = font.italic;
        let family: Vec<&RegisteredFace> = self
            .faces
            .iter()
            .filter(|f| f.family.eq_ignore_ascii_case(&font.family))
            .collect();
        let same_slant = family.iter().any(|f| f.italic == italic);
        let face = family
            .into_iter()
            .filter(|f| !same_slant || f.italic == italic)
            .min_by(|a, b| {
                let da = (a.weight.0 - font.weight.0).abs();
                let db = (b.weight.0 - font.weight.0).abs();
                da.total_cmp(&db)
            })?;
        Some(FaceMatch {
            synthetic_bold: font.weight.0 - face.weight.0 >= 200.0,
            synthetic_italic: italic && !face.italic,
            face: face.clone(),
        })
    }
}

/// The default reading family: Noto Serif (SIL Open Font License 1.1;
/// the crate's `fonts` for the egui front end, and the repository's
/// `fixtures/fonts` for the tests). Its four cuts report
/// this family name, so bold and italic are selected by weight and style
/// within it.
pub const READING_FAMILY: &str = "Noto Serif";
/// The serif the platform is expected to have, used when the reading
/// family could not be registered.
pub const SERIF_FALLBACK_FAMILY: &str = "Georgia";

/// Monospace families to try for inline code and code blocks, best first:
/// the default code family (Noto Sans Mono, beside Noto Serif in
/// `fixtures/fonts`), then the two macOS ships, the Windows and the common
/// Linux one, and the family every platform still has. A host with its own
/// mono face registers it with its backend
/// (`crate::gpui::fonts::register_fonts`) and sets
/// [`Typography::mono_family`].
pub const MONO_FAMILIES: [&str; 7] = [
    "Noto Sans Mono",
    "SF Mono",
    "Menlo",
    "Consolas",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Courier New",
];
/// The monospace family assumed before the text system has been asked
/// ([`Typography::with_family`]); [`typography_for`] replaces it with the
/// first of [`MONO_FAMILIES`] the platform reports.
pub const MONO_FAMILY: &str = MONO_FAMILIES[0];

/// What a host's font loading found: the faces it registered, and which of
/// the families this module names the text system then had.
#[derive(Clone, Debug, Default)]
pub struct FontStatus {
    /// Font files that were read and handed to the text system.
    pub loaded_files: Vec<String>,
    /// Files that could not be read, and registration errors.
    pub errors: Vec<String>,
    /// [`READING_FAMILY`] is available.
    pub reading_family: bool,
    /// [`SERIF_FALLBACK_FAMILY`] is available.
    pub serif_fallback: bool,
    /// The faces that were registered, with their bytes, for outline
    /// building by an extension.
    pub registry: FontRegistry,
    /// The first of [`MONO_FAMILIES`] the text system reported, if any.
    pub mono_family: Option<&'static str>,
    /// What the backend calls the platform's own UI font, the last
    /// resort of [`family_in_use`](FontStatus::family_in_use).
    ///
    /// It is data rather than a constant here because the name is the
    /// text system's, not the editor's: GPUI supplies CoreText's
    /// `".SystemUIFont"` (`crate::gpui::fonts::SYSTEM_FAMILY`), and a
    /// backend over another text system has its own spelling or none.
    /// A backend that names none leaves [`SERIF_FALLBACK_FAMILY`] as the
    /// last resort, and the text system falls back however it likes.
    pub system_family: Option<String>,
}

impl FontStatus {
    /// The family the view will use, best first.
    pub fn family_in_use(&self) -> &str {
        if self.reading_family {
            READING_FAMILY
        } else if self.serif_fallback {
            SERIF_FALLBACK_FAMILY
        } else {
            self.system_family
                .as_deref()
                .unwrap_or(SERIF_FALLBACK_FAMILY)
        }
    }

    /// The monospace family the view will use for code.
    pub fn mono_family_in_use(&self) -> &'static str {
        self.mono_family.unwrap_or(MONO_FAMILY)
    }
}

/// The typography for what was loaded: the reading family with weight and
/// style selection, else the platform serif, else the system font.
pub fn typography_for(status: &FontStatus) -> Typography {
    let mut typography = Typography::with_family(status.family_in_use(), None);
    typography.mono_family = status.mono_family_in_use().to_owned();
    typography
}
