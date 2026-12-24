pub mod documents;
pub mod fonts;
#[cfg(feature = "automerge")]
pub mod pages;
pub mod render;
pub mod shaper;
pub mod surface;

pub use fonts::{LoadedFonts, load_fonts, typography_for};
pub use render::Surface;
pub use shaper::{CosmicLine, CosmicRow, CosmicShaper};
pub use surface::SkiaSurface;

pub fn reading_shaper() -> CosmicShaper {
    let loaded = fonts::load_fonts(&fonts::reading_family_files(), fonts::READING_FAMILY);
    assert!(loaded.errors.is_empty(), "font errors: {:?}", loaded.errors);
    let typography = fonts::typography_for(&loaded, None);
    CosmicShaper::new(loaded, typography)
}
