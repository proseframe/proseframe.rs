#![allow(unreachable_pub)]

use proseframe::model::{Block, InstanceId, ListStyle, Mark, Schema, builtin};

use proseframe::engine::Editor;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Tag {
    Format(Mark),
}

impl Tag {
    fn open(&self) -> String {
        match self {
            Tag::Format(mark) => match delimiter(mark) {
                Some(d) => d.into(),
                None if mark.name == builtin::LINK => "[".into(),
                None => format!("{{{}={}}}", mark.name, mark_value(mark)),
            },
        }
    }

    fn close(&self) -> String {
        match self {
            Tag::Format(mark) => match delimiter(mark) {
                Some(d) => d.into(),
                None if mark.name == builtin::LINK => {
                    format!("]({})", mark.str_attr("href").unwrap_or(""))
                }
                None => format!("{{/{}}}", mark.name),
            },
        }
    }
}

fn delimiter(mark: &Mark) -> Option<&'static str> {
    match mark.name.as_str() {
        builtin::BOLD => Some("**"),
        builtin::ITALIC => Some("*"),
        builtin::UNDERLINE => Some("__"),
        builtin::STRIKETHROUGH => Some("~~"),
        builtin::CODE => Some("`"),
        _ => None,
    }
}

fn mark_value(mark: &Mark) -> String {
    mark.attrs
        .values()
        .next()
        .map(|value| value.to_string())
        .unwrap_or_else(|| "true".to_owned())
}

pub fn block_prefix_in_cell(schema: &Schema, block: &Block, cell: Option<&str>) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for parent in &block.parents {
        match schema.block(parent) {
            Some(spec) if spec.list.is_some() => depth += 1,
            Some(spec) if spec.table => match cell {
                Some(label) => out.push_str(&format!("[{parent} {label}] ")),
                None => out.push_str(&format!("[{parent}] ")),
            },
            _ if parent == builtin::BLOCKQUOTE => out.push_str("> "),
            _ => out.push_str(&format!("[{parent}] ")),
        }
    }
    out.push_str(&"  ".repeat(depth));
    let spec = schema.block(&block.type_name);
    match spec.and_then(|spec| spec.list) {
        Some(ListStyle::Bullet) => {
            out.push_str("- ");
            return out;
        }
        Some(ListStyle::Number) => {
            out.push_str("1. ");
            return out;
        }
        None => {}
    }
    if block.type_name == builtin::HEADING {
        let level = block
            .int_attr("level")
            .unwrap_or(1)
            .clamp(1, 6)
            .unsigned_abs() as usize;
        out.push_str(&format!("{} ", "#".repeat(level)));
    } else if spec.is_some_and(|spec| spec.code_like) {
        out.push_str("``` ");
    } else if block.type_name != schema.default_block().name {
        out.push_str(&format!("[{}] ", block.type_name));
    }
    out
}

pub trait Render {
    fn render(&self) -> String;
}

impl Render for Editor {
    fn render(&self) -> String {
        let doc = self.document();
        let sel = self.selection();
        let composition = self.composition_range();
        let stored = self.stored_marks().map(|m| {
            let names: Vec<String> = m.iter().map(|mark| mark.name.clone()).collect();
            format!("«{}»", names.join(","))
        });

        let tables: Vec<proseframe::model::TableId> = doc.tables();
        let maps = doc.table_maps();

        let mut lines = Vec::new();
        for block in doc.blocks() {
            let label = cell_label(self, &tables, &maps, &block.block);
            let mut line = block_prefix_in_cell(doc.schema(), &block.block, label.as_deref());
            let runs = doc.block_runs(block.index).unwrap_or_default();
            let mut per_pos: Vec<(char, Vec<Tag>, Option<InstanceId>)> = Vec::new();
            for run in runs.iter() {
                let tags: Vec<Tag> = run.formatting.iter().cloned().map(Tag::Format).collect();
                let atom = run.atom().cloned();
                for c in run.text.chars() {
                    per_pos.push((c, tags.clone(), atom.clone()));
                }
            }
            let text_start = block.range.start + 1;
            let mut stack: Vec<Tag> = Vec::new();
            for i in 0..=per_pos.len() {
                let pos = text_start + i;
                let next: Vec<Tag> = per_pos
                    .get(i)
                    .map(|(_, t, _)| t.clone())
                    .unwrap_or_default();
                if let Some(deepest) = stack.iter().position(|t| !next.contains(t)) {
                    while stack.len() > deepest {
                        line.push_str(&stack.pop().expect("non-empty").close());
                    }
                }
                if composition.is_some_and(|c| c.start == pos && c.end > c.start) {
                    line.push('⁅');
                }
                if sel.cells().is_some() {
                } else if sel.is_collapsed() {
                    if sel.head() == pos {
                        line.push('|');
                        if let Some(s) = &stored {
                            line.push_str(s);
                        }
                    }
                } else {
                    if sel.from() == pos {
                        line.push('⟨');
                        if sel.is_backward() {
                            line.push('|');
                        }
                    }
                    if sel.to() == pos {
                        line.push('⟩');
                    }
                }
                if composition.is_some_and(|c| c.end == pos && c.end > c.start) {
                    line.push('⁆');
                }
                for tag in &next {
                    if !stack.contains(tag) {
                        line.push_str(&tag.open());
                        stack.push(tag.clone());
                    }
                }
                if let Some((c, _, atom)) = per_pos.get(i) {
                    match atom {
                        Some(id) => {
                            let text = doc
                                .atom(id)
                                .and_then(|a| a.meta.text().map(str::to_owned))
                                .unwrap_or_default();
                            if text.is_empty() {
                                line.push_str(&format!("⟦{}⟧", id.family()));
                            } else {
                                line.push_str(&format!("⟦{}:{text}⟧", id.family()));
                            }
                        }
                        None => line.push(if *c == '\n' { '\u{23CE}' } else { *c }),
                    }
                }
            }
            lines.push(line);
        }
        lines.join("\n")
    }
}

fn cell_label(
    editor: &Editor,
    tables: &[proseframe::model::TableId],
    maps: &proseframe::model::TableMaps,
    block: &Block,
) -> Option<String> {
    let id = proseframe::model::TableId::from_string(block.cell_table()?);
    let which = tables.iter().position(|t| t == &id)?;
    let map = maps.get(&id)?;
    let cell = proseframe::model::CellRef::new(block.cell_row()?, block.cell_col()?);
    let mut label = format!("t{which} ");
    let Some(rect) = map.find_cell(&cell) else {
        label.push_str("orphan");
        return Some(label);
    };
    let selected = editor
        .cell_selection()
        .filter(|sel| sel.table == id)
        .and_then(|sel| Some((sel, sel.rect(map)?)))
        .filter(|(_, r)| r.contains(rect.top, rect.left));
    if selected.is_some() {
        label.push('⟨');
    }
    if map.cell(&cell).is_some_and(|c| c.header) {
        label.push('*');
    }
    label.push_str(&format!("r{}c{}", rect.top, rect.left));
    if rect.height() > 1 || rect.width() > 1 {
        label.push_str(&format!("+{}x{}", rect.height(), rect.width()));
    }
    if let Some((sel, _)) = selected {
        if sel.head == cell {
            label.push('|');
        }
        label.push('⟩');
    }
    Some(label)
}
