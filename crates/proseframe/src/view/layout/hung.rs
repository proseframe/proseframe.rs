use unicode_bidi::Level;

use crate::view::shaper::{ShapeRequest, Shaper};
use crate::view::typography::{HangEnd, HangingPunctuation};

use super::Piece;

pub(super) fn opens(c: char) -> bool {
    quote(c)
        || matches!(
            c,
            '\u{28}'
                | '\u{5B}'
                | '\u{7B}'
                | '\u{F3A}'
                | '\u{F3C}'
                | '\u{169B}'
                | '\u{201A}'
                | '\u{201E}'
                | '\u{2045}'
                | '\u{207D}'
                | '\u{208D}'
                | '\u{2308}'
                | '\u{230A}'
                | '\u{2329}'
                | '\u{2768}'
                | '\u{276A}'
                | '\u{276C}'
                | '\u{276E}'
                | '\u{2770}'
                | '\u{2772}'
                | '\u{2774}'
                | '\u{27C5}'
                | '\u{27E6}'
                | '\u{27E8}'
                | '\u{27EA}'
                | '\u{27EC}'
                | '\u{27EE}'
                | '\u{2983}'
                | '\u{2985}'
                | '\u{2987}'
                | '\u{2989}'
                | '\u{298B}'
                | '\u{298D}'
                | '\u{298F}'
                | '\u{2991}'
                | '\u{2993}'
                | '\u{2995}'
                | '\u{2997}'
                | '\u{29D8}'
                | '\u{29DA}'
                | '\u{29FC}'
                | '\u{2E22}'
                | '\u{2E24}'
                | '\u{2E26}'
                | '\u{2E28}'
                | '\u{2E42}'
                | '\u{2E55}'
                | '\u{2E57}'
                | '\u{2E59}'
                | '\u{2E5B}'
                | '\u{3008}'
                | '\u{300A}'
                | '\u{300C}'
                | '\u{300E}'
                | '\u{3010}'
                | '\u{3014}'
                | '\u{3016}'
                | '\u{3018}'
                | '\u{301A}'
                | '\u{301D}'
                | '\u{FD3F}'
                | '\u{FE17}'
                | '\u{FE35}'
                | '\u{FE37}'
                | '\u{FE39}'
                | '\u{FE3B}'
                | '\u{FE3D}'
                | '\u{FE3F}'
                | '\u{FE41}'
                | '\u{FE43}'
                | '\u{FE47}'
                | '\u{FE59}'
                | '\u{FE5B}'
                | '\u{FE5D}'
                | '\u{FF08}'
                | '\u{FF3B}'
                | '\u{FF5B}'
                | '\u{FF5F}'
                | '\u{FF62}'
        )
}

pub(super) fn closes(c: char) -> bool {
    quote(c)
        || matches!(
            c,
            '\u{29}'
                | '\u{5D}'
                | '\u{7D}'
                | '\u{F3B}'
                | '\u{F3D}'
                | '\u{169C}'
                | '\u{2046}'
                | '\u{207E}'
                | '\u{208E}'
                | '\u{2309}'
                | '\u{230B}'
                | '\u{232A}'
                | '\u{2769}'
                | '\u{276B}'
                | '\u{276D}'
                | '\u{276F}'
                | '\u{2771}'
                | '\u{2773}'
                | '\u{2775}'
                | '\u{27C6}'
                | '\u{27E7}'
                | '\u{27E9}'
                | '\u{27EB}'
                | '\u{27ED}'
                | '\u{27EF}'
                | '\u{2984}'
                | '\u{2986}'
                | '\u{2988}'
                | '\u{298A}'
                | '\u{298C}'
                | '\u{298E}'
                | '\u{2990}'
                | '\u{2992}'
                | '\u{2994}'
                | '\u{2996}'
                | '\u{2998}'
                | '\u{29D9}'
                | '\u{29DB}'
                | '\u{29FD}'
                | '\u{2E23}'
                | '\u{2E25}'
                | '\u{2E27}'
                | '\u{2E29}'
                | '\u{2E56}'
                | '\u{2E58}'
                | '\u{2E5A}'
                | '\u{2E5C}'
                | '\u{3009}'
                | '\u{300B}'
                | '\u{300D}'
                | '\u{300F}'
                | '\u{3011}'
                | '\u{3015}'
                | '\u{3017}'
                | '\u{3019}'
                | '\u{301B}'
                | '\u{301E}'
                ..='\u{301F}'
                    | '\u{FD3E}'
                    | '\u{FE18}'
                    | '\u{FE36}'
                    | '\u{FE38}'
                    | '\u{FE3A}'
                    | '\u{FE3C}'
                    | '\u{FE3E}'
                    | '\u{FE40}'
                    | '\u{FE42}'
                    | '\u{FE44}'
                    | '\u{FE48}'
                    | '\u{FE5A}'
                    | '\u{FE5C}'
                    | '\u{FE5E}'
                    | '\u{FF09}'
                    | '\u{FF3D}'
                    | '\u{FF5D}'
                    | '\u{FF60}'
                    | '\u{FF63}'
        )
}

