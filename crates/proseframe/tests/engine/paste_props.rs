use crate::engine::common::editors::every_block;
use crate::engine::proptest_config as props;
use crate::view::list_numbering::{Entry, entries, listed};

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use proseframe::engine::{ClipboardPayload, Command, Editor, Selection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{
    Alignment, AttrValue, Block, Fragment, ListMarker, Mark, MarkSpec, Payload, Schema, builtin,
};

#[derive(Clone, Debug)]
enum Inline {
    Text(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Code(String),
    Link(u8, Vec<Inline>),
    Comment(u8, Vec<Inline>),
    Citation(u8),
    Break,
}

#[derive(Clone, Debug)]
struct Item {
    text: Vec<Inline>,
    sublist: Option<List>,
}

#[derive(Clone, Debug)]
struct List {
    ordered: bool,
    items: Vec<Item>,
}

#[derive(Clone, Debug)]
enum Node {
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Quote(Vec<Node>),
    List(List),
    Code(String),
    Rule,
    Image(u8),
    Table(Vec<Row>),
}

type Row = Vec<Cell>;

#[derive(Clone, Debug)]
struct Cell {
    header: bool,
    colspan: u8,
    rowspan: u8,
    content: Vec<Node>,
}

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => "[a-c]{1,3}",
        1 => Just("*".to_owned()),
        1 => Just("**".to_owned()),
        1 => Just("`".to_owned()),
        1 => Just("é\u{301}".to_owned()),
        1 => Just("&<>".to_owned()),
    ]
}

fn inline() -> impl Strategy<Value = Inline> {
    let leaf = prop_oneof![
        6 => prop::collection::vec(word(), 1..4).prop_map(|w| Inline::Text(w.join(" "))),
        1 => "[a-c]{1,3}".prop_map(Inline::Code),
        1 => (0..4u8).prop_map(Inline::Citation),
        1 => Just(Inline::Break),
    ];
    leaf.prop_recursive(2, 8, 3, |inner| {
        let runs = prop::collection::vec(inner, 1..3);
        prop_oneof![
            runs.clone().prop_map(Inline::Bold),
            runs.clone().prop_map(Inline::Italic),
            (0..3u8, runs.clone()).prop_map(|(n, r)| Inline::Link(n, r)),
            (0..3u8, runs).prop_map(|(n, r)| Inline::Comment(n, r)),
        ]
    })
}

fn inlines() -> impl Strategy<Value = Vec<Inline>> {
    prop::collection::vec(inline(), 0..4)
}

fn list() -> impl Strategy<Value = List> {
    let item = inlines().prop_map(|text| Item {
        text,
        sublist: None,
    });
    let flat = (any::<bool>(), prop::collection::vec(item, 1..4))
        .prop_map(|(ordered, items)| List { ordered, items });
    flat.prop_recursive(3, 12, 3, |inner| {
        let item =
            (inlines(), prop::option::of(inner)).prop_map(|(text, sublist)| Item { text, sublist });
        (any::<bool>(), prop::collection::vec(item, 1..4))
            .prop_map(|(ordered, items)| List { ordered, items })
    })
}

fn leaf() -> impl Strategy<Value = Node> {
    prop_oneof![
        5 => inlines().prop_map(Node::Paragraph),
        2 => (1..4u8, inlines()).prop_map(|(l, i)| Node::Heading(l, i)),
        2 => list().prop_map(Node::List),
        1 => "[a-c]{1,3}(\n[a-c ]{0,3}){0,2}".prop_map(Node::Code),
        1 => Just(Node::Rule),
        1 => (0..3u8).prop_map(Node::Image),
    ]
}

fn node() -> impl Strategy<Value = Node> {
    leaf().prop_recursive(2, 10, 3, |inner| {
        prop::collection::vec(inner, 1..3).prop_map(Node::Quote)
    })
}

fn table() -> impl Strategy<Value = Node> {
    grid(prop_oneof![9 => node(), 1 => grid(leaf())])
}

