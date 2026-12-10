//! Places in the text: "this paragraph, so many letters in".
//!
//! A [`Place`] names a paragraph by its [`BlockId`] and a count of
//! characters into that paragraph's text. It stays good while that
//! paragraph's text is unchanged: through formatting, through a change of
//! the block's type, and through any change to other paragraphs. Once its
//! own paragraph's text changes, every use of it is refused with
//! [`PlaceError::Changed`]; it is never moved somewhere else. A place
//! cannot name the boundary between two paragraphs, because it is always
//! inside one paragraph's text.
//!
//! A [`TextRange`] is two places in document order. It stays good while
//! the paragraphs of its two ends are unchanged, whatever happens between
//! them.
//!
//! Reads hand out places ([`BlockRef`], [`RunRef`], `find`), and
//! [`PlainText`] turns another system's byte, UTF-16 or character offsets
//! back into ranges. Checking a place reads the document's own block
//! cache, never the store.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::model::blocks::Block;
use crate::model::document::Document;
use crate::model::encoding::{
    byte_offset, code_point_offset, code_point_offset_of_utf16, utf16_offset,
};
use crate::model::instances::InstanceId;
use crate::model::marks::Mark;
use crate::model::range::Range;
use crate::model::spans::TextRun;
use crate::store::{IdParseError, ObjectId};

/// A block's own identity: the id of its marker in the store. It survives
/// edits to the block, merges and reloads, and is what an application
/// keeps to name a paragraph.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(ObjectId);

impl BlockId {
    /// The id as the store wrote it.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn object(&self) -> &ObjectId {
        &self.0
    }

    pub(crate) fn from_object(id: ObjectId) -> BlockId {
        BlockId(id)
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str())
    }
}

impl fmt::Debug for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlockId({})", self.0.as_str())
    }
}

impl FromStr for BlockId {
    type Err = IdParseError;

    fn from_str(s: &str) -> Result<BlockId, IdParseError> {
        ObjectId::from_str(s).map(BlockId)
    }
}

/// How another system counts offsets into text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    /// Unicode code points, as a [`Place`] counts.
    Chars,
    /// UTF-8 bytes, as Rust's `str` counts.
    Bytes,
    /// UTF-16 code units, as JavaScript, the platforms' input methods and
    /// many services count.
    Utf16,
}

/// Why a place, a range or an offset names no text here.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlaceError {
    /// The paragraph's text changed after the place was read. Read again.
    Changed {
        /// The paragraph.
        block: BlockId,
    },
    /// The paragraph is not in the document any more.
    Gone {
        /// The paragraph.
        block: BlockId,
    },
    /// The offset is past the end of the paragraph's text, or of the
    /// plain text it was counted in.
    PastEnd {
        /// The paragraph.
        block: BlockId,
        /// The offset, as it was given.
        offset: usize,
    },
    /// The place would come before the start of the paragraph's text.
    BeforeStart {
        /// The paragraph.
        block: BlockId,
    },
    /// The offset falls inside a character: inside a UTF-8 sequence, or
    /// between the two halves of a UTF-16 surrogate pair.
    NotAnOffset {
        /// The paragraph.
        block: BlockId,
        /// How the offset counts.
        unit: Unit,
        /// The offset, as it was given.
        offset: usize,
    },
    /// The place is in another paragraph than the one asked about.
    NotInBlock {
        /// The place's paragraph.
        block: BlockId,
    },
    /// The range's start comes after its end in the document.
    Reversed {
        /// The start's paragraph.
        start: BlockId,
        /// The end's paragraph.
        end: BlockId,
    },
    /// The anchor, or the anchor's saved string, names nothing this
    /// document handed out.
    NotHere,
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlaceError::Changed { block } => {
                write!(f, "the text of block {block} changed since it was read")
            }
            PlaceError::Gone { block } => write!(f, "block {block} is not in the document"),
            PlaceError::PastEnd { block, offset } => {
                write!(f, "offset {offset} is past the end of block {block}")
            }
            PlaceError::BeforeStart { block } => {
                write!(f, "the place is before the start of block {block}")
            }
            PlaceError::NotAnOffset {
                block,
                unit,
                offset,
            } => write!(
                f,
                "{unit:?} offset {offset} falls inside a character of block {block}"
            ),
            PlaceError::NotInBlock { block } => {
                write!(f, "the place is in another block, {block}")
            }
            PlaceError::Reversed { start, end } => {
                write!(
                    f,
                    "the range's start in {start} comes after its end in {end}"
                )
            }
            PlaceError::NotHere => f.write_str("the anchor is not one of this document's"),
        }
    }
}

