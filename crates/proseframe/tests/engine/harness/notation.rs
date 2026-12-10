#![allow(unreachable_pub)]

use std::cell::RefCell;

use proseframe::engine::{CellSelection, Editor, Selection};
use proseframe::model::tablemap::TableMap;
use proseframe::model::{Document, Mark, builtin};
use proseframe::model::{Malformed, Span, TableId, tables::is_cell_attr};

pub fn render(doc: &Document, selection: Option<Selection>) -> String {
    render_cells(doc, selection, None)
}

pub fn shown(ed: &Editor) -> String {
    render(ed.document(), Some(ed.selection()))
}

pub fn render_cells(
    doc: &Document,
    selection: Option<Selection>,
    cells: Option<&CellSelection>,
) -> String {
    render_noting(doc, selection, cells, &RefCell::new(Vec::new()))
}

fn render_noting(
    doc: &Document,
    selection: Option<Selection>,
    cells: Option<&CellSelection>,
    orphans: &RefCell<Vec<String>>,
) -> String {
    let mut tags: Vec<(usize, &str)> = Vec::new();
    let cells = cells.or_else(|| selection.as_ref().and_then(|s| s.cells()));
    let cell_end = |cell: &proseframe::model::CellRef| {
        let map = doc.table(&cells?.table)?;
        let first = map.cell(cell)?.first_block()?;
        Some(doc.block(first)?.range.end)
    };
    if let Some(c) = cells {
        tags.extend(cell_end(&c.anchor).map(|p| (p, "<anchor>")));
        if c.head != c.anchor {
            tags.extend(cell_end(&c.head).map(|p| (p, "<head>")));
        }
    } else if let Some(s) = selection.as_ref() {
        if let Selection::Gap { pos, depth } = s {
            let gap = format!(" GAP-CURSOR@{pos}/{depth}");
            let doc = render_noting(doc, None, None, orphans);
            return doc + &gap;
        }
        tags.push((s.anchor().max(1), "<a>"));
        if !s.is_collapsed() {
            tags.push((s.head(), "<b>"));
        }
    }
    let blocks: Vec<Rendered> = doc
        .blocks()
        .map(|info| {
            let runs = doc.block_runs(info.index).unwrap_or_default();
            let mut pos = info.range.start + 1;
            let mut parts: Vec<String> = Vec::new();
            for (n, run) in runs.iter().enumerate() {
                let mut text = String::new();
                for c in run.text.chars() {
                    push_tags(&mut text, &tags, pos);
                    push_escaped(&mut text, c);
                    pos += 1;
                }
                if n + 1 == runs.len() {
                    push_tags(&mut text, &tags, pos);
                }
                let marks: Vec<&Mark> = run.formatting.iter().collect();
                let atom = run
                    .instances
                    .iter()
                    .find(|(_, kind)| **kind == proseframe::model::InstanceKind::Atomic);
                if let Some((id, _)) = atom {
                    let (before, after) = text
                        .split_once(proseframe::model::atoms::SENTINEL)
                        .unwrap_or((text.as_str(), ""));
                    let name = match id.family() {
                        super::builder::INLINE_IMAGE => "img".to_owned(),
                        other => other.to_owned(),
                    };
                    let mut atom = Vec::new();
                    if !before.is_empty() {
                        atom.push(format!("\"{before}\""));
                    }
                    atom.push(wrap_marks(format!("{name}()"), &marks));
                    if !after.is_empty() {
                        atom.push(format!("\"{after}\""));
                    }
                    parts.push(atom.join(", "));
                    continue;
                }
                parts.push(wrap_marks(format!("\"{text}\""), &marks));
            }
            if runs.is_empty() {
                let mut text = String::new();
                push_tags(&mut text, &tags, pos);
                if !text.is_empty() {
                    parts.push(format!("\"{text}\""));
                }
            }
            let b = &info.block;
            let name = match b.type_name.as_str() {
                builtin::PARAGRAPH => "p".to_owned(),
                builtin::HEADING => format!("h{}", b.int_attr("level").unwrap_or(1)),
                builtin::CODE_BLOCK => "pre".to_owned(),
                builtin::HORIZONTAL_RULE => "hr".to_owned(),
                builtin::IMAGE => "img".to_owned(),
                other => other.to_owned(),
            };
            Rendered {
                chain: b.parents.clone(),
                type_name: b.type_name.clone(),
                name,
                content: parts.join(", "),
                table: b.cell_table().map(str::to_owned),
            }
        })
        .collect();
    let mut i = 0;
    let cx = Cx {
        doc,
        orphans,
        all: &blocks,
    };
    format!("doc({})", level(&cx, &blocks, &mut i, &[]).join(", "))
}

