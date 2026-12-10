//! How a view takes its height: filling the box its host gives it, or
//! fitting its content.
//!
//! A document editor fills its pane and scrolls inside it
//! ([`Sizing::Fill`], the default). A note box, a comment field or a
//! chat input is the other way round: the host gives it a width, and its
//! height is what the content takes at that width
//! ([`Sizing::FitContent`]), up to an optional maximum after which it
//! stops growing and scrolls.
//!
//! # The height
//!
//! A fitted view is the typography's padding, the content, and the
//! padding again. The content is every block laid out at the column the
//! width gives, measured, not estimated: from the top of the first block
//! to the bottom of the last one's box, without the gap a block leaves
//! *after* itself (the gap between two blocks, not a margin under the
//! last), as a table cell's height is. An empty document is one line
//! tall, or as tall as its empty hint
//! ([`crate::extension::layout::DocumentLayout::set_empty_hint`]).
//!
//! [`FitContent`]'s minimum and maximum clamp that whole height, padding
//! included, as CSS's `min-height` and `max-height` clamp a box: the
//! minimum wins when the two disagree. Past the maximum the view scrolls
//! inside, as a filling view does, and keeps the caret in view.
//!
//! # A line clamp
//!
//! A note list or a comment thread shows each item's first few lines and
//! offers the rest behind a control ("Show more"), as CSS's
//! `-webkit-line-clamp` does. [`FitContent::line_clamp`] asks for that: the
//! view is as tall as its first [`LineClamp::lines`] lines, and when that
//! cuts anything off ([`Fitted::truncated`]) the last line shown ends in an
//! ellipsis, cut short to keep [`LineClamp::trailing_room`] free at the end
//! of the line for a control the host draws there ([`Fitted::last_line`]
//! says where that line is). The rest stays laid out, at its place, and is
//! not drawn.
//!
//! - **What a line is.** The lines are the rows of text down the
//!   document, in reading order. Rows that stand side by side (a table's
//!   cells) are one line, as tall as the tallest of them, and a block with
//!   no rows of text (a rule, an image, a block an application draws)
//!   is one line of its own height. Only a line that is a single row of
//!   text takes the ellipsis; any other last line is shown whole.
//! - **Where the cut falls.** On a glyph's edge, never inside a glyph or a
//!   ligature, with the white space before it trimmed, so the ellipsis
//!   follows the last word shown. When the whole row fits beside the room
//!   (it ends its paragraph and more follows), the ellipsis follows the
//!   row's text. The glyphs before the cut are the row's own, drawn from
//!   the same shaping as without the clamp, so lifting the clamp moves none
//!   of them.
//! - **Easing it open or closed.** A host that animates "Show more" sets
//!   [`LineClamp::transition`] for the frames in between: the view is then
//!   as tall as its whole content (the host clips it as the reveal goes)
//!   and draws the ellipsis, the cut line's rest and every line after at
//!   the opacities it is given. At rest the transition is `None` and the
//!   clamp is as above.
//! - **Not for writing in.** The clamp draws; it does not edit. A caret on
//!   a line past the clamp is not drawn, and a view clamped while it takes
//!   input does not scroll to it. Lift the clamp while the view is edited.
//!
//! ```
//! # #[cfg(feature = "internals")] {
//! use proseframe::model::Document;
//! use proseframe::view::fit::{FitContent, LineClamp, Sizing};
//! use proseframe::view::test_host::TestHost;
//!
//! let mut note = Document::in_memory();
//! note.insert(1, "A note long enough to wrap onto several lines at a narrow width, and more.").unwrap();
//! let mut host = TestHost::new(note);
//! // Two lines, with 60 pixels kept free at the end of the second.
//! let clamp = LineClamp::new(2).trailing_room(60.0);
//! host.set_sizing(Sizing::FitContent(FitContent::new().line_clamp(clamp)));
//! let fitted = host.measure(300.0);
//! assert!(fitted.truncated);
//! // The ellipsis ends before the room, at the content column's right edge.
//! let padding = TestHost::typography().padding;
//! let last = fitted.last_line.unwrap();
//! assert!(last.end_x <= 300.0 - padding - 60.0);
//! # }
//! ```
//!
//! # Meant for short documents
//!
//! Every block is shaped before the first frame and kept shaped: there is
//! no virtualization in this mode, because the height cannot be exact
//! without it. A note of a few paragraphs costs what those paragraphs
//! cost. A long document works, and is correct, but pays for shaping all
//! of it on the first frame and keeps every block's layout in memory;
//! fill the host instead for anything that is read by scrolling.
//!
//! # The calls
//!
//! - `measure` lays the document out at a width and answers the height,
//!   drawing nothing: what a front end calls when its framework asks for
//!   its size, and what a host calls to know how tall a note will be
//!   before it is on screen ([`crate::adapter::front_end::Bound::measure`]).
//! - a frame ([`crate::adapter::front_end::Bound::prepare`]) of a view
//!   fitted with [`crate::adapter::front_end::FrontEnd::set_sizing`] lays
//!   out every block, keeps the scroll inside the content, and
//!   answers the height it fitted ([`crate::extension::frame::Prepared::fitted`]) and the
//!   rectangle a host's own scroller should bring into view
//!   ([`crate::extension::frame::Prepared::host_reveal`]).