impl std::error::Error for PlaceError {}

/// A spot in one paragraph's text: its block, and a count of characters
/// in. See the [module docs](self) for when it stays good.
#[derive(Clone, Debug)]
pub struct Place {
    block: BlockId,
    offset: usize,
    revision: u64,
    len: usize,
    hint: usize,
}

impl PartialEq for Place {
    fn eq(&self, other: &Place) -> bool {
        self.block == other.block && self.offset == other.offset && self.revision == other.revision
    }
}

impl Eq for Place {}

impl Place {
    /// The paragraph.
    pub fn block(&self) -> &BlockId {
        &self.block
    }

    /// Characters (code points) into the paragraph's text.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The place `chars` characters further on in the same paragraph.
    ///
    /// # Errors
    ///
    /// [`PlaceError::PastEnd`] past the end of the paragraph's text as it
    /// was read.
    pub fn after(&self, chars: usize) -> Result<Place, PlaceError> {
        let offset = self.offset.saturating_add(chars);
        if offset > self.len {
            return Err(PlaceError::PastEnd {
                block: self.block.clone(),
                offset,
            });
        }
        Ok(Place {
            offset,
            ..self.clone()
        })
    }

    /// The place `chars` characters back in the same paragraph.
    ///
    /// # Errors
    ///
    /// [`PlaceError::BeforeStart`] before the paragraph's first character.
    pub fn before(&self, chars: usize) -> Result<Place, PlaceError> {
        let offset = self
            .offset
            .checked_sub(chars)
            .ok_or_else(|| PlaceError::BeforeStart {
                block: self.block.clone(),
            })?;
        Ok(Place {
            offset,
            ..self.clone()
        })
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    fn same_read(&self, other: &Place) -> bool {
        self.block == other.block && self.revision == other.revision
    }
}

/// The text between two places, start first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRange {
    start: Place,
    end: Place,
}

impl TextRange {
    /// Where it starts.
    pub fn start(&self) -> &Place {
        &self.start
    }

    /// Where it ends.
    pub fn end(&self) -> &Place {
        &self.end
    }

    /// True when it holds no text.
    pub fn is_empty(&self) -> bool {
        self.start.same_read(&self.end) && self.start.offset == self.end.offset
    }
}

fn id_of(cached: Option<&ObjectId>) -> BlockId {
    BlockId(cached.cloned().unwrap_or_else(ObjectId::root))
}

#[cfg(feature = "internals")]
impl Document {
    /// The place at a flat position: in the paragraph whose text holds
    /// it, a paragraph's end before the next one's start. For code moving
    /// from flat positions to places.
    pub fn place_at(&self, pos: usize) -> Place {
        self.place_at_position(pos)
    }

    /// The range between two flat positions, as [`Self::place_at`] reads
    /// each end.
    pub fn range_at(&self, range: Range) -> TextRange {
        self.range_at_positions(range)
    }
}