fn grid(content: impl Strategy<Value = Node>) -> impl Strategy<Value = Node> {
    let cell = (
        prop::bool::weighted(0.2),
        prop_oneof![6 => Just(1u8), 1 => Just(2u8), 1 => Just(3u8)],
        prop_oneof![6 => Just(1u8), 1 => Just(2u8), 1 => Just(3u8)],
        prop::collection::vec(content, 0..3),
    )
        .prop_map(|(header, colspan, rowspan, content)| Cell {
            header,
            colspan,
            rowspan,
            content,
        });
    prop::collection::vec(prop::collection::vec(cell, 1..4), 1..4).prop_map(Node::Table)
}

fn nodes(max: usize) -> impl Strategy<Value = Vec<Node>> {
    prop::collection::vec(prop_oneof![3 => node(), 1 => table()], 1..max)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn inline_html(out: &mut String, inline: &Inline) {
    let all = |out: &mut String, runs: &[Inline]| runs.iter().for_each(|r| inline_html(out, r));
    match inline {
        Inline::Text(t) => out.push_str(&escape(t)),
        Inline::Bold(r) => {
            out.push_str("<strong>");
            all(out, r);
            out.push_str("</strong>");
        }
        Inline::Italic(r) => {
            out.push_str("<em>");
            all(out, r);
            out.push_str("</em>");
        }
        Inline::Code(t) => out.push_str(&format!("<code>{}</code>", escape(t))),
        Inline::Link(n, r) => {
            out.push_str(&format!("<a href=\"https://a.test/{n}\">"));
            all(out, r);
            out.push_str("</a>");
        }
        Inline::Comment(n, r) => {
            out.push_str(&format!(
                "<span data-annotation=\"comment\" data-annotation-id=\"c{n}\" \
                 data-attr-body=\"body {n}\">"
            ));
            all(out, r);
            out.push_str("</span>");
        }
        Inline::Citation(n) => out.push_str(&format!(
            "<span data-atom=\"citation\" data-attr-text=\"[{n}]\">[{n}]</span>"
        )),
        Inline::Break => out.push_str("<br>"),
    }
}

fn list_html(out: &mut String, list: &List) {
    let tag = if list.ordered { "ol" } else { "ul" };
    out.push_str(&format!("<{tag}>"));
    for item in &list.items {
        out.push_str("<li>");
        item.text.iter().for_each(|r| inline_html(out, r));
        if let Some(sub) = &item.sublist {
            list_html(out, sub);
        }
        out.push_str("</li>");
    }
    out.push_str(&format!("</{tag}>"));
}

fn node_html(out: &mut String, node: &Node) {
    match node {
        Node::Paragraph(r) => {
            out.push_str("<p>");
            r.iter().for_each(|i| inline_html(out, i));
            out.push_str("</p>");
        }
        Node::Heading(level, r) => {
            out.push_str(&format!("<h{level}>"));
            r.iter().for_each(|i| inline_html(out, i));
            out.push_str(&format!("</h{level}>"));
        }
        Node::Quote(children) => {
            out.push_str("<blockquote>");
            children.iter().for_each(|c| node_html(out, c));
            out.push_str("</blockquote>");
        }
        Node::List(list) => list_html(out, list),
        Node::Code(text) => out.push_str(&format!("<pre><code>{}</code></pre>", escape(text))),
        Node::Rule => out.push_str("<hr>"),
        Node::Image(n) => out.push_str(&format!("<img src=\"i{n}.png\" alt=\"image {n}\">")),
        Node::Table(rows) => {
            out.push_str("<table>");
            for row in rows {
                out.push_str("<tr>");
                for cell in row {
                    let tag = if cell.header { "th" } else { "td" };
                    out.push_str(&format!("<{tag}"));
                    if cell.colspan > 1 {
                        out.push_str(&format!(" colspan=\"{}\"", cell.colspan));
                    }
                    if cell.rowspan > 1 {
                        out.push_str(&format!(" rowspan=\"{}\"", cell.rowspan));
                    }
                    out.push('>');
                    cell.content.iter().for_each(|c| node_html(out, c));
                    out.push_str(&format!("</{tag}>"));
                }
                out.push_str("</tr>");
            }
            out.push_str("</table>");
        }
    }
}

fn html(nodes: &[Node]) -> String {
    let mut out = String::new();
    nodes.iter().for_each(|n| node_html(&mut out, n));
    out
}

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap()
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    schema
}

