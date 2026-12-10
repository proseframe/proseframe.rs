#![allow(dead_code)]
#![allow(unreachable_pub)]

use std::collections::BTreeMap;

use proseframe::engine::{Editor, Selection};
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, Block, Document, InlineFragment, InlineSpec, MarkSpec, Payload,
    Schema, TokenRole, builtin,
};

pub fn schema_with(adjust: impl Fn(InlineSpec) -> InlineSpec) -> Schema {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("img").atomic()).unwrap();
    let specs = [
        InlineSpec::container("ig")
            .attr(AttrSpec::new("tone", AttrKind::Str).with_default(""))
            .content("text*")
            .unwrap(),
        InlineSpec::container("m").content("img text*").unwrap(),
        InlineSpec::container("g").content("(text* m)+").unwrap(),
        InlineSpec::container("fn")
            .content("text*")
            .unwrap()
            .atom(true),
    ];
    for spec in specs {
        schema.add_inline(adjust(spec)).unwrap();
    }
    schema
}

pub fn schema() -> Schema {
    schema_with(|spec| spec)
}

#[derive(Clone, Debug)]
enum Item {
    Text(String),
    Atom,
    Node {
        name: String,
        attrs: BTreeMap<String, AttrValue>,
        children: Vec<Item>,
    },
}

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn eat(&mut self, s: &str) -> bool {
        match self.rest.strip_prefix(s) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, s: &str) {
        assert!(self.eat(s), "expected {s:?} at {:?}", self.rest);
    }

    fn string(&mut self) -> String {
        self.expect("\"");
        let mut out = String::new();
        let mut chars = self.rest.char_indices();
        while let Some((k, c)) = chars.next() {
            match c {
                '\\' => out.push(chars.next().expect("an escaped character").1),
                '"' => {
                    self.rest = &self.rest[k + 1..];
                    return out;
                }
                c => out.push(c),
            }
        }
        panic!("an unclosed string");
    }

    fn name(&mut self) -> String {
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(self.rest.len());
        let name = self.rest[..end].to_owned();
        self.rest = &self.rest[end..];
        name
    }

    fn children(&mut self) -> Vec<Item> {
        let mut out = Vec::new();
        self.expect("(");
        if self.eat(")") {
            return out;
        }
        loop {
            out.push(self.item());
            if self.eat(")") {
                return out;
            }
            self.expect(", ");
        }
    }

    fn item(&mut self) -> Item {
        if self.rest.starts_with('"') {
            return Item::Text(self.string());
        }
        let name = self.name();
        if name == "img" {
            self.expect("()");
            return Item::Atom;
        }
        let mut attrs = BTreeMap::new();
        if self.eat("{") {
            let key = self.name();
            self.expect(": ");
            attrs.insert(key, AttrValue::from(self.string().as_str()));
            self.expect("}");
        }
        Item::Node {
            name,
            attrs,
            children: self.children(),
        }
    }
}

fn untag(literal: &str) -> (String, Vec<(char, usize)>) {
    let mut text = String::new();
    let mut tags = Vec::new();
    let mut rest = literal;
    let mut n = 0;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<a>") {
            tags.push(('a', n));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("<b>") {
            tags.push(('b', n));
            rest = after;
        } else {
            let c = rest.chars().next().unwrap();
            text.push(c);
            n += 1;
            rest = &rest[c.len_utf8()..];
        }
    }
    (text, tags)
}

fn fragment(items: &[Item]) -> InlineFragment {
    let mut out = InlineFragment::new();
    for item in items {
        out = match item {
            Item::Text(literal) => {
                let (text, _) = untag(literal);
                if text.is_empty() { out } else { out.text(text) }
            }
            Item::Atom => out.atom("img", Payload::new().with("text", "img")),
            Item::Node {
                name,
                attrs,
                children,
            } => out.inline(name.clone(), attrs.clone(), fragment(children)),
        };
    }
    out
}

fn tags_of(items: &[Item], mut pos: usize, tags: &mut BTreeMap<char, usize>) -> usize {
    for item in items {
        match item {
            Item::Text(literal) => {
                let (text, found) = untag(literal);
                for (tag, at) in found {
                    tags.insert(tag, pos + at);
                }
                pos += text.chars().count();
            }
            Item::Atom => pos += 1,
            Item::Node { children, .. } => pos = tags_of(children, pos + 1, tags) + 1,
        }
    }
    pos
}

