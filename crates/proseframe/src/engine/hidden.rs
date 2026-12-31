//! Hidden text: ranges of a document an application leaves out of the
//! view without changing the document.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::model::{ChangeMark, Contents, Mark, Range};

/// What a copy does with a hidden range's text: the one thing the two
/// kinds of hidden range do differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HiddenKind {
    /// Folded away: still part of what is around it, so a selection over
    /// it copies it (the blocks of a collapsed section).
    Folded,
    /// Left out: a copy holds only what is visible (words a reading
    /// filters out), so a quote copied from the cleaned-up text pastes
    /// clean.
    Omitted,
}

/// How much room a [`Placeholder`] holds, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaceholderSize {
    /// This wide, on the line where the hidden text was.
    Inline(f32),
    /// This tall, the column's width, where the blocks the range hides
    /// whole were.
    Block(f32),
}

/// Where a line may break beside an inline [`Placeholder`]'s room. The
/// room itself is never cut in two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaceholderBreaks {
    /// Nowhere: the room keeps to the words on both sides of it, as a
    /// no-break space would.
    #[default]
    Neither,
    /// Before the room, which then starts the next line at its full width,
    /// less any [`Placeholder::lead`].
    Before,
    /// After the room, so what follows it can start the next line.
    After,
    /// On either side.
    Both,
}

impl PlaceholderBreaks {
    pub(crate) fn before(self) -> bool {
        matches!(self, PlaceholderBreaks::Before | PlaceholderBreaks::Both)
    }

    pub(crate) fn after(self) -> bool {
        matches!(self, PlaceholderBreaks::After | PlaceholderBreaks::Both)
    }
}

/// Room a hidden range asks the view to hold in its place: a fold marker,
/// a toggle, a count of what is hidden.
#[derive(Clone, Debug, PartialEq)]
pub struct Placeholder {
    /// The room it holds.
    pub size: PlaceholderSize,
    /// What assistive technology reads in its place ("3 paragraphs
    /// hidden").
    pub label: String,
    /// The application's own name for it, handed back with its rectangle
    /// so a click can be told apart from a click on another one.
    pub key: u64,
    /// A band only: the application draws the band's selected look
    /// itself (an extension painting into its room, as a node view that
    /// [draws its selection](crate::extension::node::NodeView::draws_selection)
    /// does), so the view draws no selection fill over it.
    pub draws_own_selection: bool,
    /// Room on a line only: where the line may break beside it.
    pub breaks: PlaceholderBreaks,
    /// Room on a line only: how much of its width, at its start, only
    /// parts it from what is before it on the line, and is dropped when
    /// the room starts a line.
    pub lead: f32,
}

impl Placeholder {
    /// Room `width` wide on the line, read as `label`.
    pub fn inline(width: f32, label: impl Into<String>) -> Placeholder {
        Placeholder {
            size: PlaceholderSize::Inline(width),
            label: label.into(),
            key: 0,
            draws_own_selection: false,
            breaks: PlaceholderBreaks::Neither,
            lead: 0.0,
        }
    }

    /// A band `height` tall between the blocks around the hidden ones,
    /// read as `label`.
    pub fn block(height: f32, label: impl Into<String>) -> Placeholder {
        Placeholder {
            size: PlaceholderSize::Block(height),
            label: label.into(),
            key: 0,
            draws_own_selection: false,
            breaks: PlaceholderBreaks::Neither,
            lead: 0.0,
        }
    }

    /// This placeholder with the application's `key`.
    #[must_use]
    pub fn with_key(mut self, key: u64) -> Placeholder {
        self.key = key;
        self
    }

    /// This band with its selected look drawn by the application
    /// ([`Self::draws_own_selection`]).
    #[must_use]
    pub fn drawing_own_selection(mut self) -> Placeholder {
        self.draws_own_selection = true;
        self
    }

    /// This room with the line free to break beside it, where `breaks`
    /// says: for room in place of a space.
    #[must_use]
    pub fn with_breaks(mut self, breaks: PlaceholderBreaks) -> Placeholder {
        self.breaks = breaks;
        self
    }

    /// This room with the first `lead` of its width dropped when it starts
    /// a line, as a space there would be: for a label or a chip that lines
    /// up with the text's edge. It counts only where the line may break
    /// before the room ([`Self::with_breaks`]), and
    /// [`crate::extension::layout::PlaceholderBox::lead`] says how much
    /// was laid out.
    #[must_use]
    pub fn with_lead(mut self, lead: f32) -> Placeholder {
        self.lead = lead;
        self
    }

    pub(crate) fn extent(&self) -> f32 {
        let extent = match self.size {
            PlaceholderSize::Inline(width) => width,
            PlaceholderSize::Block(height) => height,
        };
        if extent.is_nan() {
            0.0
        } else {
            extent.clamp(0.0, 100_000.0)
        }
    }
}

/// One hidden range, as a [`HiddenText`] answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct HiddenRange {
    /// The positions hidden, in the document as it stands. A range may
    /// cover block markers; a range past the end is cut there and an
    /// empty one hides nothing.
    pub range: Range,
    /// What a copy does with it.
    pub kind: HiddenKind,
    /// Room to hold in its place, if any.
    pub placeholder: Option<Placeholder>,
}

impl HiddenRange {
    /// A [`HiddenKind::Folded`] range with no placeholder.
    pub fn folded(range: impl Into<Range>) -> HiddenRange {
        HiddenRange {
            range: range.into(),
            kind: HiddenKind::Folded,
            placeholder: None,
        }
    }

    /// A [`HiddenKind::Omitted`] range with no placeholder.
    pub fn omitted(range: impl Into<Range>) -> HiddenRange {
        HiddenRange {
            range: range.into(),
            kind: HiddenKind::Omitted,
            placeholder: None,
        }
    }

    /// This range with a placeholder in its place.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: Placeholder) -> HiddenRange {
        self.placeholder = Some(placeholder);
        self
    }
}

/// Which ranges of a document are hidden: the application's answer,
/// computed from outside the document and not stored in it, as a
/// [`crate::extension::TextColors`] is.
///
/// ```
/// use proseframe::engine::hidden::{HiddenRange, HiddenText};
/// use proseframe::model::{Contents, Range};
///
/// /// Every "um" in the document, left out of the view and of copies.
/// struct Ums;
///
/// impl HiddenText for Ums {
///     fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
///         let mut out = Vec::new();
///         for block in doc.blocks() {
///             let text = doc.block_text(block.index).unwrap_or_default();
///             let chars: Vec<char> = text.chars().collect();
///             for i in 0..chars.len().saturating_sub(2) {
///                 if chars[i..i + 3] == ['u', 'm', ' '] {
///                     let at = block.range.start + 1 + i;
///                     out.push(HiddenRange::omitted(Range::new(at, at + 3)));
///                 }
///             }
///         }
///         out
///     }
/// }
/// ```
pub trait HiddenText {
    /// The hidden ranges of `doc` as it stands.
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange>;
}