use crate::engine::Editor;
use crate::view::layout::{BlockLayout, DocumentLayout, Place};
use crate::view::paint::{ClampCut, Ellipsis};
use crate::view::shaper::Shaper;
use crate::view::theme::Theme;

/// How a view takes its height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum Sizing {
    /// The view fills the box its host gives it and scrolls inside: a
    /// document editor in its pane. The default.
    #[default]
    Fill,
    /// The view's height is its content's at the width it is given,
    /// clamped: a note box, a comment field, a chat input. See the
    /// [module documentation](self).
    FitContent(FitContent),
}

impl Sizing {
    /// [`Sizing::FitContent`] with no minimum and no maximum.
    pub const fn fit_content() -> Sizing {
        Sizing::FitContent(FitContent::new())
    }

    /// The fit, for [`Sizing::FitContent`]; `None` for [`Sizing::Fill`].
    pub fn fit(&self) -> Option<FitContent> {
        match self {
            Sizing::Fill => None,
            Sizing::FitContent(fit) => Some(*fit),
        }
    }
}

/// The bounds a fitted view's height is kept between, padding included.
///
/// ```
/// use proseframe::view::fit::{FitContent, Sizing};
///
/// // Grows with its text from one line up to 240 pixels, then scrolls.
/// let sizing = Sizing::FitContent(FitContent::new().max_height(240.0));
/// assert_eq!(sizing.fit().unwrap().clamp(300.0), 240.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FitContent {
    /// The least the view is tall, whatever its content. `None` for no
    /// minimum: an empty document is still one line tall.
    pub min_height: Option<f32>,
    /// The most the view grows to; past it the content scrolls inside.
    /// `None` for no maximum.
    pub max_height: Option<f32>,
    /// Show at most this many lines, the last one ellipsized when that
    /// cuts anything off ([module documentation](self#a-line-clamp)).
    /// `None` for every line.
    pub line_clamp: Option<LineClamp>,
}

impl FitContent {
    /// No minimum, no maximum and no line clamp.
    pub const fn new() -> FitContent {
        FitContent {
            min_height: None,
            max_height: None,
            line_clamp: None,
        }
    }

    /// Show at most `clamp`'s lines ([`LineClamp`]).
    #[must_use]
    pub const fn line_clamp(mut self, clamp: LineClamp) -> FitContent {
        self.line_clamp = Some(clamp);
        self
    }

    /// The least the view is tall.
    #[must_use]
    pub const fn min_height(mut self, height: f32) -> FitContent {
        self.min_height = Some(height);
        self
    }

    /// The most the view grows to before it scrolls.
    #[must_use]
    pub const fn max_height(mut self, height: f32) -> FitContent {
        self.max_height = Some(height);
        self
    }

    /// `height` kept between the bounds. The minimum wins when the two
    /// disagree, as in CSS. A bound that is NaN is no bound.
    pub fn clamp(&self, height: f32) -> f32 {
        let mut height = height;
        if let Some(max) = self.max_height.filter(|max| !max.is_nan()) {
            height = height.min(max);
        }
        if let Some(min) = self.min_height.filter(|min| !min.is_nan()) {
            height = height.max(min);
        }
        height
    }
}

