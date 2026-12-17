//! Fields shown in an editor of their own: a document whose text and
//! history belong to a field of another document.

pub use crate::engine::binding::SyncHint;
#[cfg(feature = "internals")]
pub use crate::engine::binding::{Binding, TextBinding};