impl std::fmt::Debug for dyn HiddenText + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn HiddenText").finish_non_exhaustive()
    }
}

/// Hide the text of every annotation of some kinds: anchored data the
/// document already has, used as the source without copying offsets
/// around.
///
/// ```
/// use proseframe::engine::hidden::{HiddenKind, HideAnnotations};
///
/// // Leave filler words and false starts out of the view and of copies.
/// let hide = HideAnnotations::new(HiddenKind::Omitted, ["filler", "false-start"]);
/// assert!(hide.hides_kind("filler"));
/// assert!(!hide.hides_kind("repeat"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HideAnnotations {
    kinds: BTreeSet<String>,
    kind: HiddenKind,
}

impl HideAnnotations {
    /// Hide the annotations of `kinds`, copying them as `kind` says.
    pub fn new<I, T>(kind: HiddenKind, kinds: I) -> HideAnnotations
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        HideAnnotations {
            kinds: kinds.into_iter().map(Into::into).collect(),
            kind,
        }
    }

    /// Whether annotations of `kind` are hidden.
    pub fn hides_kind(&self, kind: &str) -> bool {
        self.kinds.contains(kind)
    }
}

impl HiddenText for HideAnnotations {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        if self.kinds.is_empty() {
            return Vec::new();
        }
        doc.annotation_ranges_of(&self.kinds)
            .into_iter()
            .map(|(_, range)| HiddenRange {
                range,
                kind: self.kind,
                placeholder: None,
            })
            .collect()
    }
}

/// Hide the text whose formatting marks a predicate accepts: a word
/// marked filler, a stretch a reader switched off, anything the marks on
/// the text already say.
///
/// ```
/// use proseframe::engine::hidden::{HiddenKind, HideMarks};
///
/// // Leave every run marked `filler` out of the view and of copies.
/// let hide = HideMarks::new(HiddenKind::Omitted, |marks| {
///     marks.iter().any(|mark| mark.name == "filler")
/// });
/// # let _ = hide;
/// ```
pub struct HideMarks {
    kind: HiddenKind,
    hides: MarksPredicate,
    reads: RefCell<crate::engine::block_cache::BlockCache<BlockSpans>>,
}

type MarksPredicate = Box<dyn Fn(&BTreeSet<Mark>) -> bool>;

type BlockSpans = Vec<std::ops::Range<usize>>;

impl HideMarks {
    /// Hide the runs whose formatting marks `hides` accepts, copying them
    /// as `kind` says.
    pub fn new(kind: HiddenKind, hides: impl Fn(&BTreeSet<Mark>) -> bool + 'static) -> HideMarks {
        HideMarks {
            kind,
            hides: Box::new(hides),
            reads: RefCell::new(crate::engine::block_cache::BlockCache::new()),
        }
    }

    /// Hide the text carrying any mark named in `names`, whatever its
    /// value, copying it as `kind` says.
    ///
    /// ```
    /// use proseframe::engine::hidden::{HiddenKind, HideMarks};
    ///
    /// let hide = HideMarks::named(HiddenKind::Omitted, ["filler"]);
    /// # let _ = hide;
    /// ```
    pub fn named<I, T>(kind: HiddenKind, names: I) -> HideMarks
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        let names: BTreeSet<String> = names.into_iter().map(Into::into).collect();
        HideMarks::new(kind, move |marks| {
            marks.iter().any(|mark| names.contains(&mark.name))
        })
    }

    fn read_block(&self, doc: &Contents, index: usize) -> BlockSpans {
        let mut out = BlockSpans::new();
        let Some(runs) = doc.block_runs(index) else {
            return out;
        };
        marks_runs_read(runs.len());
        let mut at = 0;
        for run in runs.iter() {
            let end = at + run.len();
            if (self.hides)(&run.formatting) {
                match out.last_mut() {
                    Some(last) if last.end == at => last.end = end,
                    _ => out.push(at..end),
                }
            }
            at = end;
        }
        out
    }
}

impl std::fmt::Debug for HideMarks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HideMarks")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl HiddenText for HideMarks {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let mut reads = self.reads.borrow_mut();
        reads.update(doc, |doc, index| self.read_block(doc, index));
        let mut out = Vec::new();
        for (index, spans) in reads.iter() {
            if spans.is_empty() {
                continue;
            }
            let base = doc.cache.block_start(index) + 1;
            out.extend(spans.iter().map(|span| HiddenRange {
                range: Range::new(base + span.start, base + span.end),
                kind: self.kind,
                placeholder: None,
            }));
        }
        out
    }
}

#[cfg(test)]
thread_local! {
    static MARKS_RUNS_READ: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
fn marks_runs_read(n: usize) {
    MARKS_RUNS_READ.with(|count| count.set(count.get() + n));
}

#[cfg(not(test))]
fn marks_runs_read(_: usize) {}

/// Where a shown [`Placeholder`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaceholderAnchor {
    /// On a line, at the character at this position, which is the first
    /// of the hidden run.
    Inline(usize),
    /// In place of this block, the first of the run hidden whole.
    Block(usize),
}

/// A placeholder the view shows, with where it stands and the hidden run
/// it stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownPlaceholder {
    /// Where it stands.
    pub anchor: PlaceholderAnchor,
    /// The run of hidden positions it stands for (the overlapping and
    /// touching ranges together).
    pub range: Range,
    /// What the application asked for.
    pub placeholder: Placeholder,
}

/// What hiding does to one block, in the block's own character offsets:
/// what the layout lays the block out with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockHiding {
    /// The block takes no room, or only its band's.
    pub whole: bool,
    /// The block placeholder standing in its place, when it is the first
    /// block of a run hidden whole that asked for one.
    pub band: Option<Placeholder>,
    /// The hidden characters, ascending and disjoint, within the text.
    pub spans: Vec<std::ops::Range<usize>>,
    /// The inline placeholders, each at the first character of its span,
    /// ascending.
    pub inline: Vec<(usize, Placeholder)>,
}

impl BlockHiding {
    /// True when nothing in the block is hidden.
    pub fn is_empty(&self) -> bool {
        !self.whole && self.spans.is_empty()
    }

    /// Whether the character at `offset` is hidden. A placeholder's own
    /// character is hidden too: what stands there is the placeholder, not
    /// the text.
    pub fn hides(&self, offset: usize) -> bool {
        self.whole || span_containing(&self.spans, offset).is_some()
    }

