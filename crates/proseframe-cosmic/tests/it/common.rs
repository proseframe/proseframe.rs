#![allow(dead_code)]

use proseframe::extension::layout::DocumentLayout;
use proseframe::model::Document;
use proseframe::view::typography::Typography;
use proseframe_cosmic::fonts;
use proseframe_cosmic::shaper::CosmicShaper;

#[cfg(feature = "automerge")]
#[allow(unused_imports)]
pub use proseframe_cosmic::documents::article;
#[allow(unused_imports)]
pub use proseframe_cosmic::documents::{block, marks_document, place_atoms};

pub fn shaper() -> CosmicShaper {
    let loaded = fonts::load_fonts(&fonts::reading_family_files(), fonts::READING_FAMILY);
    assert!(loaded.errors.is_empty(), "font errors: {:?}", loaded.errors);
    assert!(
        loaded.has_family(fonts::READING_FAMILY),
        "families: {:?}",
        loaded.families
    );
    let typography = fonts::typography_for(&loaded, None);
    CosmicShaper::new(loaded, typography)
}

pub fn typography(shaper: &CosmicShaper) -> Typography {
    shaper.typography.clone()
}

pub fn layout_for(doc: &Document, width: f32, typography: Typography) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography);
    layout.set_width(width);
    layout.sync(doc);
    layout
}

pub fn every_row<T>(rows: impl IntoIterator<Item = (&'static str, T)>, check: impl Fn(&str, T)) {
    let wrong: Vec<String> = rows
        .into_iter()
        .filter_map(|(name, row)| {
            let failed =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(name, row)))
                    .err()?;
            let message = failed
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| failed.downcast_ref::<&str>().copied())
                .unwrap_or("a panic with no message");
            Some(format!("{name}: {message}"))
        })
        .collect();
    assert!(wrong.is_empty(), "wrong rows:\n{}", wrong.join("\n"));
}
