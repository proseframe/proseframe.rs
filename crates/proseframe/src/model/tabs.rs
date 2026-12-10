use crate::model::schema::{AttrKind, AttrSpec, AttrValue, builtin};

/// Where a tab stop puts the text after a tab: Word's left, center, right
/// and decimal tab stops (`w:tab w:val`, `tab-stops:` in the HTML Word
/// writes).
///
/// The values are logical, as [`crate::model::Alignment`]'s are: the
/// start side of a left-to-right paragraph is its left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TabKind {
    /// The text starts at the stop. Word's left (`start`) stop.
    #[default]
    Start,
    /// The text is centered on the stop. Word's center stop.
    Center,
    /// The text ends at the stop. Word's right (`end`) stop.
    End,
    /// The text's first `.` is at the stop; text with none ends at it, as
    /// at an [`TabKind::End`] stop. Word's decimal stop.
    Decimal,
}

impl TabKind {
    pub(crate) const ALL: [TabKind; 4] = [
        TabKind::Start,
        TabKind::Center,
        TabKind::End,
        TabKind::Decimal,
    ];

    pub(crate) fn stored(self) -> &'static str {
        match self {
            TabKind::Start => "start",
            TabKind::Center => "center",
            TabKind::End => "end",
            TabKind::Decimal => "decimal",
        }
    }
}

/// One tab stop of a text block: a place on its rows that a tab advances
/// the text to, and how the text after the tab sits there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStop {
    /// How far the stop is from the block's start edge, the edge its rows
    /// keep to without a first-line or hanging indent, in logical pixels
    /// (CSS pixels, 1/96 inch).
    pub position: f32,
    /// How the text after the tab sits at the stop.
    pub kind: TabKind,
}

/// A text block's own tab stops, in its [`builtin::TAB_STOPS`] attribute.
///
/// A tab goes to the first stop past where it starts. Past the last one
/// it goes to the next multiple of
/// [`crate::view::typography::Typography::tab_size`], as it does in a
/// block without stops.
///
/// Stored as a string (`From<&TabStops> for AttrValue`); read back with
/// `TabStops::try_from(value)`. The stops are kept in order of position;
/// a stop at a position that is not a positive, finite number is dropped,
/// and of two at one position the later is kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabStops(Vec<TabStop>);

impl TabStops {
    /// The stops, nearest the start edge first.
    pub fn stops(&self) -> &[TabStop] {
        &self.0
    }

    pub(crate) fn of(block: &crate::model::Block) -> TabStops {
        block
            .attr(builtin::TAB_STOPS)
            .and_then(|value| TabStops::try_from(value).ok())
            .unwrap_or_default()
    }

    pub(crate) fn spec() -> AttrSpec {
        AttrSpec::new(builtin::TAB_STOPS, AttrKind::Str).with_default("")
    }

    fn stored(&self) -> String {
        let mut out = String::new();
        for stop in &self.0 {
            if !out.is_empty() {
                out.push(',');
            }
            out.push_str(stop.kind.stored());
            out.push(' ');
            out.push_str(&rounded(stop.position));
        }
        out
    }

    fn from_stored(text: &str) -> Option<TabStops> {
        let mut stops = Vec::new();
        for entry in text.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let (kind, position) = entry.split_once(' ')?;
            let kind = TabKind::ALL
                .into_iter()
                .find(|k| k.stored().eq_ignore_ascii_case(kind.trim()))?;
            let position = position.trim().parse::<f32>().ok()?;
            stops.push(TabStop { position, kind });
        }
        Some(TabStops::from(stops))
    }
}

fn rounded(position: f32) -> String {
    let hundredths = (position * 100.0).round() / 100.0;
    let text = format!("{hundredths:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl From<Vec<TabStop>> for TabStops {
    fn from(stops: Vec<TabStop>) -> TabStops {
        let mut kept: Vec<TabStop> = Vec::with_capacity(stops.len());
        for stop in stops {
            if !(stop.position.is_finite() && stop.position > 0.0) {
                continue;
            }
            kept.retain(|other| (other.position - stop.position).abs() >= 0.005);
            kept.push(stop);
        }
        kept.sort_by(|a, b| a.position.total_cmp(&b.position));
        TabStops(kept)
    }
}

impl From<&TabStops> for AttrValue {
    fn from(stops: &TabStops) -> AttrValue {
        AttrValue::Str(stops.stored())
    }
}

impl TryFrom<&AttrValue> for TabStops {
    type Error = ();

    fn try_from(value: &AttrValue) -> Result<TabStops, ()> {
        value.as_str().and_then(TabStops::from_stored).ok_or(())
    }
}
