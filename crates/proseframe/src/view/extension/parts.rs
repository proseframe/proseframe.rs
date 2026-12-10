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
/// Nothing is written to the document, and no break is a character. The
/// caret walks from one part into the next as across a soft wrap: the
/// offset between two parts is one place, drawn at the start of the part
/// below, or at the end of the part above when the caret came from there
/// ([`crate::extension::layout::Affinity::Upstream`]). A selection, a copy, a
/// delete and assistive technology read the one paragraph the document
/// holds.
///
/// The layout asks a block's parts when it reads the block (when the
/// document is opened and each time the block changes) and keeps the
/// answer with the block, so a key typed in one block asks about that block
/// alone. Each part is shaped as a paragraph of its own and set below the
/// part before it by the paragraph gap and its header room. The view draws
/// nothing in the room: an extension paints the header there from
/// [`crate::extension::Host::headers`].
///
/// The header room reads nothing to assistive technology: the block is
/// read as one paragraph, its stored text, with no header in it. Whoever
/// paints a header exposes it to assistive technology themselves, with a
/// name of its own.
///
/// A part at an offset at or past the block's end, or a second part at
/// one offset, is left out. A block hidden whole, a block atom and a block
/// with a renderer of its own have no parts.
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
    /// setting that changes where every block breaks. A change that writes
    /// one, or whose side objects are not known
    /// ([`crate::model::Touched::Unknown`]), asks every block's parts
    /// again, though no block changed. A mark's move writes no side object.
    /// None by default: the parts are asked again only when their block
    /// changes.
    fn objects(&self) -> Vec<String> {
        Vec::new()
    }

    /// The blocks whose parts a change in `block` can change, in the
    /// document's numbering: a provider whose parts for one block read the
    /// blocks before it names the blocks after. Those are asked again in
    /// the same [`crate::extension::layout::DocumentLayout::sync`] as the
    /// block, though no change named them, and each block once, however
    /// many reaches name it. Blocks outside the document are left out.
    /// The block alone by default, as
    /// [`crate::engine::drawn::DrawnBlocks::reach`]. Asked only through
    /// [`BlockParts::reach_after`], which says when, and which calls this
    /// by default.
    fn reach(&self, block: &PartsBlock<'_>) -> std::ops::Range<usize> {
        block.index..block.index + 1
    }

    /// [`BlockParts::reach`], told what `change` did to `block`. A provider
    /// whose blocks set what the blocks after them read can widen for a
    /// new, set or gone block and keep a key typed in a block to its
    /// narrow reach, with no memory of its own of what each block was.
    ///
    /// In one [`crate::extension::layout::DocumentLayout::sync`] that reads
    /// changes (not the first, not a rebuild, and not one that asks every
    /// block's parts):
    ///
    /// 1. The document is as it is after every change the sync reads.
    ///    Each block a change named has had its [`BlockParts::parts`]
    ///    asked, once.
    /// 2. This is asked once for each of those blocks, with
    ///    [`BlockChange::Text`], [`BlockChange::Set`] or
    ///    [`BlockChange::New`] and the block as it is now, and once for
    ///    each value the document no longer holds, with
    ///    [`BlockChange::Gone`]. A block whose value was set is asked
    ///    twice: as it is, and as it was.
    /// 3. The blocks the answers name that step 1 did not ask have their
    ///    parts asked, once each.
    ///
    /// No reach is asked in a sync that asks every block. A provider that
    /// wraps another forwards this as well as [`BlockParts::reach`].
    /// [`BlockParts::reach`] of `block` by default.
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
    /// over, or a set block as it was. The block is that old value. Its
    /// index is a place in the document now: a set block's own; for a
    /// block written over, its place in the blocks written over it, or
    /// their last when they are fewer; for a block removed outright, the
    /// block before where it was.
    Gone,
}

impl std::fmt::Debug for dyn BlockParts + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn BlockParts").finish_non_exhaustive()
    }
}
