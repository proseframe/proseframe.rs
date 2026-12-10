pub mod documents;
pub mod fonts;
pub mod hooks;
#[cfg(feature = "automerge")]
pub mod pages;
pub mod painter;
pub mod render;
pub mod shaper;

pub use fonts::{LoadedFonts, load_fonts, typography_for};
pub use hooks::SkiaHooks;
pub use painter::SkiaPainter;
pub use render::Surface;
pub use shaper::{CosmicLine, CosmicRow, CosmicShaper};

pub fn reading_shaper() -> CosmicShaper {
    let loaded = fonts::load_fonts(&fonts::reading_family_files(), fonts::READING_FAMILY);
    assert!(loaded.errors.is_empty(), "font errors: {:?}", loaded.errors);
    let typography = fonts::typography_for(&loaded, None);
    CosmicShaper::new(loaded, typography)
}
