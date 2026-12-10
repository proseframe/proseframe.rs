//! Find and replace on a document, the feature way.
//!
//! [`feature`] puts the replace command on every document of a kit. Finding
//! needs no feature: [`find_all`] and [`find_all_as_read`] read the document
//! as it stands. [`replace_next_command`] and [`replace_all_command`] read
//! it too and answer a [`crate::engine::Command`] that [`crate::Document::execute`]
//! runs; however many matches it replaces, they are one Undo step.
//!
//! ```
//! use proseframe::document::search::{self, ReplaceStep, SearchQuery};
//! use proseframe::document::{Initial, Kit, Memory, Session};
//! use proseframe::engine::Selection;
//! use proseframe::model::Fragment;
//! use proseframe::Document;
//!
//! let kit = Kit::rich_text().with(search::feature())?;
//! let content = Fragment::build(|f| {
//!     f.paragraph().text("ferry pier, ferry dock");
//! });
//! let doc = Document::create(
//!     Memory,
//!     kit.profile("notes"),
//!     Session::new("p-17"),
//!     Initial::new().content(content),
//! )?;
//! let query = SearchQuery::new("ferry").replace("barge");
//! let (command, count) = doc
//!     .read(|read| search::replace_all_command(&read, &query, None, |_| false))?
//!     .expect("two matches");
//! assert_eq!(count, 2);
//! doc.execute(command)?;
//! assert_eq!(doc.read(|read| read.block_text(0))?.unwrap(), "barge pier, barge dock");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::document::Feature;
use crate::engine::search as engine;
use crate::engine::{CommandSpec, Effect, Writes};

pub use crate::engine::search::{
    MatchFilter, Pattern, PatternMatch, ReplaceStep, SearchMatch, SearchQuery, find_all,
    find_all_as_read, find_all_as_read_where, replace_all_command, replace_next_command,
};

pub(crate) const FEATURE: &str = "search";

/// The replace command, for [`replace_next_command`] and
/// [`replace_all_command`] to run. Named `"search"` in a kit.
pub fn feature() -> Feature {
    Feature::new(FEATURE).engine_command(
        CommandSpec::new(engine::REPLACE_COMMAND).effect(Effect::Writes(Writes::Text)),
        engine::apply_replacements,
    )
}