impl Document {
    /// The block at `index` in document order, as a [`BlockRef`]: its id,
    /// and the places in its text. For code that holds a block's index
    /// from the flat reads ([`Self::block`], [`Self::block_at`]) and
    /// writes by id or place. `None` past the last block.
    pub fn nth_block(&self, index: usize) -> Option<BlockRef<'_>> {
        (index < self.cache.block_count()).then(|| BlockRef::new(self, index))
    }

    /// The flat position of a place: the way back from
    /// [`Self::nth_block`] and [`BlockRef::at`], for code that hands
    /// positions to the reads and providers that still take them
    /// ([`crate::engine::hidden::HiddenRange`],
    /// [`crate::engine::drawn::DrawnRun`]). Writes take places.
    ///
    /// # Errors
    ///
    /// The place's [`PlaceError`]: its paragraph gone, or changed since
    /// the place was read.
    pub fn position_of(&self, place: &Place) -> Result<usize, PlaceError> {
        self.place_position(place)
    }

    pub(crate) fn place_at_position(&self, pos: usize) -> Place {
        let index = self.cache.block_index_at(pos.saturating_sub(1));
        let (_, len) = self.cache.block_parts(index);
        let text = self.cache.block_start(index) + 1;
        self.place_in(index, pos.saturating_sub(text).min(len))
    }

    pub(crate) fn range_at_positions(&self, range: Range) -> TextRange {
        TextRange {
            start: self.place_at_position(range.start),
            end: self.place_at_position(range.end),
        }
    }

    pub(crate) fn block_index_of(&self, id: &BlockId) -> Result<usize, PlaceError> {
        self.cache
            .block_by_id(&id.0)
            .ok_or_else(|| PlaceError::Gone { block: id.clone() })
    }

    pub(crate) fn block_id_at(&self, index: usize) -> BlockId {
        id_of(self.cache.block_id(index))
    }

    pub(crate) fn revision_of(&self, id: &ObjectId, hint: usize) -> Option<u64> {
        let index = if self.cache.block_id(hint) == Some(id) {
            hint
        } else {
            self.cache.block_by_id(id)?
        };
        Some(self.cache.revision(index))
    }

    pub(crate) fn blocks_touching(
        &self,
        from: usize,
        to: usize,
    ) -> Vec<(ObjectId, u64, usize, usize)> {
        let first = self.cache.block_index_at(from.saturating_sub(1));
        let last = self.cache.block_index_at(to).max(first);
        (first..=last)
            .filter_map(|index| {
                let id = self.cache.block_id(index)?.clone();
                Some((
                    id,
                    self.cache.revision(index),
                    self.cache.block_start(index),
                    index,
                ))
            })
            .collect()
    }

    pub(crate) fn place_in(&self, index: usize, offset: usize) -> Place {
        let (_, len) = self.cache.block_parts(index);
        Place {
            block: id_of(self.cache.block_id(index)),
            offset,
            revision: self.cache.revision(index),
            len,
            hint: index,
        }
    }

    pub(crate) fn place_index(&self, place: &Place) -> Result<usize, PlaceError> {
        let id = &place.block.0;
        let index = if self.cache.block_id(place.hint) == Some(id) {
            place.hint
        } else {
            self.cache.block_by_id(id).ok_or_else(|| PlaceError::Gone {
                block: place.block.clone(),
            })?
        };
        if self.cache.revision(index) != place.revision {
            return Err(PlaceError::Changed {
                block: place.block.clone(),
            });
        }
        Ok(index)
    }

    pub(crate) fn place_position(&self, place: &Place) -> Result<usize, PlaceError> {
        let index = self.place_index(place)?;
        Ok(self.cache.block_start(index) + 1 + place.offset)
    }

    pub(crate) fn range_positions(&self, range: &TextRange) -> Result<Range, PlaceError> {
        let start = self.place_position(&range.start)?;
        let end = self.place_position(&range.end)?;
        if start > end {
            return Err(PlaceError::Reversed {
                start: range.start.block.clone(),
                end: range.end.block.clone(),
            });
        }
        Ok(Range::new(start, end))
    }

    pub(crate) fn block_refs(&self) -> impl Iterator<Item = BlockRef<'_>> + '_ {
        (0..self.cache.block_count()).map(move |index| BlockRef::new(self, index))
    }

    pub(crate) fn block_ref(&self, id: &BlockId) -> Option<BlockRef<'_>> {
        self.cache
            .block_by_id(&id.0)
            .map(|index| BlockRef::new(self, index))
    }

    pub(crate) fn first_block_ref(&self) -> BlockRef<'_> {
        BlockRef::new(self, 0)
    }

    pub(crate) fn last_block_ref(&self) -> BlockRef<'_> {
        BlockRef::new(self, self.cache.block_count() - 1)
    }

    pub(crate) fn start_place(&self) -> Place {
        self.place_in(0, 0)
    }

    pub(crate) fn end_place(&self) -> Place {
        let last = self.cache.block_count() - 1;
        self.place_in(last, self.cache.block_parts(last).1)
    }

    pub(crate) fn everything(&self) -> TextRange {
        TextRange {
            start: self.start_place(),
            end: self.end_place(),
        }
    }

    pub(crate) fn range_between(&self, a: &Place, b: &Place) -> Result<TextRange, PlaceError> {
        let (start, end) = if self.place_position(a)? <= self.place_position(b)? {
            (a, b)
        } else {
            (b, a)
        };
        Ok(TextRange {
            start: start.clone(),
            end: end.clone(),
        })
    }

    pub(crate) fn text_of(&self, range: &TextRange) -> Result<String, PlaceError> {
        self.range_positions(range)?;
        let first = self.place_index(&range.start)?;
        let last = self.place_index(&range.end)?;
        let mut out = String::new();
        for index in first..=last {
            let text = self.cache.block_text(index).unwrap_or_default();
            let from = if index == first {
                range.start.offset
            } else {
                0
            };
            let to = if index == last {
                range.end.offset
            } else {
                self.cache.block_parts(index).1
            };
            if index > first {
                out.push('\n');
            }
            let a = byte_offset(&text, from).unwrap_or(text.len());
            let z = byte_offset(&text, to).unwrap_or(text.len());
            out.push_str(&text[a..z]);
        }
        Ok(out)
    }

    pub(crate) fn plain_text(&self) -> PlainText {
        PlainText::read(self)
    }

    pub(crate) fn find_text(&self, text: &str) -> Option<TextRange> {
        self.block_refs().find_map(|block| block.find(text))
    }

    pub(crate) fn find_all_text(&self, text: &str) -> Vec<TextRange> {
        self.block_refs()
            .flat_map(|block| block.find_all(text))
            .collect()
    }

    pub(crate) fn marks_at_place(&self, place: &Place) -> Result<BTreeSet<Mark>, PlaceError> {
        Ok(self.marks_at(self.place_position(place)?))
    }

    pub(crate) fn annotations_at_place(
        &self,
        place: &Place,
    ) -> Result<Vec<InstanceId>, PlaceError> {
        Ok(self.annotations_at(self.place_position(place)?))
    }
}

