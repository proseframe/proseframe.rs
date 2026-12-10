pub mod callout;
pub mod dates;
pub mod extension;
pub mod ink;
pub mod sample;

use proseframe::document::{Feature, Kit};
use proseframe::model::{BlockSpec, Schema};
use proseframe::view::Look;

pub use callout::CalloutPanel;
pub use dates::DatePill;
pub use extension::{Marker, ReviewExtension};
pub use ink::{Colors, Palette};

pub const COMMENT_KIND: &str = "comment";

pub const DATE_FAMILY: &str = "date";

pub const CALLOUT_BLOCK: &str = "callout";

pub const FEATURE: &str = "review";

pub fn feature(colors: Colors) -> Feature {
    Feature::new(FEATURE)
        .annotation(COMMENT_KIND, Look::painted())
        .atom(DATE_FAMILY, DatePill::new(colors))
        .block(BlockSpec::text(CALLOUT_BLOCK))
        .block_renderer(CALLOUT_BLOCK, CalloutPanel::new(colors))
        .extension(move || ReviewExtension::new(colors))
}

pub fn schema() -> Schema {
    Kit::rich_text()
        .with(feature(Colors::plain()))
        .expect("the built-in schema has none of review's names")
        .schema()
        .clone()
}
