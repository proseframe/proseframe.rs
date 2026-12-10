//! proseframe's repository-only examples, in `examples/`: the GPUI windows
//! (`gpui` feature), the egui window (`egui` feature) and the scripted
//! session; and `src/bin/document_text`, which the private-data guard runs.
//! Not published: a GPUI window needs `gpui_platform`, which is not on
//! crates.io, and the others read the repository's fixtures or host its
//! test crates, none of which the published crate can depend on.
//!
//! What the GPUI windows share is the repository's Noto faces, which
//! `document_view --noto` sets the document in so its numbers and
//! captures compare with the PNG renderer's and with runs made before the
//! view inherited its fonts.
//!
//! The crate ships no fonts and the view needs none: it takes its
//! families from the GPUI element it is placed in. Loading faces from
//! files is an application's business, and this is one application's.

// Everything here is the GPUI windows'; `document_text` builds without it.
#![cfg(feature = "gpui")]

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::App;
use proseframe::gpui::fonts::{SYSTEM_FAMILY, family_available, register_fonts};
use proseframe::view::fonts::{
    FontStatus, FontWeight, MONO_FAMILIES, MONO_FAMILY, READING_FAMILY, SERIF_FALLBACK_FAMILY,
};

/// The files [`load_noto`] registers, relative to [`noto_dir`], with the
/// family each one reports, its weight and whether it is italic.
pub const NOTO_FILES: [(&str, &str, FontWeight, bool); 6] = [
    (
        "NotoSerif-Regular.ttf",
        READING_FAMILY,
        FontWeight::NORMAL,
        false,
    ),
    (
        "NotoSerif-Italic.ttf",
        READING_FAMILY,
        FontWeight::NORMAL,
        true,
    ),
    (
        "NotoSerif-Bold.ttf",
        READING_FAMILY,
        FontWeight::BOLD,
        false,
    ),
    (
        "NotoSerif-BoldItalic.ttf",
        READING_FAMILY,
        FontWeight::BOLD,
        true,
    ),
    (
        "NotoSansMono-Regular.ttf",
        MONO_FAMILY,
        FontWeight::NORMAL,
        false,
    ),
    (
        "NotoSansMono-Bold.ttf",
        MONO_FAMILY,
        FontWeight::BOLD,
        false,
    ),
];

/// The repository's `fixtures/fonts` (see its `README.md` for the license
/// and the releases).
pub fn noto_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/fonts")
}

/// Register Noto Serif and Noto Sans Mono and report what is available;
/// `proseframe::view::fonts::typography_for` turns the report into a
/// typography naming them.
///
/// Every face that was read is recorded in the status's registry with
/// its bytes, for outline building by an extension. A file that cannot
/// be read is reported in [`FontStatus::errors`] and skipped.
pub fn load_noto(cx: &App) -> FontStatus {
    let mut status = FontStatus::default();
    let mut fonts: Vec<Cow<'static, [u8]>> = Vec::new();
    let dir = noto_dir();
    for (name, family, weight, italic) in NOTO_FILES {
        let path = dir.join(name);
        match std::fs::read(&path) {
            Ok(bytes) => {
                status
                    .registry
                    .add(family, weight, italic, Arc::from(bytes.as_slice()));
                fonts.push(Cow::Owned(bytes));
                status.loaded_files.push(path.display().to_string());
            }
            Err(err) => status.errors.push(format!("{}: {err}", path.display())),
        }
    }
    if !fonts.is_empty()
        && let Err(err) = register_fonts(cx, fonts)
    {
        status.errors.push(err);
    }
    status.reading_family = family_available(cx, READING_FAMILY);
    status.serif_fallback = family_available(cx, SERIF_FALLBACK_FAMILY);
    status.mono_family = MONO_FAMILIES
        .into_iter()
        .find(|family| family_available(cx, family));
    status.system_family = Some(SYSTEM_FAMILY.to_owned());
    status
}
