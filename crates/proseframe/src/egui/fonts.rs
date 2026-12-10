//! The faces the egui front end sets text in, built into the crate and
//! added to an [`egui::Context`] beside the application's own.
//!
//! `crate::view::fonts` says font *loading* belongs to the front end, so
//! this is this crate's share of the job. egui cannot use the system's
//! fonts, so the reading faces ship inside the `egui` feature: Noto Serif
//! in four cuts, under the SIL Open Font License 1.1 (`fonts/OFL.txt` in
//! this crate). Code is set in egui's own bundled monospace face.
//! [`crate::egui::EditorWidget`] adds them on its first pass with
//! [`egui::Context::add_font`], which keeps every font the application installed;
//! a host has nothing to do.
//!
//! # egui has no weight and no slant
//!
//! An egui font *family* is a **fallback chain of files**, searched in
//! order for a character; there is no weight axis and no slant, and
//! nothing in [`egui::TextFormat`] names one. So the four cuts the editor
//! asks for — regular, bold, italic, bold italic — are registered as four
//! separate families, and [`crate::egui::shaper::EguiShaper`] picks the family
//! rather than a weight. `crate::view::typography::Typography` can say
//! this much: `bold_family` exists for exactly this shape of font system.
//! It has no `italic_family`, so the mapping is the shaper's.
//!
//! egui's own bundled faces stay at the end of every chain, so a character
//! the reading family does not have (an emoji, a CJK glyph) still gets
//! ink. They are added under names of this crate's own, because
//! [`egui::Context::add_font`] can only put the face it adds into a
//! family, not one the context already has.
//!
//! # A pass late
//!
//! egui applies an added font at the start of the *next* pass, so on the
//! pass that adds them the families do not exist yet, and laying text out
//! in a family that does not exist is a panic in epaint. `ensure`
//! answers whether they are there; the widget draws only its background
//! on a pass where they are not, and asks egui to run the pass again
//! ([`egui::Context::request_discard`]), which is when they arrive.

use crate::view::typography::Typography;
use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{FontData, FontDefinitions, FontFamily};

crate::model::pub_for_internals_item! {
    /// The family name the reading face is registered under.
    pub const READING: &str = "Noto Serif";
}
pub(crate) const READING_BOLD: &str = "Noto Serif Bold";
pub(crate) const READING_ITALIC: &str = "Noto Serif Italic";
pub(crate) const READING_BOLD_ITALIC: &str = "Noto Serif Bold Italic";

crate::model::pub_for_internals_item! {
    /// The four faces this front end registers, as `(family name, file)`,
    /// each the only face of the family named after it (ahead of egui's
    /// bundled faces).
    pub const FACES: [(&str, &[u8]); 4] = [
        (READING, include_bytes!("../../fonts/NotoSerif-Regular.ttf")),
        (
            READING_BOLD,
            include_bytes!("../../fonts/NotoSerif-Bold.ttf"),
        ),
        (
            READING_ITALIC,
            include_bytes!("../../fonts/NotoSerif-Italic.ttf"),
        ),
        (
            READING_BOLD_ITALIC,
            include_bytes!("../../fonts/NotoSerif-BoldItalic.ttf"),
        ),
    ];
}

const DATA_PREFIX: &str = "proseframe: ";

const FALLBACK_PREFIX: &str = "proseframe fallback: ";

fn data_name(family: &str) -> String {
    format!("{DATA_PREFIX}{family}")
}

fn queued_id() -> egui::Id {
    egui::Id::new("proseframe::egui::fonts::queued")
}

crate::model::pub_for_internals_item! {
    /// Add the faces to `ctx`'s fonts, beside the application's own, from the next
    /// pass on. Safe before the first pass and on every pass after: once
    /// queued, they are not queued again until [`ensure`] has seen them
    /// arrive.
    ///
    /// [`crate::egui::EditorWidget`] calls this itself. A host calls it only
    /// to use [`crate::egui::shaper::EguiShaper`] without the widget.
    pub fn install(ctx: &egui::Context) {
        if ctx.data(|d| d.get_temp::<bool>(queued_id()).unwrap_or(false)) {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(queued_id(), true));
        let family = |name: &str| FontFamily::Name(name.into());
        for (name, bytes) in FACES {
            ctx.add_font(FontInsert::new(
                &data_name(name),
                FontData::from_static(bytes),
                vec![InsertFontFamily {
                    family: family(name),
                    priority: FontPriority::Highest,
                }],
            ));
        }
        let defaults = FontDefinitions::default();
        let chain = defaults
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        for font in chain {
            let Some(data) = defaults.font_data.get(&font) else {
                continue;
            };
            ctx.add_font(FontInsert::new(
                &format!("{FALLBACK_PREFIX}{font}"),
                (**data).clone(),
                FACES
                    .iter()
                    .map(|(name, _)| InsertFontFamily {
                        family: family(name),
                        priority: FontPriority::Lowest,
                    })
                    .collect(),
            ));
        }
    }
}

crate::model::pub_for_internals_item! {
    /// Whether the faces are in the fonts of the pass that is running, each
    /// first in its family; when they are not, [`install`] them for the next
    /// one. Call it inside a pass (egui has no fonts at all before the
    /// first).
    pub fn ensure(ctx: &egui::Context) -> bool {
        let present = ctx.fonts(|fonts| {
            let families = &fonts.definitions().families;
            FACES.iter().all(|(name, _)| {
                families
                    .get(&FontFamily::Name((*name).into()))
                    .and_then(|chain| chain.first())
                    .is_some_and(|first| *first == data_name(name))
            })
        });
        if present {
            ctx.data_mut(|d| d.remove_temp::<bool>(queued_id()));
        } else {
            install(ctx);
        }
        present
    }
}

/// The typography for the families registered above: Noto Serif for
/// reading with a separate bold family, and egui's bundled monospace
/// face for code.
pub fn typography() -> Typography {
    let mut typography = Typography::with_family(READING, Some(READING_BOLD.to_owned()));
    typography.mono_family = FontFamily::Monospace.to_string();
    typography
}
