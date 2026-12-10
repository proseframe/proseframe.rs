//! A public module's docs are published.

/// Published: a bare `pub` item.
pub fn shown() {}

/// Not published: a private item.
fn private() {}

/// Not published: `pub(crate)`.
pub(crate) fn crate_only() {}

/// Published: a public enum.
pub enum Choice {
    /// Published: a variant.
    One,
    Two(u8),
    /// Published: a struct variant after a tuple variant.
    Three {
        /// Published: a field of a variant.
        inner: fn() -> u8,
    },
}

/// Published.
pub struct Record {
    /// Published: a `pub` field.
    pub open: u8,
    /// Not published: a private field.
    closed: u8,
}

/// Published.
pub trait Shape {
    /// Published: a trait item.
    fn area(&self) -> f32;

    /// Published: a provided method.
    fn double(&self) -> f32 {
        /// Not published: an item inside a function body.
        const TWO: f32 = 2.0;
        // A plain comment goes.
        self.area() * TWO
    }
}

/// Published: an impl block.
impl Record {
    /// Published: a `pub` method.
    pub fn new() -> Self {
        Self { open: 0, closed: 0 }
    }

    /// Not published: a private method.
    fn touch(&mut self) {
        self.closed = private_value(self.open);
    }
}

impl Shape for Record {
    /// Published: a trait impl's item.
    fn area(&self) -> f32 {
        f32::from(self.open)
    }
}

fn private_value(x: u8) -> u8 {
    private();
    crate_only();
    x
}

/// Published: an exported macro.
#[macro_export]
macro_rules! shown_macro {
    () => {};
}

/// Not published: a macro that is not exported.
macro_rules! hidden_macro {
    () => {};
}