/// One paragraph of the document, as it was when it was read: its id, its
/// type, its text and its runs, each run with its own range. Borrowed from
/// the read it came from.
pub struct BlockRef<'d> {
    doc: &'d Document,
    index: usize,
    start: Place,
    runs: OnceCell<Cow<'d, [TextRun]>>,
    text: OnceCell<String>,
}

impl fmt::Debug for BlockRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockRef")
            .field("id", self.id())
            .field("kind", self.kind())
            .field("text", &self.text())
            .finish()
    }
}

impl<'d> BlockRef<'d> {
    fn new(doc: &'d Document, index: usize) -> BlockRef<'d> {
        BlockRef {
            doc,
            index,
            start: doc.place_in(index, 0),
            runs: OnceCell::new(),
            text: OnceCell::new(),
        }
    }

    fn place(&self, offset: usize) -> Place {
        Place {
            offset,
            ..self.start.clone()
        }
    }

    fn check(&self, place: &Place) -> Result<(), PlaceError> {
        if place.block != self.start.block {
            return Err(PlaceError::NotInBlock {
                block: place.block.clone(),
            });
        }
        if place.revision != self.start.revision {
            return Err(PlaceError::Changed {
                block: place.block.clone(),
            });
        }
        Ok(())
    }

    /// The block's id.
    pub fn id(&self) -> &BlockId {
        &self.start.block
    }

    /// Its type, parents and attributes.
    pub fn kind(&self) -> &'d Block {
        self.doc.cache.block_parts(self.index).0
    }

    /// Its text. An inline atom is one U+FFFC.
    pub fn text(&self) -> &str {
        self.text
            .get_or_init(|| self.doc.cache.block_text(self.index).unwrap_or_default())
    }

