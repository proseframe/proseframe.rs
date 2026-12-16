#![allow(unreachable_pub)]

use std::collections::BTreeMap;

use proseframe::engine::Selection;
use proseframe::model::atoms::SENTINEL_STR;
use proseframe::model::testing;
use proseframe::model::{Block, Document, Mark, Range, Schema, builtin};
use proseframe::model::{Expansion, MarkSpec, Payload, TableId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Doc,
    P,
    H(u8),
    Pre,
    Blockquote,
    Ul,
    Ol,
    Li,
    Hr,
    Table,
    Tr,
    Cell(CellAttrs),
    Container(&'static str),
}

pub fn container_spec(name: &str) -> Option<proseframe::model::BlockSpec> {
    use proseframe::model::{AttrKind, AttrSpec, BlockSpec};
    match name {
        "aside" => Some(
            BlockSpec::container("aside")
                .instanced()
                .isolating()
                .attr(
                    AttrSpec::new("tone", AttrKind::Enum(vec!["info".into(), "warn".into()]))
                        .with_default("info"),
                )
                .attr(AttrSpec::new("label", AttrKind::Str).with_default("")),
        ),
        "section" => Some(
            BlockSpec::container("section")
                .instanced()
                .attr(AttrSpec::new("title", AttrKind::Str).with_default("")),
        ),
        "callout" => Some(
            BlockSpec::container("callout")
                .instanced()
                .defining()
                .attr(AttrSpec::new("title", AttrKind::Str).with_default("")),
        ),
        _ => None,
    }
}

pub const CONTAINERS: [&str; 3] = ["aside", "section", "callout"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellAttrs {
    pub header: bool,
    pub colspan: usize,
    pub rowspan: usize,
    pub colwidth: Vec<i64>,
}

impl CellAttrs {
    pub fn new(header: bool) -> CellAttrs {
        CellAttrs {
            header,
            colspan: 1,
            rowspan: 1,
            colwidth: Vec::new(),
        }
    }

    pub fn colspan(mut self, n: usize) -> CellAttrs {
        self.colspan = n;
        self
    }

    pub fn rowspan(mut self, n: usize) -> CellAttrs {
        self.rowspan = n;
        self
    }

    pub fn colwidth<const N: usize>(mut self, widths: [i64; N]) -> CellAttrs {
        self.colwidth = widths.into();
        self
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub children: Vec<Child>,
}

#[derive(Clone, Debug)]
pub enum Child {
    Text(String),
    Node(Node),
    Inline(Inline),
}

impl From<&str> for Child {
    fn from(s: &str) -> Child {
        Child::Text(s.to_owned())
    }
}

impl From<Node> for Child {
    fn from(n: Node) -> Child {
        Child::Node(n)
    }
}

impl From<Inline> for Child {
    fn from(i: Inline) -> Child {
        Child::Inline(i)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Inline(pub Vec<Piece>);

#[derive(Clone, Debug)]
pub enum Piece {
    Text { raw: String, marks: Vec<Mark> },
    Break { marks: Vec<Mark> },
    Image { marks: Vec<Mark> },
}

pub fn node(kind: Kind, children: Vec<Child>) -> Node {
    Node { kind, children }
}

pub fn cell(attrs: CellAttrs, children: Vec<Child>) -> Node {
    node(Kind::Cell(attrs), children)
}

pub fn c(colspan: usize, rowspan: usize) -> Node {
    spanning(false, colspan, rowspan, "x")
}

pub fn c_text(colspan: usize, rowspan: usize, text: &str) -> Node {
    spanning(false, colspan, rowspan, text)
}

pub fn h(colspan: usize, rowspan: usize) -> Node {
    spanning(true, colspan, rowspan, "x")
}

fn spanning(header: bool, colspan: usize, rowspan: usize, text: &str) -> Node {
    let attrs = CellAttrs {
        colspan,
        rowspan,
        ..CellAttrs::new(header)
    };
    cell(attrs, vec![Child::Node(para(text))])
}

fn para(text: &str) -> Node {
    let children = if text.is_empty() {
        Vec::new()
    } else {
        vec![Child::Text(text.to_owned())]
    };
    node(Kind::P, children)
}

fn plain_cell(header: bool, text: &str) -> Node {
    cell(CellAttrs::new(header), vec![Child::Node(para(text))])
}

pub fn c11() -> Node {
    c(1, 1)
}

pub fn c_empty() -> Node {
    plain_cell(false, "")
}

pub fn c_cursor() -> Node {
    plain_cell(false, "x<cursor>")
}

pub fn c_cursor_before() -> Node {
    plain_cell(false, "<cursor>x")
}

pub fn c_anchor() -> Node {
    plain_cell(false, "x<anchor>")
}

pub fn c_head() -> Node {
    plain_cell(false, "x<head>")
}

pub fn h11() -> Node {
    h(1, 1)
}

pub fn h_empty() -> Node {
    plain_cell(true, "")
}

pub fn h_cursor() -> Node {
    plain_cell(true, "x<cursor>")
}

pub fn hard_break() -> Inline {
    Inline(vec![Piece::Break { marks: Vec::new() }])
}

pub fn image() -> Inline {
    Inline(vec![Piece::Image { marks: Vec::new() }])
}

pub fn marked(mark: Mark, children: Vec<Child>) -> Inline {
    let mut out = Vec::new();
    for child in children {
        let pieces = match child {
            Child::Text(raw) => vec![Piece::Text {
                raw,
                marks: Vec::new(),
            }],
            Child::Inline(Inline(pieces)) => pieces,
            Child::Node(n) => panic!("a {:?} node cannot sit inside a mark", n.kind),
        };
        for mut piece in pieces {
            let (Piece::Text { marks, .. } | Piece::Break { marks } | Piece::Image { marks }) =
                &mut piece;
            marks.retain(|m| m.name != mark.name);
            marks.push(mark.clone());
            out.push(piece);
        }
    }
    Inline(out)
}

pub const INLINE_IMAGE: &str = "inline-image";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Text,
    Between { node: Option<Range> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub pos: usize,
    pub place: Place,
    pub cell: bool,
}

#[derive(Clone, Debug)]
pub struct FlatBlock {
    pub block: Block,
    pub runs: Vec<(String, Vec<Mark>)>,
}

#[derive(Clone, Debug)]
pub struct BuiltTable {
    pub id: String,
    pub rows: Vec<String>,
    pub cols: Vec<String>,
    pub widths: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartSelection {
    Text(Selection),
    Cells { anchor: usize, head: usize },
}

#[derive(Clone, Debug)]
pub struct Built {
    pub blocks: Vec<FlatBlock>,
    pub tables: Vec<BuiltTable>,
    pub tags: BTreeMap<String, Tag>,
    pub problems: Vec<String>,
    pub store: Store,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Store {
    #[default]
    AsBuilt,
    ExpansionOff,
    LinkNotInclusive,
}

pub const FORMATTING_MARKS: [&str; 6] = [
    builtin::BOLD,
    builtin::ITALIC,
    builtin::UNDERLINE,
    builtin::STRIKETHROUGH,
    builtin::CODE,
    builtin::LINK,
];

impl From<Node> for Built {
    fn from(root: Node) -> Built {
        Built::from_tree(root)
    }
}

impl Built {
    pub fn from_tree(root: Node) -> Built {
        let mut f = Flattener::default();
        match root.kind {
            Kind::Doc => f.wrapper(&root.children, &[], None),
            Kind::Table => f.wrapper(&[Child::Node(root)], &[], None),
            other => panic!("the root must be doc!(..) or table!(..), not {other:?}"),
        }
        if f.blocks.is_empty() {
            f.problems.push("an empty document".into());
        }
        Built {
            blocks: f.blocks,
            tables: f.tables,
            tags: f.tags,
            problems: f.problems,
            store: Store::AsBuilt,
        }
    }

    pub fn in_store(mut self, store: Store) -> Built {
        self.store = store;
        self
    }

    fn configure(&self, d: &mut Document) {
        match self.store {
            Store::AsBuilt => {}
            Store::ExpansionOff => {
                for name in FORMATTING_MARKS {
                    d.configure_expansion(name, Expansion::None);
                }
            }
            Store::LinkNotInclusive => {}
        }
    }

    pub fn tag(&self, name: &str) -> usize {
        self.tags
            .get(name)
            .unwrap_or_else(|| panic!("no <{name}> tag"))
            .pos
    }

    pub fn has_tag(&self, name: &str) -> bool {
        self.tags.contains_key(name)
    }

    pub fn schema(&self) -> Schema {
        let mut schema = Schema::builtin();
        for name in CONTAINERS {
            let prefix = format!("{name}:");
            let holds = |b: &FlatBlock| b.block.parents.iter().any(|p| p.starts_with(&prefix));
            if self.blocks.iter().any(holds) {
                schema
                    .add_block(container_spec(name).expect("a known container"))
                    .expect("the container");
            }
        }
        let has_image = |b: &FlatBlock| b.runs.iter().any(|(text, _)| text == SENTINEL_STR);
        if self.blocks.iter().any(has_image) {
            schema
                .add_mark(MarkSpec::flag(INLINE_IMAGE).atomic())
                .expect("the inline image family");
        }
        if self.store == Store::LinkNotInclusive {
            let link = schema
                .mark(builtin::LINK)
                .expect("the built-in link")
                .clone();
            schema
                .replace_mark(link.inclusive(false))
                .expect("the built-in link");
        }
        schema
    }

    pub fn document(&self) -> Document {
        assert!(
            self.problems.is_empty(),
            "not representable: {}",
            self.problems.join("; ")
        );
        let mut d = testing::fresh_with_schema(self.schema());
        self.configure(&mut d);
        for t in &self.tables {
            d.create_table(&TableId::from_string(&t.id), &t.rows, &t.cols, &t.widths)
                .expect("table");
        }
        let mut marks: Vec<(Range, Mark)> = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if i == 0 {
                d.set_block_type(0, b.block.clone()).expect("root block");
            } else {
                d.split_block(d.len(), b.block.clone()).expect("block");
            }
            for (text, run_marks) in &b.runs {
                let start = d.len();
                if text == SENTINEL_STR {
                    d.insert_atom(start, INLINE_IMAGE, &Payload::new())
                        .expect("inline image");
                } else {
                    d.insert(start, text).expect("text");
                }
                for m in run_marks {
                    match marks.iter_mut().find(|(r, k)| k == m && r.end == start) {
                        Some((r, _)) => r.end = d.len(),
                        None => marks.push((Range::new(start, d.len()), m.clone())),
                    }
                }
            }
        }
        for (range, mark) in marks {
            d.set_mark(range, &mark, true).expect("mark");
        }
        let mut d = testing::reload_with_schema(&mut d, self.schema());
        self.configure(&mut d);
        d
    }

    pub fn selection(&self) -> Selection {
        match self.start_selection() {
            StartSelection::Text(s) => s,
            StartSelection::Cells { .. } => panic!("the tags give a cell selection"),
        }
    }

    pub fn start_selection(&self) -> StartSelection {
        if let Some(cursor) = self.tags.get("cursor") {
            return StartSelection::Text(Selection::caret(cursor.pos));
        }
        if let Some(anchor) = self.tags.get("anchor") {
            let head = self.tags.get("head").map_or(anchor.pos, |h| h.pos);
            return StartSelection::Cells {
                anchor: anchor.pos,
                head,
            };
        }
        if let Some(node) = self.tags.get("node") {
            return match &node.place {
                Place::Between { node: Some(r) } if node.cell => StartSelection::Cells {
                    anchor: r.start + 1,
                    head: r.start + 1,
                },
                Place::Between { node: Some(r) } => StartSelection::Text(self.node_at(*r)),
                _ => panic!("<node> must stand before a node"),
            };
        }
        StartSelection::Text(self.text_selection())
    }

    fn text_selection(&self) -> Selection {
        let Some(a) = self.tags.get("a") else {
            return Selection::caret(1);
        };
        match &a.place {
            Place::Text => match self.tags.get("b") {
                Some(b) => Selection::new(a.pos, b.pos),
                None => Selection::caret(a.pos),
            },
            Place::Between { node: Some(r) } => self.node_at(*r),
            Place::Between { node: None } => {
                panic!("<a> is at the end of a child list: there is no node after it to select")
            }
        }
    }

    fn node_at(&self, r: Range) -> Selection {
        let schema = self.schema();
        let mut pos = 0;
        for b in &self.blocks {
            if pos == r.start {
                let atom = schema
                    .block(&b.block.type_name)
                    .is_some_and(|spec| spec.content == proseframe::model::BlockContent::Atom);
                if atom {
                    return Selection::node(r.start);
                }
                break;
            }
            pos += 1 + b
                .runs
                .iter()
                .map(|(text, _)| {
                    if text == SENTINEL_STR {
                        1
                    } else {
                        text.chars().count()
                    }
                })
                .sum::<usize>();
        }
        Selection::new(r.start.max(1), r.end)
    }
}

struct InCell {
    table: String,
    row: String,
    col: String,
    own: Option<CellAttrs>,
}

#[derive(Default)]
struct Flattener {
    blocks: Vec<FlatBlock>,
    tables: Vec<BuiltTable>,
    cell: Option<InCell>,
    tags: BTreeMap<String, Tag>,
    problems: Vec<String>,
    pos: usize,
    instances: usize,
}

impl Flattener {
    fn wrapper(&mut self, children: &[Child], chain: &[String], item: Option<&str>) {
        let mut pending: Vec<String> = Vec::new();
        let mut previous: Option<Kind> = None;
        let mut first = true;
        for child in children {
            let n = match child {
                Child::Text(raw) => {
                    let (text, tags) = strip_tags(raw);
                    if !text.is_empty() {
                        self.problems
                            .push(format!("text {text:?} directly inside a wrapper"));
                    }
                    pending.extend(tags.into_iter().map(|(name, _)| name));
                    continue;
                }
                Child::Inline(_) => {
                    self.problems
                        .push("inline content directly inside a wrapper".into());
                    continue;
                }
                Child::Node(n) => n,
            };
            if previous.as_ref() == Some(&n.kind)
                && matches!(n.kind, Kind::Blockquote | Kind::Ul | Kind::Ol)
            {
                self.problems.push(format!(
                    "(W) two adjacent {:?} wrappers are one wrapper in the flat model",
                    n.kind
                ));
            }
            previous = Some(n.kind.clone());
            let start = self.pos;
            let is_item_block = first && item.is_some();
            if is_item_block && n.kind != Kind::P {
                self.problems.push(format!(
                    "a list item must start with a paragraph (the item is that text block), found {:?}",
                    n.kind
                ));
            }
            first = false;
            let inner: Vec<String> = match item {
                Some(t) if !is_item_block => [chain, &[t.to_owned()]].concat(),
                _ => chain.to_vec(),
            };
            self.node(n, &inner, item.filter(|_| is_item_block));
            for name in pending.drain(..) {
                let node = Some(Range::new(start, self.pos));
                self.tags.insert(
                    name,
                    Tag {
                        pos: start,
                        place: Place::Between { node },
                        cell: false,
                    },
                );
            }
        }
        if previous.is_none() && (item.is_some() || !chain.is_empty()) {
            self.problems
                .push("an empty wrapper has no blocks to carry it".into());
        }
        for name in pending {
            self.tags.insert(
                name,
                Tag {
                    pos: self.pos,
                    place: Place::Between { node: None },
                    cell: false,
                },
            );
        }
    }

    fn node(&mut self, n: &Node, chain: &[String], as_item: Option<&str>) {
        match &n.kind {
            Kind::Doc => self.problems.push("doc inside doc".into()),
            Kind::Blockquote => {
                let inner = [chain, &[builtin::BLOCKQUOTE.to_owned()]].concat();
                self.wrapper(&n.children, &inner, None);
            }
            Kind::Ul | Kind::Ol => {
                let item = if n.kind == Kind::Ul {
                    builtin::BULLET_ITEM
                } else {
                    builtin::ORDERED_ITEM
                };
                self.list(&n.children, chain, item);
            }
            Kind::Li => self.problems.push("li outside ul/ol".into()),
            Kind::Table => self.table(&n.children, chain),
            Kind::Tr => self.problems.push("tr outside table".into()),
            Kind::Cell(_) => self.problems.push("td/th outside tr".into()),
            Kind::Hr => self.block(Block::new(builtin::HORIZONTAL_RULE), &[], chain),
            Kind::P => {
                let name = as_item.unwrap_or(builtin::PARAGRAPH);
                self.block(Block::new(name), &n.children, chain);
            }
            Kind::H(level) => self.block(
                Block::new(builtin::HEADING).with_attr("level", *level),
                &n.children,
                chain,
            ),
            Kind::Pre => self.block(Block::new(builtin::CODE_BLOCK), &n.children, chain),
            Kind::Container(name) => {
                self.instances += 1;
                let entry = format!("{name}:c{}", self.instances);
                let inner = [chain, &[entry]].concat();
                self.wrapper(&n.children, &inner, None);
            }
        }
    }

    fn list(&mut self, children: &[Child], chain: &[String], item: &str) {
        let mut pending: Vec<String> = Vec::new();
        let mut any = false;
        for child in children {
            match child {
                Child::Text(raw) => {
                    let (text, tags) = strip_tags(raw);
                    if !text.is_empty() {
                        self.problems
                            .push(format!("text {text:?} directly in a list"));
                    }
                    pending.extend(tags.into_iter().map(|(name, _)| name));
                }
                Child::Node(n) if n.kind == Kind::Li => {
                    any = true;
                    let start = self.pos;
                    self.wrapper(&n.children, chain, Some(item));
                    for name in pending.drain(..) {
                        let node = Some(Range::new(start, self.pos));
                        let place = Place::Between { node };
                        let cell = false;
                        self.tags.insert(
                            name,
                            Tag {
                                pos: start,
                                place,
                                cell,
                            },
                        );
                    }
                }
                _ => self.problems.push("a list holds only li!(..)".into()),
            }
        }
        if !any {
            self.problems.push("an empty list".into());
        }
        for name in pending {
            let place = Place::Between { node: None };
            let (pos, cell) = (self.pos, false);
            self.tags.insert(name, Tag { pos, place, cell });
        }
    }

    fn table(&mut self, children: &[Child], chain: &[String]) {
        if self.cell.is_some() {
            self.problems.push("a table inside a cell".into());
            return;
        }
        let id = format!("t{}", self.tables.len());
        let inner = [chain, &[builtin::TABLE.to_owned()]].concat();
        let rows: Vec<&Node> = children
            .iter()
            .filter_map(|c| match c {
                Child::Node(n) if n.kind == Kind::Tr => Some(n),
                _ => {
                    self.problems.push("a table holds only tr!(..)".into());
                    None
                }
            })
            .collect();
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); rows.len()];
        let mut widths: BTreeMap<String, i64> = BTreeMap::new();
        let mut width = 0;
        for (r, row) in rows.iter().enumerate() {
            let mut col = 0;
            let mut pending: Vec<String> = Vec::new();
            for child in &row.children {
                let (attrs, content) = match child {
                    Child::Text(raw) => {
                        let (text, tags) = strip_tags(raw);
                        if !text.is_empty() {
                            self.problems
                                .push(format!("text {text:?} directly in a row"));
                        }
                        pending.extend(tags.into_iter().map(|(name, _)| name));
                        continue;
                    }
                    Child::Node(Node {
                        kind: Kind::Cell(attrs),
                        children,
                    }) => (attrs, children),
                    _ => {
                        self.problems.push("a row holds only cells".into());
                        continue;
                    }
                };
                while taken[r].get(col).copied().unwrap_or(false) {
                    col += 1;
                }
                if r + attrs.rowspan > rows.len() {
                    self.problems
                        .push(format!("a rowspan of {} past the last row", attrs.rowspan));
                }
                for line in taken.iter_mut().skip(r).take(attrs.rowspan) {
                    if line.len() < col + attrs.colspan {
                        line.resize(col + attrs.colspan, false);
                    }
                    for slot in &mut line[col..col + attrs.colspan] {
                        if std::mem::replace(slot, true) {
                            self.problems.push("two cells overlap".into());
                        }
                    }
                }
                if !attrs.colwidth.is_empty() && attrs.colwidth.len() != attrs.colspan {
                    self.problems
                        .push("colwidth must hold one width per column covered".into());
                }
                for (k, w) in attrs.colwidth.iter().enumerate().filter(|(_, w)| **w != 0) {
                    if widths
                        .insert(format!("c{}", col + k), *w)
                        .is_some_and(|old| old != *w)
                    {
                        self.problems.push(format!(
                            "two cells give column {} different widths",
                            col + k
                        ));
                    }
                }
                let start = self.pos;
                self.cell = Some(InCell {
                    table: id.clone(),
                    row: format!("r{r}"),
                    col: format!("c{col}"),
                    own: Some(attrs.clone()),
                });
                self.wrapper(content, &inner, None);
                if self.cell.take().is_some_and(|c| c.own.is_some()) {
                    self.problems.push("a cell with no block in it".into());
                }
                for name in pending.drain(..) {
                    let place = Place::Between {
                        node: Some(Range::new(start, self.pos)),
                    };
                    let (pos, cell) = (start, true);
                    self.tags.insert(name, Tag { pos, place, cell });
                }
                col += attrs.colspan;
            }
            if !pending.is_empty() {
                self.problems.push("a tag at the end of a row".into());
            }
            width = width.max(taken[r].len());
        }
        if rows.is_empty() || width == 0 {
            self.problems.push("a table with no cells".into());
        }
        self.tables.push(BuiltTable {
            id,
            rows: (0..rows.len()).map(|r| format!("r{r}")).collect(),
            cols: (0..width).map(|c| format!("c{c}")).collect(),
            widths,
        });
    }

    fn block(&mut self, block: Block, children: &[Child], chain: &[String]) {
        let block = match &mut self.cell {
            None => block,
            Some(cell) => {
                let mut block = block
                    .with_attr("table", cell.table.as_str())
                    .with_attr("row", cell.row.as_str())
                    .with_attr("col", cell.col.as_str());
                if let Some(own) = cell.own.take() {
                    if own.rowspan != 1 {
                        block = block.with_attr("rowspan", own.rowspan as i64);
                    }
                    if own.colspan != 1 {
                        block = block.with_attr("colspan", own.colspan as i64);
                    }
                    if own.header {
                        block = block.with_attr("header", true);
                    }
                }
                block
            }
        };
        self.pos += 1;
        let mut runs: Vec<(String, Vec<Mark>)> = Vec::new();
        let push = |runs: &mut Vec<(String, Vec<Mark>)>, text: String, mut marks: Vec<Mark>| {
            if text.is_empty() {
                return;
            }
            marks.sort();
            match runs.last_mut() {
                Some((t, m)) if *m == marks && t != SENTINEL_STR => t.push_str(&text),
                _ => runs.push((text, marks)),
            }
        };
        for child in children {
            let pieces = match child {
                Child::Text(raw) => vec![Piece::Text {
                    raw: raw.clone(),
                    marks: Vec::new(),
                }],
                Child::Inline(Inline(pieces)) => pieces.clone(),
                Child::Node(n) => {
                    self.problems
                        .push(format!("a {:?} node inside a text block", n.kind));
                    continue;
                }
            };
            for piece in pieces {
                match piece {
                    Piece::Text { raw, marks } => {
                        let (text, tags) = strip_tags(&raw);
                        for (name, offset) in tags {
                            let pos = self.pos + offset;
                            let (place, cell) = (Place::Text, false);
                            self.tags.insert(name, Tag { pos, place, cell });
                        }
                        self.pos += text.chars().count();
                        push(&mut runs, text, marks);
                    }
                    Piece::Break { marks } => {
                        self.pos += 1;
                        push(&mut runs, "\n".into(), marks);
                    }
                    Piece::Image { mut marks } => {
                        self.pos += 1;
                        marks.sort();
                        runs.push((SENTINEL_STR.to_owned(), marks));
                    }
                }
            }
        }
        self.blocks.push(FlatBlock {
            block: block.with_parents(chain.iter().cloned()),
            runs,
        });
    }
}

pub fn strip_tags(raw: &str) -> (String, Vec<(String, usize)>) {
    let chars: Vec<char> = raw.chars().collect();
    let (mut out, mut tags, mut i) = (String::new(), Vec::new(), 0);
    while i < chars.len() {
        if chars[i] == '<' {
            let word = |c: &char| c.is_alphanumeric() || *c == '_';
            let end = (i + 1..chars.len()).find(|&j| !word(&chars[j]));
            if let Some(j) = end.filter(|&j| j > i + 1 && chars[j] == '>') {
                tags.push((chars[i + 1..j].iter().collect(), out.chars().count()));
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, tags)
}

impl Built {
    pub fn from_notation(text: &str) -> Built {
        let mut docs = Built::list_from_notation(text);
        assert!(
            docs.len() == 1,
            "one document, found {}: {text}",
            docs.len()
        );
        docs.remove(0)
    }

    pub fn list_from_notation(text: &str) -> Vec<Built> {
        let chars: Vec<char> = text.chars().collect();
        let mut at = 0;
        let mut out = Vec::new();
        loop {
            skip_space(&chars, &mut at);
            if at == chars.len() {
                return out;
            }
            if !out.is_empty() {
                assert!(
                    chars[at] == ',',
                    "documents are separated by commas: {text}"
                );
                at += 1;
            }
            match notation_child(&chars, &mut at) {
                Child::Node(n) if matches!(n.kind, Kind::Doc) => out.push(Built::from_tree(n)),
                other => panic!("the notation must be doc(..), found {other:?}"),
            }
        }
    }
}

fn skip_space(chars: &[char], at: &mut usize) {
    while chars.get(*at).is_some_and(|c| c.is_whitespace()) {
        *at += 1;
    }
}

pub fn notation_string(chars: &[char], at: &mut usize) -> String {
    assert_eq!(chars.get(*at), Some(&'"'), "a string starts with a quote");
    *at += 1;
    let mut s = String::new();
    loop {
        let c = *chars.get(*at).expect("an unterminated string");
        *at += 1;
        match c {
            '"' => return s,
            '\\' => {
                let e = *chars.get(*at).expect("an unterminated escape");
                *at += 1;
                match e {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    'u' => {
                        let close = chars[*at..].iter().position(|c| *c == '}');
                        let close = *at + close.expect("an unterminated \\u{..}");
                        let hex: String = chars[*at + 1..close].iter().collect();
                        let code = u32::from_str_radix(&hex, 16).expect("a \\u{hex}");
                        s.push(char::from_u32(code).expect("a character"));
                        *at = close + 1;
                    }
                    e => s.push(e),
                }
            }
            c => s.push(c),
        }
    }
}

fn notation_attrs(chars: &[char], at: &mut usize) -> Vec<(String, String)> {
    *at += 1;
    let mut out = Vec::new();
    loop {
        skip_space(chars, at);
        match chars.get(*at) {
            Some('}') => {
                *at += 1;
                return out;
            }
            Some(',') => *at += 1,
            Some(_) => {
                let start = *at;
                while chars
                    .get(*at)
                    .is_some_and(|c| c.is_alphanumeric() || *c == '_')
                {
                    *at += 1;
                }
                let key: String = chars[start..*at].iter().collect();
                skip_space(chars, at);
                assert_eq!(chars.get(*at), Some(&':'), "{key}: value");
                *at += 1;
                skip_space(chars, at);
                let value = if chars.get(*at) == Some(&'"') {
                    notation_string(chars, at)
                } else {
                    let start = *at;
                    while chars.get(*at).is_some_and(|c| c.is_ascii_digit()) {
                        *at += 1;
                    }
                    chars[start..*at].iter().collect()
                };
                out.push((key, value));
            }
            None => panic!("an unclosed {{"),
        }
    }
}

fn notation_child(chars: &[char], at: &mut usize) -> Child {
    use proseframe::model::{Mark, builtin};
    skip_space(chars, at);
    if chars.get(*at) == Some(&'"') {
        return Child::Text(notation_string(chars, at));
    }
    let start = *at;
    while chars.get(*at).is_some_and(|c| c.is_alphanumeric()) {
        *at += 1;
    }
    let name: String = chars[start..*at].iter().collect();
    skip_space(chars, at);
    let (mut attrs, mut children) = (Vec::new(), Vec::new());
    if chars.get(*at) == Some(&'(') {
        *at += 1;
        skip_space(chars, at);
        if chars.get(*at) == Some(&'{') {
            attrs = notation_attrs(chars, at);
        }
        loop {
            skip_space(chars, at);
            match chars.get(*at) {
                Some(')') => {
                    *at += 1;
                    break;
                }
                Some(',') => *at += 1,
                Some(_) => children.push(notation_child(chars, at)),
                None => panic!("an unclosed {name}("),
            }
        }
    }
    let mark = |m: &'static str, children| Child::Inline(marked(Mark::flag(m), children));
    let kind = match name.as_str() {
        "doc" => Kind::Doc,
        "p" => Kind::P,
        "h1" => Kind::H(1),
        "h2" => Kind::H(2),
        "h3" => Kind::H(3),
        "h4" => Kind::H(4),
        "h5" => Kind::H(5),
        "h6" => Kind::H(6),
        "pre" => Kind::Pre,
        "blockquote" => Kind::Blockquote,
        "ul" => Kind::Ul,
        "ol" => Kind::Ol,
        "li" => Kind::Li,
        "hr" => Kind::Hr,
        "table" => Kind::Table,
        "tr" => Kind::Tr,
        "td" | "th" => {
            let mut cell = CellAttrs::new(name == "th");
            for (key, value) in &attrs {
                let n = || value.parse().expect("a number");
                cell = match key.as_str() {
                    "colspan" => cell.colspan(n()),
                    "rowspan" => cell.rowspan(n()),
                    other => panic!("the notation reader does not know {name}'s {other}"),
                };
            }
            Kind::Cell(cell)
        }
        "aside" => Kind::Container("aside"),
        "section" => Kind::Container("section"),
        "callout" => Kind::Container("callout"),
        "c11" | "h11" | "cEmpty" | "hEmpty" => {
            let text = if name.ends_with("11") { "x" } else { "" };
            let para = node(Kind::P, vec![Child::Text(text.to_owned())]);
            return Child::Node(cell(
                CellAttrs::new(name.starts_with('h')),
                vec![Child::Node(para)],
            ));
        }
        "em" => return mark(builtin::ITALIC, children),
        "strong" => return mark(builtin::BOLD, children),
        "code" => return mark(builtin::CODE, children),
        "s" => return mark(builtin::STRIKETHROUGH, children),
        "u" => return mark(builtin::UNDERLINE, children),
        "a" => {
            let href = attrs.iter().find(|(k, _)| k == "href");
            let href = href.map_or("foo", |(_, v)| v.as_str());
            let link = Mark::with_attr(builtin::LINK, "href", href);
            return Child::Inline(marked(link, children));
        }
        "br" => return Child::Inline(hard_break()),
        "img" => return Child::Inline(image()),
        other => panic!("the notation reader does not know {other:?}"),
    };
    Child::Node(node(kind, children))
}
