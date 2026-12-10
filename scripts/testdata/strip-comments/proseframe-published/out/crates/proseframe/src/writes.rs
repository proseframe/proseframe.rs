//! A public module's docs are published.

/// Published.
pub struct Writer;

impl Writer {
    pub_when! {
        /// Published: a macro a module above defines makes it a public item.
        fn write(&self) {}
    }
}
