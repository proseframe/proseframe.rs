use unicode_segmentation::UnicodeSegmentation;

use crate::view::typography::TextCase;

const COMBINING_DOT_ABOVE: char = '\u{307}';

#[derive(Clone, Copy, PartialEq)]
enum Rules {
    Root,
    Turkic,
    Lithuanian,
}

impl Rules {
    fn of(language: &str) -> Rules {
        let primary = language.split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("tr") || primary.eq_ignore_ascii_case("az") {
            Rules::Turkic
        } else if primary.eq_ignore_ascii_case("lt") {
            Rules::Lithuanian
        } else {
            Rules::Root
        }
    }
}

pub(super) fn recased(text: &str, cases: &[TextCase], language: &str) -> Vec<(usize, String)> {
    if cases.iter().all(|case| *case == TextCase::None) {
        return Vec::new();
    }
    let rules = Rules::of(language);
    let chars: Vec<char> = text.chars().collect();
    let lowered: Vec<char> = if cases.contains(&TextCase::Lower) {
        text.to_lowercase().chars().collect()
    } else {
        Vec::new()
    };
    let word_starts = if cases.contains(&TextCase::Capitalize) {
        word_starts(text, chars.len())
    } else {
        Vec::new()
    };
    let mut out = Vec::new();
    let mut lower_at = 0;
    for (i, &c) in chars.iter().enumerate() {
        let lowers = if c == 'Σ' {
            1
        } else {
            c.to_lowercase().count()
        };
        let lower = lowered.get(lower_at..lower_at + lowers);
        lower_at += lowers;
        let base = base_before(&chars, i);
        let after = chars.get(i + 1).copied();
        let shown = match cases.get(i).copied().unwrap_or_default() {
            TextCase::None => None,
            TextCase::Upper => Some(upper(c, base, rules)),
            TextCase::Lower => Some(lower_of(c, (base, after), rules, lower)),
            TextCase::Capitalize => {
                let starts = |k: usize| word_starts.get(k).copied().unwrap_or(false);
                if starts(i) && c.is_lowercase() {
                    title(c, rules)
                } else if rules == Rules::Lithuanian
                    && c == COMBINING_DOT_ABOVE
                    && base.is_some_and(|(k, b)| starts(k) && soft_dotted(b))
                {
                    Some(String::new())
                } else {
                    None
                }
            }
        };
        if let Some(shown) = shown
            && !is_just(&shown, c)
        {
            out.push((i, shown));
        }
    }
    out
}

fn base_before(chars: &[char], i: usize) -> Option<(usize, char)> {
    let mut k = i;
    while k > 0 {
        k -= 1;
        if !is_combining(chars[k]) {
            return Some((k, chars[k]));
        }
        if chars[k] == COMBINING_DOT_ABOVE {
            return None;
        }
    }
    None
}

fn is_just(shown: &str, c: char) -> bool {
    let mut chars = shown.chars();
    chars.next() == Some(c) && chars.next().is_none()
}

fn word_starts(text: &str, count: usize) -> Vec<bool> {
    let mut starts = vec![false; count];
    let mut char_at = 0;
    let mut byte_at = 0;
    for (byte, _) in text.split_word_bound_indices() {
        char_at += text[byte_at..byte].chars().count();
        byte_at = byte;
        if let Some(start) = starts.get_mut(char_at) {
            *start = true;
        }
    }
    starts
}

fn upper(c: char, base: Option<(usize, char)>, rules: Rules) -> String {
    match rules {
        Rules::Turkic if c == 'i' => "İ".to_owned(),
        Rules::Lithuanian
            if c == COMBINING_DOT_ABOVE && base.is_some_and(|(_, b)| soft_dotted(b)) =>
        {
            String::new()
        }
        _ => c.to_uppercase().collect(),
    }
}

fn lower_of(
    c: char,
    (base, after): (Option<(usize, char)>, Option<char>),
    rules: Rules,
    lowered: Option<&[char]>,
) -> String {
    match rules {
        Rules::Turkic => match c {
            'I' if after == Some(COMBINING_DOT_ABOVE) => return "i".to_owned(),
            'I' => return "ı".to_owned(),
            'İ' => return "i".to_owned(),
            COMBINING_DOT_ABOVE if base.is_some_and(|(_, b)| b == 'I') => return String::new(),
            _ => {}
        },
        Rules::Lithuanian => {
            let above = after.is_some_and(combining_above);
            match c {
                'I' if above => return "i\u{307}".to_owned(),
                'J' if above => return "j\u{307}".to_owned(),
                'Į' if above => return "į\u{307}".to_owned(),
                'Ì' => return "i\u{307}\u{300}".to_owned(),
                'Í' => return "i\u{307}\u{301}".to_owned(),
                'Ĩ' => return "i\u{307}\u{303}".to_owned(),
                _ => {}
            }
        }
        Rules::Root => {}
    }
    match lowered {
        Some(lowered) => lowered.iter().collect(),
        None => c.to_lowercase().collect(),
    }
}