    /// The inline placeholder standing at `offset`, if one does.
    pub fn placeholder_at(&self, offset: usize) -> Option<&Placeholder> {
        self.inline
            .binary_search_by_key(&offset, |(at, _)| *at)
            .ok()
            .map(|i| &self.inline[i].1)
    }

    /// The block's visible text: what the caret moves over and what words
    /// are found in, each visible character once and each placeholder as
    /// one [`crate::model::atoms::SENTINEL`] when `placeholders`, with the
    /// stretch of the block's text each one stands for.
    pub fn visible(&self, text: &str, placeholders: bool) -> VisibleText {
        let mut out = VisibleText::default();
        for (i, ch) in text.chars().enumerate() {
            match span_containing(&self.spans, i) {
                None if !self.whole => {
                    out.text.push(ch);
                    out.units.push(i..i + 1);
                }
                Some(span)
                    if placeholders
                        && span.start == i
                        && !self.whole
                        && self.placeholder_at(i).is_some() =>
                {
                    out.text.push(crate::model::atoms::SENTINEL);
                    out.units.push(span.clone());
                }
                _ => {}
            }
        }
        out
    }
}

fn span_containing(
    spans: &[std::ops::Range<usize>],
    offset: usize,
) -> Option<&std::ops::Range<usize>> {
    let i = spans.partition_point(|span| span.end <= offset);
    spans.get(i).filter(|span| span.start <= offset)
}

/// A block's text with its hidden characters taken out
/// ([`BlockHiding::visible`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisibleText {
    /// The visible characters, a placeholder as one sentinel.
    pub text: String,
    /// For each character of `text`, the stretch of the block's text it
    /// stands for: one character, or a placeholder's whole span.
    pub units: Vec<std::ops::Range<usize>>,
}

impl VisibleText {
    /// The visible offset of block offset `offset`: how many units end at
    /// or before it.
    pub fn visible_offset(&self, offset: usize) -> usize {
        self.units.partition_point(|unit| unit.end <= offset)
    }

    /// The block offset a caret lands at when it arrives at visible offset
    /// `visible` moving forward: right after the unit before it, so it
    /// stays on the side of a hidden run it came from. `None` at the
    /// start, where no unit is before it.
    pub fn after_unit(&self, visible: usize) -> Option<usize> {
        visible
            .checked_sub(1)
            .and_then(|i| self.units.get(i))
            .map(|unit| unit.end)
    }

    /// The block offset a caret lands at when it arrives at visible offset
    /// `visible` moving backward: right before the unit there. `None` at
    /// the end.
    pub fn before_unit(&self, visible: usize) -> Option<usize> {
        self.units.get(visible).map(|unit| unit.start)
    }

    /// The number of visible units.
    pub fn len(&self) -> usize {
        self.units.len()
    }

    /// True when nothing is visible.
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }
}

/// What is hidden in one state of a document: every provider's answer,
/// resolved against the document it was asked about.
#[derive(Debug, Default)]
pub struct Hidden {
    spans: Vec<Range>,
    omitted: Vec<Range>,
    whole: Vec<usize>,
    inline: Vec<ShownPlaceholder>,
    bands: Vec<ShownPlaceholder>,
    stamp: Option<(ChangeMark, u64)>,
    shown: Option<Vec<ShownSpan>>,
    left: Vec<usize>,
    ranges: Vec<HiddenRange>,
    len: usize,
    since: Option<Since>,
}

#[derive(Clone, Debug)]
pub(crate) struct Since {
    before: (ChangeMark, u64),
    pub(crate) blocks: std::ops::Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShownSpan {
    pub(crate) start: usize,
    pub(crate) letters: usize,
    pub(crate) end: usize,
}

impl ShownSpan {
    fn spare(&self) -> Option<Range> {
        let from = self.start + self.letters;
        (from < self.end).then(|| Range::new(from, self.end))
    }
}

impl Hidden {
    /// Resolve `ranges` against `doc`: merge them, find the blocks they hide
    /// whole and the placeholders that can be shown.
    pub fn resolve(doc: &Contents, ranges: Vec<HiddenRange>) -> Hidden {
        let ranges = in_order(doc, ranges);
        let spans = merged(ranges.iter().map(|hidden| hidden.range));
        let omitted = merged(
            ranges
                .iter()
                .filter(|hidden| hidden.kind == HiddenKind::Omitted)
                .map(|hidden| hidden.range),
        );
        let mut whole = whole_blocks(doc, &spans);
        let lines: Vec<usize> = spans
            .iter()
            .filter_map(|span| inline_line(doc, &ranges, *span))
            .collect();
        whole.retain(|block| !lines.contains(block));
        let mut inline = Vec::new();
        let mut bands = Vec::new();
        let mut next = 0usize;
        for span in &spans {
            while next < ranges.len() && ranges[next].range.start < span.start {
                next += 1;
            }
            let mut i = next;
            while i < ranges.len() && ranges[i].range.start == span.start {
                if let Some(placeholder) = &ranges[i].placeholder {
                    let shown = match placeholder.size {
                        PlaceholderSize::Inline(_) => {
                            let block = doc.cache.block_index_at(span.start);
                            (!doc.is_block(span.start) && whole.binary_search(&block).is_err())
                                .then_some(PlaceholderAnchor::Inline(span.start))
                        }
                        PlaceholderSize::Block(_) => {
                            let first = doc.cache.block_index_at(span.start);
                            whole
                                .iter()
                                .copied()
                                .skip_while(|&b| b < first)
                                .find(|&b| doc.cache.block_start(b) < span.end)
                                .map(PlaceholderAnchor::Block)
                        }
                    };
                    if let Some(anchor) = shown {
                        let shown = ShownPlaceholder {
                            anchor,
                            range: *span,
                            placeholder: placeholder.clone(),
                        };
                        match anchor {
                            PlaceholderAnchor::Inline(_) => inline.push(shown),
                            PlaceholderAnchor::Block(_) => bands.push(shown),
                        }
                        break;
                    }
                }
                i += 1;
            }
        }
        Hidden {
            spans,
            omitted,
            whole,
            inline,
            bands,
            stamp: None,
            shown: None,
            left: Vec::new(),
            ranges,
            len: doc.len(),
            since: None,
        }
    }

    fn resolve_after(before: &Hidden, doc: &Contents, ranges: Vec<HiddenRange>) -> Hidden {
        let ranges = in_order(doc, ranges);
        match before.edited_to(doc, &ranges) {
            Some(hidden) => Hidden { ranges, ..hidden },
            None => Hidden::resolve(doc, ranges),
        }
    }