#[derive(Clone)]
struct Rendered {
    chain: Vec<String>,
    type_name: String,
    name: String,
    content: String,
    table: Option<String>,
}

struct Cx<'a> {
    doc: &'a Document,
    orphans: &'a RefCell<Vec<String>>,
    all: &'a [Rendered],
}

fn list_name(type_name: &str) -> Option<&'static str> {
    match type_name {
        builtin::BULLET_ITEM => Some("ul"),
        builtin::ORDERED_ITEM => Some("ol"),
        _ => None,
    }
}

fn level(cx: &Cx, blocks: &[Rendered], i: &mut usize, prefix: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(b) = blocks.get(*i).filter(|b| b.chain.starts_with(prefix)) {
        if b.chain.len() > prefix.len() {
            let next = b.chain[prefix.len()].clone();
            let inner = [prefix, std::slice::from_ref(&next)].concat();
            if next == builtin::TABLE
                && let Some(id) = b.table.clone()
                && let Some(map) = cx.doc.table(&TableId::from_string(&id))
            {
                while blocks.get(*i).is_some_and(|x| {
                    x.chain.starts_with(&inner) && x.table.as_deref() == Some(id.as_str())
                }) {
                    *i += 1;
                }
                out.push(table(cx, &map, &inner));
                continue;
            }
            let nodes = level(cx, blocks, i, &inner).join(", ");
            out.push(match next.as_str() {
                builtin::BLOCKQUOTE => format!("blockquote({nodes})"),
                other
                    if crate::harness::builder::CONTAINERS.iter().any(|name| {
                        other
                            .strip_prefix(name)
                            .is_some_and(|id| id.starts_with(':'))
                    }) =>
                {
                    let name = other.split_once(':').map_or(other, |(name, _)| name);
                    format!("{name}({nodes})")
                }
                other => {
                    cx.orphans.borrow_mut().push(format!(
                        "blocks whose parent chain names a {other} that is not there: {nodes}"
                    ));
                    format!("within[{other}]({nodes})")
                }
            });
        } else if let Some(list) = list_name(&b.type_name) {
            let kind = b.type_name.clone();
            let mut items = Vec::new();
            while let Some(item) = blocks
                .get(*i)
                .filter(|x| x.chain == prefix && x.type_name == kind)
            {
                *i += 1;
                let mut nodes = vec![format!("p({})", item.content)];
                nodes.extend(level(
                    cx,
                    blocks,
                    i,
                    &[prefix, std::slice::from_ref(&kind)].concat(),
                ));
                items.push(format!("li({})", nodes.join(", ")));
            }
            out.push(format!("{list}({})", items.join(", ")));
        } else {
            *i += 1;
            out.push(
                if b.content.is_empty() && matches!(b.name.as_str(), "hr" | "img") {
                    b.name.clone()
                } else {
                    format!("{}({})", b.name, b.content)
                },
            );
        }
    }
    out
}

