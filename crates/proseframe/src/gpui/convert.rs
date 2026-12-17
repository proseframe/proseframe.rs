//! The boundary between the editor's own neutral types and GPUI's.

use gpui::{CursorStyle, FontStyle, Hsla, MouseButton, Pixels, Point, Rgba, WindowAppearance};

use crate::view::extension::{CursorIcon, Modifiers, PointerButton};
use crate::view::fonts::{FontDescriptor, FontWeight};
use crate::view::shaper::{FontId, GlyphId};
use crate::view::theme::{Appearance, Color, Theme};

/// An editor color as GPUI's straight RGBA: a field copy.
pub fn rgba(color: Color) -> Rgba {
    Rgba {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

/// A GPUI straight RGBA as the editor's color.
pub fn color(color: Rgba) -> Color {
    Color {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

/// An editor color as GPUI's `Hsla`, through `Rgba`.
pub fn hsla(c: Color) -> Hsla {
    rgba(c).into()
}

pub(crate) fn appearance(appearance: WindowAppearance) -> Appearance {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
    }
}

pub(crate) fn font_id(id: gpui::FontId) -> FontId {
    FontId(id.0)
}

pub(crate) fn glyph_id(id: gpui::GlyphId) -> GlyphId {
    GlyphId(crate::gpui::compat::glyph_number(id))
}

pub(crate) fn font_weight(weight: gpui::FontWeight) -> FontWeight {
    FontWeight(weight.0)
}

pub(crate) fn font_descriptor(font: &gpui::Font) -> FontDescriptor {
    FontDescriptor {
        family: font.family.to_string(),
        weight: font_weight(font.weight),
        italic: matches!(font.style, FontStyle::Italic | FontStyle::Oblique),
    }
}

pub(crate) fn modifiers(modifiers: gpui::Modifiers) -> Modifiers {
    Modifiers {
        control: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
        platform: modifiers.platform,
        function: modifiers.function,
    }
}

pub(crate) fn cursor_style(icon: CursorIcon) -> CursorStyle {
    match icon {
        CursorIcon::Arrow => CursorStyle::Arrow,
        CursorIcon::IBeam => CursorStyle::IBeam,
        CursorIcon::PointingHand => CursorStyle::PointingHand,
        CursorIcon::Crosshair => CursorStyle::Crosshair,
        CursorIcon::ResizeLeftRight => CursorStyle::ResizeLeftRight,
        CursorIcon::Grab => CursorStyle::OpenHand,
        CursorIcon::Grabbing => CursorStyle::ClosedHand,
    }
}

pub(crate) fn pointer_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Left),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Right => Some(PointerButton::Right),
        MouseButton::Navigate(_) => None,
    }
}

pub(crate) fn to_point(p: Point<Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

/// The scheme for a window appearance.
pub fn theme_for_appearance(a: WindowAppearance) -> Theme {
    Theme::for_appearance(appearance(a))
}