pub fn parse(schema: Schema, notation: &str) -> (Document, Selection) {
    let notation = notation.trim();
    let (body, node) = match notation.rsplit_once(" NODE@") {
        Some((body, pos)) => (body, Some(pos.trim().parse::<usize>().unwrap())),
        None => (notation, None),
    };
    let mut parser = Parser { rest: body };
    let mut blocks = Vec::new();
    loop {
        assert_eq!(parser.name(), "p", "a paragraph at {:?}", parser.rest);
        blocks.push(parser.children());
        if !parser.eat(", ") {
            break;
        }
    }
    assert!(parser.rest.is_empty(), "left over: {:?}", parser.rest);
    let mut d = testing::fresh_with_schema(schema);
    let mut tags = BTreeMap::new();
    let mut start = 1;
    for (k, items) in blocks.iter().enumerate() {
        if k > 0 {
            let end = d.len();
            d.split_block(end, Block::new(builtin::PARAGRAPH)).unwrap();
            start = d.len();
        }
        let mut pos = start;
        for item in items {
            match item {
                Item::Text(literal) => {
                    let (text, _) = untag(literal);
                    d.insert(pos, &text).unwrap();
                    pos += text.chars().count();
                }
                Item::Atom => {
                    d.insert_atom(pos, "img", &Payload::new().with("text", "img"))
                        .unwrap();
                    pos += 1;
                }
                Item::Node {
                    name,
                    attrs,
                    children,
                } => {
                    let content = fragment(children);
                    d.insert_inline_with(pos, name, attrs, &content).unwrap();
                    pos = tags_of(std::slice::from_ref(item), pos, &mut BTreeMap::new());
                }
            }
        }
        tags_of(items, start, &mut tags);
    }
    let d = testing::without_history(&mut d);
    let selection = match (node, tags.get(&'a'), tags.get(&'b')) {
        (Some(pos), ..) => Selection::Node {
            pos,
            level: None,
            end: pos + 1,
        },
        (None, Some(&a), Some(&b)) => Selection::new(a, b),
        (None, Some(&a), None) => Selection::caret(a),
        (None, None, _) => Selection::caret(1),
    };
    (d, selection)
}

pub fn editor(schema: Schema, notation: &str) -> Editor {
    let (d, selection) = parse(schema, notation);
    let mut ed = Editor::with_document(
        d,
        proseframe::engine::SurfaceConfig::rich_text_for(proseframe::engine::Platform::Mac),
    );
    ed.set_selection(selection).unwrap();
    ed
}

pub fn show(ed: &Editor) -> String {
    show_with(ed.document(), Some(&ed.selection()))
}

pub fn show_with(d: &Document, selection: Option<&Selection>) -> String {
    let (anchor, head) = match selection {
        Some(&Selection::Text { anchor, head, .. }) => (Some(anchor), Some(head)),
        _ => (None, None),
    };
    let tag = |q: usize| {
        let mut out = String::new();
        if anchor == Some(q) {
            out.push_str("<a>");
        }
        if head == Some(q) && head != anchor {
            out.push_str("<b>");
        }
        out
    };
    let mut blocks = Vec::new();
    for block in d.blocks() {
        let start = block.range.start + 1;
        let text: Vec<char> = d
            .block_text(block.index)
            .unwrap_or_default()
            .chars()
            .collect();
        let end = start + text.len();
        let (inner, _) = show_inline(d, &text, start, start, end, &tag);
        blocks.push(format!("p({inner})"));
    }
    let mut out = blocks.join(", ");
    if let Some(&Selection::Node { pos, .. }) = selection {
        let index = d.block_at(pos).index;
        out.push_str(&format!(" NODE@{}", pos + index));
    }
    out
}

fn show_inline(
    d: &Document,
    text: &[char],
    base: usize,
    mut pos: usize,
    end: usize,
    tag: &dyn Fn(usize) -> String,
) -> (String, usize) {
    let mut parts: Vec<String> = Vec::new();
    let mut buf: Option<String> = None;
    let flush = |parts: &mut Vec<String>, buf: &mut Option<String>| {
        if let Some(s) = buf.take() {
            parts.push(format!("\"{s}\""));
        }
    };
    while pos < end {
        if let Some(token) = d.inline_token_at(pos)
            && token.paired
            && token.role == TokenRole::Open
        {
            let node = d.inline(&token.id).unwrap();
            let t = tag(pos);
            if !t.is_empty() {
                buf.get_or_insert_with(String::new).push_str(&t);
            }
            flush(&mut parts, &mut buf);
            let attrs = d.inline_attrs(&node.id);
            let tone = match attrs.get("tone") {
                Some(AttrValue::Str(tone)) if !tone.is_empty() => format!("{{tone: {tone:?}}}"),
                _ => String::new(),
            };
            let (inner, after) = show_inline(d, text, base, pos + 1, node.close, tag);
            parts.push(format!("{}{tone}({inner})", node.family()));
            pos = after + 1;
            continue;
        }
        if d.is_atom_at(pos) {
            let t = tag(pos);
            if !t.is_empty() {
                buf.get_or_insert_with(String::new).push_str(&t);
            }
            flush(&mut parts, &mut buf);
            parts.push("img()".to_owned());
            pos += 1;
            continue;
        }
        let c = text[pos - base];
        let s = buf.get_or_insert_with(String::new);
        s.push_str(&tag(pos));
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c => s.push(c),
        }
        pos += 1;
    }
    let t = tag(pos);
    if !t.is_empty() {
        buf.get_or_insert_with(String::new).push_str(&t);
    }
    flush(&mut parts, &mut buf);
    (parts.join(", "), pos)
}

pub fn document_of(notation: &str) -> String {
    let body = notation.trim().split(" stored=").next().unwrap();
    let (d, _) = parse(schema(), body);
    show_with(&d, None)
}