fn quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\''
            | '\u{AB}'
            | '\u{BB}'
            | '\u{2018}'..='\u{2019}'
            | '\u{201B}'..='\u{201D}'
            | '\u{201F}'
            | '\u{2039}'..='\u{203A}'
            | '\u{2E02}'..='\u{2E05}'
            | '\u{2E09}'..='\u{2E0A}'
            | '\u{2E0C}'..='\u{2E0D}'
            | '\u{2E1C}'..='\u{2E1D}'
            | '\u{2E20}'..='\u{2E21}'
    )
}

pub(super) fn stops(c: char) -> bool {
    matches!(
        c,
        ',' | '.'
            | '\u{60C}'
            | '\u{6D4}'
            | '\u{3001}'
            | '\u{3002}'
            | '\u{FE50}'
            | '\u{FE51}'
            | '\u{FE52}'
            | '\u{FF0C}'
            | '\u{FF0E}'
            | '\u{FF61}'
            | '\u{FF64}'
    )
}

pub(super) fn opening(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    hanging: HangingPunctuation,
) -> f32 {
    if !hanging.first {
        return 0.0;
    }
    let mut chars = request.text.chars();
    let (Some(c), Some(next)) = (chars.next(), chars.next()) else {
        return 0.0;
    };
    if !opens(c) || next.is_whitespace() {
        return 0.0;
    }
    let piece = Piece::of(request, 0..c.len_utf8());
    let alone = shaper.shape(&ShapeRequest {
        wrap_width: f32::MAX,
        ..piece.request(request)
    });
    let width = alone
        .fragments
        .first()
        .and_then(|frag| Some(frag.xs.get(1)? - frag.xs.first()?))
        .unwrap_or(0.0);
    if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ends<'a> {
    end: HangEnd,
    close: Option<usize>,
    levels: &'a [Level],
    base: u8,
}

impl<'a> Ends<'a> {
    pub(super) const OFF: Ends<'static> = Ends {
        end: HangEnd::Never,
        close: None,
        levels: &[],
        base: 0,
    };

    pub(super) fn of(hanging: HangingPunctuation, text: &str) -> Ends<'static> {
        let close = hanging
            .last
            .then(|| {
                text.char_indices()
                    .rfind(|(_, c)| !c.is_whitespace())
                    .filter(|&(_, c)| closes(c))
                    .map(|(at, _)| at)
            })
            .flatten();
        Ends {
            end: hanging.end,
            close,
            ..Ends::OFF
        }
    }

    pub(super) fn at_levels<'b>(self, levels: &'b [Level], rtl: bool) -> Ends<'b> {
        Ends {
            end: self.end,
            close: self.close,
            levels,
            base: u8::from(rtl),
        }
    }

    fn at_its_edge(self, byte: usize) -> bool {
        self.levels
            .get(byte)
            .is_none_or(|level| level.number() == self.base)
    }

    pub(super) fn is_off(self) -> bool {
        self.end == HangEnd::Never && self.close.is_none()
    }

    pub(super) fn may_hang(self, c: char, byte: usize) -> bool {
        self.at_its_edge(byte)
            && ((self.end != HangEnd::Never && stops(c)) || (self.close == Some(byte) && closes(c)))
    }

    pub(super) fn hangs(self, c: char, byte: usize, overflows: bool) -> bool {
        if !self.at_its_edge(byte) {
            return false;
        }
        if self.close == Some(byte) && closes(c) {
            return true;
        }
        stops(c)
            && match self.end {
                HangEnd::Never => false,
                HangEnd::Allow => overflows,
                HangEnd::Force => true,
            }
    }
}