    /// The length of its text in characters (code points).
    pub fn len(&self) -> usize {
        self.start.len
    }

    /// True when it holds no text.
    pub fn is_empty(&self) -> bool {
        self.start.len == 0
    }

    /// Its runs of uniform formatting and annotations, in order, each with
    /// its range.
    pub fn runs(&self) -> impl Iterator<Item = RunRef<'_>> + '_ {
        let runs = self.runs.get_or_init(|| {
            self.doc
                .cache
                .runs(self.index)
                .unwrap_or(Cow::Borrowed(&[]))
        });
        let mut offset = 0;
        runs.iter().map(move |run| {
            let start = offset;
            offset += run.len();
            RunRef {
                run,
                range: TextRange {
                    start: self.place(start),
                    end: self.place(offset),
                },
            }
        })
    }

    /// Where its text starts.
    pub fn start(&self) -> Place {
        self.start.clone()
    }

    /// Where its text ends.
    pub fn end(&self) -> Place {
        self.place(self.start.len)
    }

    /// Its whole text as a range.
    pub fn range(&self) -> TextRange {
        TextRange {
            start: self.start(),
            end: self.end(),
        }
    }

    /// The place `chars` characters into its text.
    ///
    /// # Errors
    ///
    /// [`PlaceError::PastEnd`] past the end of its text.
    pub fn at(&self, chars: usize) -> Result<Place, PlaceError> {
        self.start.after(chars)
    }

    /// The place `byte` UTF-8 bytes into its text.
    ///
    /// # Errors
    ///
    /// [`PlaceError::PastEnd`] past the end of its text, and
    /// [`PlaceError::NotAnOffset`] inside a character.
    pub fn at_byte(&self, byte: usize) -> Result<Place, PlaceError> {
        let text = self.text();
        if byte > text.len() {
            return Err(self.past_end(byte));
        }
        code_point_offset(text, byte)
            .map(|offset| self.place(offset))
            .ok_or_else(|| self.not_an_offset(Unit::Bytes, byte))
    }

    /// The place `units` UTF-16 code units into its text.
    ///
    /// # Errors
    ///
    /// [`PlaceError::PastEnd`] past the end of its text, and
    /// [`PlaceError::NotAnOffset`] between the halves of a surrogate pair.
    pub fn at_utf16(&self, units: usize) -> Result<Place, PlaceError> {
        let text = self.text();
        if units > text.encode_utf16().count() {
            return Err(self.past_end(units));
        }
        code_point_offset_of_utf16(text, units)
            .map(|offset| self.place(offset))
            .ok_or_else(|| self.not_an_offset(Unit::Utf16, units))
    }

    /// How many UTF-8 bytes into its text `place` is.
    ///
    /// # Errors
    ///
    /// [`PlaceError::NotInBlock`] for a place in another paragraph, and
    /// [`PlaceError::Changed`] for one read before this paragraph's text
    /// changed.
    pub fn byte_of(&self, place: &Place) -> Result<usize, PlaceError> {
        self.check(place)?;
        Ok(byte_offset(self.text(), place.offset).unwrap_or(self.text().len()))
    }

    /// How many UTF-16 code units into its text `place` is.
    ///
    /// # Errors
    ///
    /// As [`Self::byte_of`].
    pub fn utf16_of(&self, place: &Place) -> Result<usize, PlaceError> {
        self.check(place)?;
        Ok(utf16_offset(self.text(), place.offset).unwrap_or(0))
    }

    /// The first occurrence of `text` in its text, matched exactly.
    pub fn find(&self, text: &str) -> Option<TextRange> {
        self.find_all(text).into_iter().next()
    }

    pub(crate) fn find_all(&self, needle: &str) -> Vec<TextRange> {
        if needle.is_empty() {
            return Vec::new();
        }
        let text = self.text();
        let width = needle.chars().count();
        let mut out = Vec::new();
        let mut counted = (0, 0);
        for (byte, _) in text.match_indices(needle) {
            let offset = counted.1 + text[counted.0..byte].chars().count();
            counted = (byte, offset);
            out.push(TextRange {
                start: self.place(offset),
                end: self.place(offset + width),
            });
        }
        out
    }