    fn edited_to(&self, doc: &Contents, ranges: &[HiddenRange]) -> Option<Hidden> {
        let (mark, generation) = self.stamp?;
        let changes = doc.changes_since(mark)?;
        if changes.iter().any(|change| change.structure_changed) {
            return None;
        }
        let first = changes.iter().map(|change| change.blocks.start).min()?;
        let end = changes.iter().map(|change| change.blocks.end).max()?;
        if first >= end || end > doc.block_count() {
            return None;
        }
        let in_table = |block| doc.cache.block_parts(block).0.cell_table().is_some();
        if (first..end).any(in_table) {
            return None;
        }
        let marker = doc.cache.block_start(first);
        let (_, text_end) = doc.cache.text_bounds(end - 1);
        let shift = Shift {
            from: self.len,
            to: doc.len(),
        };
        let was_end = shift.back(text_end)?;
        let before = |ranges: &[HiddenRange]| ranges.partition_point(|h| h.range.start <= marker);
        let through =
            |ranges: &[HiddenRange], end| ranges.partition_point(|h| h.range.start <= end);
        let (was, now) = (&self.ranges, ranges);
        let (was_from, now_from) = (before(was), before(now));
        let (was_to, now_to) = (through(was, was_end), through(now, text_end));
        let kept = was[..was_from] == now[..now_from]
            && was[..was_from].iter().all(|h| h.range.end <= marker)
            && was[was_from..was_to].iter().all(|h| h.range.end <= was_end)
            && now[now_from..now_to]
                .iter()
                .all(|h| h.range.end <= text_end)
            && was.len() - was_to == now.len() - now_to
            && was[was_to..].iter().zip(&now[now_to..]).all(|(was, now)| {
                shift.range(was.range) == now.range
                    && was.kind == now.kind
                    && was.placeholder == now.placeholder
            });
        if !kept {
            return None;
        }
        let edited = Hidden::resolve(doc, now[now_from..now_to].to_vec());
        let spans = |was: &[Range], edited: Vec<Range>| {
            let from = was.partition_point(|span| span.start <= marker);
            let to = was.partition_point(|span| span.start <= was_end);
            let after = was[to..].iter().map(|span| shift.range(*span));
            let mut out = Vec::with_capacity(from + edited.len() + was.len() - to);
            out.extend_from_slice(&was[..from]);
            out.extend(edited);
            out.extend(after);
            out
        };
        let shown = |was: &[ShownPlaceholder], edited: Vec<ShownPlaceholder>| {
            let from = was.partition_point(|shown| shown.range.start <= marker);
            let to = was.partition_point(|shown| shown.range.start <= was_end);
            let after = was[to..].iter().map(|shown| shift.placeholder(shown));
            (was[..from].iter().cloned())
                .chain(edited)
                .chain(after)
                .collect()
        };
        let mut whole = self.whole.clone();
        let from = whole.partition_point(|&block| block < first);
        let to = whole.partition_point(|&block| block < end);
        whole.splice(from..to, edited.whole);
        Some(Hidden {
            spans: spans(&self.spans, edited.spans),
            omitted: spans(&self.omitted, edited.omitted),
            whole,
            inline: shown(&self.inline, edited.inline),
            bands: shown(&self.bands, edited.bands),
            stamp: None,
            shown: None,
            left: Vec::new(),
            ranges: Vec::new(),
            len: doc.len(),
            since: Some(Since {
                before: (mark, generation),
                blocks: first..end,
            }),
        })
    }

    pub(crate) fn edited_since(&self, before: &Hidden) -> Option<std::ops::Range<usize>> {
        let since = self.since.as_ref()?;
        (before.stamp == Some(since.before)).then(|| since.blocks.clone())
    }

    pub(crate) fn left(&self) -> &[usize] {
        &self.left
    }

    pub(crate) fn shown_spans(&self) -> Option<&[ShownSpan]> {
        self.shown.as_deref()
    }

    fn shown_place(&self, doc: &Contents, pos: usize) -> Option<usize> {
        let shown = self.shown.as_deref().filter(|shown| !shown.is_empty())?;
        let i = shown.partition_point(|span| span.end <= pos);
        if let Some(span) = shown.get(i)
            && let Some(spare) = span.spare()
            && spare.start <= pos
            && pos < spare.end
        {
            return Some(span.end);
        }
        let run = covering(&self.spans, pos)?;
        if run.start != pos
            || pos
                <= doc
                    .cache
                    .block_start(doc.cache.block_index_at(run.end.saturating_sub(1)))
        {
            return None;
        }
        shown
            .binary_search_by_key(&run.end, |span| span.start)
            .ok()
            .map(|i| shown[i].start)
    }

    /// Nothing is hidden.
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Every hidden position, overlapping and touching ranges merged:
    /// ascending and disjoint.
    pub fn spans(&self) -> &[Range] {
        &self.spans
    }

    /// The positions a copy leaves out ([`HiddenKind::Omitted`]), merged
    /// the same way.
    pub fn omitted(&self) -> &[Range] {
        &self.omitted
    }

    /// The blocks hidden whole, ascending.
    pub fn hidden_blocks(&self) -> &[usize] {
        &self.whole
    }

    /// Whether block `index` is hidden whole.
    pub fn hides_block(&self, index: usize) -> bool {
        self.whole.binary_search(&index).is_ok()
    }

    /// Whether the position `pos` (a character or a block marker) is
    /// hidden.
    pub fn hides(&self, pos: usize) -> bool {
        covering(&self.spans, pos).is_some()
    }

    /// Whether a copy leaves the character at `pos` out.
    pub fn omits(&self, pos: usize) -> bool {
        covering(&self.omitted, pos).is_some()
    }

    /// The hidden run holding `pos`, if one does.
    pub fn span_at(&self, pos: usize) -> Option<Range> {
        covering(&self.spans, pos).copied()
    }

    /// Whether any position of `range` is hidden.
    pub fn intersects(&self, range: Range) -> bool {
        let i = self.spans.partition_point(|span| span.end <= range.start);
        self.spans
            .get(i)
            .is_some_and(|span| span.start < range.end && !range.is_empty())
    }

    /// The placeholders shown: the inline ones by position, then the
    /// bands by block.
    pub fn placeholders(&self) -> impl Iterator<Item = &ShownPlaceholder> {
        self.inline.iter().chain(self.bands.iter())
    }

    /// The document state and hiding generation this was resolved for:
    /// `None` for one made by [`Hidden::resolve`] outside a [`Hiding`].
    pub fn stamp(&self) -> Option<(ChangeMark, u64)> {
        self.stamp
    }

