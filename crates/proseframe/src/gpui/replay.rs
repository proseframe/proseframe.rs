use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, Context, Element, ElementId, Entity,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Render, StyleRefinement,
    Window, prelude::*,
};

use crate::gpui::compat;
use crate::gpui::shaper::PaintShaper;
use crate::gpui::toolkit::GpuiSurface;
use crate::view::extension::{Extension, Slot};
use crate::view::paint::Part;
use crate::view::seam::{Painting, PartKey, Piece};
use crate::view::typography::Typography;

pub(crate) struct Replay {
    views: Vec<(u64, Entity<PartView>)>,
    job: Rc<RefCell<Option<Job>>>,
    pub(crate) painted: Vec<(Part, bool)>,
    pub(crate) totals: ReplayTotals,
}

/// What a view's paints have done since it was made, part by part
/// (`EditorView::replay_totals`): for a host measuring what a frame
/// costs, or a test holding a frame to painting only what moved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReplayTotals {
    /// Frames painted whole: replay off, or text moving.
    pub whole: u64,
    /// Runs of the view's own drawing (the glyphs, the selection, the
    /// blocks' boxes) painted afresh in a frame painted part by part.
    pub own_painted: u64,
    /// And drawn again from the frame before.
    pub own_replayed: u64,
    /// Each slot's groups painted afresh, and drawn again, in frames painted
    /// part by part.
    pub slots: BTreeMap<Slot, (u64, u64)>,
}

impl Default for Replay {
    fn default() -> Replay {
        Replay {
            views: Vec::new(),
            job: Rc::new(RefCell::new(None)),
            painted: Vec::new(),
            totals: ReplayTotals::default(),
        }
    }
}

impl std::fmt::Debug for Replay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replay")
            .field("views", &self.views.len())
            .finish_non_exhaustive()
    }
}

pub(crate) struct Job {
    painting: Rc<Painting>,
    extensions: Vec<Box<dyn Extension>>,
    typography: Typography,
    bounds: Bounds<Pixels>,
    painted: Vec<bool>,
    animate: bool,
}

pub(crate) struct Planned(Vec<AnyElement>);

impl std::fmt::Debug for Planned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Planned").field(&self.0.len()).finish()
    }
}

impl Replay {
    pub(crate) fn plan(&mut self, parts: &[PartKey], cx: &mut App) -> Option<Planned> {
        let keys: Option<Vec<u64>> = parts.iter().map(|part| part.key).collect();
        let Some(keys) = keys.filter(|keys| !keys.is_empty()) else {
            self.views.clear();
            return None;
        };
        self.views.truncate(keys.len());
        let elements = keys
            .iter()
            .enumerate()
            .map(|(part, &key)| {
                let reused = self.views.get(part).filter(|(was, _)| *was == key);
                let view = match reused {
                    Some((_, view)) => view.clone(),
                    None => {
                        let job = self.job.clone();
                        let view = cx.new(|_| PartView { job, part });
                        if part < self.views.len() {
                            self.views[part] = (key, view.clone());
                        } else {
                            self.views.push((key, view.clone()));
                        }
                        view
                    }
                };
                AnyView::from(view)
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            })
            .collect();
        Some(Planned(elements))
    }

    pub(crate) fn prepaint(
        planned: &mut Planned,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(compat::content_mask(bounds)), |window| {
            for element in &mut planned.0 {
                element.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                element.prepaint_at(bounds.origin, window, cx);
            }
        });
    }

    pub(crate) fn job(&self) -> Rc<RefCell<Option<Job>>> {
        self.job.clone()
    }

    pub(crate) fn start(
        cell: &RefCell<Option<Job>>,
        (painting, extensions, typography): (Rc<Painting>, Vec<Box<dyn Extension>>, Typography),
        bounds: Bounds<Pixels>,
    ) {
        *cell.borrow_mut() = Some(Job {
            painted: vec![false; painting.pieces.len()],
            painting,
            extensions,
            typography,
            bounds,
            animate: false,
        });
    }

    pub(crate) fn paint_planned(
        planned: &mut Planned,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(compat::content_mask(bounds)), |window| {
            for element in &mut planned.0 {
                element.paint(window, cx);
            }
        });
    }

    pub(crate) fn finish(&mut self) -> (bool, Vec<Box<dyn Extension>>) {
        let job = self.job.borrow_mut().take().expect("the paint's job");
        self.painted = job
            .painting
            .pieces
            .iter()
            .zip(&job.painted)
            .filter_map(|((piece, _), fresh)| match piece {
                Piece::Part(part) => Some((part.clone(), *fresh)),
                Piece::Backdrop(..) | Piece::Whole => None,
            })
            .collect();
        for (part, fresh) in &self.painted {
            let (painted, replayed) = match part {
                Part::Steps(_) => (&mut self.totals.own_painted, &mut self.totals.own_replayed),
                Part::Group { slot, .. } => {
                    let (painted, replayed) = self.totals.slots.entry(*slot).or_default();
                    (painted, replayed)
                }
            };
            *if *fresh { painted } else { replayed } += 1;
        }
        (job.animate, job.extensions)
    }

    pub(crate) fn painted_whole(&mut self) {
        self.painted.clear();
        self.totals.whole += 1;
    }
}

struct PartView {
    job: Rc<RefCell<Option<Job>>>,
    part: usize,
}

impl Render for PartView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        PartElement {
            job: self.job.clone(),
            part: self.part,
        }
    }
}

struct PartElement {
    job: Rc<RefCell<Option<Job>>>,
    part: usize,
}

#[cfg(not(feature = "gpui"))]
impl gpui::IntoElement for PartElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for PartElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = gpui::Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut job = self.job.borrow_mut();
        let Some(Job {
            painting,
            extensions,
            typography,
            bounds,
            painted,
            animate,
        }) = job.as_mut()
        else {
            return;
        };
        let shaper = PaintShaper::of(window, typography.clone());
        let mut surface = GpuiSurface::new(
            window,
            cx,
            (painting.frame, painting.origin),
            *bounds,
            typography,
        );
        *animate |= painting.paint_piece(self.part, extensions, typography, &shaper, &mut surface);
        if let Some(fresh) = painted.get_mut(self.part) {
            *fresh = true;
        }
    }
}
