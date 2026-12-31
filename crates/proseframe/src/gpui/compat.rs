use gpui::{Bounds, ContentMask, Font, Hsla, Pixels, TextRun};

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

#[allow(clippy::needless_update)]
pub(crate) fn content_mask(bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
    ContentMask {
        bounds,
        ..Default::default()
    }
}
