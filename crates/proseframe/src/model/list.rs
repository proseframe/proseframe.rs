use crate::model::schema::{AttrKind, AttrSpec, AttrValue, ListStyle, builtin};

/// What a list item's marker shows: CSS `list-style-type`, HTML's `<ol
/// type>`, Word's number format and bullet glyph.
///
/// A numbered item takes one of the five number styles, a bulleted item
/// one of the three bullet shapes. Stored as a string in the item's
/// [`builtin::MARKER`] attribute (`From<ListMarker> for AttrValue`); read
/// back with `ListMarker::try_from(value)`. An item without the attribute
/// shows the page's marker for its depth
/// ([`crate::view::typography::Typography::number_markers`] and
/// [`crate::view::typography::Typography::bullet_markers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ListMarker {
    /// `1.`, `2.`, `3.`. CSS `decimal`, HTML `type="1"`.
    Decimal,
    /// `a.`, `b.`, … `z.`, `aa.`. CSS `lower-alpha`, HTML `type="a"`.
    LowerAlpha,
    /// `A.`, `B.`, … `Z.`, `AA.`. CSS `upper-alpha`, HTML `type="A"`.
    UpperAlpha,
    /// `i.`, `ii.`, `iii.`, `iv.`. CSS `lower-roman`, HTML `type="i"`.
    /// Past 3999, and at 0, the number is shown in decimal, as CSS does.
    LowerRoman,
    /// `I.`, `II.`, `III.`, `IV.`. CSS `upper-roman`, HTML `type="I"`.
    UpperRoman,
    /// A filled round bullet, `•`. CSS `disc`.
    Disc,
    /// A hollow round bullet, `◦`. CSS `circle`.
    Circle,
    /// A filled square bullet, `▪`. CSS `square`.
    Square,
}

/// Where a numbered list item's count comes from: HTML's `<ol start>` and
/// `<li value>`, Word's "Restart numbering", "Set numbering value" and
/// "Continue numbering".
///
/// Stored in two attributes of the item, [`builtin::START`] and
/// [`builtin::CONTINUE`]; an item with neither is
/// [`ListNumbering::Counted`]. When both are present (two people set them
/// at once), the start number wins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ListNumbering {
    /// One more than the item before it at its depth, or 1 when it begins
    /// a list: after a block that is not a list item, or under a new
    /// parent item.
    #[default]
    Counted,
    /// This number, whatever came before. The items after it count on
    /// from it.
    StartAt(u32),
    /// As [`ListNumbering::Counted`], except where the item begins a
    /// list: there it counts on from the last numbered item at its depth
    /// before it, past the paragraphs and other lists between.
    Continue,
}

impl ListMarker {
    pub(crate) const NUMBERS: [ListMarker; 5] = [
        ListMarker::Decimal,
        ListMarker::LowerAlpha,
        ListMarker::UpperAlpha,
        ListMarker::LowerRoman,
        ListMarker::UpperRoman,
    ];

    pub(crate) const BULLETS: [ListMarker; 3] =
        [ListMarker::Disc, ListMarker::Circle, ListMarker::Square];

    pub(crate) const NUMBER_CYCLE: [ListMarker; 3] = [
        ListMarker::Decimal,
        ListMarker::LowerAlpha,
        ListMarker::LowerRoman,
    ];

    pub(crate) fn shown(style: ListStyle, depth: usize, block: &crate::model::Block) -> ListMarker {
        ListMarker::of(block).unwrap_or_else(|| {
            let cycle = match style {
                ListStyle::Number => ListMarker::NUMBER_CYCLE,
                ListStyle::Bullet => ListMarker::BULLETS,
            };
            cycle[depth % cycle.len()]
        })
    }

    pub(crate) fn stored(self) -> &'static str {
        match self {
            ListMarker::Decimal => "decimal",
            ListMarker::LowerAlpha => "lower-alpha",
            ListMarker::UpperAlpha => "upper-alpha",
            ListMarker::LowerRoman => "lower-roman",
            ListMarker::UpperRoman => "upper-roman",
            ListMarker::Disc => "disc",
            ListMarker::Circle => "circle",
            ListMarker::Square => "square",
        }
    }

    pub(crate) fn from_stored(text: &str) -> Option<ListMarker> {
        ListMarker::NUMBERS
            .into_iter()
            .chain(ListMarker::BULLETS)
            .find(|marker| marker.stored() == text)
    }

    pub(crate) fn counts(self) -> bool {
        ListMarker::NUMBERS.contains(&self)
    }

    pub(crate) fn of(block: &crate::model::Block) -> Option<ListMarker> {
        block
            .attr(builtin::MARKER)
            .and_then(|value| ListMarker::try_from(value).ok())
    }

    pub(crate) fn text(self, number: u32) -> String {
        let counted = match self {
            ListMarker::Disc => return "\u{2022}".to_owned(),
            ListMarker::Circle => return "\u{25E6}".to_owned(),
            ListMarker::Square => return "\u{25AA}".to_owned(),
            ListMarker::Decimal => None,
            ListMarker::LowerAlpha => alphabetic(number, b'a'),
            ListMarker::UpperAlpha => alphabetic(number, b'A'),
            ListMarker::LowerRoman => roman(number).map(|r| r.to_ascii_lowercase()),
            ListMarker::UpperRoman => roman(number),
        };
        let mut text = counted.unwrap_or_else(|| number.to_string());
        text.push('.');
        text
    }

    pub(crate) fn spec(markers: &[ListMarker]) -> AttrSpec {
        AttrSpec::new(
            builtin::MARKER,
            AttrKind::Enum(markers.iter().map(|m| m.stored().to_owned()).collect()),
        )
        .with_default(markers[0].stored())
    }
}