fn table(cx: &Cx, map: &TableMap, prefix: &[String]) -> String {
    let all = cx.all;
    let mut rows: Vec<String> = Vec::new();
    for r in 0..map.height() {
        let mut cells: Vec<String> = Vec::new();
        for cell in map.grid_cells() {
            if cell.rect.top != r {
                continue;
            }
            if cell.phantom {
                cells.push("missing".into());
                continue;
            }
            let own: Vec<Rendered> = cell.blocks.iter().map(|&b| all[b].clone()).collect();
            let content = level(cx, &own, &mut 0, prefix).join(", ");
            let (cs, rs) = (cell.colspan(), cell.rowspan());
            let letter = if cell.header { 'h' } else { 'c' };
            cells.push(match content.as_str() {
                "p(\"x\")" if (cs, rs) == (1, 1) => format!("{letter}11"),
                "p(\"x\")" => format!("{letter}({cs}, {rs})"),
                "p()" if (cs, rs) == (1, 1) => format!("{letter}Empty"),
                _ => {
                    let mut attrs = Vec::new();
                    if cs != 1 {
                        attrs.push(format!("colspan: {cs}"));
                    }
                    if rs != 1 {
                        attrs.push(format!("rowspan: {rs}"));
                    }
                    let name = if cell.header { "th" } else { "td" };
                    if attrs.is_empty() {
                        format!("{name}({content})")
                    } else {
                        format!("{name}({{{}}}, {content})", attrs.join(", "))
                    }
                }
            });
        }
        rows.push(format!("tr({})", cells.join(", ")));
    }
    let widths = column_widths(map);
    if widths.iter().any(|w| *w != 0) {
        let widths: Vec<String> = widths.iter().map(i64::to_string).collect();
        rows.insert(0, format!("{{colwidth: [{}]}}", widths.join(", ")));
    }
    let mut out = format!("table({})", rows.join(", "));
    for cell in map.orphans() {
        let own: Vec<Rendered> = cell.blocks.iter().map(|&b| all[b].clone()).collect();
        let content = level(cx, &own, &mut 0, prefix).join(", ");
        out.push_str(&format!(", orphan-cell({content})"));
    }
    out
}

pub fn column_widths(map: &TableMap) -> Vec<i64> {
    map.cols()
        .iter()
        .map(|col| map.column_width(col).unwrap_or(0))
        .collect()
}

fn push_tags(text: &mut String, tags: &[(usize, &str)], pos: usize) {
    for (at, tag) in tags {
        if *at == pos {
            text.push_str(tag);
        }
    }
}

fn push_escaped(text: &mut String, c: char) {
    match c {
        '"' => text.push_str("\\\""),
        '\\' => text.push_str("\\\\"),
        '\n' => text.push_str("\\n"),
        c => text.push(c),
    }
}

fn wrap_marks(inner: String, marks: &[&Mark]) -> String {
    marks
        .iter()
        .rev()
        .fold(inner, |inner, mark| match mark.name.as_str() {
            builtin::BOLD => format!("strong({inner})"),
            builtin::ITALIC => format!("em({inner})"),
            builtin::STRIKETHROUGH => format!("s({inner})"),
            builtin::UNDERLINE => format!("u({inner})"),
            builtin::LINK => match mark.str_attr("href") {
                Some("foo") | None => format!("a({inner})"),
                Some(href) => format!("a({{href: {href:?}}}, {inner})"),
            },
            name => format!("{name}({inner})"),
        })
}

pub fn first_difference(a: &str, b: &str) -> String {
    let n = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    format!("{}^", " ".repeat(n))
}

#[derive(Debug, PartialEq)]
pub enum Item {
    Block(Vec<Span>),
    Table(TableShape),
}

#[derive(Debug, PartialEq)]
pub struct TableShape {
    pub height: usize,
    pub width: usize,
    pub widths: Vec<i64>,
    pub cells: Vec<CellShape>,
    pub orphans: Vec<Vec<Vec<Span>>>,
}

