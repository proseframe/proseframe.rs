use crate::model::{Mark, Range, Result, Schema, builtin};

use crate::engine::editor::Editor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Found {
    start: usize,
    lead: usize,
    text: Range,
    end: usize,
}

struct PasteRule {
    mark: Mark,
    kind: Kind,
}

enum Kind {
    Delimited(&'static str),
    Code,
    Url,
}

impl PasteRule {
    fn find(&self, text: &[char], link_protocols: &[String]) -> Vec<Found> {
        match self.kind {
            Kind::Delimited(delim) => delimited(text, delim),
            Kind::Code => code_spans(text),
            Kind::Url => urls(text, link_protocols),
        }
    }

    fn mark_for(&self, text: &[char], found: &Found) -> Mark {
        match self.kind {
            Kind::Url => {
                let href: String = text[found.text.start..found.text.end].iter().collect();
                Mark::with_attr(builtin::LINK, "href", href)
            }
            _ => self.mark.clone(),
        }
    }
}

const ALLOWED_PROTOCOLS: &[&str] = &[
    "http", "https", "ftp", "ftps", "mailto", "tel", "callto", "sms", "cid", "xmpp",
];

pub(crate) fn is_allowed_uri(uri: &str, extra: &[String]) -> bool {
    if uri.is_empty() {
        return true;
    }
    let uri: Vec<char> = uri.chars().filter(|&c| !is_uri_whitespace(c)).collect();
    let Some(first) = uri.first() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return true;
    }
    let lower: String = uri.iter().collect::<String>().to_ascii_lowercase();
    let mut allowed = ALLOWED_PROTOCOLS
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str));
    if allowed.any(|p| {
        lower
            .strip_prefix(p)
            .is_some_and(|rest| rest.starts_with(':'))
    }) {
        return true;
    }
    let scheme_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-');
    let continues = |c: char| c.is_ascii_alphabetic() || matches!(c, '+' | '.' | '-' | ':');
    for k in 1..=uri.len() {
        if !scheme_char(uri[k - 1]) {
            break;
        }
        if uri.get(k).is_none_or(|&c| !continues(c)) {
            return true;
        }
    }
    false
}

fn is_uri_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{20}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{180e}'
            | '\u{2000}'..='\u{2029}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

pub(crate) fn is_allowed_mark(mark: &Mark, schema: &Schema) -> bool {
    mark.name != builtin::LINK
        || is_allowed_uri(mark.str_attr("href").unwrap_or(""), schema.link_protocols())
}

const TRAILING: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];

fn urls(text: &[char], extra: &[String]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < text.len() {
        if !(text[i] == ':' && text[i + 1] == '/' && text[i + 2] == '/') {
            i += 1;
            continue;
        }
        let mut start = i;
        while start > 0 && text[start - 1].is_ascii_alphanumeric() {
            start -= 1;
        }
        let protocol: String = text[start..i].iter().collect::<String>().to_lowercase();
        let allowed = ALLOWED_PROTOCOLS.contains(&protocol.as_str()) || extra.contains(&protocol);
        if start == i || !allowed {
            i += 3;
            continue;
        }
        let mut end = i + 3;
        while text
            .get(end)
            .is_some_and(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '`'))
        {
            end += 1;
        }
        while end > i + 3 && TRAILING.contains(&text[end - 1]) {
            end -= 1;
        }
        if end == i + 3 {
            i += 3;
            continue;
        }
        out.push(Found {
            start,
            lead: 0,
            text: Range::new(start, end),
            end,
        });
        i = end;
    }
    out
}

fn rules() -> Vec<PasteRule> {
    vec![
        PasteRule {
            mark: Mark::flag(builtin::STRIKETHROUGH),
            kind: Kind::Delimited("~~"),
        },
        PasteRule {
            mark: Mark::flag(builtin::LINK),
            kind: Kind::Url,
        },
        PasteRule {
            mark: Mark::flag(builtin::ITALIC),
            kind: Kind::Delimited("*"),
        },
        PasteRule {
            mark: Mark::flag(builtin::ITALIC),
            kind: Kind::Delimited("_"),
        },
        PasteRule {
            mark: Mark::flag(builtin::CODE),
            kind: Kind::Code,
        },
        PasteRule {
            mark: Mark::flag(builtin::BOLD),
            kind: Kind::Delimited("**"),
        },
        PasteRule {
            mark: Mark::flag(builtin::BOLD),
            kind: Kind::Delimited("__"),
        },
    ]
}

