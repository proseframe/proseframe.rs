use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::view::layout::{BlockLayout, DocumentLayout, Place, Rect, RunDecoration};

use super::moment::Drawn;
use super::motion::{
    After, BlockMotion, BlockRole, Build, GapMotion, GapShot, Inks, Offset, PieceKind, Reflow,
    RowGlyph, SAME_MOVE, Side, Snapshot, glyphs_of, keys, source, without_inline,
};

/// Which document positions of the page before an edit are which of the
/// page after ([`Reflow::edit`]), as the motion matched them: what an
/// extension maps a position of its own with (a mark it keeps, an anchor)
/// to follow text the edit moved, across a paragraph split or join too.
///
/// A position is a character's (or a block marker's). Text the edit took
/// out maps to nothing, and so does text of a block the motion never laid
/// out (it was far from the viewport on both pages): the motion matches
/// only the text it draws and the blocks the edit did not touch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditMap {
    segments: Vec<Segment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Segment {
    old: usize,
    new: usize,
    len: usize,
}

impl EditMap {
    /// Where the character (or marker) at `old` on the page before is on
    /// the page after; `None` when the edit took it out or the motion did
    /// not match it.
    pub fn map(&self, old: usize) -> Option<usize> {
        let at = self.segments.partition_point(|s| s.old + s.len <= old);
        let s = self.segments.get(at)?;
        (old >= s.old).then(|| s.new + (old - s.old))
    }

    /// Where the character (or marker) at `new` on the page after was on
    /// the page before; `None` when the edit put it in or the motion did
    /// not match it.
    pub fn map_back(&self, new: usize) -> Option<usize> {
        let at = self.segments.partition_point(|s| s.new + s.len <= new);
        let s = self.segments.get(at)?;
        (new >= s.new).then(|| s.old + (new - s.new))
    }

    /// The parts of `old` (positions of the page before) the edit kept, as
    /// ranges of the page after, in order: one for a range the edit did
    /// not touch, several for one it cut or split across blocks, none for
    /// one it took out.
    pub fn map_range(&self, old: Range<usize>) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = Vec::new();
        let first = self
            .segments
            .partition_point(|s| s.old + s.len <= old.start);
        for s in &self.segments[first..] {
            if s.old >= old.end {
                break;
            }
            let lo = old.start.max(s.old);
            let hi = old.end.min(s.old + s.len);
            if lo >= hi {
                continue;
            }
            let range = s.new + (lo - s.old)..s.new + (hi - s.old);
            match out.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => out.push(range),
            }
        }
        out
    }

    /// Every kept stretch, `(old, new, len)`, in order.
    pub fn segments(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        self.segments.iter().map(|s| (s.old, s.new, s.len))
    }

    fn finish(mut segments: Vec<Segment>) -> EditMap {
        segments.retain(|s| s.len > 0);
        segments.sort_by_key(|s| s.old);
        let mut out: Vec<Segment> = Vec::with_capacity(segments.len());
        for s in segments {
            match out.last_mut() {
                Some(last) if last.old + last.len == s.old && last.new + last.len == s.new => {
                    last.len += s.len;
                }
                Some(last) if s.old < last.old + last.len || s.new < last.new + last.len => {}
                _ => out.push(s),
            }
        }
        EditMap { segments: out }
    }
}

const MARKER: u32 = 1 << 31;

#[derive(Clone, Copy, Debug)]
struct Token {
    block: usize,
    byte: usize,
    char_at: usize,
    bytes: usize,
    chars: usize,
    marker: bool,
}

#[derive(Default)]
struct Tokens {
    ids: Vec<u32>,
    at: Vec<Token>,
}

struct Interner<'t> {
    words: HashMap<&'t str, u32>,
    next_opaque: u32,
}

impl<'t> Interner<'t> {
    fn new() -> Interner<'t> {
        Interner {
            words: HashMap::new(),
            next_opaque: u32::MAX,
        }
    }

    fn word(&mut self, word: &'t str) -> u32 {
        let next = self.words.len() as u32 + 1;
        *self.words.entry(word).or_insert(next)
    }

    fn whole(&mut self, text: &'t str) -> u32 {
        self.word(text)
    }

    fn opaque(&mut self) -> u32 {
        self.next_opaque -= 1;
        self.next_opaque
    }
}

impl Tokens {
    fn marker_before<'t>(&mut self, block: usize, text: &'t str, interner: &mut Interner<'t>) {
        let first = text
            .split(char::is_whitespace)
            .next()
            .filter(|w| !w.is_empty())
            .map_or(0, |w| interner.word(w));
        self.marker_with(block, MARKER | first);
    }

    fn opaque_marker(&mut self, block: usize, interner: &mut Interner<'_>) {
        self.marker_with(block, interner.opaque());
    }

    fn marker_with(&mut self, block: usize, id: u32) {
        self.ids.push(id);
        self.at.push(Token {
            block,
            byte: 0,
            char_at: 0,
            bytes: 0,
            chars: 0,
            marker: true,
        });
    }

    fn opaque(&mut self, block: usize, interner: &mut Interner<'_>) {
        self.ids.push(interner.opaque());
        self.at.push(Token {
            block,
            byte: 0,
            char_at: 0,
            bytes: 0,
            chars: 0,
            marker: false,
        });
    }

    fn text<'t>(&mut self, block: usize, text: &'t str, interner: &mut Interner<'t>) {
        let mut chars = text.char_indices().peekable();
        let mut char_at = 0;
        while let Some((byte, c)) = chars.next() {
            let start_char = char_at;
            char_at += 1;
            let mut end = byte + c.len_utf8();
            if !c.is_whitespace() {
                let word_char = c.is_alphanumeric();
                while let Some(&(b, next)) = chars.peek() {
                    if next.is_whitespace() || next.is_alphanumeric() != word_char {
                        break;
                    }
                    end = b + next.len_utf8();
                    char_at += 1;
                    chars.next();
                }
            }
            self.ids.push(interner.word(&text[byte..end]));
            self.at.push(Token {
                block,
                byte,
                char_at: start_char,
                bytes: end - byte,
                chars: char_at - start_char,
                marker: false,
            });
        }
    }
}

const MAX_DIFFERENCES: usize = 1024;

const MAX_COMPARED: usize = 200_000;

fn matches(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (am, bm) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);
    let mut out: Vec<(usize, usize)> = (0..prefix).map(|i| (i, i)).collect();
    if am.len() + bm.len() <= MAX_COMPARED
        && let Some(middle) = myers(am, bm, MAX_DIFFERENCES)
    {
        out.extend(middle.into_iter().map(|(i, j)| (i + prefix, j + prefix)));
    }
    let (a_end, b_end) = (a.len() - suffix, b.len() - suffix);
    out.extend((0..suffix).map(|i| (a_end + i, b_end + i)));
    out
}

