use crate::model::schema::{AttrKind, AttrSpec, AttrValue, builtin};

/// How a text block sets its rows: CSS `text-align` and
/// `text-align-last`, and Word's paragraph alignment (`w:jc`).
///
/// The values are logical, as CSS's `start` and `end` are: the start
/// side of a left-to-right paragraph is its left.
///
/// Stored as a string in the block's [`builtin::ALIGN`] attribute
/// (`From<Alignment> for AttrValue`); read back with
/// `Alignment::try_from(value)`. A block without the attribute is
/// [`Alignment::Start`], the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Alignment {
    /// Every row from the start edge: left in a left-to-right paragraph.
    /// CSS `start` (`left`), Word's `start` (`left`).
    #[default]
    Start,
    /// Every row centered in the column. CSS and Word `center`.
    Center,
    /// Every row against the end edge: right in a left-to-right
    /// paragraph. CSS `end` (`right`), Word's `end` (`right`).
    End,
    /// Every row but the last spread to both edges, the space between
    /// its words widened; the last row, and a row that ends in a line
    /// break, from the start edge. CSS `justify`, Word's `both`.
    Justify,
    /// Every row spread to both edges, the last one too. CSS
    /// `justify-all` (`text-align: justify` with `text-align-last:
    /// justify`), Word's `distribute`.
    JustifyAll,
}

impl Alignment {
    pub(crate) const ALL: [Alignment; 5] = [
        Alignment::Start,
        Alignment::Center,
        Alignment::End,
        Alignment::Justify,
        Alignment::JustifyAll,
    ];

    pub(crate) fn stored(self) -> &'static str {
        match self {
            Alignment::Start => "start",
            Alignment::Center => "center",
            Alignment::End => "end",
            Alignment::Justify => "justify",
            Alignment::JustifyAll => "justify-all",
        }
    }

    pub(crate) fn from_stored(text: &str) -> Option<Alignment> {
        Alignment::ALL.into_iter().find(|a| a.stored() == text)
    }

    pub(crate) fn of(block: &crate::model::Block) -> Alignment {
        block
            .attr(builtin::ALIGN)
            .and_then(|value| Alignment::try_from(value).ok())
            .unwrap_or_default()
    }

    pub(crate) fn spec() -> AttrSpec {
        AttrSpec::new(
            builtin::ALIGN,
            AttrKind::Enum(
                Alignment::ALL
                    .iter()
                    .map(|a| a.stored().to_owned())
                    .collect(),
            ),
        )
        .with_default(Alignment::Start.stored())
    }
}

impl From<Alignment> for AttrValue {
    fn from(alignment: Alignment) -> AttrValue {
        AttrValue::Str(alignment.stored().to_owned())
    }
}

impl TryFrom<&AttrValue> for Alignment {
    type Error = ();

    fn try_from(value: &AttrValue) -> Result<Alignment, ()> {
        value.as_str().and_then(Alignment::from_stored).ok_or(())
    }
}