/// At most a number of lines, the last one shown ending in an ellipsis
/// when that cuts anything off: CSS's `-webkit-line-clamp`, with room kept
/// at the end of the last line for a control the host draws there
/// ([module documentation](self#a-line-clamp)).
///
/// ```
/// use proseframe::view::fit::{ClampTransition, FitContent, LineClamp};
///
/// // Three lines, the third cut short of a 64 px "Show more".
/// let clamp = LineClamp::new(3).trailing_room(64.0);
/// let fit = FitContent::new().line_clamp(clamp);
/// assert_eq!(fit.line_clamp.unwrap().lines, 3);
/// // Halfway through easing it open.
/// let opening = clamp.transition(ClampTransition { ellipsis: 0.5, tail: 0.5, after: 0.5 });
/// assert!(opening.transition.is_some());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LineClamp {
    /// The most lines shown; at least one.
    pub lines: usize,
    /// How much of the last line shown, in logical pixels from the content
    /// column's right edge, the ellipsis keeps clear: where the host's
    /// control goes. Zero by default.
    pub trailing_room: f32,
    /// The clamp easing open or closed: `None` at rest.
    pub transition: Option<ClampTransition>,
}

impl LineClamp {
    /// At most `lines` lines (one, for zero), no trailing room, at rest.
    pub const fn new(lines: usize) -> LineClamp {
        LineClamp {
            lines: if lines == 0 { 1 } else { lines },
            trailing_room: 0.0,
            transition: None,
        }
    }

    /// Keep `room` logical pixels clear at the end of the last line.
    #[must_use]
    pub const fn trailing_room(mut self, room: f32) -> LineClamp {
        self.trailing_room = room;
        self
    }

    /// Draw the clamp easing open or closed ([`ClampTransition`]).
    #[must_use]
    pub const fn transition(mut self, transition: ClampTransition) -> LineClamp {
        self.transition = Some(transition);
        self
    }
}

/// A line clamp in between at rest and lifted: the view is as tall as its
/// whole content, and draws the parts the clamp changes at these
/// opacities, each 0 to 1. At rest clamped they are 1, 0 and 0; lifted,
/// 0, 1 and 1. Everything else (the lines before the last one shown, and
/// that line up to the cut) is drawn whole throughout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClampTransition {
    /// The ellipsis.
    pub ellipsis: f32,
    /// The rest of the last line shown, past the cut.
    pub tail: f32,
    /// Every line after the last one shown.
    pub after: f32,
}

/// A line of a fitted view, in the view's own coordinates (logical
/// pixels from its top-left corner, padding included): where a host puts
/// a control beside it ([`Fitted::last_line`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LineBox {
    /// The top of the line.
    pub top: f32,
    /// How tall it is.
    pub height: f32,
    /// Where what it shows ends: its text's last glyph without the white
    /// space after it, or the ellipsis a clamp ended it with.
    pub end_x: f32,
}

/// What fitting a view to its content measured.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Fitted {
    /// The view's height: [`Fitted::content_height`] kept between the
    /// [`FitContent`] bounds.
    pub height: f32,
    /// The height the whole content takes, the padding above and below
    /// it included, before the bounds: more than [`Fitted::height`] when
    /// the view is at its maximum and scrolls, or its line clamp cut it
    /// short.
    pub content_height: f32,
    /// The line clamp cut something off ([`FitContent::line_clamp`]): the
    /// view shows its first lines, the last one ellipsized.
    pub truncated: bool,
    /// The last line the view shows (the one a clamp ellipsized, or the
    /// content's last): where a control beside it goes. `None` for a view
    /// with nothing laid out.
    pub last_line: Option<LineBox>,
    shown_height: f32,
}

impl Fitted {
    /// Whether the content is taller than the view, which then scrolls
    /// inside. What a line clamp cut off is not scrolled to.
    pub fn scrolls(&self) -> bool {
        self.shown_height > self.height + 0.01
    }

