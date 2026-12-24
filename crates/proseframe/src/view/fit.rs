//! How a view takes its height: filling the box its host gives it, or
//! fitting its content.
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

use crate::engine::Editor;
use crate::view::layout::{BlockLayout, DocumentLayout, Place, bidi};
use crate::view::paint::{ClampCut, Ellipsis, WIDE};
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
    /// column's edge, the ellipsis keeps clear: where the host's control
    /// goes. The edge is the one the line ends at: the right, or the left
    /// for a right-to-left paragraph ([`LineBox::rtl`]). Zero by default.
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
/// 0, 1 and 1.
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
    /// space after it, or the ellipsis a clamp ended it with. The right
    /// end of it, or the left end where [`Self::rtl`].
    pub end_x: f32,
    /// Whether the line belongs to a right-to-left paragraph, so that it
    /// ends on its left and a control after it goes to the left of
    /// [`Self::end_x`].
    pub rtl: bool,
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
    pub width: f32,
    pub theme: Theme,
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
    pub width: f32,
    pub content_width: f32,
}

pub(crate) struct Fit {
    pub fitted: Fitted,
    pub laid_out: usize,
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
        rtl: line_is_rtl(line),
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
        shown: None,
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
        let room = clamp.trailing_room.max(0.0) + width;
        let top = place.y + block.text_y + block.row_top(*row);
        let ellipsis_x = if block.visual.rtl {
            let x = left + row_end(block, *row, room - left);
            cut.shown = Some((x, WIDE));
            end_x = x - width;
            x - width
        } else {
            let x = left + row_end(block, *row, content_width - room - left);
            cut.shown = Some((-WIDE, x));
            end_x = x + width;
            x
        };
        cut.ellipsis = Some(Ellipsis {
            origin: (ellipsis_x, top),
            font_size,
            line_height: block.style.line_height,
            color: ink,
        });
    }
    Some((line, end_x, Cut { cut, transition }))
}

fn row_end(block: &BlockLayout, row: usize, limit: f32) -> f32 {
    let Some(fragment) = block.fragments.get(row) else {
        return 0.0;
    };
    let text = block
        .text
        .get(fragment.byte_range.clone())
        .unwrap_or_default();
    let glyph_starts: std::collections::HashSet<usize> =
        crate::view::glyphs::row_glyphs(block, 0.0, row)
            .map(|glyph| glyph.byte_index)
            .collect();
    let mut clusters: Vec<(f32, f32, bool)> = Vec::new();
    for (k, (at, c)) in text.char_indices().enumerate() {
        let (left, right) = bidi::char_edges(
            fragment,
            block.visual.row(row),
            fragment.char_range.start + k,
        );
        let starts =
            glyph_starts.is_empty() || glyph_starts.contains(&(fragment.byte_range.start + at));
        match clusters.last_mut() {
            Some(cluster) if !starts && !c.is_whitespace() => {
                *cluster = (cluster.0.min(left), cluster.1.max(right), true);
            }
            _ => clusters.push((left, right, !c.is_whitespace())),
        }
    }
    let first = fragment.xs.first().copied().unwrap_or(0.0);
    let inked = clusters.iter().filter(|cluster| cluster.2);
    if block.visual.rtl {
        inked
            .map(|cluster| cluster.0)
            .filter(|left| *left >= limit - 0.01)
            .min_by(f32::total_cmp)
            .unwrap_or_else(|| clusters.iter().map(|c| c.1).fold(first, f32::max))
    } else {
        inked
            .map(|cluster| cluster.1)
            .filter(|right| *right <= limit + 0.01)
            .max_by(f32::total_cmp)
            .unwrap_or(first)
    }
}

fn line_is_rtl(line: &Line) -> bool {
    line.rows.iter().all(|row| row.layout.visual.rtl)
}

fn line_end_x(line: &Line) -> f32 {
    let rtl = line_is_rtl(line);
    let ends = line.rows.iter().map(|row| {
        let (place, block) = (&row.place, &row.layout);
        match row.row {
            Some(r) if block.visual.rtl == rtl => {
                let limit = if rtl {
                    f32::NEG_INFINITY
                } else {
                    f32::INFINITY
                };
                place.x + block.text_x + row_end(block, r, limit)
            }
            _ if rtl => place.x,
            _ => place.x + place.width,
        }
    });
    if rtl {
        ends.fold(f32::INFINITY, f32::min)
    } else {
        ends.fold(f32::NEG_INFINITY, f32::max)
    }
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