fn editor() -> Editor {
    let schema = schema();
    let mut config = every_block(&schema);
    config.annotations = SurfaceConfig::every_annotation_of(&schema);
    Editor::with_document(testing::fresh_with_schema(schema), config)
}

fn html_payload(html: String) -> ClipboardPayload {
    ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html),
    }
}

fn holding(html: String) -> Result<Editor, String> {
    let mut ed = editor();
    paste(&mut ed, html_payload(html), "building the document")?;
    Ok(ed)
}

fn select(ed: &mut Editor, anchor: u16, head: u16) -> Result<(), String> {
    let len = ed.document().len();
    let pos = |raw: u16| 1 + raw as usize % len.max(1);
    for (pos, extend) in [(pos(anchor), false), (pos(head), true)] {
        ed.execute(Command::MoveTo { pos, extend })
            .map_err(|e| format!("MoveTo {pos}: {e:?}"))?;
    }
    Ok(())
}

fn paste(ed: &mut Editor, payload: ClipboardPayload, what: &str) -> Result<(), String> {
    ed.execute(Command::Paste(payload.clone()))
        .map_err(|e| format!("{what}: paste failed: {e:?}\npayload: {payload:?}"))?;
    props::whole::editor(ed, false).map_err(|e| format!("{what}: {e}\npayload: {payload:?}"))?;
    the_end_of_the_document_is_reachable(ed)
        .map_err(|e| format!("{what}: {e}\npayload: {payload:?}"))
}

fn the_end_of_the_document_is_reachable(ed: &mut Editor) -> Result<(), String> {
    let kept = ed.selection();
    let len = ed.document().len();
    ed.set_selection(Selection::gap(len, 0))
        .map_err(|e| format!("{e:?}"))?;
    let reached = ed.selection();
    ed.set_selection(kept).map_err(|e| format!("{e:?}"))?;
    match reached {
        Selection::Gap { pos, .. } | Selection::Text { head: pos, .. } if pos == len => Ok(()),
        other => Err(format!(
            "the caret cannot reach the end of the document at {len}: {other:?}"
        )),
    }
}

fn within_deadline(body: impl FnOnce() -> Result<(), String> + Send + 'static) {
    if let Err(failure) = props::within_deadline(body) {
        panic!("{failure}");
    }
}

#[derive(Clone, Debug)]
enum Where {
    At(u16, u16),
    All,
    InCell(u16, bool),
    Cells(u16, u16),
}

#[derive(Clone, Debug)]
enum Clip {
    Html(String),
    Copied {
        source: Vec<Node>,
        anchor: u16,
        head: u16,
        html_only: bool,
    },
    Own {
        anchor: u16,
        head: u16,
        html_only: bool,
    },
    Cells {
        table: Node,
        anchor: u16,
        head: u16,
        html_only: bool,
    },
    Text(String),
}

fn place() -> impl Strategy<Value = Where> {
    prop_oneof![
        6 => (any::<u16>(), any::<u16>()).prop_map(|(a, h)| Where::At(a, h)),
        3 => any::<u16>().prop_map(|a| Where::At(a, a)),
        1 => Just(Where::All),
        2 => (any::<u16>(), any::<bool>()).prop_map(|(n, end)| Where::InCell(n, end)),
        2 => (any::<u16>(), any::<u16>()).prop_map(|(a, h)| Where::Cells(a, h)),
    ]
}

fn clip() -> impl Strategy<Value = Clip> {
    prop_oneof![
        3 => nodes(4).prop_map(|nodes| Clip::Html(html(&nodes))),
        3 => (nodes(5), any::<u16>(), any::<u16>(), any::<bool>()).prop_map(
            |(source, anchor, head, html_only)| Clip::Copied { source, anchor, head, html_only }
        ),
        2 => (any::<u16>(), any::<u16>(), any::<bool>())
            .prop_map(|(anchor, head, html_only)| Clip::Own { anchor, head, html_only }),
        2 => (table(), any::<u16>(), any::<u16>(), any::<bool>()).prop_map(
            |(table, anchor, head, html_only)| Clip::Cells { table, anchor, head, html_only }
        ),
        1 => "[a-c *`\n]{0,12}".prop_map(Clip::Text),
    ]
}