    fn past_end(&self, offset: usize) -> PlaceError {
        PlaceError::PastEnd {
            block: self.start.block.clone(),
            offset,
        }
    }

    fn not_an_offset(&self, unit: Unit, offset: usize) -> PlaceError {
        PlaceError::NotAnOffset {
            block: self.start.block.clone(),
            unit,
            offset,
        }
    }
}

/// One run of a paragraph: text with uniform formatting and annotations,
/// and its range.
#[derive(Debug)]
pub struct RunRef<'b> {
    run: &'b TextRun,
    range: TextRange,
}

impl<'b> RunRef<'b> {
    /// Its text.
    pub fn text(&self) -> &'b str {
        &self.run.text
    }

    /// Where it is.
    pub fn range(&self) -> TextRange {
        self.range.clone()
    }

    /// Its formatting.
    pub fn formatting(&self) -> &'b BTreeSet<Mark> {
        &self.run.formatting
    }

    /// The range annotations covering it, in id order.
    pub fn annotations(&self) -> impl Iterator<Item = &'b InstanceId> + 'b {
        self.run.annotations()
    }

    /// The inline atom it is, when it is one: a run of exactly one U+FFFC.
    pub fn atom(&self) -> Option<&'b InstanceId> {
        self.run.atom()
    }
}

#[derive(Clone, Debug)]
struct Part {
    start: Place,
    byte: usize,
    utf16: usize,
    chars: usize,
    bytes: usize,
}

impl Part {
    fn start_in(&self, unit: Unit) -> usize {
        match unit {
            Unit::Chars => self.chars,
            Unit::Bytes => self.byte,
            Unit::Utf16 => self.utf16,
        }
    }
}

/// The document's text as one plain string for another system: a speech
/// aligner, a language model, a browser. Paragraphs are separated by one
/// line break, and an inline atom is one U+FFFC, so every character of
/// the string is one character of the document or a break.
///
/// It remembers the paragraphs it was read from, so the offsets another
/// system answers in it turn back into ranges ([`Self::range_from_bytes`],
/// [`Self::range_from_utf16`], [`Self::range_from_chars`]). Such a range
/// carries what the paragraph was when this was read: once that
/// paragraph's text changes, the document refuses the range with
/// [`PlaceError::Changed`].
#[derive(Clone, Debug)]
pub struct PlainText {
    text: String,
    parts: Vec<Part>,
}

