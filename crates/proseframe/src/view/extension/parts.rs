use crate::model::{Block, Contents};

/// One block, as a [`BlockParts`] is asked about it.
#[derive(Clone, Copy, Debug)]
pub struct PartsBlock<'a> {
    /// The block's index in the document.
    pub index: usize,
    /// Its type, parents and attributes.
    pub block: &'a Block,
    /// The document, to read the block's runs and their marks from
    /// ([`Contents::block_runs`]).
    pub document: &'a Contents,
}

/// Where a part of a block starts, and the room above it for a header the
/// application draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The character offset in the block's stored text where the part
    /// starts, counted as a [`crate::extension::ColoredRange`] is. At
    /// 0 the part is the block's first, and its header room is above the
    /// block's first row.
    pub offset: usize,
    /// How tall the header room is, in logical pixels. Clamped to
    /// 0..100,000; NaN reads as 0.
    pub header: f32,
    /// The application's own name for the part, handed back with its
    /// header room ([`crate::extension::layout::HeaderBox::key`]).
    pub key: u64,
}

impl Part {
    /// A part starting at `offset`, with `header` pixels of room above it.
    /// The offset is the part's first drawn letter: whitespace at the
    /// offset is drawn, not hung as at a soft wrap. A part reads as its own
    /// paragraph, so the caller names the first letter.
    pub fn at(offset: usize, header: f32) -> Part {
        Part {
            offset,
            header,
            key: 0,
        }
    }

    /// This part with the application's `key`.
    #[must_use]
    pub fn with_key(mut self, key: u64) -> Part {
        self.key = key;
        self
    }

    pub(crate) fn room(&self) -> f32 {
        if self.header.is_nan() {
            0.0
        } else {
            self.header.clamp(0.0, 100_000.0)
        }
    }
}

/// Parts of a block the view draws as paragraphs of their own, each with
/// room above it for a header, while the document holds one block: a
/// paragraph of speech broken where the speaker changes.
///
/// ```
/// use proseframe::extension::{BlockParts, Part, PartsBlock};
///
/// /// A new part wherever the `speaker` mark changes.
/// struct Speakers;
///
/// impl BlockParts for Speakers {
///     fn parts(&self, block: &PartsBlock<'_>) -> Vec<Part> {
///         let runs = block.document.block_runs(block.index).unwrap_or_default();
///         let mut out = Vec::new();
///         let (mut at, mut last) = (0, None);
///         for run in runs.iter() {
///             let speaker = run
///                 .formatting
///                 .iter()
///                 .find(|mark| mark.name == "speaker")
///                 .cloned();
///             if out.is_empty() || speaker != last {
///                 out.push(Part::at(at, 24.0));
///                 last = speaker;
///             }
///             at += run.len();
///         }
///         out
///     }
/// }
/// ```
pub trait BlockParts {
    /// The parts of one block, in any order. An empty answer draws the
    /// block as one paragraph.
    fn parts(&self, block: &PartsBlock<'_>) -> Vec<Part>;

    /// The side objects ([`crate::model::objects`]) the parts read, as a
    /// setting that changes where every block breaks.
    fn objects(&self) -> Vec<String> {
        Vec::new()
    }

    /// The blocks whose parts a change in `block` can change, in the
    /// document's numbering: a provider whose parts for one block read the
    /// blocks before it names the blocks after.
    fn reach(&self, block: &PartsBlock<'_>) -> std::ops::Range<usize> {
        block.index..block.index + 1
    }

    /// [`BlockParts::reach`], told what `change` did to `block`. A provider
    /// whose blocks set what the blocks after them read can widen for a
    /// new, set or gone block and keep a key typed in a block to its
    /// narrow reach, with no memory of its own of what each block was.
    fn reach_after(&self, block: &PartsBlock<'_>, change: BlockChange) -> std::ops::Range<usize> {
        let _ = change;
        self.reach(block)
    }
}

/// What the changes a sync reads did to the block a
/// [`BlockParts::reach_after`] is asked about: a key typed, an edit, or a
/// teammate's change taken in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockChange {
    /// The block was here before the change, and its type, parents and
    /// attributes are as they were: its text or its marks changed. The
    /// block is as it is now.
    Text,
    /// The block was here before the change and its type, parents or
    /// attributes changed; its text may have changed too. The block is as
    /// it is now. It is asked about as it was too, with
    /// [`BlockChange::Gone`].
    Set,
    /// The block was not in the document before the change: the new half
    /// of a split, a pasted or inserted block, a teammate's new block, or a
    /// block a change wrote over another. The block is as it is now.
    New,
    /// A value the document no longer holds: a block removed or written
    /// over, or a set block as it was. The block is that old value.
    Gone,
}

impl std::fmt::Debug for dyn BlockParts + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn BlockParts").finish_non_exhaustive()
    }
}
