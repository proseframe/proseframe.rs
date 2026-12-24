use std::ops::Range as StdRange;

use crate::model::Block;
use crate::view::theme::Color;

/// One block's text, as a [`TextColors`] is asked about it.
#[derive(Clone, Copy, Debug)]
pub struct TextBlock<'a> {
    /// The block's index in the document.
    pub index: usize,
    /// Its type, parents and attributes (a code block's language, say).
    pub block: &'a Block,
    /// Its text. An inline atom is its one sentinel character here, as in
    /// the document.
    pub text: &'a str,
}

/// A range of a block's text in a color of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct ColoredRange {
    /// Character offsets in [`TextBlock::text`], end exclusive. A range
    /// that runs past the end is cut there; an empty one colors nothing.
    pub range: StdRange<usize>,
    /// The ink.
    pub color: Color,
}

impl ColoredRange {
    /// `range` in `color`.
    pub fn new(range: StdRange<usize>, color: Color) -> ColoredRange {
        ColoredRange { range, color }
    }
}

/// Colors for ranges of text, computed from outside the document and not
/// stored in it: syntax highlighting, recolored search matches, a
/// text-color mark an application defines itself.
///
/// ```
/// use proseframe::extension::{ColoredRange, TextBlock, TextColors};
/// use proseframe::view::theme::Color;
///
/// /// Every "TODO" in red.
/// struct Todos;
///
/// impl TextColors for Todos {
///     fn colors(&self, block: &TextBlock<'_>) -> Vec<ColoredRange> {
///         let chars: Vec<char> = block.text.chars().collect();
///         let word: Vec<char> = "TODO".chars().collect();
///         (0..chars.len())
///             .filter(|&i| chars[i..].starts_with(&word))
///             .map(|i| ColoredRange::new(i..i + word.len(), Color::rgb(0xd00000)))
///             .collect()
///     }
/// }
/// ```
pub trait TextColors {
    /// The colored ranges of one block's text, in any order. Asked once
    /// per layout of the block; an empty answer leaves the block's inks
    /// as the marks and the theme give them.
    fn colors(&self, block: &TextBlock<'_>) -> Vec<ColoredRange>;
}

impl std::fmt::Debug for dyn TextColors + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn TextColors").finish_non_exhaustive()
    }
}