    /// What hiding does to the block whose marker is at `start` and which
    /// holds `chars` characters of text, block `index` of the document
    /// this was resolved for.
    pub fn block_hiding(&self, index: usize, start: usize, chars: usize) -> BlockHiding {
        let mut out = BlockHiding::default();
        if self.spans.is_empty() {
            return out;
        }
        out.whole = self.hides_block(index);
        if out.whole {
            out.band = self
                .bands
                .iter()
                .find(|shown| shown.anchor == PlaceholderAnchor::Block(index))
                .map(|shown| shown.placeholder.clone());
        }
        let text = Range::new(start + 1, start + 1 + chars);
        let mut i = self.spans.partition_point(|span| span.end <= text.start);
        while let Some(span) = self.spans.get(i) {
            if span.start >= text.end {
                break;
            }
            if let Some(clipped) = span.intersection(text) {
                out.spans
                    .push(clipped.start - text.start..clipped.end - text.start);
            }
            i += 1;
        }
        let first = self
            .inline
            .partition_point(|shown| inline_at(shown) < text.start);
        for shown in &self.inline[first..] {
            let at = inline_at(shown);
            if at >= text.end {
                break;
            }
            out.inline
                .push((at - text.start, shown.placeholder.clone()));
        }
        out
    }

    pub(crate) fn block_hiding_in(&self, doc: &Contents, index: usize) -> BlockHiding {
        let (start, chars) = (doc.cache.block_start(index), doc.cache.block_parts(index).1);
        self.block_hiding(index, start, chars)
    }

    /// Whether a caret may stand at `pos` in `doc`: not in a block hidden
    /// whole, and not between two hidden characters of a block's text.
    pub fn caret_allowed(&self, doc: &Contents, pos: usize) -> bool {
        if self.spans.is_empty() {
            return true;
        }
        if self.shown_place(doc, pos).is_some() {
            return false;
        }
        let index = doc.cache.block_index_at(pos.saturating_sub(1));
        if self.hides_block(index) {
            return false;
        }
        let (text_start, text_end) = doc.cache.text_bounds(index);
        !(pos > text_start && pos < text_end && self.hides(pos - 1) && self.hides(pos))
    }

    /// The caret position nearest `pos` towards `forward` that
    /// [`Self::caret_allowed`] allows: `pos` itself when it is allowed;
    /// the edge of the hidden run it is inside; past the blocks hidden
    /// whole it is in. `None` when nothing that way is allowed.
    pub fn snap(&self, doc: &Contents, pos: usize, forward: bool) -> Option<usize> {
        if let Some(to) = self.shown_place(doc, pos) {
            return self.snap(doc, to, true);
        }
        let to = self.snap_hidden(doc, pos, forward)?;
        match self.shown_place(doc, to) {
            Some(shown) => self.snap(doc, shown, true),
            None => Some(to),
        }
    }

    fn snap_hidden(&self, doc: &Contents, pos: usize, forward: bool) -> Option<usize> {
        if self.caret_allowed(doc, pos) {
            return Some(pos);
        }
        let index = doc.cache.block_index_at(pos.saturating_sub(1));
        let (text_start, text_end) = doc.cache.text_bounds(index);
        if !self.hides_block(index) {
            let span = self.span_at(pos)?;
            return Some(if forward {
                span.end.min(text_end)
            } else {
                span.start.max(text_start)
            });
        }
        let count = doc.block_count();
        let mut block = index;
        loop {
            block = if forward {
                block.checked_add(1).filter(|&b| b < count)?
            } else {
                block.checked_sub(1)?
            };
            if self.hides_block(block) {
                continue;
            }
            let (start, end) = doc.cache.text_bounds(block);
            return Some(if forward { start } else { end });
        }
    }

    /// [`Self::snap`] towards `forward`, else the other way.
    pub fn nearest(&self, doc: &Contents, pos: usize, forward: bool) -> Option<usize> {
        self.snap(doc, pos, forward)
            .or_else(|| self.snap(doc, pos, !forward))
    }
}

fn in_order(doc: &Contents, mut ranges: Vec<HiddenRange>) -> Vec<HiddenRange> {
    let len = doc.len();
    ranges.retain_mut(|hidden| {
        let (a, b) = (hidden.range.start.min(len), hidden.range.end.min(len));
        hidden.range = Range::new(a, b);
        !hidden.range.is_empty()
    });
    ranges.sort_by_key(|hidden| hidden.range.start);
    ranges
}

struct Shift {
    from: usize,
    to: usize,
}

impl Shift {
    fn back(&self, pos: usize) -> Option<usize> {
        (pos + self.from).checked_sub(self.to)
    }

    fn range(&self, range: Range) -> Range {
        let at = |pos: usize| pos + self.to - self.from;
        Range::new(at(range.start), at(range.end))
    }

