use crate::model::schema::{AttrKind, AttrSpec, AttrValue, builtin};

/// Which way a text block's paragraph runs: HTML's `dir` and CSS's
/// `direction`, and Word's paragraph direction (`w:bidi`).
///
/// The paragraph's direction is the base the Unicode Bidirectional
/// Algorithm (UAX #9) orders its text from: a right-to-left paragraph
/// starts at the right, sets an English phrase inside it left to right,
/// and puts its start alignment, its indents and its list marker on the
/// right. Text inside a paragraph is ordered by its characters either way,
/// so a Hebrew quotation in an English paragraph reads right to left.
///
/// Stored as a string in the block's [`builtin::DIR`] attribute
/// (`From<TextDirection> for AttrValue`); read back with
/// `TextDirection::try_from(value)`. A block without the attribute is
/// [`TextDirection::Auto`], the default.
///
/// A shaper meets it too ([`crate::adapter::front_end::shaper::ShapeRequest::direction`]):
/// the layout asks for one directional run at a time, `Ltr` or `Rtl`, and
/// for everything else `Auto`, which leaves the order to the text stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextDirection {
    /// The first strong character of the block's text decides, as HTML's
    /// `dir="auto"` does: a letter of a right-to-left script makes the
    /// paragraph right to left, any other letter left to right, and a
    /// block with neither (empty, or digits and punctuation only) is left
    /// to right.
    #[default]
    Auto,
    /// Left to right. HTML `dir="ltr"`.
    Ltr,
    /// Right to left. HTML `dir="rtl"`.
    Rtl,
}

impl TextDirection {
    pub(crate) const ALL: [TextDirection; 3] =
        [TextDirection::Auto, TextDirection::Ltr, TextDirection::Rtl];

    pub(crate) fn stored(self) -> &'static str {
        match self {
            TextDirection::Auto => "auto",
            TextDirection::Ltr => "ltr",
            TextDirection::Rtl => "rtl",
        }
    }

    pub(crate) fn from_stored(text: &str) -> Option<TextDirection> {
        TextDirection::ALL
            .into_iter()
            .find(|d| d.stored().eq_ignore_ascii_case(text.trim()))
    }

    pub(crate) fn of(block: &crate::model::Block) -> TextDirection {
        block
            .attr(builtin::DIR)
            .and_then(|value| TextDirection::try_from(value).ok())
            .unwrap_or_default()
    }

    pub(crate) fn is_rtl_paragraph(self, mono: bool, text: &str) -> bool {
        match self {
            TextDirection::Auto if mono => false,
            direction => direction.is_rtl_for(text),
        }
    }

    pub(crate) fn is_rtl_for(self, text: &str) -> bool {
        match self {
            TextDirection::Ltr => false,
            TextDirection::Rtl => true,
            TextDirection::Auto => first_strong_is_rtl(text),
        }
    }

    pub(crate) fn spec() -> AttrSpec {
        AttrSpec::new(
            builtin::DIR,
            AttrKind::Enum(
                TextDirection::ALL
                    .iter()
                    .map(|d| d.stored().to_owned())
                    .collect(),
            ),
        )
        .with_default(TextDirection::Auto.stored())
    }
}

pub(crate) fn first_strong_is_rtl(text: &str) -> bool {
    unicode_bidi::get_base_direction_full(text) == unicode_bidi::Direction::Rtl
}

impl From<TextDirection> for AttrValue {
    fn from(direction: TextDirection) -> AttrValue {
        AttrValue::Str(direction.stored().to_owned())
    }
}

impl TryFrom<&AttrValue> for TextDirection {
    type Error = ();

    fn try_from(value: &AttrValue) -> Result<TextDirection, ()> {
        value
            .as_str()
            .and_then(TextDirection::from_stored)
            .ok_or(())
    }
}