#[expect(
    clippy::cast_sign_loss,
    reason = "every index is a diagonal plus its offset, or a place on a page: never negative"
)]
fn myers(a: &[u32], b: &[u32], max_d: usize) -> Option<Vec<(usize, usize)>> {
    if a.is_empty() || b.is_empty() {
        return Some(Vec::new());
    }
    let (n, m) = (a.len() as isize, b.len() as isize);
    let limit = (a.len() + b.len()).min(max_d) as isize;
    let offset = limit + 1;
    let mut v = vec![0isize; (2 * limit + 3) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=limit {
        let mut done = false;
        let mut k = -d;
        while k <= d {
            let i = (k + offset) as usize;
            let down = k == -d || (k != d && v[i - 1] < v[i + 1]);
            let mut x = if down { v[i + 1] } else { v[i - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= n && y >= m {
                done = true;
                break;
            }
            k += 2;
        }
        trace.push(v[(offset - d) as usize..=(offset + d) as usize].to_vec());
        if done {
            return Some(backtrack(&trace, n, m));
        }
    }
    None
}

#[expect(
    clippy::cast_sign_loss,
    reason = "every index is a diagonal plus its offset, or a place on a page: never negative"
)]
fn backtrack(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..trace.len()).rev() {
        if d == 0 {
            while x > 0 && y > 0 {
                x -= 1;
                y -= 1;
                pairs.push((x as usize, y as usize));
            }
            break;
        }
        let k = x - y;
        let d = d as isize;
        let prev = &trace[(d - 1) as usize];
        let at = |k: isize| prev[(k + d - 1) as usize];
        let down = k == -d || (k != d && at(k - 1) < at(k + 1));
        let prev_k = if down { k + 1 } else { k - 1 };
        let prev_x = at(prev_k);
        let prev_y = prev_x - prev_k;
        let (sx, sy) = if down {
            (prev_x, prev_y + 1)
        } else {
            (prev_x + 1, prev_y)
        };
        while x > sx && y > sy {
            x -= 1;
            y -= 1;
            pairs.push((x as usize, y as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    pairs.reverse();
    pairs
}

const SAME_BLOCK_ROW: u64 = 1 << 32;

const MAX_ROW_CELLS: usize = 1 << 22;

fn pair_rows(old: usize, new: usize, worth: &dyn Fn(usize, usize) -> u64) -> Vec<Option<usize>> {
    let mut pairs = vec![None; old];
    if old == 0 || new == 0 || (old + 1) * (new + 1) > MAX_ROW_CELLS {
        return pairs;
    }
    let w = new + 1;
    let mut best = vec![0u64; (old + 1) * w];
    for a in 1..=old {
        for b in 1..=new {
            let skip = best[(a - 1) * w + b].max(best[a * w + b - 1]);
            let gain = worth(a - 1, b - 1);
            best[a * w + b] = if gain > 0 {
                skip.max(best[(a - 1) * w + b - 1] + gain)
            } else {
                skip
            };
        }
    }
    let (mut a, mut b) = (old, new);
    while a > 0 && b > 0 {
        let gain = worth(a - 1, b - 1);
        if gain > 0 && best[a * w + b] == best[(a - 1) * w + b - 1] + gain {
            pairs[a - 1] = Some(b - 1);
            a -= 1;
            b -= 1;
        } else if best[a * w + b] == best[(a - 1) * w + b] {
            a -= 1;
        } else {
            b -= 1;
        }
    }
    pairs
}

pub(super) fn gap_motions(
    before: &[GapShot],
    k: f32,
    after: &[(usize, Rect, Option<usize>, Option<usize>)],
    map: impl Fn(usize) -> Option<usize>,
) -> Vec<GapMotion> {
    let mut used = vec![false; after.len()];
    let mut out = Vec::with_capacity(before.len().max(after.len()));
    let mut by_below: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut by_above_at_end: HashMap<usize, Vec<usize>> = HashMap::new();
    for (n, &(_, _, above, below)) in after.iter().enumerate().rev() {
        match (below, above) {
            (Some(below), _) => by_below.entry(below).or_default().push(n),
            (None, Some(above)) => by_above_at_end.entry(above).or_default().push(n),
            (None, None) => {}
        }
    }
    for shot in before {
        let rect = Rect::new(
            shot.frame.x,
            shot.frame.y + k,
            shot.frame.width,
            shot.frame.height,
        );
        let below = shot.below.and_then(&map);
        let above = shot.above.and_then(&map);
        let candidates = match (shot.below, below, above) {
            (Some(_), Some(below), _) => by_below.get_mut(&below),
            (None, _, Some(above)) => by_above_at_end.get_mut(&above),
            _ => None,
        };
        let found = candidates.and_then(|c| {
            while let Some(&n) = c.last() {
                if !used[n] {
                    return c.pop();
                }
                c.pop();
            }
            None
        });
        match found {
            Some(n) => {
                used[n] = true;
                let (gap, frame, a_above, a_below) = after[n];
                out.push(GapMotion {
                    before: Some((shot.gap, rect)),
                    after: Some((gap, frame)),
                    rides: a_below.or(a_above),
                    on_top: a_below.is_some(),
                });
            }
            None => out.push(GapMotion {
                before: Some((shot.gap, rect)),
                after: None,
                rides: below.or(above),
                on_top: below.is_some(),
            }),
        }
    }
    for (n, &(gap, frame, above, below)) in after.iter().enumerate() {
        if !used[n] {
            out.push(GapMotion {
                before: None,
                after: Some((gap, frame)),
                rides: below.or(above),
                on_top: below.is_some(),
            });
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
struct Row {
    block: usize,
    row: usize,
    top: f32,
}

#[derive(Clone, Copy, Debug)]
struct StretchGlyph {
    block: usize,
    row: usize,
    glyph: RowGlyph,
    key: (usize, u32),
}

#[derive(Default)]
struct Stretch {
    old_identity: HashMap<usize, usize>,
    new_identity: HashMap<usize, usize>,
    old_glyphs: Vec<StretchGlyph>,
    new_glyphs: Vec<StretchGlyph>,
    old_rows: Vec<Row>,
    new_rows: Vec<Row>,
    old_of: Vec<Option<usize>>,
    kept: Vec<bool>,
    pair_old: Vec<Option<usize>>,
    pair_new: Vec<Option<usize>>,
    image: HashMap<usize, usize>,
    receives: HashSet<usize>,
    segments: Vec<Segment>,
    old_blocks: HashMap<usize, (Rc<BlockLayout>, (f32, f32))>,
    whole: HashSet<usize>,
}

type InPlay = (Place, Rc<BlockLayout>);

#[derive(Clone, Debug)]
struct Plan {
    index: usize,
    index_before: Option<usize>,
    role: BlockRole,
    layout: Rc<BlockLayout>,
    before: Option<Rc<BlockLayout>>,
    from: (f32, f32),
    to: (f32, f32),
    heights: (f32, f32),
    glyphs: GlyphLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GlyphLevel {
    No,
    Stretch,
    Same,
    Fold,
}

fn looks_same(a: &BlockLayout, b: &BlockLayout) -> bool {
    a.text == b.text
        && a.block == b.block
        && a.runs == b.runs
        && a.style == b.style
        && a.decorations == b.decorations
        && a.background == b.background
        && a.hiding == b.hiding
        && a.renderer.is_none()
        && b.renderer.is_none()
        && a.atoms.is_empty()
        && b.atoms.is_empty()
        && a.marker.as_ref().map(|m| &m.text) == b.marker.as_ref().map(|m| &m.text)
        && a.rows() == b.rows()
        && (a.height - b.height).abs() < 0.01
        && (a.text_x - b.text_x).abs() < 0.01
        && (a.text_y - b.text_y).abs() < 0.01
        && (a.width - b.width).abs() < 0.01
}

fn same_glyph(a: &RowGlyph, b: &RowGlyph) -> bool {
    a.glyph == b.glyph
        && a.font == b.font
        && (a.font_size - b.font_size).abs() < 0.01
        && a.is_emoji == b.is_emoji
        && a.atom.is_some() == b.atom.is_some()
        && (a.atom.is_none() || (a.advance - b.advance).abs() < 0.5)
        && a.placeholder == b.placeholder
}

impl Reflow {
    pub(super) fn from_edit(
        before: &Snapshot,
        before_scroll: f32,
        layout: &mut DocumentLayout,
        after: After<'_>,
    ) -> Option<Reflow> {
        let old_count = before.places.len();
        if [
            before.keys.len(),
            before.layouts.len(),
            before.whole.len(),
            before.heights.len(),
            before.starts.len(),
            before.chars.len(),
        ]
        .iter()
        .any(|&n| n != old_count)
        {
            return None;
        }
        let count = layout.block_count();
        let k = after.scroll - before_scroll;
        let band = after.band;
        let typography = layout.typography().clone();
        let hidden = layout.hidden().clone();
        let drawn = after.interrupted.map(|moment| Drawn::of(moment, k));

        let new_keys: Vec<u64> = (0..count).map(|j| layout.block_key(j)).collect();
        let gone_after: Vec<bool> = (0..count)
            .map(|j| hidden.hides_block(j) || layout.is_collapsed(j))
            .collect();
        let new_play: BTreeMap<usize, InPlay> = layout
            .laid_out_places_in(band.0..band.1)
            .into_iter()
            .map(|(j, place, block)| (j, (place, block)))
            .collect();
        let old_origin = |i: usize| (before.places[i].x, before.places[i].y + k);
        let shows = |i: usize| !before.whole[i] && before.layouts[i].is_some();
        let mut old_play: BTreeSet<usize> = (0..old_count)
            .filter(|&i| {
                let top = before.places[i].y + k;
                shows(i) && top < band.1 && top + before.heights[i] > band.0
            })
            .collect();
        if let Some(drawn) = &drawn {
            old_play.extend(drawn.block_indices().filter(|&i| i < old_count && shows(i)));
        }

        let key_to_new: HashMap<u64, usize> = new_keys
            .iter()
            .enumerate()
            .map(|(j, key)| (*key, j))
            .collect();
        let rewritten: HashSet<u64> = before.rewritten.iter().copied().collect();
        let mut anchors: Vec<(usize, usize)> = Vec::new();
        for (i, key) in before.keys.iter().enumerate() {
            if rewritten.contains(key) {
                continue;
            }
            let Some(&j) = key_to_new.get(key) else {
                continue;
            };
            if anchors.last().is_some_and(|&(_, last)| j <= last) {
                continue;
            }
            anchors.push((i, j));
        }

        let mut stretches: Vec<Stretch> = Vec::new();
        let mut segments: Vec<Segment> = Vec::new();
        let (mut pi, mut pj) = (0, 0);
        for &(i, j) in anchors.iter().chain(std::iter::once(&(old_count, count))) {
            if i > pi || j > pj {
                let old_span = match (
                    old_play.range(pi..i).next(),
                    old_play.range(pi..i).next_back(),
                ) {
                    (Some(&lo), Some(&hi)) => lo..hi + 1,
                    _ => pi..pi,
                };
                let new_span = match (
                    new_play.range(pj..j).next(),
                    new_play.range(pj..j).next_back(),
                ) {
                    (Some((&lo, _)), Some((&hi, _))) => lo..hi + 1,
                    _ => pj..pj,
                };
                stretches.push(match_stretch(
                    before, k, old_span, new_span, &old_play, &new_play, layout,
                ));
            }
            if i < old_count && j < count {
                segments.push(Segment {
                    old: before.starts[i],
                    new: layout.block_start(j),
                    len: 1 + before.chars[i].min(layout.block_chars(j)),
                });
            }
            pi = i + 1;
            pj = j + 1;
        }
        for stretch in &mut stretches {
            segments.append(&mut stretch.segments);
        }
        let identity_old: HashMap<usize, usize> = anchors
            .iter()
            .copied()
            .chain(
                stretches
                    .iter()
                    .flat_map(|s| s.old_identity.iter().map(|(&i, &j)| (i, j))),
            )
            .collect();
        let identity_new: HashMap<usize, usize> =
            identity_old.iter().map(|(&i, &j)| (j, i)).collect();
        let anchor_set: HashSet<usize> = anchors.iter().map(|&(_, j)| j).collect();

        let mut plans: Vec<(f64, Plan)> = Vec::new();
        let mut synthetic = count;
        let mut new_stretch: HashMap<usize, usize> = HashMap::new();
        let mut old_stretch: HashMap<usize, usize> = HashMap::new();
        for (s, stretch) in stretches.iter().enumerate() {
            for g in &stretch.new_glyphs {
                new_stretch.insert(g.block, s);
            }
            for r in &stretch.new_rows {
                new_stretch.insert(r.block, s);
            }
            for r in &stretch.old_rows {
                old_stretch.insert(r.block, s);
            }
        }
        let mut inherited: HashMap<usize, usize> = HashMap::new();
        let mut inheritor: HashMap<usize, usize> = HashMap::new();
        for stretch in &stretches {
            let mut seen: HashSet<usize> = HashSet::new();
            for (b, row) in stretch.new_rows.iter().enumerate() {
                if !seen.insert(row.block) {
                    continue;
                }
                let Some(a) = stretch.pair_new[b] else {
                    continue;
                };
                let i = stretch.old_rows[a].block;
                if !identity_old.contains_key(&i) && !inheritor.contains_key(&i) {
                    inherited.insert(row.block, i);
                    inheritor.insert(i, row.block);
                }
            }
        }
        let inherits = |j: usize| inherited.get(&j).copied();
        let rewritten_at: HashMap<u64, usize> = before
            .keys
            .iter()
            .enumerate()
            .filter(|(_, key)| rewritten.contains(key))
            .map(|(i, key)| (*key, i))
            .collect();
        let same_letters: HashMap<usize, usize> = new_play
            .keys()
            .filter(|j| !identity_new.contains_key(j))
            .filter_map(|&j| {
                let &i = rewritten_at.get(&new_keys[j])?;
                let was = before.letters.get(i).copied().flatten()?;
                (layout.block_letters(j) == Some(was)).then_some((j, i))
            })
            .collect();
        for (&j, &i) in &same_letters {
            segments.push(Segment {
                old: before.starts[i],
                new: layout.block_start(j),
                len: 1 + before.chars[i].min(layout.block_chars(j)),
            });
        }
        let kept = |j: usize, i: usize, la: &Rc<BlockLayout>, to: (f32, f32), pieces: bool| {
            let lb = before.layouts[i].clone();
            if before.whole[i] {
                return Plan {
                    index: j,
                    index_before: Some(i),
                    role: BlockRole::FadesIn,
                    layout: la.clone(),
                    before: None,
                    from: (f32::NAN, f32::NAN),
                    to,
                    heights: (0.0, la.height),
                    glyphs: GlyphLevel::Fold,
                };
            }
            let glyph_level = pieces
                && la.renderer.is_none()
                && lb.as_ref().is_some_and(|lb| {
                    (!Rc::ptr_eq(lb, la) && lb.hiding != la.hiding)
                        || drawn.as_ref().is_some_and(|d| d.glyph_level(i))
                });
            Plan {
                index: j,
                index_before: Some(i),
                role: if glyph_level {
                    BlockRole::Pieces
                } else {
                    BlockRole::Moves
                },
                layout: la.clone(),
                before: lb,
                from: (to.0, before.places[i].y + k),
                to,
                heights: (before.heights[i], la.height),
                glyphs: if glyph_level {
                    GlyphLevel::Same
                } else {
                    GlyphLevel::No
                },
            }
        };

        for (&j, (place, la)) in &new_play {
            let to = (place.x, place.y);
            let ident = identity_new.get(&j).copied();
            let in_stretch = !anchor_set.contains(&j);
            let receives = new_stretch
                .get(&j)
                .is_some_and(|&s| stretches[s].receives.contains(&j));
            let ident_in_play = ident.is_some_and(|i| old_play.contains(&i));
            let plan = if gone_after[j] {
                Plan {
                    index: j,
                    index_before: ident,
                    role: BlockRole::Moves,
                    layout: la.clone(),
                    before: ident.and_then(|i| before.layouts[i].clone()),
                    from: ident.map_or(to, |i| (to.0, before.places[i].y + k)),
                    to,
                    heights: (ident.map_or(0.0, |i| before.heights[i]), la.height),
                    glyphs: GlyphLevel::No,
                }
            } else if !in_stretch {
                let i = ident.expect("an anchor has its block before");
                kept(j, i, la, to, ident_in_play)
            } else if let Some(&i) = same_letters.get(&j) {
                kept(j, i, la, to, true)
            } else if let Some(i) = ident.filter(|&i| {
                old_play.contains(&i)
                    && !drawn.as_ref().is_some_and(|d| d.glyph_level(i))
                    && new_stretch
                        .get(&j)
                        .is_some_and(|&s| stretches[s].whole.contains(&j))
                    && before.layouts[i]
                        .as_ref()
                        .is_some_and(|lb| looks_same(lb, la))
            }) {
                Plan {
                    index: j,
                    index_before: Some(i),
                    role: BlockRole::Moves,
                    layout: la.clone(),
                    before: before.layouts[i].clone(),
                    from: (to.0, before.places[i].y + k),
                    to,
                    heights: (before.heights[i], la.height),
                    glyphs: GlyphLevel::No,
                }
            } else if ident_in_play || receives {
                let from = match (ident, inherits(j)) {
                    (Some(i), _) => old_origin(i),
                    (None, Some(i)) => {
                        let s = &stretches[new_stretch[&j]];
                        let b = s.new_rows.iter().position(|r| r.block == j);
                        let shift = b
                            .and_then(|b| Some(s.new_rows[b].top - s.old_rows[s.pair_new[b]?].top))
                            .unwrap_or(to.1 - old_origin(i).1);
                        (to.0, to.1 - shift)
                    }
                    (None, None) => (f32::NAN, f32::NAN),
                };
                let source = ident.or_else(|| inherits(j));
                Plan {
                    index: j,
                    index_before: ident,
                    role: BlockRole::Pieces,
                    layout: la.clone(),
                    before: source.and_then(|i| before.layouts[i].clone()),
                    from,
                    to,
                    heights: (source.map_or(0.0, |i| before.heights[i]), la.height),
                    glyphs: GlyphLevel::Stretch,
                }
            } else if let Some(i) = ident.filter(|&i| !before.whole[i]) {
                Plan {
                    index: j,
                    index_before: Some(i),
                    role: BlockRole::Moves,
                    layout: la.clone(),
                    before: before.layouts[i].clone(),
                    from: (to.0, before.places[i].y + k),
                    to,
                    heights: (before.heights[i], la.height),
                    glyphs: GlyphLevel::No,
                }
            } else {
                Plan {
                    index: j,
                    index_before: ident,
                    role: BlockRole::FadesIn,
                    layout: la.clone(),
                    before: None,
                    from: (f32::NAN, f32::NAN),
                    to,
                    heights: (0.0, la.height),
                    glyphs: GlyphLevel::Fold,
                }
            };
            plans.push((j as f64, plan));
        }
        let placed_before: HashSet<usize> = plans
            .iter()
            .filter_map(|(_, plan)| plan.index_before)
            .collect();
        let new_place_of = |i: usize| -> f64 {
            (0..i)
                .rev()
                .find_map(|o| {
                    identity_old.get(&o).copied().or_else(|| {
                        stretches
                            .get(*old_stretch.get(&o)?)
                            .and_then(|s| s.image.get(&o).copied())
                    })
                })
                .map_or(-0.5, |j| j as f64 + 0.5)
        };
        for &i in &old_play {
            if placed_before.contains(&i) {
                continue;
            }
            let Some(lb) = before.layouts[i].clone() else {
                continue;
            };
            let origin = old_origin(i);
            let ident = identity_old.get(&i).copied();
            let kept_any = old_stretch.get(&i).is_some_and(|&s| {
                let stretch = &stretches[s];
                stretch
                    .old_glyphs
                    .iter()
                    .zip(&stretch.kept)
                    .any(|(g, kept)| g.block == i && *kept)
            });
            if kept_any {
                continue;
            }
            let order = ident.map_or_else(|| new_place_of(i), |j| j as f64);
            let plan = match ident {
                Some(j) if !gone_after[j] => Plan {
                    index: j,
                    index_before: Some(i),
                    role: BlockRole::Moves,
                    layout: lb.clone(),
                    before: Some(lb.clone()),
                    from: origin,
                    to: (origin.0, layout.block_top(j)),
                    heights: (before.heights[i], layout.block_height(j)),
                    glyphs: GlyphLevel::No,
                },
                _ => {
                    let index = match ident {
                        Some(j) => j,
                        None => {
                            synthetic += 1;
                            synthetic - 1
                        }
                    };
                    Plan {
                        index,
                        index_before: Some(i),
                        role: BlockRole::FadesOut,
                        layout: lb.clone(),
                        before: Some(lb.clone()),
                        from: origin,
                        to: (f32::NAN, f32::NAN),
                        heights: (before.heights[i], 0.0),
                        glyphs: GlyphLevel::Fold,
                    }
                }
            };
            plans.push((order, plan));
        }
        plans.sort_by(|a, b| a.0.total_cmp(&b.0));

        let old_to_motion: HashMap<usize, usize> = plans
            .iter()
            .filter_map(|(_, plan)| Some((plan.index_before?, plan.index)))
            .collect();
        let successor = |i: usize| -> Option<usize> {
            if let Some(&j) = identity_old.get(&i) {
                return Some(j);
            }
            if let Some(&m) = old_to_motion.get(&i) {
                return Some(m);
            }
            let s = &stretches[*old_stretch.get(&i)?];
            inheritor
                .get(&i)
                .copied()
                .or_else(|| s.image.get(&i).copied())
        };
        let after_gaps = layout.gap_frames_between();
        let gaps = gap_motions(&before.gaps, k, &after_gaps, successor);
        let opening: HashMap<usize, f32> = gaps
            .iter()
            .filter(|g| g.before.is_none() && g.on_top)
            .filter_map(|g| Some((g.rides?, g.after?.1.height)))
            .collect();

        let mut flow = 0.0f32;
        for (_, plan) in &mut plans {
            let opening = opening.get(&plan.index).copied().unwrap_or(0.0);
            if plan.from.1.is_nan() {
                plan.from = (plan.to.0, plan.to.1 - flow - opening);
            }
            if plan.to.1.is_nan() {
                plan.to = (plan.from.0, plan.from.1 + flow);
            }
            flow = (plan.to.1 + plan.heights.1) - (plan.from.1 + plan.heights.0);
        }
        let plan_of: HashMap<usize, usize> = plans
            .iter()
            .enumerate()
            .map(|(p, (_, plan))| (plan.index, p))
            .collect();

        let mut out = Reflow {
            blocks: Vec::new(),
            pieces: Vec::new(),
            glyphs: Vec::new(),
            lines: Vec::new(),
            decorations: Vec::new(),
            tables: Vec::new(),
            words_growing: false,
            blocks_growing: false,
            folds: false,
            height: after.fitted,
            gaps: Vec::new(),
            edit: Some(Rc::new(EditMap::finish(segments))),
            starts: BTreeMap::new(),
            glyph_origins: Vec::new(),
            glyph_piece: Vec::new(),
            block_pieces: HashMap::new(),
            glyph_offsets: Vec::new(),
            block_offsets: Vec::new(),
            height_offset: Offset::default(),
        };
        let mut build = Build {
            theme: after.theme,
            typography: &typography,
            rules: after.rules,
            lines: HashMap::new(),
        };
        let (mut put_in, mut taken_out) = (0usize, 0usize);
        let (mut folded_in, mut folded_out) = (0usize, 0usize);
        for (_, plan) in &plans {
            let shift = plan.to.1 - plan.from.1;
            match plan.glyphs {
                GlyphLevel::Fold => {
                    let (kind, side_layout, origin) = if plan.role == BlockRole::FadesIn {
                        folded_in += 1;
                        (PieceKind::FoldIn, &plan.layout, plan.to)
                    } else {
                        folded_out += 1;
                        (PieceKind::FoldOut, &plan.layout, plan.from)
                    };
                    let first = out.glyphs.len();
                    out.fold(&mut build, plan.index, kind, side_layout, origin, shift);
                    let old = plan.index_before.filter(|_| kind == PieceKind::FoldOut);
                    out.origins_for(first, old);
                }
                GlyphLevel::Same => {
                    let (Some(lb), Some(i)) = (&plan.before, plan.index_before) else {
                        continue;
                    };
                    let first = out.glyphs.len();
                    let (shown, hidden_now) = out.pieces_of(
                        &mut build,
                        plan.index,
                        Side {
                            layout: lb,
                            origin: (before.places[i].x, plan.from.1),
                        },
                        Side {
                            layout: &plan.layout,
                            origin: plan.to,
                        },
                        shift,
                    );
                    put_in += shown;
                    taken_out += hidden_now;
                    out.origins_for(first, Some(i));
                }
                GlyphLevel::No | GlyphLevel::Stretch => {}
            }
        }
        for stretch in &stretches {
            let (ins, del) = out.stretch_pieces(&mut build, stretch, &plans, &plan_of, &new_play);
            put_in += ins;
            taken_out += del;
        }
        for (_, plan) in plans {
            let rules = if matches!(plan.role, BlockRole::FadesIn | BlockRole::FadesOut) {
                build.block_rules(&plan.layout)
            } else {
                Vec::new()
            };
            let paint = if plan.role == BlockRole::Pieces {
                without_inline(&plan.layout)
            } else {
                plan.layout.clone()
            };
            if plan.index < count {
                out.starts
                    .insert(plan.index, layout.block_start(plan.index));
            }
            out.blocks.push(BlockMotion {
                index: plan.index,
                layout: plan.layout,
                before: plan.before,
                paint,
                role: plan.role,
                from: plan.from,
                to: plan.to,
                opacity: if plan.role == BlockRole::FadesIn {
                    0.0
                } else {
                    1.0
                },
                rules,
                follows: None,
                index_before: plan.index_before,
            });
        }
        let opened = gaps.iter().filter(|g| g.before.is_none()).count();
        let closed = gaps.iter().filter(|g| g.after.is_none()).count();
        out.words_growing = put_in > taken_out;
        out.blocks_growing = folded_in + opened > folded_out + closed;
        out.folds = folded_in + folded_out + opened + closed > 0;
        out.gaps = gaps;
        out.tables_of(before, layout, after.band, k, drawn.as_ref());
        for table in &mut out.tables {
            if table.to.is_none() {
                table.first_block = table.first_block.and_then(&successor);
            }
        }
        if let Some(drawn) = &drawn {
            out.take_over(drawn);
        }
        out.glyph_piece = vec![0; out.glyphs.len()];
        for (p, piece) in out.pieces.iter().enumerate() {
            for g in piece.glyphs.clone() {
                out.glyph_piece[g] = p;
            }
            out.block_pieces.entry(piece.block).or_default().push(p);
        }
        out.moves().then_some(out)
    }

    fn origins_for(&mut self, first: usize, old: Option<usize>) {
        self.glyph_origins.resize(first, None);
        for g in first..self.glyphs.len() {
            let glyph = &self.glyphs[g];
            self.glyph_origins
                .push(old.map(|i| (i, glyph.byte_index, glyph.cluster)));
        }
    }

    fn stretch_pieces(
        &mut self,
        build: &mut Build<'_>,
        stretch: &Stretch,
        plans: &[(f64, Plan)],
        plan_of: &HashMap<usize, usize>,
        new_play: &BTreeMap<usize, InPlay>,
    ) -> (usize, usize) {
        let plan = |index: usize| plan_of.get(&index).map(|&p| &plans[p].1);
        let in_pieces = |index: usize| plan(index).is_some_and(|p| p.glyphs == GlyphLevel::Stretch);
        let old_shift: Vec<f32> = (0..stretch.old_rows.len())
            .map(|a| self.old_row_shift(stretch, a, &plan))
            .collect();
        let new_shift: Vec<f32> = (0..stretch.new_rows.len())
            .map(|b| match stretch.pair_new[b] {
                Some(a) => stretch.new_rows[b].top - stretch.old_rows[a].top,
                None => plan(stretch.new_rows[b].block).map_or(0.0, |p| p.to.1 - p.from.1),
            })
            .collect();
        let place_of = |a: usize| -> Option<f32> {
            if let Some(b) = stretch.pair_old[a] {
                return Some(b as f32);
            }
            if let Some(b) = (0..a).rev().find_map(|p| stretch.pair_old[p]) {
                return Some(b as f32 + 0.5);
            }
            (a + 1..stretch.pair_old.len())
                .find_map(|n| stretch.pair_old[n])
                .map(|b| b as f32 - 0.5)
        };
        let fades_whole: HashSet<usize> = plans
            .iter()
            .filter(|(_, plan)| plan.glyphs == GlyphLevel::Fold)
            .filter_map(|(_, plan)| plan.index_before)
            .collect();
        let first_piece = self.pieces.len();
        let mut rests: Vec<(Rc<BlockLayout>, (f32, f32), usize)> = Vec::new();
        let (mut put_in, mut taken_out) = (0, 0);
        let mut piece_of_old: Vec<Option<usize>> = vec![None; stretch.old_glyphs.len()];

        let mut current: Option<(usize, usize, usize)> = None;
        let mut previous_old: Option<usize> = None;
        let mut last_slide: Option<(usize, f32)> = None;
        for (n, ng) in stretch.new_glyphs.iter().enumerate() {
            if !in_pieces(ng.block) {
                continue;
            }
            let Some((place, la)) = new_play.get(&ng.block) else {
                continue;
            };
            let inks = Inks::new(la, build.theme);
            let b = ng.row;
            if last_slide.is_some_and(|(row, _)| row != b) {
                last_slide = None;
            }
            match stretch.old_of[n] {
                Some(o) => {
                    let og = &stretch.old_glyphs[o];
                    let a = og.row;
                    let moves = (ng.glyph.x - og.glyph.x, ng.glyph.y - og.glyph.y);
                    let continues = current.is_some_and(|(p, ca, cb)| {
                        let piece = &self.pieces[p];
                        matches!(
                            piece.kind,
                            PieceKind::Slide | PieceKind::Down | PieceKind::Up
                        ) && (ca, cb) == (a, b)
                            && previous_old.is_some_and(|prev| prev + 1 == o)
                            && (piece.moves.0 - moves.0).abs() < SAME_MOVE
                            && (piece.moves.1 - moves.1).abs() < SAME_MOVE
                    });
                    if !continues {
                        let kind = match place_of(a) {
                            Some(at) if (at - b as f32).abs() < 0.01 => PieceKind::Slide,
                            Some(at) if (b as f32) > at => PieceKind::Down,
                            Some(_) => PieceKind::Up,
                            None => PieceKind::Slide,
                        };
                        let line = self.line(build, la, ng.glyph.line);
                        self.start_piece(
                            ng.block,
                            kind,
                            (stretch.old_rows[a].row, stretch.new_rows[b].row),
                            moves,
                            old_shift[a],
                            line,
                        );
                        let p = self.pieces.len() - 1;
                        self.pieces[p].enter_shift = new_shift[b];
                        rests.push((la.clone(), (place.x, place.y), ng.glyph.row));
                        current = Some((p, a, b));
                    }
                    let (p, _, _) = current.expect("a piece was just made or continued");
                    if self.pieces[p].kind == PieceKind::Slide {
                        last_slide = Some((b, self.pieces[p].moves.0));
                    }
                    self.glyphs.push(source(&ng.glyph, ng.key, &inks));
                    self.glyph_origins
                        .push(Some((og.block, og.key.0, og.key.1)));
                    self.pieces[p].glyphs.end = self.glyphs.len();
                    if self.pieces[p].line.is_none() {
                        self.pieces[p].line = self.line(build, la, ng.glyph.line);
                    }
                    piece_of_old[o] = Some(p);
                    previous_old = Some(o);
                }
                None => {
                    put_in += 1;
                    let continues = current.is_some_and(|(p, _, cb)| {
                        self.pieces[p].kind == PieceKind::Insert && cb == b
                    });
                    if !continues {
                        let ride = last_slide.map_or(0.0, |(_, along)| along);
                        let line = self.line(build, la, ng.glyph.line);
                        self.start_piece(
                            ng.block,
                            PieceKind::Insert,
                            (stretch.new_rows[b].row, stretch.new_rows[b].row),
                            (ride, new_shift[b]),
                            new_shift[b],
                            line,
                        );
                        rests.push((la.clone(), (place.x, place.y), ng.glyph.row));
                        current = Some((self.pieces.len() - 1, usize::MAX, b));
                    }
                    let (p, _, _) = current.expect("a piece was just made or continued");
                    self.glyphs.push(source(&ng.glyph, ng.key, &inks));
                    self.glyph_origins.push(None);
                    self.pieces[p].glyphs.end = self.glyphs.len();
                    if self.pieces[p].line.is_none() {
                        self.pieces[p].line = self.line(build, la, ng.glyph.line);
                    }
                    previous_old = None;
                }
            }
        }

        let mut current: Option<(usize, usize)> = None;
        for (o, og) in stretch.old_glyphs.iter().enumerate() {
            if stretch.kept[o] {
                current = None;
                continue;
            }
            if fades_whole.contains(&og.block) {
                continue;
            }
            let a = og.row;
            let same_row = |x: usize| stretch.old_glyphs[x].row == a;
            let host_piece = (0..o)
                .rev()
                .take_while(|&x| same_row(x))
                .find_map(|x| piece_of_old[x])
                .or_else(|| {
                    (o + 1..stretch.old_glyphs.len())
                        .take_while(|&x| same_row(x))
                        .find_map(|x| piece_of_old[x])
                });
            let host = host_piece
                .map(|p| self.pieces[p].block)
                .or_else(|| {
                    stretch
                        .old_identity
                        .get(&og.block)
                        .copied()
                        .filter(|&j| in_pieces(j))
                })
                .or_else(|| {
                    stretch
                        .image
                        .get(&og.block)
                        .copied()
                        .filter(|&j| in_pieces(j))
                });
            let Some(host) = host else {
                continue;
            };
            let Some((layout_before, origin)) = stretch.old_blocks.get(&og.block) else {
                continue;
            };
            let (layout_before, origin) = (layout_before.clone(), *origin);
            taken_out += 1;
            let continues = current.is_some_and(|(p, ca)| {
                self.pieces[p].kind == PieceKind::Delete && ca == a && self.pieces[p].block == host
            });
            let inks = Inks::new(&layout_before, build.theme);
            if !continues {
                let ride = o
                    .checked_sub(1)
                    .filter(|&prev| same_row(prev))
                    .and_then(|prev| piece_of_old[prev])
                    .map(|p| &self.pieces[p])
                    .filter(|piece| piece.kind == PieceKind::Slide)
                    .map_or(0.0, |piece| piece.moves.0);
                let line = self.line(build, &layout_before, og.glyph.line);
                self.start_piece(
                    host,
                    PieceKind::Delete,
                    (stretch.old_rows[a].row, stretch.old_rows[a].row),
                    (ride, old_shift[a]),
                    old_shift[a],
                    line,
                );
                rests.push((layout_before.clone(), origin, og.glyph.row));
                current = Some((self.pieces.len() - 1, a));
            }
            let (p, _) = current.expect("a piece was just made or continued");
            self.glyphs.push(source(&og.glyph, og.key, &inks));
            self.glyph_origins
                .push(Some((og.block, og.key.0, og.key.1)));
            self.pieces[p].glyphs.end = self.glyphs.len();
            if self.pieces[p].line.is_none() {
                self.pieces[p].line = self.line(build, &layout_before, og.glyph.line);
            }
        }

        let mut inline: HashMap<usize, Vec<RunDecoration>> = HashMap::new();
        for (offset, (rest_layout, origin, row)) in rests.into_iter().enumerate() {
            let p = first_piece + offset;
            let key = Rc::as_ptr(&rest_layout) as usize;
            let decorations = inline
                .entry(key)
                .or_insert_with(|| build.inline(&rest_layout))
                .clone();
            self.cut_decorations(
                build,
                p,
                Side {
                    layout: &rest_layout,
                    origin,
                },
                row,
                &decorations,
            );
        }
        (put_in, taken_out)
    }

    fn old_row_shift<'p>(
        &self,
        stretch: &Stretch,
        a: usize,
        plan: &dyn Fn(usize) -> Option<&'p Plan>,
    ) -> f32 {
        let row = &stretch.old_rows[a];
        if let Some(b) = stretch.pair_old[a] {
            return stretch.new_rows[b].top - row.top;
        }
        if let Some(j) = stretch.old_identity.get(&row.block)
            && let Some(p) = plan(*j)
        {
            return p.to.1 - p.from.1;
        }
        let same_block = |x: &usize| stretch.old_rows[*x].block == row.block;
        (0..a)
            .rev()
            .filter(same_block)
            .chain((a + 1..stretch.old_rows.len()).filter(same_block))
            .find_map(|x| {
                let b = stretch.pair_old[x]?;
                Some(stretch.new_rows[b].top - stretch.old_rows[x].top)
            })
            .unwrap_or(0.0)
    }
}

fn whole_ids<'t>(texts: &[Option<&'t str>], interner: &mut Interner<'t>) -> Vec<u32> {
    texts
        .iter()
        .map(|t| match t {
            Some(t) => interner.whole(t),
            None => interner.opaque(),
        })
        .collect()
}

fn match_stretch(
    before: &Snapshot,
    k: f32,
    old: Range<usize>,
    new: Range<usize>,
    old_play: &BTreeSet<usize>,
    new_play: &BTreeMap<usize, InPlay>,
    layout: &DocumentLayout,
) -> Stretch {
    let mut stretch = Stretch::default();
    let old_layouts: Vec<Option<Rc<BlockLayout>>> = old
        .clone()
        .map(|i| before.layouts[i].clone().filter(|_| old_play.contains(&i)))
        .collect();
    let new_layouts: Vec<Option<Rc<BlockLayout>>> = new
        .clone()
        .map(|j| new_play.get(&j).map(|(_, l)| l.clone()))
        .collect();
    let mut interner = Interner::new();
    let old_text: Vec<Option<&str>> = old_layouts
        .iter()
        .map(|l| l.as_ref().map(|l| l.text.as_str()))
        .collect();
    let new_text: Vec<Option<&str>> = new_layouts
        .iter()
        .map(|l| l.as_ref().map(|l| l.text.as_str()))
        .collect();
    let old_ids = whole_ids(&old_text, &mut interner);
    let new_ids = whole_ids(&new_text, &mut interner);
    let mut char_map: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    let mut keep = |stretch: &mut Stretch, ta: Token, tb: Token| {
        if ta.marker {
            stretch.old_identity.insert(ta.block, tb.block);
            stretch.new_identity.insert(tb.block, ta.block);
            stretch.segments.push(Segment {
                old: before.starts[ta.block],
                new: layout.block_start(tb.block),
                len: 1,
            });
            return;
        }
        if ta.bytes == 0 {
            return;
        }
        stretch.segments.push(Segment {
            old: before.starts[ta.block] + 1 + ta.char_at,
            new: layout.block_start(tb.block) + 1 + tb.char_at,
            len: ta.chars,
        });
        let Some(text) = old_text[ta.block - old.start] else {
            return;
        };
        for (off, _) in text[ta.byte..ta.byte + ta.bytes].char_indices() {
            char_map.insert((ta.block, ta.byte + off), (tb.block, tb.byte + off));
        }
    };
    let mut runs: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut pa, mut pb) = (0, 0);
    for (x, y) in matches(&old_ids, &new_ids)
        .into_iter()
        .chain(std::iter::once((old_ids.len(), new_ids.len())))
    {
        if x > pa || y > pb {
            runs.push((pa..x, pb..y));
        }
        if x < old_ids.len() && y < new_ids.len() {
            let (i, j) = (old.start + x, new.start + y);
            let text = old_text[x].unwrap_or("");
            let chars = text.chars().count();
            let whole = |block| Token {
                block,
                byte: 0,
                char_at: 0,
                bytes: text.len(),
                chars,
                marker: false,
            };
            let marker = |block| Token {
                marker: true,
                ..whole(block)
            };
            keep(&mut stretch, marker(i), marker(j));
            keep(&mut stretch, whole(i), whole(j));
        }
        pa = x + 1;
        pb = y + 1;
    }
    for (ra, rb) in runs {
        let mut a = Tokens::default();
        let mut b = Tokens::default();
        for x in ra {
            let i = old.start + x;
            match old_text[x] {
                Some(text) => {
                    a.marker_before(i, text, &mut interner);
                    a.text(i, text, &mut interner);
                }
                None => {
                    a.opaque_marker(i, &mut interner);
                    if before.chars[i] > 0 {
                        a.opaque(i, &mut interner);
                    }
                }
            }
        }
        for y in rb {
            let j = new.start + y;
            match new_text[y] {
                Some(text) => {
                    b.marker_before(j, text, &mut interner);
                    b.text(j, text, &mut interner);
                }
                None => {
                    b.opaque_marker(j, &mut interner);
                    if layout.block_chars(j) > 0 {
                        b.opaque(j, &mut interner);
                    }
                }
            }
        }
        for (x, y) in matches(&a.ids, &b.ids) {
            keep(&mut stretch, a.at[x], b.at[y]);
        }
    }

    for (n, i) in old.clone().enumerate() {
        let Some(lb) = &old_layouts[n] else {
            continue;
        };
        let origin = (before.places[i].x, before.places[i].y + k);
        stretch.old_blocks.insert(i, (lb.clone(), origin));
        let base = stretch.old_rows.len();
        for row in 0..lb.rows() {
            stretch.old_rows.push(Row {
                block: i,
                row,
                top: origin.1 + lb.text_y + lb.row_top(row),
            });
        }
        let glyphs = glyphs_of(lb, origin);
        let glyph_keys = keys(&glyphs);
        for (g, key) in glyphs.into_iter().zip(glyph_keys) {
            stretch.old_glyphs.push(StretchGlyph {
                block: i,
                row: base + g.row,
                glyph: g,
                key,
            });
        }
    }
    let mut new_at: HashMap<(usize, usize, u32), usize> = HashMap::new();
    for (n, j) in new.clone().enumerate() {
        let Some(la) = &new_layouts[n] else {
            continue;
        };
        let (place, _) = &new_play[&j];
        let origin = (place.x, place.y);
        let base = stretch.new_rows.len();
        for row in 0..la.rows() {
            stretch.new_rows.push(Row {
                block: j,
                row,
                top: origin.1 + la.text_y + la.row_top(row),
            });
        }
        let glyphs = glyphs_of(la, origin);
        let glyph_keys = keys(&glyphs);
        for (g, key) in glyphs.into_iter().zip(glyph_keys) {
            new_at.insert((j, key.0, key.1), stretch.new_glyphs.len());
            stretch.new_glyphs.push(StretchGlyph {
                block: j,
                row: base + g.row,
                glyph: g,
                key,
            });
        }
    }
    stretch.old_of = vec![None; stretch.new_glyphs.len()];
    stretch.kept = vec![false; stretch.old_glyphs.len()];
    let mut worth: HashMap<(usize, usize), u64> = HashMap::new();
    for (o, og) in stretch.old_glyphs.iter().enumerate() {
        let Some(&(j, byte)) = char_map.get(&(og.block, og.key.0)) else {
            continue;
        };
        let Some(&n) = new_at.get(&(j, byte, og.key.1)) else {
            continue;
        };
        if stretch.old_of[n].is_some() || !same_glyph(&og.glyph, &stretch.new_glyphs[n].glyph) {
            continue;
        }
        stretch.old_of[n] = Some(o);
        stretch.kept[o] = true;
        stretch.receives.insert(j);
        stretch.image.entry(og.block).or_insert(j);
        *worth
            .entry((og.row, stretch.new_glyphs[n].row))
            .or_default() += 1;
    }
    for (a, row) in stretch.old_rows.iter().enumerate() {
        let Some(&j) = stretch.old_identity.get(&row.block) else {
            continue;
        };
        if let Some(b) = stretch
            .new_rows
            .iter()
            .position(|r| r.block == j && r.row == row.row)
        {
            *worth.entry((a, b)).or_default() += SAME_BLOCK_ROW;
        }
    }
    let mut new_counts: HashMap<usize, (usize, usize)> = HashMap::new();
    for (n, ng) in stretch.new_glyphs.iter().enumerate() {
        let entry = new_counts.entry(ng.block).or_default();
        entry.0 += 1;
        let from_identity = stretch.old_of[n].is_some_and(|o| {
            stretch.new_identity.get(&ng.block) == Some(&stretch.old_glyphs[o].block)
        });
        if from_identity {
            entry.1 += 1;
        }
    }
    let mut old_counts: HashMap<usize, (usize, usize)> = HashMap::new();
    for (o, og) in stretch.old_glyphs.iter().enumerate() {
        let entry = old_counts.entry(og.block).or_default();
        entry.0 += 1;
        if stretch.kept[o] {
            entry.1 += 1;
        }
    }
    for (&j, &(all, from_identity)) in &new_counts {
        let Some(&i) = stretch.new_identity.get(&j) else {
            continue;
        };
        let old = old_counts.get(&i).copied().unwrap_or_default();
        if all == from_identity && old.0 == old.1 && old.0 == all {
            stretch.whole.insert(j);
        }
    }
    stretch.pair_old = pair_rows(stretch.old_rows.len(), stretch.new_rows.len(), &|a, b| {
        worth.get(&(a, b)).copied().unwrap_or(0)
    });
    stretch.pair_new = vec![None; stretch.new_rows.len()];
    for (a, b) in stretch.pair_old.iter().enumerate() {
        if let Some(b) = b {
            stretch.pair_new[*b] = Some(a);
        }
    }
    stretch
}
