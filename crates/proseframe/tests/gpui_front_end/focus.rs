use gpui::Window;

pub(crate) fn focus(handle: &gpui::FocusHandle, window: &mut Window, cx: &mut gpui::App) {
    window.focus(handle, cx);
}
