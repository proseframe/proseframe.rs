//! The crate's docs: rustdoc publishes them.

macro_rules! pub_when {
    ($(#[$attr:meta])* fn $($item:tt)+) => {
        $(#[$attr])*
        pub fn $($item)+
    };
}

mod hidden;
pub mod open;
pub mod writes;

/// Re-exported, so published.
pub use hidden::Shown;