impl PlainText {
    fn read(doc: &Document) -> PlainText {
        let mut text = String::new();
        let mut parts = Vec::with_capacity(doc.cache.block_count());
        let (mut utf16, mut chars) = (0, 0);
        for index in 0..doc.cache.block_count() {
            if index > 0 {
                text.push('\n');
                utf16 += 1;
                chars += 1;
            }
            let start = doc.place_in(index, 0);
            let byte = text.len();
            for run in doc.cache.runs(index).unwrap_or(Cow::Borrowed(&[])).iter() {
                text.push_str(&run.text);
            }
            let block = &text[byte..];
            parts.push(Part {
                byte,
                utf16,
                chars,
                bytes: block.len(),
                start,
            });
            utf16 += block.encode_utf16().count();
            chars += parts[index].start.len;
        }
        PlainText { text, parts }
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The range that `range`, in UTF-8 bytes of [`Self::as_str`], covers.
    ///
    /// # Errors
    ///
    /// [`PlaceError::PastEnd`] past the end of the text, and
    /// [`PlaceError::NotAnOffset`] inside a character.
    pub fn range_from_bytes(&self, range: std::ops::Range<usize>) -> Result<TextRange, PlaceError> {
        self.range_from(Unit::Bytes, range)
    }

    /// The range that `range`, in UTF-16 code units of [`Self::as_str`],
    /// covers.
    ///
    /// # Errors
    ///
    /// As [`Self::range_from_bytes`].
    pub fn range_from_utf16(&self, range: std::ops::Range<usize>) -> Result<TextRange, PlaceError> {
        self.range_from(Unit::Utf16, range)
    }

    /// The range that `range`, in characters (code points) of
    /// [`Self::as_str`], covers.
    ///
    /// # Errors
    ///
    /// [`PlaceError::PastEnd`] past the end of the text.
    pub fn range_from_chars(&self, range: std::ops::Range<usize>) -> Result<TextRange, PlaceError> {
        self.range_from(Unit::Chars, range)
    }

    /// Where `range` is in [`Self::as_str`], in UTF-8 bytes.
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`] for a paragraph this text was not read from,
    /// and [`PlaceError::Changed`] for one whose text was different when
    /// this was read.
    pub fn bytes_of(&self, range: &TextRange) -> Result<std::ops::Range<usize>, PlaceError> {
        Ok(self.offset_of(Unit::Bytes, &range.start)?..self.offset_of(Unit::Bytes, &range.end)?)
    }

    /// Where `range` is in [`Self::as_str`], in UTF-16 code units.
    ///
    /// # Errors
    ///
    /// As [`Self::bytes_of`].
    pub fn utf16_of(&self, range: &TextRange) -> Result<std::ops::Range<usize>, PlaceError> {
        Ok(self.offset_of(Unit::Utf16, &range.start)?..self.offset_of(Unit::Utf16, &range.end)?)
    }

    fn block_text(&self, part: &Part) -> &str {
        &self.text[part.byte..part.byte + part.bytes]
    }

    fn range_from(
        &self,
        unit: Unit,
        range: std::ops::Range<usize>,
    ) -> Result<TextRange, PlaceError> {
        let start = self.place_from(unit, range.start)?;
        let end = self.place_from(unit, range.end)?;
        if (start.hint, start.offset) > (end.hint, end.offset) {
            return Err(PlaceError::Reversed {
                start: start.block,
                end: end.block,
            });
        }
        Ok(TextRange { start, end })
    }

    fn place_from(&self, unit: Unit, offset: usize) -> Result<Place, PlaceError> {
        let at = self
            .parts
            .partition_point(|part| part.start_in(unit) <= offset)
            .saturating_sub(1);
        let part = &self.parts[at];
        let within = offset - part.start_in(unit);
        let text = self.block_text(part);
        let past_end = || PlaceError::PastEnd {
            block: part.start.block.clone(),
            offset,
        };
        let chars = match unit {
            Unit::Chars => (within <= part.start.len)
                .then_some(within)
                .ok_or_else(past_end)?,
            Unit::Bytes => {
                if within > text.len() {
                    return Err(past_end());
                }
                code_point_offset(text, within).ok_or_else(|| PlaceError::NotAnOffset {
                    block: part.start.block.clone(),
                    unit,
                    offset,
                })?
            }
            Unit::Utf16 => {
                if within > text.encode_utf16().count() {
                    return Err(past_end());
                }
                code_point_offset_of_utf16(text, within).ok_or_else(|| PlaceError::NotAnOffset {
                    block: part.start.block.clone(),
                    unit,
                    offset,
                })?
            }
        };
        Ok(Place {
            offset: chars,
            ..part.start.clone()
        })
    }

    fn offset_of(&self, unit: Unit, place: &Place) -> Result<usize, PlaceError> {
        let part = match self.parts.get(place.hint) {
            Some(part) if part.start.block == place.block => part,
            _ => self
                .parts
                .iter()
                .find(|part| part.start.block == place.block)
                .ok_or_else(|| PlaceError::Gone {
                    block: place.block.clone(),
                })?,
        };
        if part.start.revision != place.revision {
            return Err(PlaceError::Changed {
                block: place.block.clone(),
            });
        }
        let text = self.block_text(part);
        let within = match unit {
            Unit::Chars => place.offset,
            Unit::Bytes => byte_offset(text, place.offset).unwrap_or(text.len()),
            Unit::Utf16 => utf16_offset(text, place.offset).unwrap_or(0),
        };
        Ok(part.start_in(unit) + within)
    }
}
