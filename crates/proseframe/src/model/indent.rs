use crate::model::schema::{AttrKind, AttrSpec, AttrValue, builtin};

/// How far a text block's rows after its first are set in from its first
/// row: Word's hanging indent, written in its HTML as `margin-left: 1in;
/// text-indent: -1in`. A tab on the first row stops there, as in Word.
///
/// Stored in a block's [`builtin::HANGING_INDENT`] attribute as a string
/// (`From<&HangingIndent> for AttrValue`); read back with
/// `HangingIndent::try_from(value)`. The distance is in logical pixels
/// (CSS pixels, 1/96 inch), kept to a hundredth; a distance that is not a
/// positive, finite number is no hang, stored as the empty string.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HangingIndent(f32);

impl HangingIndent {
    /// The distance, in logical pixels; 0 for a block that does not hang.
    pub fn pixels(self) -> f32 {
        self.0
    }

    pub(crate) fn of(block: &crate::model::Block) -> HangingIndent {
        block
            .attr(builtin::HANGING_INDENT)
            .and_then(|value| HangingIndent::try_from(value).ok())
            .unwrap_or_default()
    }

    pub(crate) fn spec() -> AttrSpec {
        AttrSpec::new(builtin::HANGING_INDENT, AttrKind::Str).with_default("")
    }

    fn stored(self) -> String {
        if self.0 == 0.0 {
            return String::new();
        }
        let text = format!("{:.2}", self.0);
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

impl From<f32> for HangingIndent {
    fn from(pixels: f32) -> HangingIndent {
        let hundredths = (pixels * 100.0).round() / 100.0;
        if hundredths.is_finite() && hundredths > 0.0 {
            HangingIndent(hundredths)
        } else {
            HangingIndent(0.0)
        }
    }
}

impl From<&HangingIndent> for AttrValue {
    fn from(hang: &HangingIndent) -> AttrValue {
        AttrValue::Str(hang.stored())
    }
}

impl TryFrom<&AttrValue> for HangingIndent {
    type Error = ();

    fn try_from(value: &AttrValue) -> Result<HangingIndent, ()> {
        let text = value.as_str().ok_or(())?.trim();
        if text.is_empty() {
            return Ok(HangingIndent(0.0));
        }
        text.parse::<f32>().map(HangingIndent::from).map_err(|_| ())
    }
}