fn title(c: char, rules: Rules) -> Option<String> {
    if rules == Rules::Turkic && c == 'i' {
        return Some("İ".to_owned());
    }
    let special = match c {
        'ǆ' => "ǅ",
        'ǉ' => "ǈ",
        'ǌ' => "ǋ",
        'ǳ' => "ǲ",
        'ß' => "Ss",
        'ﬀ' => "Ff",
        'ﬁ' => "Fi",
        'ﬂ' => "Fl",
        'ﬃ' => "Ffi",
        'ﬄ' => "Ffl",
        'ﬅ' | 'ﬆ' => "St",
        'և' => "Եւ",
        'ﬓ' => "Մն",
        'ﬔ' => "Մե",
        'ﬕ' => "Մի",
        'ﬖ' => "Վն",
        'ﬗ' => "Մխ",
        'ᾳ' => "ᾼ",
        'ῃ' => "ῌ",
        'ῳ' => "ῼ",
        'ᾲ' => "\u{1FBA}\u{345}",
        'ᾴ' => "\u{386}\u{345}",
        'ῂ' => "\u{1FCA}\u{345}",
        'ῄ' => "\u{389}\u{345}",
        'ῲ' => "\u{1FFA}\u{345}",
        'ῴ' => "\u{38F}\u{345}",
        'ᾷ' => "\u{391}\u{342}\u{345}",
        'ῇ' => "\u{397}\u{342}\u{345}",
        'ῷ' => "\u{3A9}\u{342}\u{345}",
        '\u{10D0}'..='\u{10FA}' | '\u{10FD}'..='\u{10FF}' => return None,
        '\u{1F80}'..='\u{1F87}' | '\u{1F90}'..='\u{1F97}' | '\u{1FA0}'..='\u{1FA7}' => {
            return char::from_u32(c as u32 + 8).map(String::from);
        }
        _ => return Some(c.to_uppercase().collect()),
    };
    Some(special.to_owned())
}

fn soft_dotted(c: char) -> bool {
    matches!(c, 'i' | 'j' | 'į' | 'ɨ' | 'і' | 'ј' | 'ị' | 'ḭ')
}

fn combining_above(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{314}' | '\u{33D}'..='\u{344}' | '\u{346}' | '\u{34A}'..='\u{34C}')
}

fn is_combining(c: char) -> bool {
    matches!(
        c,
        '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str, case: TextCase, language: &str) -> String {
        let cases = vec![case; text.chars().count()];
        let changes = recased(text, &cases, language);
        let mut out = String::new();
        for (i, c) in text.chars().enumerate() {
            match changes.iter().find(|(at, _)| *at == i) {
                Some((_, shown)) => out.push_str(shown),
                None => out.push(c),
            }
        }
        out
    }

    #[test]
    fn titlecase_differs_from_uppercase_where_unicode_says() {
        for (text, want) in [
            ("ǆungla", "ǅungla"),
            ("ßa", "Ssa"),
            ("ﬁx ﬂow", "Fix Flow"),
            ("ᾳ ᾀ", "ᾼ ᾈ"),
            ("ნიკო", "ნიკო"),
            ("don't well-known", "Don't Well-Known"),
            ("(hello) 3rd", "(Hello) 3rd"),
            ("éclair ÉCLAIR", "Éclair ÉCLAIR"),
        ] {
            assert_eq!(shown(text, TextCase::Capitalize, "en"), want, "{text}");
        }
    }

    #[test]
    fn turkic_and_lithuanian_letters_follow_their_language() {
        assert_eq!(shown("iıIİ", TextCase::Upper, "tr-TR"), "İIIİ");
        assert_eq!(shown("iıIİ", TextCase::Lower, "az"), "iııi");
        assert_eq!(shown("I\u{307}", TextCase::Lower, "tr"), "i");
        assert_eq!(shown("istanbul", TextCase::Capitalize, "tr"), "İstanbul");
        assert_eq!(shown("i\u{307}\u{301}", TextCase::Upper, "lt"), "I\u{301}");
        assert_eq!(
            shown("I\u{300}Í", TextCase::Lower, "lt"),
            "i\u{307}\u{300}i\u{307}\u{301}"
        );
        assert_eq!(shown("iI", TextCase::Upper, "en"), "II");
        assert_eq!(shown("İ", TextCase::Lower, "en"), "i\u{307}");
    }
}
