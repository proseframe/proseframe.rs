use gpui::{
    App, Bounds, ContentMask, FocusHandle, Font, Hsla, Pixels, Point, ShapedLine, TextRun, Window,
};

#[cfg(feature = "gpui")]
pub(crate) use gpui::ScrollEvent;

#[cfg(not(feature = "gpui"))]
#[allow(deprecated)]
pub(crate) type ScrollEvent = gpui::ScrollWheelEvent;

#[cfg(feature = "gpui")]
pub(crate) fn focus(window: &mut Window, handle: &FocusHandle, cx: &mut App) {
    window.focus(handle, cx);
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn focus(window: &mut Window, handle: &FocusHandle, cx: &mut App) {
    call_focus(Window::focus, window, handle, cx);
}

#[cfg(not(feature = "gpui"))]
trait Call<Shape, Args> {
    type Output;
    fn call(self, args: Args) -> Self::Output;
}

#[cfg(not(feature = "gpui"))]
struct Crates;

#[cfg(not(feature = "gpui"))]
struct Zed;

/// `Window::focus(&mut self, handle)` in 0.2.2.
#[cfg(not(feature = "gpui"))]
impl<'a, F> Call<Crates, (&'a mut Window, &'a FocusHandle, &'a mut App)> for F
where
    F: FnOnce(&mut Window, &FocusHandle),
{
    type Output = ();
    fn call(self, (window, handle, _cx): (&'a mut Window, &'a FocusHandle, &'a mut App)) {
        self(window, handle)
    }
}

/// `Window::focus(&mut self, handle, cx)` in Zed's repository.
#[cfg(not(feature = "gpui"))]
impl<'a, F> Call<Zed, (&'a mut Window, &'a FocusHandle, &'a mut App)> for F
where
    F: FnOnce(&mut Window, &FocusHandle, &mut App),
{
    type Output = ();
    fn call(self, (window, handle, cx): (&'a mut Window, &'a FocusHandle, &'a mut App)) {
        self(window, handle, cx)
    }
}

#[cfg(not(feature = "gpui"))]
fn call_focus<'a, Shape>(
    method: impl Call<Shape, (&'a mut Window, &'a FocusHandle, &'a mut App), Output = ()>,
    window: &'a mut Window,
    handle: &'a FocusHandle,
    cx: &'a mut App,
) {
    method.call((window, handle, cx));
}

#[cfg(feature = "gpui")]
#[allow(clippy::needless_update)]
pub(crate) fn text_run(len: usize, font: Font, color: Hsla) -> TextRun {
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
        ..Default::default()
    }
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn text_run(len: usize, font: Font, color: Hsla) -> TextRun {
    let mut run = gpui::TextStyle::default().to_run(len);
    run.font = font;
    run.color = color;
    run.background_color = None;
    run.underline = None;
    run.strikethrough = None;
    run
}

#[cfg(feature = "gpui-fork-runs")]
pub(crate) fn line_breaks(text: &str) -> Option<Vec<usize>> {
    Some(gpui::LineWrapper::break_indices(text).collect())
}

#[cfg(not(feature = "gpui-fork-runs"))]
pub(crate) fn line_breaks(_text: &str) -> Option<Vec<usize>> {
    None
}

#[cfg(feature = "gpui-fork-runs")]
pub(crate) fn run_size(run: &gpui::ShapedRun) -> Option<Pixels> {
    run.font_size
}

#[cfg(not(feature = "gpui-fork-runs"))]
pub(crate) fn run_size(_run: &gpui::ShapedRun) -> Option<Pixels> {
    None
}

#[cfg(feature = "gpui-fork-runs")]
pub(crate) fn set_run_size(run: &mut TextRun, font_size: Pixels, baseline_shift: Pixels) {
    run.font_size = Some(font_size);
    run.baseline_shift = baseline_shift;
}

#[cfg(not(feature = "gpui-fork-runs"))]
pub(crate) fn set_run_size(_run: &mut TextRun, _font_size: Pixels, _baseline_shift: Pixels) {}

#[cfg(not(feature = "gpui-fork-runs"))]
pub(crate) fn spaced(run: TextRun, _letter_spacing: f32) -> TextRun {
    run
}

#[cfg(feature = "gpui-fork-runs")]
pub(crate) fn spaced(mut run: TextRun, letter_spacing: f32) -> TextRun {
    run.letter_spacing = gpui::px(letter_spacing);
    run
}

#[cfg(feature = "gpui-fork-runs")]
pub(crate) fn scaled_run(run: &TextRun, line: Pixels, scale: f32) -> Option<TextRun> {
    Some(TextRun {
        font_size: Some(run.font_size.unwrap_or(line) * scale),
        ..run.clone()
    })
}

#[cfg(not(feature = "gpui-fork-runs"))]
pub(crate) fn scaled_run(_run: &TextRun, _line: Pixels, _scale: f32) -> Option<TextRun> {
    None
}

#[allow(clippy::needless_update)]
pub(crate) fn content_mask(bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
    ContentMask {
        bounds,
        ..Default::default()
    }
}

#[cfg(feature = "gpui")]
pub(crate) fn glyph_number(id: gpui::GlyphId) -> u32 {
    id.0
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn glyph_number(id: gpui::GlyphId) -> u32 {
    // SAFETY: `gpui::GlyphId` is `#[repr(C)] struct GlyphId(u32)` in 0.2.x.
    unsafe { std::mem::transmute::<gpui::GlyphId, u32>(id) }
}

#[cfg(feature = "gpui")]
pub(crate) fn glyph_from_number(number: u32) -> gpui::GlyphId {
    gpui::GlyphId(number)
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn glyph_from_number(number: u32) -> gpui::GlyphId {
    // SAFETY: `gpui::GlyphId` is `#[repr(C)] struct GlyphId(u32)` in 0.2.x.
    unsafe { std::mem::transmute::<u32, gpui::GlyphId>(number) }
}

#[cfg(feature = "gpui")]
pub(crate) fn paint_line(
    line: &ShapedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = line.paint(origin, line_height, gpui::TextAlign::Left, None, window, cx);
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn paint_line(
    line: &ShapedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    call_paint(ShapedLine::paint, line, origin, line_height, window, cx);
}

#[cfg(not(feature = "gpui"))]
type PaintArgs<'a> = (
    &'a ShapedLine,
    Point<Pixels>,
    Pixels,
    &'a mut Window,
    &'a mut App,
);

/// `ShapedLine::paint(&self, origin, line_height, window, cx)` in 0.2.2.
#[cfg(not(feature = "gpui"))]
impl<'a, F, R> Call<Crates, PaintArgs<'a>> for F
where
    F: FnOnce(&ShapedLine, Point<Pixels>, Pixels, &mut Window, &mut App) -> R,
{
    type Output = R;
    fn call(self, (line, origin, line_height, window, cx): PaintArgs<'a>) -> R {
        self(line, origin, line_height, window, cx)
    }
}

/// `ShapedLine::paint(&self, origin, line_height, align, align_width,
/// window, cx)` in Zed's repository, left-aligned.
#[cfg(not(feature = "gpui"))]
impl<'a, F, R> Call<Zed, PaintArgs<'a>> for F
where
    F: FnOnce(
        &ShapedLine,
        Point<Pixels>,
        Pixels,
        gpui::TextAlign,
        Option<Pixels>,
        &mut Window,
        &mut App,
    ) -> R,
{
    type Output = R;
    fn call(self, (line, origin, line_height, window, cx): PaintArgs<'a>) -> R {
        self(
            line,
            origin,
            line_height,
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
    }
}

#[cfg(not(feature = "gpui"))]
fn call_paint<'a, Shape, R>(
    method: impl Call<Shape, PaintArgs<'a>, Output = R>,
    line: &'a ShapedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    window: &'a mut Window,
    cx: &'a mut App,
) {
    let _ = method.call((line, origin, line_height, window, cx));
}

#[cfg(feature = "gpui")]
pub(crate) fn reduce_motion(cx: &App) -> bool {
    cx.reduce_motion()
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn reduce_motion(_cx: &App) -> bool {
    false
}

#[cfg(feature = "gpui")]
pub(crate) fn a11y_active(window: &Window) -> bool {
    window.is_a11y_active()
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn a11y_active(_window: &Window) -> bool {
    false
}

#[cfg(feature = "gpui")]
pub(crate) fn drop_shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow::new(gpui::px(0.0), gpui::px(y), color)
            .blur_radius(gpui::px(blur / 2.0))
            .spread_radius(gpui::px(spread)),
    ]
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn drop_shadow(_color: Hsla, _y: f32, _blur: f32, _spread: f32) -> Vec<gpui::BoxShadow> {
    Vec::new()
}

#[cfg(feature = "gpui")]
pub(crate) fn paint_layer<R>(
    window: &mut Window,
    _bounds: Bounds<Pixels>,
    f: impl FnOnce(&mut Window) -> R,
) -> R {
    window.paint_layer(f)
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn paint_layer<R>(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    f: impl FnOnce(&mut Window) -> R,
) -> R {
    window.paint_layer(bounds, f)
}

#[cfg(feature = "gpui")]
pub(crate) fn stroke_options(line_width: f32, miter_limit: f32) -> gpui::StrokeOptions {
    gpui::StrokeOptions {
        line_width,
        miter_limit,
        ..gpui::StrokeOptions::default()
    }
}

#[cfg(not(feature = "gpui"))]
pub(crate) fn stroke_options(line_width: f32, miter_limit: f32) -> gpui::StrokeOptions {
    gpui::StrokeOptions::default()
        .with_line_width(line_width)
        .with_miter_limit(miter_limit)
}