fn spaces_then(text: &[char], at: usize, delim: &[char]) -> bool {
    let mut i = at;
    while text.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
        if text[i.saturating_sub(1)].is_whitespace() && starts_with(text, i, delim) {
            return true;
        }
    }
    false
}

pub(crate) fn starts_with(text: &[char], at: usize, delim: &[char]) -> bool {
    text.len() >= at + delim.len() && text[at..at + delim.len()] == *delim
}

fn delimited(text: &[char], delim: &str) -> Vec<Found> {
    let d: Vec<char> = delim.chars().collect();
    let c = d[0];
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let lead = if at == 0 {
            0
        } else if text[at].is_whitespace() {
            1
        } else {
            at += 1;
            continue;
        };
        let open = at + lead;
        let inner = open + d.len();
        let close = starts_with(text, open, &d)
            .then_some(())
            .filter(|()| !spaces_then(text, inner, &d))
            .and_then(|()| (inner..text.len()).find(|&i| text[i] == c))
            .filter(|&close| close != inner && starts_with(text, close, &d))
            .filter(|&close| !spaces_then(text, close + d.len(), &d));
        let Some(close) = close else {
            at += 1;
            continue;
        };
        let end = close + d.len();
        out.push(Found {
            start: at,
            lead,
            text: Range::new(inner, close),
            end,
        });
        at = end;
    }
    out
}

fn code_spans(text: &[char]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if text[i] != '`' {
            i += 1;
            continue;
        }
        let Some(close) = (i + 1..text.len()).find(|&j| text[j] == '`') else {
            break;
        };
        if close == i + 1 || text.get(close + 1) == Some(&'`') {
            i += 1;
            continue;
        }
        if i > 0 && text[i - 1] == '`' {
            i = close + 1;
            continue;
        }
        out.push(Found {
            start: i,
            lead: 0,
            text: Range::new(i + 1, close),
            end: close + 1,
        });
        i = close + 1;
    }
    out
}

pub(crate) fn is_unicode_whitespace(c: char) -> bool {
    matches!(c as u32,
        0x0000..=0x0020 | 0x00A0 | 0x1680 | 0x180E | 0x2000..=0x2029 | 0x205F | 0x3000)
}

impl Editor {
    pub(crate) fn autolink_target(&self, index: usize, upto: usize) -> Option<(Range, Mark)> {
        if !self.config.input_rules || !self.config.formatting {
            return None;
        }
        let info = self.doc.block(index)?;
        if crate::engine::blocks::is_code_like(self.doc.schema(), &info.block) {
            return None;
        }
        let text_start = info.range.start + 1;
        let chars: Vec<char> = self.doc.block_text(index)?.chars().collect();
        let end = upto.checked_sub(text_start)?.min(chars.len());
        let word_end = (0..end)
            .rev()
            .find(|&i| !is_unicode_whitespace(chars[i]))
            .map(|i| i + 1)?;
        let word_start = (0..word_end)
            .rev()
            .find(|&i| is_unicode_whitespace(chars[i]))
            .map_or(0, |i| i + 1);
        let word = &chars[word_start..word_end];
        let found = urls(word, self.doc.schema().link_protocols());
        let [link] = found.as_slice() else {
            return None;
        };
        let whole = link.text.start == 0 && link.text.end == word.len();
        let bracketed = word.len() >= 3
            && link.text.start == 1
            && link.text.end == word.len() - 1
            && matches!((word[0], word[word.len() - 1]), ('(', ')') | ('[', ']'));
        if !whole && !bracketed {
            return None;
        }
        let range = Range::new(
            text_start + word_start + link.text.start,
            text_start + word_start + link.text.end,
        );
        let code = Mark::flag(builtin::CODE);
        if self.clipped_runs(range).iter().any(|(_, run)| {
            run.formatting.contains(&code) || run.formatting.iter().any(|m| m.name == builtin::LINK)
        }) {
            return None;
        }
        let href: String = word[link.text.start..link.text.end].iter().collect();
        Some((range, Mark::with_attr(builtin::LINK, "href", href)))
    }

    pub(crate) fn autolink_last_word(&mut self, index: usize, upto: usize) -> Result<()> {
        let Some((range, mark)) = self.autolink_target(index, upto) else {
            return Ok(());
        };
        self.grouped(|ed| ed.doc.set_mark(range, &mark, true))
    }