    pub(crate) fn shown_height(&self) -> f32 {
        self.shown_height
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    /// The view's width, in pixels.
    pub width: f32,
    /// The colors (baked into the shaped runs).
    pub theme: Theme,
    /// Device pixels per logical pixel.
    pub scale: f32,
}

pub(crate) fn settle(
    editor: &Editor,
    layout: &mut DocumentLayout,
    shaper: &dyn Shaper,
    settings: Settings,
) -> f32 {
    let width = if settings.width >= 0.0 {
        settings.width
    } else {
        0.0
    };
    layout.set_theme(settings.theme);
    layout.set_scale(settings.scale);
    layout.note_shaper_generation(shaper.generation());
    let typography = layout.typography();
    let content_width = (width - 2.0 * typography.padding)
        .min(typography.max_width)
        .max(1.0);
    layout.set_width(content_width);
    layout.set_hiding(Some(editor.hiding().clone()));
    layout.sync(editor.document());
    content_width
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Column {
    /// The view's width.
    pub width: f32,
    /// The column's width ([`settle`]'s answer).
    pub content_width: f32,
}

pub(crate) struct Fit {
    pub fitted: Fitted,
    /// How many blocks the fit laid out.
    pub laid_out: usize,
    /// The clamp's cut, in document space, when it cut anything off.
    pub cut: Option<ClampCut>,
}

pub(crate) fn fitted(
    editor: &Editor,
    layout: &mut DocumentLayout,
    shaper: &dyn Shaper,
    fit: FitContent,
    column: Column,
) -> Fit {
    let laid_out = layout.layout_all(editor.document(), shaper);
    let padding = layout.typography().padding;
    let content_height = layout.content_height() + 2.0 * padding;
    let lines = content_lines(layout);
    let offset = ((column.width - column.content_width) / 2.0, padding);
    let to_view = |line: &Line, end_x: f32| LineBox {
        top: line.top + offset.1,
        height: line.bottom - line.top,
        end_x: end_x + offset.0,
    };
    let clamped = fit
        .line_clamp
        .and_then(|clamp| clamp_lines(layout, shaper, &lines, clamp, column.content_width));
    let (shown_height, last_line, cut) = match clamped {
        Some((line, end_x, cut)) => {
            let shown = match cut.transition {
                Some(_) => content_height,
                None => line.bottom + 2.0 * padding,
            };
            (shown, Some(to_view(&line, end_x)), Some(cut))
        }
        None => (
            content_height,
            lines.last().map(|line| to_view(line, line_end_x(line))),
            None,
        ),
    };
    Fit {
        fitted: Fitted {
            height: fit.clamp(shown_height),
            content_height,
            truncated: cut.is_some(),
            last_line,
            shown_height,
        },
        laid_out,
        cut: cut.map(|cut| cut.cut),
    }
}

/// What the ellipsis is: the horizontal ellipsis, as a typographer sets
/// one (CSS's `text-overflow: ellipsis`).
pub const ELLIPSIS: &str = "\u{2026}";

#[derive(Clone, Debug)]
struct Line {
    top: f32,
    bottom: f32,
    rows: Vec<LineRow>,
}

#[derive(Clone, Debug)]
struct LineRow {
    place: Place,
    layout: std::rc::Rc<BlockLayout>,
    row: Option<usize>,
}

fn content_lines(layout: &mut DocumentLayout) -> Vec<Line> {
    let mut rows: Vec<(f32, f32, LineRow)> = Vec::new();
    for (_, place, block) in layout.laid_out_places_in(f32::NEG_INFINITY..f32::INFINITY) {
        let line_height = block.style.line_height;
        if block.renderer.is_none() && !block.fragments.is_empty() && !block.hiding.whole {
            for row in 0..block.fragments.len() {
                let top = place.y + block.text_y + block.row_top(row);
                rows.push((
                    top,
                    top + line_height,
                    LineRow {
                        place,
                        layout: block.clone(),
                        row: Some(row),
                    },
                ));
            }
        } else {
            let top = place.y + block.style.gap_before;
            let bottom = (place.y + block.height - block.style.gap_after).max(top);
            rows.push((
                top,
                bottom,
                LineRow {
                    place,
                    layout: block.clone(),
                    row: None,
                },
            ));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut lines: Vec<Line> = Vec::new();
    for (top, bottom, row) in rows {
        match lines.last_mut() {
            Some(line) if top < line.bottom - 0.5 => {
                line.bottom = line.bottom.max(bottom);
                line.rows.push(row);
            }
            _ => lines.push(Line {
                top,
                bottom,
                rows: vec![row],
            }),
        }
    }
    lines
}

#[derive(Clone, Copy, Debug)]
struct Cut {
    cut: ClampCut,
    transition: Option<ClampTransition>,
}

fn clamp_lines(
    layout: &DocumentLayout,
    shaper: &dyn Shaper,
    lines: &[Line],
    clamp: LineClamp,
    content_width: f32,
) -> Option<(Line, f32, Cut)> {
    let shown = clamp.lines.max(1);
    if lines.len() <= shown {
        return None;
    }
    let line = lines[shown - 1].clone();
    let transition = clamp.transition;
    let opacity = |value: f32| value.clamp(0.0, 1.0);
    let (ellipsis_opacity, tail, after) = match transition {
        Some(t) => (opacity(t.ellipsis), opacity(t.tail), opacity(t.after)),
        None => (1.0, 0.0, 0.0),
    };
    let mut cut = ClampCut {
        line: (line.top, line.bottom),
        cut_x: None,
        ellipsis: None,
        ellipsis_opacity,
        tail,
        after,
    };
    let mut end_x = line_end_x(&line);
    if let [
        LineRow {
            place,
            layout: block,
            row: Some(row),
        },
    ] = line.rows.as_slice()
    {
        let font_size = block.style.font_size;
        let ink = layout.theme().text;
        let width = shaper.shape_label(ELLIPSIS, None, font_size, ink).width;
        let left = place.x + block.text_x;
        let budget = content_width - clamp.trailing_room.max(0.0) - left;
        let x = cut_x(block, *row, budget - width);
        let top = place.y + block.text_y + block.row_top(*row);
        cut.cut_x = Some(left + x);
        cut.ellipsis = Some(Ellipsis {
            origin: (left + x, top),
            font_size,
            line_height: block.style.line_height,
            color: ink,
        });
        end_x = left + x + width;
    }
    Some((line, end_x, Cut { cut, transition }))
}

fn cut_x(block: &BlockLayout, row: usize, limit: f32) -> f32 {
    let Some(fragment) = block.fragments.get(row) else {
        return 0.0;
    };
    let text = block
        .text
        .get(fragment.byte_range.clone())
        .unwrap_or_default();
    let chars: Vec<(usize, char)> = text
        .char_indices()
        .map(|(at, c)| (fragment.byte_range.start + at, c))
        .collect();
    let glyph_starts: std::collections::HashSet<usize> =
        crate::view::glyphs::row_glyphs(block, 0.0, row)
            .map(|glyph| glyph.byte_index)
            .collect();
    let every = glyph_starts.is_empty();
    let edge = |k: usize| k == chars.len() || every || glyph_starts.contains(&chars[k].0);
    let x = |k: usize| fragment.xs.get(k).copied().unwrap_or(0.0);
    let mut k = chars.len();
    loop {
        while k > 0 && chars[k - 1].1.is_whitespace() {
            k -= 1;
        }
        if k == 0 || (edge(k) && x(k) <= limit + 0.01) {
            break;
        }
        k -= 1;
    }
    x(k)
}

fn line_end_x(line: &Line) -> f32 {
    line.rows
        .iter()
        .map(|row| match row.row {
            Some(r) => {
                let left = row.place.x + row.layout.text_x;
                let Some(fragment) = row.layout.fragments.get(r) else {
                    return left;
                };
                let text = row
                    .layout
                    .text
                    .get(fragment.byte_range.clone())
                    .unwrap_or_default();
                let trimmed = text.trim_end().chars().count();
                left + fragment.xs.get(trimmed).copied().unwrap_or(0.0)
            }
            None => row.place.x + row.place.width,
        })
        .fold(f32::NEG_INFINITY, f32::max)
}

pub(crate) fn measure(
    editor: &Editor,
    layout: &mut DocumentLayout,
    shaper: &dyn Shaper,
    width: f32,
    theme: Theme,
    scale: f32,
    fit: FitContent,
) -> Fitted {
    let content_width = settle(
        editor,
        layout,
        shaper,
        Settings {
            width,
            theme,
            scale,
        },
    );
    let column = Column {
        width: if width >= 0.0 { width } else { 0.0 },
        content_width,
    };
    fitted(editor, layout, shaper, fit, column).fitted
}
