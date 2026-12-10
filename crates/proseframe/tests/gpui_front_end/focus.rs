use gpui::Window;

pub(crate) fn focus(handle: &gpui::FocusHandle, window: &mut Window, cx: &mut gpui::App) {
    #[cfg(feature = "gpui")]
    window.focus(handle, cx);
    #[cfg(not(feature = "gpui"))]
    focus_by_shape(Window::focus, handle, window, cx);
}

#[cfg(not(feature = "gpui"))]
fn focus_by_shape<Shape>(
    method: impl Focus<Shape>,
    handle: &gpui::FocusHandle,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    method.focus(handle, window, cx);
}

#[cfg(not(feature = "gpui"))]
trait Focus<Shape> {
    fn focus(self, handle: &gpui::FocusHandle, window: &mut Window, cx: &mut gpui::App);
}

#[cfg(not(feature = "gpui"))]
struct Crates;

#[cfg(not(feature = "gpui"))]
struct Fork;

#[cfg(not(feature = "gpui"))]
impl<F: FnOnce(&mut Window, &gpui::FocusHandle)> Focus<Crates> for F {
    fn focus(self, handle: &gpui::FocusHandle, window: &mut Window, _cx: &mut gpui::App) {
        self(window, handle)
    }
}

#[cfg(not(feature = "gpui"))]
impl<F: FnOnce(&mut Window, &gpui::FocusHandle, &mut gpui::App)> Focus<Fork> for F {
    fn focus(self, handle: &gpui::FocusHandle, window: &mut Window, cx: &mut gpui::App) {
        self(window, handle, cx)
    }
}