fn alphabetic(number: u32, first: u8) -> Option<String> {
    if number == 0 {
        return None;
    }
    let mut letters = Vec::new();
    let mut left = number;
    while left > 0 {
        left -= 1;
        letters.push(char::from(first + u8::try_from(left % 26).unwrap_or(0)));
        left /= 26;
    }
    Some(letters.into_iter().rev().collect())
}

const ROMAN_PLACES: [(u32, &str); 13] = [
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];

fn roman(number: u32) -> Option<String> {
    if !(1..=3999).contains(&number) {
        return None;
    }
    let mut out = String::new();
    let mut left = number;
    for (value, letters) in ROMAN_PLACES {
        while left >= value {
            out.push_str(letters);
            left -= value;
        }
    }
    Some(out)
}

impl ListNumbering {
    pub(crate) fn of(block: &crate::model::Block) -> ListNumbering {
        if let Some(start) = block
            .int_attr(builtin::START)
            .and_then(|n| u32::try_from(n).ok())
        {
            return ListNumbering::StartAt(start);
        }
        if block
            .attr(builtin::CONTINUE)
            .and_then(AttrValue::as_bool)
            .unwrap_or(false)
        {
            return ListNumbering::Continue;
        }
        ListNumbering::Counted
    }

    pub(crate) fn specs() -> [AttrSpec; 2] {
        [
            AttrSpec::int_range(builtin::START, 0, i64::from(u32::MAX)).with_default(1_i64),
            AttrSpec::new(builtin::CONTINUE, AttrKind::Bool).with_default(false),
        ]
    }

    pub(crate) fn numbered(self, block: &crate::model::Block) -> crate::model::Block {
        let mut next = block.clone();
        next.attrs.remove(builtin::START);
        next.attrs.remove(builtin::CONTINUE);
        match self {
            ListNumbering::Counted => {}
            ListNumbering::StartAt(n) => {
                next.attrs
                    .insert(builtin::START.to_owned(), AttrValue::Int(i64::from(n)));
            }
            ListNumbering::Continue => {
                next.attrs
                    .insert(builtin::CONTINUE.to_owned(), AttrValue::Bool(true));
            }
        }
        next
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Open {
    style: ListStyle,
    count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListCounters {
    open: Vec<Option<Open>>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CountedItem {
    pub(crate) style: ListStyle,
    pub(crate) depth: usize,
    pub(crate) numbering: ListNumbering,
}

impl ListCounters {
    pub(crate) fn clear(&mut self) {
        self.open.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    pub(crate) fn count(&mut self, item: CountedItem, before: impl FnOnce() -> Option<u32>) -> u32 {
        self.open.truncate(item.depth + 1);
        self.open.resize(item.depth + 1, None);
        let counted = self.open[item.depth]
            .filter(|open| open.style == item.style)
            .map(|open| open.count.saturating_add(1));
        let numbering = match item.style {
            ListStyle::Number => item.numbering,
            ListStyle::Bullet => ListNumbering::Counted,
        };
        let count = match (numbering, counted) {
            (ListNumbering::StartAt(start), _) => start,
            (_, Some(next)) => next,
            (ListNumbering::Continue, None) => before().map_or(1, |last| last.saturating_add(1)),
            (_, None) => 1,
        };
        self.open[item.depth] = Some(Open {
            style: item.style,
            count,
        });
        count
    }

    pub(crate) fn reopen(&mut self, style: ListStyle, depth: usize, count: u32) {
        if self.open.len() <= depth {
            self.open.resize(depth + 1, None);
        }
        self.open[depth] = Some(Open { style, count });
    }
}

impl From<ListMarker> for AttrValue {
    fn from(marker: ListMarker) -> AttrValue {
        AttrValue::Str(marker.stored().to_owned())
    }
}

impl TryFrom<&AttrValue> for ListMarker {
    type Error = ();

    fn try_from(value: &AttrValue) -> Result<ListMarker, ()> {
        value.as_str().and_then(ListMarker::from_stored).ok_or(())
    }
}