    fn placeholder(&self, shown: &ShownPlaceholder) -> ShownPlaceholder {
        ShownPlaceholder {
            anchor: match shown.anchor {
                PlaceholderAnchor::Inline(at) => {
                    PlaceholderAnchor::Inline(at + self.to - self.from)
                }
                block => block,
            },
            range: self.range(shown.range),
            placeholder: shown.placeholder.clone(),
        }
    }
}

fn shown_spans(
    doc: &Contents,
    ranges: &[HiddenRange],
    runs: &[(
        crate::engine::drawn::DrawnRun,
        Option<Rc<dyn crate::engine::drawn::DrawnText>>,
    )],
) -> Vec<ShownSpan> {
    let len = doc.len();
    let hidden = merged(
        ranges
            .iter()
            .map(|hidden| Range::new(hidden.range.start.min(len), hidden.range.end.min(len)))
            .filter(|range| !range.is_empty()),
    );
    let mut spans: Vec<ShownSpan> = runs
        .iter()
        .map(|(run, _)| run)
        .filter(|run| crate::engine::drawn::shown_fits(doc, &hidden, run))
        .map(|run| ShownSpan {
            start: run.pos,
            letters: run.len().min(run.replaces),
            end: run.pos + run.replaces,
        })
        .collect();
    spans.sort_by_key(|span| span.start);
    let mut out: Vec<ShownSpan> = Vec::with_capacity(spans.len());
    for span in spans {
        if out.last().is_none_or(|before| before.end <= span.start) {
            out.push(span);
        }
    }
    out
}

fn inline_at(shown: &ShownPlaceholder) -> usize {
    match shown.anchor {
        PlaceholderAnchor::Inline(at) => at,
        PlaceholderAnchor::Block(_) => shown.range.start,
    }
}

fn covering(ranges: &[Range], pos: usize) -> Option<&Range> {
    let i = ranges.partition_point(|range| range.end <= pos);
    ranges.get(i).filter(|range| range.start <= pos)
}

fn merged(ranges: impl Iterator<Item = Range>) -> Vec<Range> {
    let mut sorted: Vec<Range> = ranges.collect();
    sorted.sort_by_key(|range| range.start);
    let mut out: Vec<Range> = Vec::with_capacity(sorted.len());
    for range in sorted {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

fn inline_line(doc: &Contents, ranges: &[HiddenRange], span: Range) -> Option<usize> {
    let from = ranges.partition_point(|hidden| hidden.range.start < span.start);
    let placeholder = ranges[from..]
        .iter()
        .take_while(|hidden| hidden.range.start == span.start)
        .find_map(|hidden| hidden.placeholder.as_ref())?;
    if !matches!(placeholder.size, PlaceholderSize::Inline(_)) || doc.is_block(span.start) {
        return None;
    }
    let block = doc.cache.block_index_at(span.start);
    (doc.cache.block_start(block) + 1 == span.start
        && doc.cache.block_parts(block).0.cell_table().is_none())
    .then_some(block)
}

fn whole_blocks(doc: &Contents, spans: &[Range]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    let mut cells: BTreeSet<String> = BTreeSet::new();
    let count = doc.block_count();
    for span in spans {
        let mut index = doc.cache.block_index_at(span.start);
        while index < count {
            let start = doc.cache.block_start(index);
            if start >= span.end {
                break;
            }
            let (block, chars) = doc.cache.block_parts(index);
            let covered = if chars == 0 {
                span.contains(start)
            } else {
                span.start <= start + 1 && start + 1 + chars <= span.end
            };
            if covered && out.last() != Some(&index) {
                out.push(index);
                if let Some(table) = block.cell_table() {
                    cells.insert(table.to_owned());
                }
            }
            index += 1;
        }
    }
    if cells.is_empty() {
        return out;
    }
    let maps = doc.table_maps();
    let hidden_tables: BTreeSet<String> = cells
        .into_iter()
        .filter(|table| {
            maps.get(&crate::model::TableId::from_string(table.clone()))
                .is_some_and(|map| {
                    map.grid_cells()
                        .iter()
                        .flat_map(|cell| cell.blocks.iter())
                        .all(|block| out.binary_search(block).is_ok())
                })
        })
        .collect();
    out.retain(|&index| {
        let (block, _) = doc.cache.block_parts(index);
        block
            .cell_table()
            .is_none_or(|table| hidden_tables.contains(table))
    });
    out
}

#[derive(Debug)]
pub(crate) struct Providers<P: ?Sized> {
    list: RefCell<Vec<(String, Rc<P>)>>,
    generation: Cell<u64>,
}

impl<P: ?Sized> Default for Providers<P> {
    fn default() -> Providers<P> {
        Providers {
            list: RefCell::new(Vec::new()),
            generation: Cell::new(0),
        }
    }
}

impl<P: ?Sized> Providers<P> {
    pub(crate) fn list(&self) -> std::cell::Ref<'_, Vec<(String, Rc<P>)>> {
        self.list.borrow()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.list.borrow().is_empty()
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.list
            .borrow()
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub(crate) fn bump(&self) {
        self.generation.set(self.generation.get() + 1);
    }

    pub(crate) fn set(&self, name: String, provider: Rc<P>) -> Option<Rc<P>> {
        let mut list = self.list.borrow_mut();
        match list.iter_mut().find(|(n, _)| *n == name) {
            Some((_, slot)) => Some(std::mem::replace(slot, provider)),
            None => {
                list.push((name, provider));
                None
            }
        }
    }

    pub(crate) fn remove(&self, name: &str) -> Option<Rc<P>> {
        let mut list = self.list.borrow_mut();
        let at = list.iter().position(|(n, _)| n == name)?;
        Some(list.remove(at).1)
    }

    pub(crate) fn detached(&self) -> Providers<P> {
        Providers {
            list: RefCell::new(self.list.borrow().clone()),
            generation: Cell::new(self.generation.get()),
        }
    }
}

/// The application's hidden text for one editor: the providers, by name,
/// and what they answered for the document as it last stood. It carries
/// the application's drawn text too ([`crate::engine::drawn`]), which is
/// shared the same way.
#[derive(Debug)]
pub struct Hiding {
    providers: Providers<dyn HiddenText>,
    cache: RefCell<Option<(Rc<Hidden>, u64)>>,
    empty: Rc<Hidden>,
    drawing: crate::engine::drawn::Drawing,
}

impl Default for Hiding {
    fn default() -> Hiding {
        Hiding::new()
    }
}

impl Hiding {
    /// Nothing hidden.
    pub fn new() -> Hiding {
        Hiding {
            providers: Providers::default(),
            cache: RefCell::new(None),
            empty: Rc::new(Hidden::default()),
            drawing: crate::engine::drawn::Drawing::default(),
        }
    }

    /// What is hidden in `doc` as it stands: the providers' answers,
    /// resolved, asked again only when the document or the providers
    /// changed since the last call. With no provider this is the same
    /// empty set every time.
    pub fn resolve(&self, doc: &Contents) -> Rc<Hidden> {
        self.resolve_for(doc, None)
    }

    pub(crate) fn resolve_first(
        &self,
        doc: &Contents,
        first: &[std::ops::Range<usize>],
    ) -> Rc<Hidden> {
        self.resolve_for(doc, Some(first))
    }

    fn resolve_for(&self, doc: &Contents, first: Option<&[std::ops::Range<usize>]>) -> Rc<Hidden> {
        if self.providers.is_empty()
            && self
                .drawing
                .asked_for(doc, first)
                .is_none_or(|asked| !asked.shows)
        {
            return self.empty.clone();
        }
        let stamp = (doc.change_mark(), self.providers.generation());
        let drawn_at = self.drawing.asked_count();
        let unedited = |mark| doc.changes_since(mark).is_some_and(<[_]>::is_empty);
        if let Some((hidden, at)) = self.cache.borrow().as_ref()
            && hidden
                .stamp
                .is_some_and(|(mark, generation)| generation == stamp.1 && unedited(mark))
            && *at == drawn_at
            && covers(&hidden.left, first)
        {
            return hidden.clone();
        }
        let mut left = Vec::new();
        let mut ranges: Vec<HiddenRange> = Vec::new();
        for (_, provider) in self.providers.list().iter() {
            let (answer, later) = doc.asking_first(first, || provider.hidden(doc));
            ranges.extend(answer);
            left.extend(later);
        }
        let asked = self
            .drawing
            .asked_for(doc, first)
            .filter(|asked| asked.shows);
        if let Some(asked) = &asked {
            left.extend_from_slice(&asked.left);
        }
        left.sort_unstable();
        left.dedup();
        let shown = asked.map(|asked| shown_spans(doc, &ranges, &asked.runs));
        if let Some((hidden, at)) = self.cache.borrow_mut().as_mut()
            && hidden.stamp == Some(stamp)
            && hidden.shown == shown
            && hidden.left == left
        {
            *at = drawn_at;
            return hidden.clone();
        }
        if let Some(shown) = &shown {
            ranges.extend(
                shown
                    .iter()
                    .filter_map(ShownSpan::spare)
                    .map(HiddenRange::omitted),
            );
        }
        let before = self
            .cache
            .borrow()
            .as_ref()
            .map(|(before, _)| before.clone())
            .filter(|before| before.stamp.is_some_and(|(_, at)| at == stamp.1));
        let mut hidden = match before {
            Some(before) => Hidden::resolve_after(&before, doc, ranges),
            None => Hidden::resolve(doc, ranges),
        };
        hidden.stamp = Some(stamp);
        hidden.shown = shown;
        hidden.left = left;
        let hidden = Rc::new(hidden);
        *self.cache.borrow_mut() = Some((hidden.clone(), drawn_at));
        hidden
    }

    /// A counter that moves every time a provider is added or removed or
    /// [`crate::document::Edit::redraw`] runs: a change to
    /// what is hidden that is not a change to the document.
    pub fn generation(&self) -> u64 {
        self.providers.generation()
    }

    /// Whether any provider is installed.
    pub fn is_active(&self) -> bool {
        !self.providers.is_empty()
    }

    /// The names of the providers, in the order they were added.
    pub fn names(&self) -> Vec<String> {
        self.providers.names()
    }

    pub(crate) fn set(
        &self,
        name: String,
        provider: Rc<dyn HiddenText>,
    ) -> Option<Rc<dyn HiddenText>> {
        let previous = self.providers.set(name, provider);
        self.changed();
        previous
    }

    pub(crate) fn remove(&self, name: &str) -> Option<Rc<dyn HiddenText>> {
        let previous = self.providers.remove(name)?;
        self.changed();
        Some(previous)
    }

    pub(crate) fn changed(&self) {
        self.providers.bump();
        *self.cache.borrow_mut() = None;
    }

    pub(crate) fn detached(&self) -> Hiding {
        Hiding {
            providers: self.providers.detached(),
            cache: self.cache.clone(),
            empty: self.empty.clone(),
            drawing: self.drawing.detached(),
        }
    }

    /// What is drawn in `doc` as it stands ([`crate::engine::drawn::Drawn`]):
    /// the drawn-text providers' answers, resolved against what is hidden,
    /// asked again only when the document, what is hidden or the providers
    /// changed since the last call.
    pub fn drawn(&self, doc: &Contents) -> Rc<crate::engine::drawn::Drawn> {
        self.drawn_for(doc, None)
    }

    pub(crate) fn drawn_first(
        &self,
        doc: &Contents,
        first: &[std::ops::Range<usize>],
    ) -> Rc<crate::engine::drawn::Drawn> {
        self.drawn_for(doc, Some(first))
    }

    fn drawn_for(
        &self,
        doc: &Contents,
        first: Option<&[std::ops::Range<usize>]>,
    ) -> Rc<crate::engine::drawn::Drawn> {
        if !self.drawing.is_active() && !self.is_active() {
            return self.drawing.resolve_for(doc, &self.empty, 0, first);
        }
        let hidden = self.resolve_for(doc, first);
        self.drawing
            .resolve_for(doc, &hidden, self.providers.generation(), first)
    }

    /// A counter that moves every time a drawn-text provider is added or
    /// removed, [`crate::document::Edit::redraw`] runs or the preview changes
    /// ([`crate::document::Edit::preview`]).
    pub fn drawn_generation(&self) -> u64 {
        self.drawing.generation()
    }

    /// Whether any drawn-text provider is installed or a preview set.
    pub fn draws(&self) -> bool {
        self.drawing.is_active()
    }

    pub(crate) fn set_drawn_preview(
        &self,
        doc: &Contents,
        preview: Option<crate::engine::drawn::DrawnPreview>,
    ) {
        self.drawing.set_preview(doc, preview);
    }

    /// The names of the drawn-text providers, in the order they were added.
    pub fn drawn_names(&self) -> Vec<String> {
        self.drawing.names()
    }

    pub(crate) fn set_drawn(
        &self,
        name: String,
        provider: Rc<dyn crate::engine::drawn::DrawnText>,
    ) -> Option<Rc<dyn crate::engine::drawn::DrawnText>> {
        self.drawing.set(name, provider)
    }

    pub(crate) fn remove_drawn(
        &self,
        name: &str,
    ) -> Option<Rc<dyn crate::engine::drawn::DrawnText>> {
        self.drawing.remove(name)
    }

    pub(crate) fn redrawn(&self) {
        self.drawing.changed();
    }
}

pub(crate) fn covers(left: &[usize], first: Option<&[std::ops::Range<usize>]>) -> bool {
    match first {
        None => left.is_empty(),
        Some(first) => !left
            .iter()
            .any(|block| first.iter().any(|blocks| blocks.contains(block))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BlockType;

    fn three() -> Contents {
        let mut doc = crate::model::testing::fresh();
        doc.insert(1, "ab").unwrap();
        doc.split_block(3, BlockType::Paragraph).unwrap();
        doc.split_block(4, BlockType::Paragraph).unwrap();
        doc.insert(5, "cd").unwrap();
        doc
    }

    #[test]
    fn overlapping_and_touching_ranges_hide_as_one_run() {
        let doc = three();
        let hidden = Hidden::resolve(
            &doc,
            vec![
                HiddenRange::folded(Range::new(2, 3)),
                HiddenRange::omitted(Range::new(1, 2)),
                HiddenRange::folded(Range::new(9, 40)),
                HiddenRange::folded(Range::new(6, 6)),
            ],
        );
        assert_eq!(hidden.spans(), &[Range::new(1, 3)]);
        assert_eq!(hidden.omitted(), &[Range::new(1, 2)]);
        assert!(hidden.omits(1) && !hidden.omits(2));
    }

    #[test]
    fn a_block_is_hidden_whole_by_its_text_or_an_empty_one_by_its_marker() {
        let doc = three();
        let hidden = Hidden::resolve(&doc, vec![HiddenRange::folded(Range::new(1, 3))]);
        assert_eq!(hidden.hidden_blocks(), &[0]);
        let hidden = Hidden::resolve(&doc, vec![HiddenRange::folded(Range::new(3, 6))]);
        assert_eq!(hidden.hidden_blocks(), &[1]);
        assert_eq!(
            hidden.block_hiding(2, 4, 2).spans,
            vec![0..1],
            "the boundary stays; the text before it hides inline"
        );
    }

    #[test]
    fn the_caret_stands_only_at_the_edges_of_a_run() {
        let doc = three();
        let hidden = Hidden::resolve(&doc, vec![HiddenRange::omitted(Range::new(5, 7))]);
        assert!(hidden.hides_block(2));
        assert!(!hidden.caret_allowed(&doc, 5));
        assert_eq!(hidden.snap(&doc, 6, true), None, "nothing visible after");
        assert_eq!(
            hidden.snap(&doc, 6, false),
            Some(4),
            "the empty block's end"
        );

        let hidden = Hidden::resolve(&doc, vec![HiddenRange::omitted(Range::new(1, 2))]);
        assert!(hidden.caret_allowed(&doc, 1) && hidden.caret_allowed(&doc, 2));
        let hidden = Hidden::resolve(&doc, vec![HiddenRange::omitted(Range::new(5, 7))]);
        assert_eq!(hidden.nearest(&doc, 7, true), Some(4));
    }

    #[test]
    fn a_placeholder_is_shown_where_its_place_exists() {
        let doc = three();
        let inline = Placeholder::inline(10.0, "x");
        let band = Placeholder::block(30.0, "y");
        let shown = |ranges: Vec<HiddenRange>| -> Vec<PlaceholderAnchor> {
            Hidden::resolve(&doc, ranges)
                .placeholders()
                .map(|p| p.anchor)
                .collect()
        };
        let at = |range: (usize, usize), placeholder: &Placeholder| {
            HiddenRange::folded(Range::new(range.0, range.1)).with_placeholder(placeholder.clone())
        };
        assert_eq!(
            shown(vec![at((2, 3), &inline)]),
            vec![PlaceholderAnchor::Inline(2)]
        );
        assert_eq!(
            shown(vec![at((3, 4), &band)]),
            vec![PlaceholderAnchor::Block(1)]
        );
        assert!(shown(vec![at((4, 5), &inline)]).is_empty());
        assert!(shown(vec![at((5, 6), &band)]).is_empty());
        assert_eq!(
            shown(vec![at((2, 3), &inline), at((3, 4), &band)]),
            vec![PlaceholderAnchor::Inline(2)]
        );
        let hidden = Hidden::resolve(&doc, vec![at((2, 3), &inline)]);
        assert_eq!(hidden.block_hiding(0, 0, 2).inline, vec![(1, inline)]);
        let hidden = Hidden::resolve(&doc, vec![at((3, 4), &band)]);
        assert_eq!(hidden.block_hiding(1, 3, 0).band, Some(band));
    }

    #[test]
    fn a_block_all_hidden_keeps_its_line_for_an_inline_placeholder_at_its_start() {
        let doc = three();
        let inline = Placeholder::inline(10.0, "x");
        let at = |range: (usize, usize), placeholder: Option<&Placeholder>| {
            let hidden = HiddenRange::omitted(Range::new(range.0, range.1));
            match placeholder {
                Some(p) => hidden.with_placeholder(p.clone()),
                None => hidden,
            }
        };
        let hidden = Hidden::resolve(&doc, vec![at((5, 7), Some(&inline))]);
        assert!(hidden.hidden_blocks().is_empty());
        assert_eq!(
            hidden.placeholders().map(|p| p.anchor).collect::<Vec<_>>(),
            vec![PlaceholderAnchor::Inline(5)]
        );
        assert_eq!(
            hidden.block_hiding(2, 4, 2).inline,
            vec![(0, inline.clone())]
        );
        assert!(hidden.caret_allowed(&doc, 5) && hidden.caret_allowed(&doc, 7));
        assert!(!hidden.caret_allowed(&doc, 6));
        let hidden = Hidden::resolve(&doc, vec![at((5, 7), None)]);
        assert_eq!(hidden.hidden_blocks(), &[2]);
        let hidden = Hidden::resolve(&doc, vec![at((4, 7), Some(&inline))]);
        assert_eq!(hidden.hidden_blocks(), &[2]);
        assert_eq!(hidden.placeholders().count(), 0);
        let hidden = Hidden::resolve(&doc, vec![at((1, 5), Some(&inline))]);
        assert_eq!(hidden.hidden_blocks(), &[1]);
    }

    #[test]
    fn typing_and_asking_with_hide_marks_re_read_the_runs_of_their_block_alone() {
        use crate::engine::{Command, Editor, Selection, SurfaceConfig};
        let mut doc = crate::model::testing::fresh();
        let bold = Mark::flag(crate::model::builtin::BOLD);
        for k in 0..20 {
            if k > 0 {
                doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
            }
            let start = doc.len();
            doc.insert(start, "alpha beta gamma").unwrap();
            doc.set_mark(start + 6..start + 10, &bold, true).unwrap();
        }
        let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text());
        ed.set_hidden_text(
            "bold",
            Rc::new(HideMarks::new(HiddenKind::Omitted, move |marks| {
                marks.contains(&Mark::flag(crate::model::builtin::BOLD))
            })),
        );
        let _ = ed.hidden();

        let at = ed.document().block(10).unwrap().range.start + 2;
        ed.set_selection(Selection::caret(at)).unwrap();
        let runs = ed.document().block_runs(10).unwrap().len();
        let read = |ed: &mut Editor, act: &dyn Fn(&mut Editor)| {
            MARKS_RUNS_READ.with(|n| n.set(0));
            act(ed);
            let _ = ed.hidden();
            MARKS_RUNS_READ.with(|n| n.get())
        };
        let type_a_letter = |ed: &mut Editor| {
            ed.execute(Command::InsertText("x".into())).unwrap();
        };
        assert_eq!(read(&mut ed, &type_a_letter), runs);
        let asked = read(&mut ed, &|ed| {
            for _ in 0..3 {
                assert!(ed.can(&Command::SplitBlock));
                assert!(ed.can(&Command::InsertText("y".into())));
            }
        });
        assert!(asked <= 6 * 2 * runs, "six dry runs read {asked} runs");
        assert_eq!(read(&mut ed, &type_a_letter), runs, "after the dry runs");
    }

    #[test]
    fn the_visible_text_maps_back_to_the_side_a_caret_came_from() {
        let hiding = BlockHiding {
            spans: std::iter::once(2..4).collect(),
            ..BlockHiding::default()
        };
        let visible = hiding.visible("abXXcd", true);
        assert_eq!(visible.text, "abcd");
        assert_eq!(visible.visible_offset(2), 2);
        assert_eq!(visible.visible_offset(4), 2);
        assert_eq!(visible.after_unit(2), Some(2));
        assert_eq!(visible.before_unit(2), Some(4));
    }
}