fn cell_positions(ed: &Editor) -> Vec<Vec<(usize, usize)>> {
    let doc = ed.document();
    doc.tables()
        .into_iter()
        .filter_map(|id| doc.table(&id))
        .map(|map| {
            map.grid_cells()
                .into_iter()
                .filter(|cell| !cell.phantom)
                .filter_map(|cell| cell.blocks.first().and_then(|&i| doc.block(i)))
                .map(|block| (block.text_range().start, block.text_range().end))
                .collect::<Vec<_>>()
        })
        .filter(|cells| !cells.is_empty())
        .collect()
}

fn select_cells(ed: &mut Editor, anchor: u16, head: u16) -> Result<bool, String> {
    let tables = cell_positions(ed);
    let Some(cells) = tables.get(anchor as usize % tables.len().max(1)) else {
        return Ok(false);
    };
    let (anchor, head) = (
        cells[anchor as usize % cells.len()].0,
        cells[head as usize % cells.len()].0,
    );
    ed.execute(Command::SelectCells { anchor, head })
        .map_err(|e| format!("SelectCells {anchor}..{head}: {e:?}"))?;
    Ok(true)
}

fn go(ed: &mut Editor, place: &Where) -> Result<(), String> {
    match *place {
        Where::At(anchor, head) => select(ed, anchor, head),
        Where::All => ed
            .execute(Command::SelectAll)
            .map(|_| ())
            .map_err(|e| format!("SelectAll: {e:?}")),
        Where::InCell(n, end) => {
            let cells: Vec<(usize, usize)> = cell_positions(ed).into_iter().flatten().collect();
            let Some(&(start, stop)) = cells.get(n as usize % cells.len().max(1)) else {
                return select(ed, n, n);
            };
            let pos = if end { stop } else { start };
            ed.execute(Command::MoveTo { pos, extend: false })
                .map(|_| ())
                .map_err(|e| format!("MoveTo {pos}: {e:?}"))
        }
        Where::Cells(anchor, head) => {
            if select_cells(ed, anchor, head)? {
                Ok(())
            } else {
                select(ed, anchor, anchor)
            }
        }
    }
}

fn copied(
    ed: &mut Editor,
    anchor: u16,
    head: u16,
    html_only: bool,
) -> Result<Option<ClipboardPayload>, String> {
    select(ed, anchor, head)?;
    Ok(ed.copy_selection().map(|mut payload| {
        if html_only {
            payload.fragment = None;
        }
        payload
    }))
}

