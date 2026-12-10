use proseframe::engine::Selection;
use proseframe::model::{Document, InlineChild, Mark, TokenRole, builtin};

fn mark_name(mark: &Mark) -> (usize, String) {
    match mark.name.as_str() {
        builtin::LINK => (0, "link".into()),
        builtin::ITALIC => (1, "em".into()),
        builtin::BOLD => (2, "strong".into()),
        builtin::CODE => (3, "code".into()),
        other => (4, other.to_owned()),
    }
}

fn key_at(doc: &Document, pos: usize) -> String {
    let mut marks: Vec<(usize, String)> = doc.marks_at(pos).iter().map(mark_name).collect();
    marks.sort();
    marks
        .into_iter()
        .map(|(_, name)| name)
        .collect::<Vec<_>>()
        .join(",")
}

fn wrap(key: &str, inner: String) -> String {
    if key.is_empty() {
        return inner;
    }
    key.split(',')
        .rev()
        .fold(inner, |inner, mark| format!("{mark}({inner})"))
}

struct Printer<'a> {
    doc: &'a Document,
    text: Option<(usize, usize)>,
}

impl Printer<'_> {
    fn tag(&self, pos: usize) -> String {
        let Some((anchor, head)) = self.text else {
            return String::new();
        };
        let mut out = String::new();
        if pos == anchor {
            out.push_str("<a>");
        }
        if pos == head && head != anchor {
            out.push_str("<b>");
        }
        out
    }

    fn inline(&self, from: usize, to: usize, nodes: &[proseframe::model::InlineRef]) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut buf: Option<(String, String)> = None;
        let flush = |parts: &mut Vec<String>, buf: &mut Option<(String, String)>| {
            if let Some((key, text)) = buf.take() {
                parts.push(wrap(&key, format!("\"{text}\"")));
            }
        };
        let put =
            |parts: &mut Vec<String>, buf: &mut Option<(String, String)>, key: String, s: &str| {
                match buf {
                    Some((k, text)) if *k == key => text.push_str(s),
                    _ => {
                        flush(parts, buf);
                        *buf = Some((key, s.to_owned()));
                    }
                }
            };
        let text: Vec<char> = {
            let block = self.doc.block_at(from);
            let start = block.range.start + 1;
            self.doc
                .block_text(block.index)
                .unwrap_or_default()
                .chars()
                .skip(from - start)
                .take(to - from)
                .collect()
        };
        let mut pos = from;
        while pos < to {
            let tag = self.tag(pos);
            if let Some(node) = nodes.iter().find(|n| n.open == pos) {
                if !tag.is_empty() {
                    put(&mut parts, &mut buf, String::new(), &tag);
                }
                flush(&mut parts, &mut buf);
                let inner: Vec<proseframe::model::InlineRef> = self
                    .doc
                    .inline_children(node)
                    .into_iter()
                    .filter_map(|child| match child {
                        InlineChild::Inline(r) => Some(r),
                        _ => None,
                    })
                    .collect();
                let content = self.inline(node.open + 1, node.close, &inner);
                parts.push(wrap(
                    &key_at(self.doc, node.open),
                    format!("{}({content})", node.family()),
                ));
                pos = node.close + 1;
                continue;
            }
            if self.doc.is_atom_at(pos) {
                if !tag.is_empty() {
                    put(&mut parts, &mut buf, String::new(), &tag);
                }
                flush(&mut parts, &mut buf);
                parts.push(wrap(&key_at(self.doc, pos), "img()".into()));
                pos += 1;
                continue;
            }
            let c = text[pos - from];
            if let Some(token) = self.doc.inline_token_at(pos) {
                let mark = if token.role == TokenRole::Open {
                    "⟦"
                } else {
                    "⟧"
                };
                put(&mut parts, &mut buf, String::new(), &format!("{tag}{mark}"));
                pos += 1;
                continue;
            }
            let escaped = match c {
                '"' => "\\\"".to_owned(),
                '\\' => "\\\\".to_owned(),
                c => c.to_string(),
            };
            put(
                &mut parts,
                &mut buf,
                key_at(self.doc, pos),
                &format!("{tag}{escaped}"),
            );
            pos += 1;
        }
        let tag = self.tag(to);
        if !tag.is_empty() {
            put(&mut parts, &mut buf, String::new(), &tag);
        }
        flush(&mut parts, &mut buf);
        parts.join(", ")
    }
}

pub fn show(doc: &Document, selection: Option<&Selection>) -> String {
    let text = selection.and_then(|s| match s {
        Selection::Text { .. } => Some((s.anchor(), s.head())),
        _ => None,
    });
    let printer = Printer { doc, text };
    let all = doc.inline_nodes();
    let blocks: Vec<String> = doc
        .blocks()
        .map(|info| {
            let range = info.text_range();
            let top: Vec<_> = all
                .iter()
                .filter(|n| n.block == info.index && n.depth == 0)
                .cloned()
                .collect();
            format!("p({})", printer.inline(range.start, range.end, &top))
        })
        .collect();
    let mut out = blocks.join(", ");
    if let Some(Selection::Node { pos, .. }) = selection {
        out.push_str(&format!(" NODE@{}", reference_pos(doc, *pos)));
    }
    out
}

pub fn reference_pos(doc: &Document, pos: usize) -> usize {
    pos + doc.block_at(pos).index
}

pub fn our_pos(doc: &Document, reference: usize) -> usize {
    let mut pos = reference;
    while reference_pos(doc, pos) > reference {
        pos -= 1;
    }
    pos
}

pub fn oracle(file: &str) -> String {
    let path = format!(
        "{}/tests/engine/oracle/{file}",
        std::env::var("CARGO_MANIFEST_DIR").unwrap()
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

pub fn section(out: &str, n: usize) -> Vec<String> {
    let head = format!("## {n}.");
    out.lines()
        .skip_while(|l| !l.starts_with(&head))
        .skip(1)
        .take_while(|l| !l.starts_with("## ") && !l.starts_with("# end"))
        .filter(|l| !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}