#[derive(Debug, PartialEq)]
pub struct CellShape {
    pub row: usize,
    pub col: usize,
    pub rowspan: usize,
    pub colspan: usize,
    pub header: bool,
    pub missing: bool,
    pub content: Vec<Vec<Span>>,
}

pub fn shape(doc: &Document) -> Vec<Item> {
    let mut groups: Vec<Vec<Span>> = Vec::new();
    let mut atoms = 0;
    let mut instances: Vec<String> = Vec::new();
    let mut nth_instance = |entry: &str| -> String {
        let Some((name, _)) = entry.split_once(':') else {
            return entry.to_owned();
        };
        if !crate::harness::builder::CONTAINERS.contains(&name) {
            return entry.to_owned();
        }
        let n = match instances.iter().position(|e| e == entry) {
            Some(n) => n,
            None => {
                instances.push(entry.to_owned());
                instances.len() - 1
            }
        };
        format!("{name}:#{n}")
    };
    for mut span in doc.spans() {
        if let Span::Text(run) = &mut span {
            run.instances = std::mem::take(&mut run.instances)
                .into_iter()
                .map(|(id, kind)| match kind {
                    proseframe::model::InstanceKind::Atomic => {
                        atoms += 1;
                        let nth = format!("#{atoms}");
                        (
                            proseframe::model::InstanceId::from_parts(id.family(), nth),
                            kind,
                        )
                    }
                    _ => (id, kind),
                })
                .collect();
        }
        match span {
            Span::Block(mut block) => {
                if block.type_name == builtin::CODE_BLOCK {
                    block.attrs.remove("language");
                }
                block.parents = block.parents.iter().map(|p| nth_instance(p)).collect();
                groups.push(vec![Span::Block(block)]);
            }
            text => groups.last_mut().expect("text inside a block").push(text),
        }
    }
    let content = |blocks: &[usize]| -> Vec<Vec<Span>> {
        blocks
            .iter()
            .map(|&b| {
                let mut group = groups[b].clone();
                if let Some(Span::Block(block)) = group.first_mut() {
                    block.attrs.retain(|key, _| !is_cell_attr(key));
                }
                group
            })
            .collect()
    };
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for group in &groups {
        let Some(Span::Block(block)) = group.first() else {
            unreachable!()
        };
        let map = block
            .cell_table()
            .and_then(|id| Some((id, doc.table(&TableId::from_string(id))?)));
        let Some((id, map)) = map else {
            out.push(Item::Block(group.clone()));
            continue;
        };
        if seen.iter().any(|s| s == id) {
            continue;
        }
        seen.push(id.to_owned());
        let mut cells: Vec<CellShape> = map
            .grid_cells()
            .iter()
            .map(|cell| CellShape {
                row: cell.rect.top,
                col: cell.rect.left,
                rowspan: cell.rowspan(),
                colspan: cell.colspan(),
                header: cell.header,
                missing: cell.phantom,
                content: content(&cell.blocks),
            })
            .collect();
        cells.sort_by_key(|c| (c.row, c.col));
        out.push(Item::Table(TableShape {
            height: map.height(),
            width: map.width(),
            widths: column_widths(&map),
            cells,
            orphans: map.orphans().iter().map(|c| content(&c.blocks)).collect(),
        }));
    }
    out
}

pub fn malformed(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let mut model_orphans = Vec::new();
    for problem in doc.validate() {
        match problem {
            Malformed::Orphan { .. } => model_orphans.push(problem.to_string()),
            other => out.push(other.to_string()),
        }
    }
    let shown = RefCell::new(Vec::new());
    render_noting(doc, None, None, &shown);
    let shown = shown.into_inner();
    if shown.is_empty() {
        out.extend(model_orphans);
    } else {
        assert!(
            !model_orphans.is_empty(),
            "the notation shows an orphan Document::validate does not find: {shown:?}"
        );
        out.extend(shown);
    }
    out
}