fn session(document: String, steps: Vec<(Where, Clip)>) -> Result<(), String> {
    let mut ed = holding(document)?;
    for (i, (place, clip)) in steps.into_iter().enumerate() {
        let what = format!("step {i}: {clip:?} at {place:?}");
        let payload = match clip {
            Clip::Html(html) => html_payload(html),
            Clip::Copied {
                source,
                anchor,
                head,
                html_only,
            } => {
                let mut source = holding(html(&source))?;
                match copied(&mut source, anchor, head, html_only)? {
                    Some(payload) => payload,
                    None => continue,
                }
            }
            Clip::Own {
                anchor,
                head,
                html_only,
            } => match copied(&mut ed, anchor, head, html_only)? {
                Some(payload) => payload,
                None => continue,
            },
            Clip::Cells {
                table,
                anchor,
                head,
                html_only,
            } => {
                let mut source = holding(html(&[table]))?;
                if !select_cells(&mut source, anchor, head)? {
                    continue;
                }
                match source.copy_selection() {
                    Some(mut payload) => {
                        if html_only {
                            payload.fragment = None;
                        }
                        payload
                    }
                    None => continue,
                }
            }
            Clip::Text(text) => ClipboardPayload::plain(text),
        };
        go(&mut ed, &place)?;
        paste(&mut ed, payload, &what)?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Char(char),
    Atom(String, Payload),
}

type Annotated = BTreeSet<(String, String)>;

type Normal = (String, String, Vec<(Piece, BTreeSet<Mark>, Annotated)>);

fn normalized(fragment: &Fragment) -> (Vec<Normal>, Vec<Vec<String>>) {
    let kinds: BTreeMap<&str, (String, String)> = fragment
        .annotations
        .iter()
        .map(|a| (a.id.as_str(), (a.kind.clone(), format!("{:?}", a.payload))))
        .collect();
    let mut labels: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let blocks = fragment
        .blocks
        .iter()
        .map(|block| {
            let mut attrs = block.block.attrs.clone();
            for key in ["table", "row", "col"] {
                if let Some(id) = attrs.get(key).map(|v| format!("{v:?}")) {
                    let next = labels.len();
                    let label = *labels.entry((key, id)).or_insert(next);
                    attrs.insert(key.to_owned(), (label as i64).into());
                }
            }
            let mut pieces = Vec::new();
            for run in &block.runs {
                let annotated: Annotated = run
                    .annotations
                    .iter()
                    .filter_map(|id| kinds.get(id.as_str()).cloned())
                    .collect();
                match &run.atom {
                    Some(atom) => pieces.push((
                        Piece::Atom(atom.family.clone(), atom.meta.clone()),
                        run.formatting.clone(),
                        annotated,
                    )),
                    None => pieces.extend(
                        run.text
                            .chars()
                            .map(|c| (Piece::Char(c), run.formatting.clone(), annotated.clone())),
                    ),
                }
            }
            (block.block.type_name.clone(), format!("{attrs:?}"), pieces)
        })
        .collect();
    let chains = fragment
        .blocks
        .iter()
        .map(|block| block.block.parents.clone())
        .collect();
    (blocks, chains)
}

fn whole(ed: &mut Editor) -> Result<Fragment, String> {
    ed.execute(Command::SelectAll)
        .map_err(|e| format!("SelectAll: {e:?}"))?;
    ed.copy_selection()
        .and_then(|payload| payload.fragment)
        .ok_or_else(|| "a whole document copies nothing".to_owned())
}

fn words(fragment: &Fragment) -> String {
    fragment
        .blocks
        .iter()
        .flat_map(|block| block.runs.iter())
        .flat_map(|run| match &run.atom {
            Some(atom) => atom.fallback_text().chars().collect::<Vec<_>>(),
            None => run.text.chars().collect(),
        })
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn round_trip(document: String, anchor: u16, head: u16) -> Result<(), String> {
    let mut source = holding(document)?;
    let Some(payload) = copied(&mut source, anchor, head, false)? else {
        return Ok(());
    };
    let fragment = payload
        .fragment
        .clone()
        .expect("a copy carries its fragment");

    let mut pasted = editor();
    paste(
        &mut pasted,
        payload.clone(),
        "the fragment into an empty document",
    )?;
    let back = whole(&mut pasted)?;
    let ((want, want_chains), (got, got_chains)) = (normalized(&fragment), normalized(&back));
    let outside = want_chains.first().is_some_and(Vec::is_empty);
    let cut_table = [fragment.blocks.first(), fragment.blocks.last()]
        .into_iter()
        .flatten()
        .any(|block| block.block.is_cell());
    if cut_table {
        if words(&fragment) != words(&back) {
            return Err(format!(
                "the fragment did not reproduce the words\ncopied: {:?}\npasted: {:?}",
                words(&fragment),
                words(&back)
            ));
        }
    } else if want != got || (outside && want_chains != got_chains) {
        return Err(format!(
            "the fragment did not reproduce the selection\ncopied: {want:?}\n  {want_chains:?}\npasted: {got:?}\n  {got_chains:?}"
        ));
    }

    let mut pasted = editor();
    let html = ClipboardPayload {
        fragment: None,
        ..payload
    };
    paste(&mut pasted, html, "the HTML into an empty document")?;
    let back = whole(&mut pasted)?;
    if words(&fragment) != words(&back) {
        return Err(format!(
            "the HTML did not reproduce the words\ncopied: {:?}\npasted: {:?}",
            words(&fragment),
            words(&back)
        ));
    }
    Ok(())
}

const ALIGNMENTS: [Alignment; 5] = [
    Alignment::Start,
    Alignment::Center,
    Alignment::End,
    Alignment::Justify,
    Alignment::JustifyAll,
];

fn aligned_html(kind: u8, alignment: Alignment, spelling: u8, text: &str) -> String {
    let css = match alignment {
        Alignment::Center => "center",
        Alignment::End => "right",
        Alignment::Justify => "justify",
        Alignment::JustifyAll => "justify",
        _ => "left",
    };
    let all = alignment == Alignment::JustifyAll;
    let attrs = match (spelling, all) {
        (0, false) => format!(" style=\"text-align:{css}\""),
        (0, true) => " style=\"text-align:justify;text-align-last:justify\"".to_owned(),
        (1, false) => format!(" align={css}"),
        (_, true) => {
            " class=MsoNormal align=justify style='text-align:justify;text-justify:distribute-all-lines'"
                .to_owned()
        }
        (_, false) if alignment == Alignment::Justify => {
            " class=MsoNormal align=justify style='text-align:justify;text-justify:inter-ideograph'"
                .to_owned()
        }
        _ => format!(" class=MsoNormal align={css} style='text-align:{css}'"),
    };
    match kind {
        0 => format!("<p{attrs}>{text}</p>"),
        1 => format!("<h2{attrs}>{text}</h2>"),
        _ => format!("<ul><li{attrs}>{text}</li></ul>"),
    }
}

fn alignments(ed: &Editor) -> Vec<Alignment> {
    let doc = ed.document();
    (0..doc.block_count())
        .map(|i| {
            doc.block(i)
                .unwrap()
                .block
                .attr(builtin::ALIGN)
                .map_or(Alignment::Start, |v| Alignment::try_from(v).unwrap())
        })
        .collect()
}

fn alignment_round_trip(blocks: Vec<(u8, usize, u8, String)>) -> Result<(), String> {
    let wanted: Vec<Alignment> = blocks.iter().map(|b| ALIGNMENTS[b.1]).collect();
    let html: String = blocks
        .iter()
        .map(|(kind, alignment, spelling, text)| {
            aligned_html(*kind, ALIGNMENTS[*alignment], *spelling, &escape(text))
        })
        .collect();
    let mut first = editor();
    paste(&mut first, html_payload(html.clone()), "the aligned HTML")?;
    if alignments(&first) != wanted {
        return Err(format!(
            "pasted {html}\nwanted {wanted:?}\ngot {:?}",
            alignments(&first)
        ));
    }
    first
        .execute(Command::SelectAll)
        .map_err(|e| format!("{e:?}"))?;
    let copy = first.copy_selection().ok_or("nothing copied")?;
    let copied = copy.html.clone().ok_or("no HTML copied")?;
    let mut second = editor();
    paste(&mut second, html_payload(copied.clone()), "the copied HTML")?;
    if alignments(&second) != wanted {
        return Err(format!(
            "copied {copied}\nwanted {wanted:?}\ngot {:?}",
            alignments(&second)
        ));
    }
    Ok(())
}

fn numbering_of(block: &Block) -> (String, usize, Option<AttrValue>, bool, ListMarker) {
    let depth = block.parents.len();
    let numbered = block.type_name == builtin::ORDERED_ITEM;
    let start = block.attr(builtin::START).cloned();
    let continued =
        start.is_none() && block.attr(builtin::CONTINUE) == Some(&AttrValue::Bool(true));
    let cycle = if numbered {
        [
            ListMarker::Decimal,
            ListMarker::LowerAlpha,
            ListMarker::LowerRoman,
        ]
    } else {
        [ListMarker::Disc, ListMarker::Circle, ListMarker::Square]
    };
    let marker = block
        .attr(builtin::MARKER)
        .map_or(cycle[depth % 3], |m| ListMarker::try_from(m).unwrap());
    (block.type_name.clone(), depth, start, continued, marker)
}

fn listed_blocks(ed: &Editor) -> Vec<(String, usize, Option<AttrValue>, bool, ListMarker)> {
    let doc = ed.document();
    (0..doc.block_count())
        .map(|i| doc.block(i).unwrap().block)
        .filter(|block| block.type_name != builtin::PARAGRAPH)
        .map(|block| numbering_of(&block))
        .collect()
}

fn copied_and_pasted(from: &mut Editor) -> Result<Editor, String> {
    from.execute(Command::SelectAll)
        .map_err(|e| format!("{e:?}"))?;
    let copy = from.copy_selection().ok_or("nothing copied")?;
    let mut to = Editor::with_document(testing::fresh(), every_block(&Schema::builtin()));
    paste(
        &mut to,
        html_payload(copy.html.ok_or("no HTML copied")?),
        "the copied HTML",
    )?;
    Ok(to)
}

fn numbering_round_trip(entries: Vec<Entry>) -> Result<(), String> {
    let mut original = Editor::with_document(listed(&entries), every_block(&Schema::builtin()));
    let wanted = listed_blocks(&original);
    let mut pasted = copied_and_pasted(&mut original)?;
    if listed_blocks(&pasted) != wanted {
        return Err(format!(
            "wanted {wanted:?}\ngot {:?}",
            listed_blocks(&pasted)
        ));
    }
    let again = copied_and_pasted(&mut pasted)?;
    if listed_blocks(&again) != wanted {
        return Err(format!(
            "wanted {wanted:?}\ngot again {:?}",
            listed_blocks(&again)
        ));
    }
    Ok(())
}

proptest! {
    #![proptest_config(props::config(150))]

    #[test]
    fn a_lists_start_numbers_continued_numbering_and_markers_survive_a_copy_and_a_paste_back(
        entries in entries(1..12),
    ) {
        within_deadline(move || numbering_round_trip(entries));
    }

    #[test]
    fn pasted_alignment_survives_a_copy_and_a_paste_back(
        blocks in prop::collection::vec((0u8..3, 0usize..5, 0u8..3, word()), 1..6),
    ) {
        within_deadline(move || alignment_round_trip(blocks));
    }

    #[test]
    fn random_pastes_leave_a_valid_document(
        document in nodes(6),
        steps in prop::collection::vec((place(), clip()), 1..5),
    ) {
        within_deadline(move || session(html(&document), steps));
    }

    #[test]
    fn a_copied_selection_pastes_back_as_it_was(
        document in nodes(6),
        anchor in any::<u16>(),
        head in any::<u16>(),
    ) {
        within_deadline(move || round_trip(html(&document), anchor, head));
    }
}

fn pinned(html: &str) -> String {
    html.trim_end().to_owned()
}

#[test]
fn pastes_it_once_failed_on_leave_a_valid_document() {
    let html = |html: &str| Clip::Html(pinned(html));
    let cases: Vec<(&str, Vec<(Where, Clip)>)> = vec![
        (
            include_str!("fixtures/pasted/quotes_with_comments_and_citations.html"),
            vec![(
                Where::At(44786, 44786),
                html("<blockquote><hr></blockquote>"),
            )],
        ),
        (
            "<blockquote><hr></blockquote>",
            vec![(Where::All, html("<p><strong>a</strong></p>"))],
        ),
        (
            include_str!("fixtures/pasted/nested_lists_in_quotes.html"),
            vec![
                (
                    Where::At(34238, 41368),
                    html(include_str!(
                        "fixtures/pasted/quotes_with_a_heading_and_an_image.html"
                    )),
                ),
                (
                    Where::At(17966, 59558),
                    Clip::Own {
                        anchor: 29817,
                        head: 9211,
                        html_only: true,
                    },
                ),
            ],
        ),
        (
            "<table><tr><td><p>a</p></td></tr></table>",
            vec![(
                Where::InCell(0, false),
                html("<blockquote><p>b</p><hr></blockquote>"),
            )],
        ),
        (
            "<table><tr><td><p></p></td></tr></table>",
            vec![
                (Where::All, html("<p></p>")),
                (
                    Where::InCell(0, false),
                    html("<hr><pre><code>a</code></pre>"),
                ),
                (Where::Cells(0, 0), Clip::Text("b".into())),
            ],
        ),
    ];
    for (document, steps) in cases {
        within_deadline(move || session(pinned(document), steps));
    }
}

#[test]
fn copies_it_once_failed_on_paste_back_as_they_were() {
    let cases = [
        (
            "<blockquote><hr></blockquote><blockquote><blockquote><ul><li>a</li></ul></blockquote></blockquote>",
            45323,
            13746,
        ),
        ("<blockquote><hr></blockquote>", 0, 0),
        (
            include_str!("fixtures/pasted/a_commented_list_in_a_quote.html"),
            886,
            9225,
        ),
    ];
    for (document, anchor, head) in cases {
        within_deadline(move || round_trip(pinned(document), anchor, head));
    }
}
