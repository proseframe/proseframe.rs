//! The faces the egui front end sets text in, built into the crate and
//! added to an [`egui::Context`] beside the application's own: Noto Serif,
//! under the SIL Open Font License 1.1 (`fonts/OFL.txt` in this crate).

use crate::view::typography::Typography;
use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{FontData, FontDefinitions, FontFamily};

crate::model::pub_for_internals_item! {
    pub const READING: &str = "Noto Serif";
}
pub(crate) const READING_BOLD: &str = "Noto Serif Bold";
pub(crate) const READING_ITALIC: &str = "Noto Serif Italic";
pub(crate) const READING_BOLD_ITALIC: &str = "Noto Serif Bold Italic";

crate::model::pub_for_internals_item! {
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
