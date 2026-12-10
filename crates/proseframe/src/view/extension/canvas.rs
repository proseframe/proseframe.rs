use std::any::Any;
use std::rc::Rc;

use super::{Frame, InputOwner, Painter};
use crate::model::Mark;
use crate::view::frame::MeasuredAnnotation;
use crate::view::layout::{BlockLayout, RangeRow, Rect};
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

/// One run of a mark on screen, measured ([`Canvas::marks_of`]).
#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredMark {
    /// The block it is in.
    pub block: usize,
    /// The mark, with its attribute.
    pub mark: Mark,
    /// The characters it covers, as offsets in the block's text.
    pub range: std::ops::Range<usize>,
    /// One per row it covers, in document space.
    pub rows: Vec<RangeRow>,
}

/// What an [`Extension`](super::Extension) paints onto: the view's
/// [`Painter`], and what a drawing needs to know that the painter does
/// not carry — the typography in force and this frame's annotations,
/// already measured.
///
/// A `Canvas` is a [`Painter`] itself, forwarding every verb, so a
/// drawing function written against `&mut dyn Painter` takes one as it
/// is.
#[derive(Debug)]
pub struct Canvas<'a> {
    painter: &'a mut dyn Painter,
    typography: &'a Typography,
    annotations: &'a [MeasuredAnnotation],
}

impl<'a> Canvas<'a> {
    /// A canvas over a painter. The view builds one per group it paints;
    /// a test that calls an extension's `paint` directly builds its own.
    pub fn new(
        painter: &'a mut dyn Painter,
        typography: &'a Typography,
        annotations: &'a [MeasuredAnnotation],
    ) -> Canvas<'a> {
        Canvas {
            painter,
            typography,
            annotations,
        }
    }

    /// The typography in force: the family and sizes a label is set in.
    pub fn typography(&self) -> &Typography {
        self.typography
    }

    /// The editor's colors this frame. An extension's own colors are
    /// its own style data, supplied by whoever installs it; these are
    /// what it derives plain fallbacks from, and `Theme::dark` says which
    /// appearance to pick for.
    pub fn theme(&self) -> &Theme {
        &self.painter.frame().theme
    }

    /// Who handles the input the extensions pass on, this frame.
    pub fn input_owner(&self) -> InputOwner {
        self.painter.frame().input
    }

    /// This frame's range annotations of every kind an installed bundle
    /// draws, in document order, each with its rows.
    ///
    /// Only annotations that meet the exposed blocks are here, and only
    /// rows of blocks already laid out: measuring anything more at paint
    /// time could move blocks the frame has already placed. A dangling
    /// annotation (one whose text was deleted) is never here.
    pub fn annotations(&self) -> &'a [MeasuredAnnotation] {
        self.annotations
    }

    /// [`Canvas::annotations`] of one kind.
    pub fn annotations_of<'k>(
        &self,
        kind: &'k str,
    ) -> impl Iterator<Item = &'a MeasuredAnnotation> + use<'a, 'k> {
        self.annotations.iter().filter(move |a| a.kind == kind)
    }

    /// The runs of marks named `name` in the blocks exposed this frame,
    /// in block order, each with its rows in document space: measured
    /// with each block's layout when the block was laid out, so a frame
    /// measures none again. Only marks whose look is not plain
    /// ([`crate::view::Look`]) are measured; a mark its look does not
    /// show ([`crate::view::Look::when`]) is not here.
    pub fn marks_of(&self, name: &str) -> Vec<MeasuredMark> {
        let mut out = Vec::new();
        for (index, (bx, by), layout) in self.painter.exposed_blocks() {
            for run in layout.marked.iter().filter(|run| run.mark.name == name) {
                let rows = run
                    .rows
                    .iter()
                    .map(|row| {
                        let mut measured = layout.block_range_row(row);
                        measured.row.block = *index;
                        measured.line = measured.line.translated(*bx, *by);
                        measured.ink = measured.ink.translated(*bx, *by);
                        measured.baseline += by;
                        measured
                    })
                    .collect();
                out.push(MeasuredMark {
                    block: *index,
                    mark: run.mark.clone(),
                    range: run.range.clone(),
                    rows,
                });
            }
        }
        out
    }

    /// The painter underneath, for code that wants the bare trait object
    /// back.
    pub fn painter(&mut self) -> &mut dyn Painter {
        &mut *self.painter
    }

    /// While text moves after a change of what is hidden (or an edit a
    /// host asked to animate), the motion at this frame ([`crate::view::reflow::Moment`]): ask it where a range
    /// ([`Moment::range`](crate::view::reflow::Moment::range)), a row
    /// ([`Moment::row`](crate::view::reflow::Moment::row)) or any place
    /// ([`Moment::point`](crate::view::reflow::Moment::point)) of the page
    /// before or after the change is drawn now, to make a drawing of your
    /// own follow the text. `None` while nothing moves, which is when the
    /// layout's own geometry is where everything is drawn.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn reflow(&self) -> Option<&crate::view::reflow::Moment> {
        self.painter.reflow()
    }
}

impl Painter for Canvas<'_> {
    fn frame(&self) -> &Frame {
        self.painter.frame()
    }

    fn origin(&self) -> (f32, f32) {
        self.painter.origin()
    }

    fn exposed_blocks(&self) -> &[(usize, (f32, f32), Rc<BlockLayout>)] {
        self.painter.exposed_blocks()
    }

    fn request_animation_frame(&mut self) {
        self.painter.request_animation_frame();
    }

    fn fill_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.painter.fill_rect(rect, radius, color);
    }

    fn fill_bordered_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        self.painter
            .fill_bordered_rect(rect, radius, fill, border_width, border);
    }

    fn draw_label(&mut self, rect: Rect, text: &str, family: &str, size: f32, color: Color) {
        self.painter.draw_label(rect, text, family, size, color);
    }

    fn measure_label(&self, text: &str, family: &str, size: f32) -> f32 {
        self.painter.measure_label(text, family, size)
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        self.painter.stroke_polyline(points, width, color);
    }

    fn backend(&mut self) -> &mut dyn Any {
        self.painter.backend()
    }

    #[cfg(feature = "reflow")]
    fn opacity(&self) -> f32 {
        self.painter.opacity()
    }

    #[cfg(feature = "reflow")]
    fn reflow(&self) -> Option<&crate::view::reflow::Moment> {
        self.painter.reflow()
    }
}