    pub(crate) fn run_paste_rules(&mut self, range: Range) -> Result<usize> {
        if !self.config.input_rules || !self.config.formatting || range.is_empty() {
            return Ok(range.end);
        }
        let rules = rules();
        let blocks: Vec<usize> = self
            .blocks_touched(range)
            .into_iter()
            .filter(|info| !crate::engine::blocks::is_code_like(self.doc.schema(), &info.block))
            .map(|info| info.index)
            .collect();
        let mut end = range.end;
        for index in blocks.into_iter().rev() {
            for rule in rules.iter().rev() {
                end -= self.run_paste_rule(index, Range::new(range.start, end), rule)?;
            }
        }
        Ok(end)
    }

    fn run_paste_rule(&mut self, index: usize, range: Range, rule: &PasteRule) -> Result<usize> {
        let Some(info) = self.doc.block(index) else {
            return Ok(0);
        };
        let block = info.text_range();
        let scan = Range::new(block.start.max(range.start), block.end.min(range.end));
        if scan.is_empty() {
            return Ok(0);
        }
        let Some(text) = self.doc.block_text(index) else {
            return Ok(0);
        };
        let chars: Vec<char> = text.chars().collect();
        let offset = scan.start - block.start;
        let len = scan.end - scan.start;
        if offset + len > chars.len() {
            return Ok(0);
        }
        let mut deleted = 0;
        let protocols = self.doc.schema().link_protocols();
        let found = rule.find(&chars[offset..offset + len], protocols);
        for one in found.into_iter().rev() {
            let base = scan.start;
            let text_range = Range::new(base + one.text.start, base + one.text.end);
            let code = Mark::flag(builtin::CODE);
            if rule.mark != code
                && self
                    .clipped_runs(text_range)
                    .iter()
                    .any(|(_, run)| run.formatting.contains(&code))
            {
                continue;
            }
            let match_start = base + one.start;
            let match_end = base + one.end;
            if text_range.end < match_end {
                self.doc.delete(Range::new(text_range.end, match_end))?;
                deleted += match_end - text_range.end;
            }
            if text_range.start > match_start + one.lead {
                self.doc
                    .delete(Range::new(match_start + one.lead, text_range.start))?;
                deleted += text_range.start - (match_start + one.lead);
            }
            let marked = Range::new(
                match_start + one.lead,
                match_start + one.lead + one.text.len(),
            );
            let mark = rule.mark_for(&chars[offset..offset + len], &one);
            self.doc.set_mark(marked, &mark, true)?;
        }
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn a_delimited_rule_finds_a_whole_line() {
        let found = delimited(&chars("**Test**"), "**");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, Range::new(2, 6));
        assert_eq!(found[0].end, 8);
    }

    #[test]
    fn a_star_pair_is_not_a_double_star_pair() {
        assert!(delimited(&chars("**Test**"), "*").is_empty());
        assert!(delimited(&chars("*Test*"), "**").is_empty());
    }

    #[test]
    fn a_delimited_rule_needs_a_start_or_a_space_before_it() {
        assert!(delimited(&chars("a**Test**"), "**").is_empty());
        let found = delimited(&chars("a **Test**"), "**");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].start, found[0].lead), (1, 1));
    }

    #[test]
    fn a_url_ends_at_whitespace_and_not_at_a_query() {
        let text = chars("some text https://example1.com?a=1&b=2 around an url");
        let found = urls(&text, &[]);
        assert_eq!(found.len(), 1);
        let got: String = text[found[0].text.start..found[0].text.end]
            .iter()
            .collect();
        assert_eq!(got, "https://example1.com?a=1&b=2");
    }

    #[test]
    fn a_url_drops_a_sentence_mark_and_an_unknown_protocol() {
        let text = chars("see https://example.com.");
        let found = urls(&text, &[]);
        let got: String = text[found[0].text.start..found[0].text.end]
            .iter()
            .collect();
        assert_eq!(got, "https://example.com");
        assert!(urls(&chars("javascript://alert(1)"), &[]).is_empty());
    }

    #[test]
    fn an_extra_protocol_is_found_and_allowed_and_nothing_else_is() {
        let extra = ["custom".to_owned()];
        let text = chars("see custom://thing here");
        let found = urls(&text, &extra);
        let got: String = text[found[0].text.start..found[0].text.end]
            .iter()
            .collect();
        assert_eq!(got, "custom://thing");
        assert!(urls(&text, &[]).is_empty());
        assert!(is_allowed_uri("CUSTOM:thing", &extra));
        assert!(!is_allowed_uri("custom:thing", &[]));
        assert!(!is_allowed_uri("different-custom://thing", &extra));
        assert!(!is_allowed_uri("javascript:alert(1)", &extra));
    }

    #[test]
    fn code_spans_skip_one_that_follows_a_backtick() {
        let found = code_spans(&chars("``a` and `b`"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, Range::new(10, 11));
    }
}
