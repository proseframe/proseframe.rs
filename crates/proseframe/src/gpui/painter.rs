use std::any::Any;

use gpui::{App, BorderStyle, Bounds, Pixels, Point, Window, point, px, quad, size};

use crate::gpui::convert::rgba;
use crate::view::extension::{Frame, Painter};
use crate::view::layout::Rect;
use crate::view::paint::Quad;

/// The painting context of one plane on a GPUI window: the window and the
/// app, the frame and the document-to-window mapping. An extension that
/// paints with GPUI itself reaches it through [`GpuiPainter::from`].
///
/// # Editing this type
///
/// [`GpuiPainter::backend`] erases this borrow's lifetime to `'static` to get
/// past `dyn Any`. That is sound only while all of these hold, and none of
/// them is checked by the compiler:
///
/// - **Nothing outside this file gets a `&mut` to the erased painter.**
///   [`GpuiPainter::from`] wraps it in a [`GpuiTarget`] whose field is
///   private and which only reborrows the window and the `App` for its
///   own lifetime. A `&mut GpuiPainter` handed out instead, at any
///   lifetime, would be unsound: the painter is invariant in its
///   lifetime, so with two painters lent at once a `mem::swap` of the two
///   would leave the longer-lived painter holding the shorter one's
///   window.
/// - **No accessor returns more than the borrow it was given.** Every
///   method of [`GpuiTarget`] ties its result to the target's lifetime,
///   which the painter's real borrow of the window outlives; one that
///   handed out the erased `&'static mut Window` would outlive the window.
/// - **No `Clone`, `Copy` or `Default`,** derived or written: any of them
///   would let a caller take a second painter — and so a second `&mut` to
///   the same window — out of the one it was lent.
/// - **The constructor stays `pub(crate)`** and every field stays private,
///   so the only `GpuiPainter` in existence is the one the view builds
///   around a live `&mut Window` for the length of one paint call.
/// - **`Erased` stays private.** It is what `backend` hands out, and a
///   `dyn Any` can only be downcast by code that can name the type, so
///   `from` below is the only downcast that can exist. Outside code
///   cannot reach the `'static` painter at all:
///
///   ```compile_fail,E0603
///   use proseframe::gpui::painter::Erased;
///   ```
///
///   nor, since `backend` does not hand out a `GpuiPainter`, can it get
///   one by downcasting to `GpuiPainter<'static>`: that downcast compiles
///   but never matches, and returns `None`.
pub struct GpuiPainter<'a> {
    window: &'a mut Window,
    cx: &'a mut App,
    frame: Frame,
    origin: (f32, f32),
    scale: f32,
}

#[repr(transparent)]
struct Erased(GpuiPainter<'static>);

/// The window behind a neutral painter, for an extension that paints
/// through GPUI itself (a path, a shader, a shaped line): what
/// [`GpuiPainter::from`] answers. It lends the window and the `App` for
/// as long as it was given the painter, and no longer.
pub struct GpuiTarget<'p>(&'p mut Erased);

impl std::fmt::Debug for GpuiPainter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuiPainter")
            .field("frame", &self.frame)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for GpuiTarget<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuiTarget").finish_non_exhaustive()
    }
}

impl<'a> GpuiPainter<'a> {
    pub(crate) fn new(
        window: &'a mut Window,
        cx: &'a mut App,
        frame: Frame,
        origin: (f32, f32),
    ) -> GpuiPainter<'a> {
        GpuiPainter {
            window,
            cx,
            frame,
            origin,
            scale: 1.0,
        }
    }

    pub(crate) fn scaled(mut self, scale: f32) -> GpuiPainter<'a> {
        self.scale = scale;
        self
    }

    fn rect(&self, r: Rect) -> Bounds<Pixels> {
        to_scaled_rect(r, self.origin, self.scale)
    }

    /// The window behind a neutral painter: what an extension that paints
    /// through GPUI itself calls first.
    ///
    /// # Panics
    ///
    /// If the view is not a GPUI one, which is a programming error: an
    /// extension written against GPUI cannot draw anything on another
    /// backend.
    pub fn from<'p>(painter: &'p mut dyn Painter) -> GpuiTarget<'p> {
        let Some(erased) = painter.backend().downcast_mut::<Erased>() else {
            panic!(
                "this Painter is not GPUI's: an extension that paints through \
                 `GpuiPainter::from` can only be installed on a GPUI view"
            );
        };
        GpuiTarget(erased)
    }

    pub(crate) fn window_and_app(&mut self) -> (&mut Window, &mut App) {
        (&mut *self.window, &mut *self.cx)
    }

    pub(crate) fn placed(&self) -> (Frame, (f32, f32)) {
        (self.frame, self.origin)
    }

    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    fn to_window_point(&self, x: f32, y: f32) -> Point<Pixels> {
        if self.scale == 1.0 {
            return point(px(x + self.origin.0), px(y + self.origin.1));
        }
        point(
            px(self.origin.0 + x * self.scale),
            px(self.origin.1 + y * self.scale),
        )
    }
}

