//! The crate's docs: rustdoc publishes them.

// A plain comment in lib.rs goes.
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
