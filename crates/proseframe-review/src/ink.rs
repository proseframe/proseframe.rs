use proseframe::extension::Painter;
use proseframe::view::theme::{Color, Theme};

pub const UNDERLINE_DROP: f32 = 3.0;
pub const AMPLITUDE: f32 = 1.5;
pub const PERIOD: f32 = 6.0;
pub const THICKNESS: f32 = 1.5;

pub const MARKER_SIZE: f32 = 10.0;
pub const MARGIN_GAP: f32 = 8.0;
pub const MARKER_PITCH: f32 = MARKER_SIZE + 3.0;

pub const PILL_ROUNDNESS: f32 = 0.5;
pub const PILL_TEXT_SCALE: f32 = 0.82;
pub const PILL_PAD_X: f32 = 5.0;

pub const CALLOUT_BAR: f32 = 3.0;
pub const CALLOUT_PAD_Y: f32 = 10.0;
pub const CALLOUT_RADIUS: f32 = 4.0;
pub const CALLOUT_LABEL_SCALE: f32 = 0.7;
pub const CALLOUT_LABEL_GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub highlight: Color,
    pub highlight_active: Color,
    pub ink: Color,
    pub ink_active: Color,
    pub marker_ring: Color,
    pub pill: Color,
    pub pill_ink: Color,
    pub callout: Color,
    pub callout_bar: Color,
}

impl Palette {
    pub fn plain(theme: &Theme) -> Palette {
        let thin = |color: Color, alpha: f32| Color {
            a: color.a * alpha,
            ..color
        };
        Palette {
            highlight: thin(theme.selection, 0.45),
            highlight_active: thin(theme.selection, 0.9),
            ink: theme.muted,
            ink_active: theme.text,
            marker_ring: theme.background,
            pill: theme.chip_background,
            pill_ink: theme.chip_text,
            callout: theme.code_block_background,
            callout_bar: theme.muted,
        }
    }

    pub fn highlight_for(&self, active: bool) -> Color {
        if active {
            self.highlight_active
        } else {
            self.highlight
        }
    }

    pub fn ink_for(&self, active: bool) -> Color {
        if active { self.ink_active } else { self.ink }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Colors {
    host: Option<(Palette, Palette)>,
}

impl Colors {
    pub fn plain() -> Colors {
        Colors { host: None }
    }

    pub fn host(light: Palette, dark: Palette) -> Colors {
        Colors {
            host: Some((light, dark)),
        }
    }

    pub fn palette(&self, theme: &Theme) -> Palette {
        match self.host {
            None => Palette::plain(theme),
            Some((light, dark)) => {
                if theme.dark {
                    dark
                } else {
                    light
                }
            }
        }
    }
}

pub fn squiggle(x: f32, width: f32, middle: f32, color: Color, painter: &mut dyn Painter) -> usize {
    if !(width.is_finite() && width > 0.0) {
        return 0;
    }
    let half = PERIOD / 2.0;
    let mut points: Vec<(f32, f32)> = Vec::new();
    let mut along = 0.0;
    while along < width {
        points.push((x + along, middle + wave(along)));
        along += half;
    }
    if points.last().is_none_or(|(last, _)| *last < x + width) {
        points.push((x + width, middle + wave(width)));
    }
    painter.stroke_polyline(&points, THICKNESS, color);
    points.len()
}

pub fn wave(along: f32) -> f32 {
    let phase = (along / PERIOD).rem_euclid(1.0);
    AMPLITUDE * (4.0 * (phase - 0.5).abs() - 1.0)
}