pub(crate) fn to_scaled_rect(r: Rect, origin: (f32, f32), scale: f32) -> Bounds<Pixels> {
    if scale == 1.0 {
        return to_window_rect(r, origin);
    }
    Bounds::new(
        point(px(origin.0 + r.x * scale), px(origin.1 + r.y * scale)),
        size(px(r.width * scale), px(r.height * scale)),
    )
}

impl<'p> GpuiTarget<'p> {
    /// The window, for `paint_path`, `paint_quad` and the rest.
    pub fn window(self) -> &'p mut Window {
        &mut *self.0.0.window
    }

    /// The window and the `App` together (text painting needs both).
    pub fn window_and_app(self) -> (&'p mut Window, &'p mut App) {
        let painter = &mut self.0.0;
        (&mut *painter.window, &mut *painter.cx)
    }

    /// A document-space rectangle in window coordinates.
    pub fn to_window(&self, r: Rect) -> Bounds<Pixels> {
        self.0.0.rect(r)
    }

    /// The uniform scale everything is drawn at: 1 but for a node's image
    /// drawn scaled. A hook or a renderer that draws with GPUI itself
    /// multiplies its own lengths by it, as [`GpuiTarget::to_window`] does
    /// its rectangles.
    pub fn scale(&self) -> f32 {
        self.0.0.scale
    }

    /// A document-space point in window coordinates.
    pub fn to_window_point(&self, x: f32, y: f32) -> Point<Pixels> {
        self.0.0.to_window_point(x, y)
    }
}

pub(crate) fn to_window_rect(r: Rect, origin: (f32, f32)) -> Bounds<Pixels> {
    Bounds::new(
        point(px(r.x + origin.0), px(r.y + origin.1)),
        size(px(r.width), px(r.height)),
    )
}

pub(crate) fn to_quad(q: &Quad, origin: (f32, f32)) -> gpui::PaintQuad {
    quad(
        to_window_rect(q.rect, origin),
        px(q.radius),
        rgba(q.fill),
        px(q.border_width),
        rgba(q.border),
        if q.border_width > 0.0 {
            BorderStyle::Solid
        } else {
            BorderStyle::default()
        },
    )
}

impl GpuiPainter<'_> {
    pub(crate) fn backend(&mut self) -> &mut dyn Any {
        // SAFETY: a painter borrows the window for the length of one
        // paint call, so the type behind `dyn Any` cannot be `'static` on
        // its own and the lifetime is erased here. `Erased` is
        // `#[repr(transparent)]` over `GpuiPainter<'static>`, so this
        // transmute between two thin references only renames the pointee
        // and lengthens a lifetime that nothing can observe: `Erased` is
        // private, so the only code that can name it — and so the only
        // code that can downcast this `dyn Any` back to a painter — is
        // `GpuiPainter::from`, which hands it on only inside a
        // `GpuiTarget`, and that reborrows the window for no longer than
        // the `&mut dyn Painter` it was given, which this painter's real
        // borrow outlives.
        //
        // The other invariants this leans on are on [`GpuiPainter`]: no
        // `&mut` to the erased painter outside this file, no accessor
        // returning more than its borrow, no `Clone`/`Copy`/`Default`,
        // private fields and a `pub(crate)` constructor. Breaking any of
        // them breaks this, with no error from the compiler.
        let erased: &mut Erased = unsafe { std::mem::transmute(self) };
        erased
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::paint;
    use crate::view::theme::Color;

    #[test]
    fn a_step_s_quad_and_the_painter_s_are_the_same_gpui_quad() {
        let origin = (11.0, 23.0);
        let theme = crate::view::theme::Theme::light();
        let rect = Rect::new(2.0, 3.0, 40.0, 20.0);

        let filled = to_quad(&paint::Quad::fill(rect, theme.selection), origin);
        assert_eq!(filled.bounds, to_window_rect(rect, origin));
        assert_eq!(filled.bounds.origin, point(px(13.0), px(26.0)));
        assert_eq!(filled.corner_radii, px(0.0).into());
        assert_eq!(filled.background, rgba(theme.selection).into());
        assert_eq!(filled.border_widths, px(0.0).into());
        assert_eq!(filled.border_color, gpui::transparent_black());
        assert_eq!(filled.border_style, BorderStyle::Solid);

        let radius = 6.0;
        let rounded = to_quad(
            &paint::Quad::rounded(rect, radius, theme.code_block_background),
            origin,
        );
        assert_eq!(rounded.corner_radii, px(radius).into());
        assert_eq!(rounded.background, rgba(theme.code_block_background).into());
        assert_eq!(rounded.border_widths, px(0.0).into());

        let bordered = to_quad(
            &paint::Quad::bordered(rect, 1.0, theme.table_border),
            origin,
        );
        assert_eq!(bordered.background, rgba(Color::TRANSPARENT).into());
        assert_eq!(bordered.border_widths, px(1.0).into());
        assert_eq!(bordered.border_color, rgba(theme.table_border).into());
        assert_eq!(bordered.border_style, BorderStyle::Solid);

        assert_eq!(BorderStyle::default(), BorderStyle::Solid);
    }
}
