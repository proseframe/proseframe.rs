#![allow(unreachable_pub)]
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use proseframe::model::{Annotated, Block, Document, InstanceId, Mark};

fn describe_payload(annotation: &Annotated) -> String {
    let entries: Vec<String> = annotation
        .payload()
        .iter()
        .map(|(key, value)| format!("{key}={}", describe_object(value)))
        .collect();
    format!("{{{}}}", entries.join(","))
}

pub fn dump(doc: &Document) -> String {
    let mut apps = doc.annotations();
    apps.sort_by(|a, b| {
        let key = |x: &Annotated| {
            (
                x.range.map(|r| (r.start, r.end)),
                x.kind().to_owned(),
                describe_payload(x),
            )
        };
        key(a).cmp(&key(b))
    });
    let numbers: BTreeMap<InstanceId, usize> = apps
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id.clone(), i))
        .collect();
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for (n, id) in doc.tables().iter().enumerate() {
        ids.insert(id.as_str().to_owned(), format!("t{n}"));
        let Some(map) = doc.table(id) else { continue };
        for (i, row) in map.rows().iter().enumerate() {
            ids.insert(row.clone(), format!("r{i}"));
        }
        for (i, col) in map.cols().iter().enumerate() {
            ids.insert(col.clone(), format!("c{i}"));
        }
    }
    let mut out = String::new();
    writeln!(out, "len {}", doc.len()).unwrap();
    writeln!(out, "blocks {}", doc.block_count()).unwrap();
    for block in doc.blocks() {
        writeln!(
            out,
            "block {} {}..{} {}",
            block.index,
            block.range.start,
            block.range.end,
            describe_block(&block.block, &ids)
        )
        .unwrap();
        for run in doc.block_runs(block.index).unwrap_or_default().iter() {
            let formats: Vec<String> = run.formatting.iter().map(describe_mark).collect();
            let apps: Vec<String> = run
                .annotations()
                .map(|a| match numbers.get(a) {
                    Some(n) => format!("#{n}"),
                    None => format!("?{a}"),
                })
                .collect();
            let atoms = match run.atom() {
                Some(id) => format!(" atom={}", id.family()),
                None => String::new(),
            };
            writeln!(
                out,
                "  run {} [{}] [{}] {:?}{atoms}",
                run.len(),
                formats.join(","),
                apps.join(","),
                run.text
            )
            .unwrap();
        }
    }
    let atoms = doc.atoms();
    if !atoms.is_empty() {
        writeln!(out, "atoms {}", atoms.len()).unwrap();
        for atom in &atoms {
            let where_ = match atom.range {
                Some(r) => format!("{}", r.start),
                None => "dangling".to_owned(),
            };
            let meta: Vec<String> = atom
                .meta
                .iter()
                .map(|(key, value)| format!("{key}={}", describe_object(value)))
                .collect();
            writeln!(
                out,
                "atom {} {where_} {{{}}}",
                atom.id.family(),
                meta.join(",")
            )
            .unwrap();
        }
    }
    let tables = doc.tables();
    if !tables.is_empty() {
        writeln!(out, "tables {}", tables.len()).unwrap();
        for (n, id) in tables.iter().enumerate() {
            let Some(map) = doc.table(id) else {
                writeln!(out, "table t{n} gone").unwrap();
                continue;
            };
            let widths: Vec<String> = map
                .cols()
                .iter()
                .enumerate()
                .filter_map(|(i, col)| map.column_width(col).map(|w| format!("c{i}={w}")))
                .collect();
            writeln!(
                out,
                "table t{n} {}x{} [{}]",
                map.height(),
                map.width(),
                widths.join(",")
            )
            .unwrap();
            for cell in map.grid_cells() {
                let blocks: Vec<String> = cell.blocks.iter().map(|i| i.to_string()).collect();
                writeln!(
                    out,
                    "  cell r{}c{} {}x{}{}{} [{}]",
                    cell.rect.top,
                    cell.rect.left,
                    cell.rowspan(),
                    cell.colspan(),
                    if cell.header { " header" } else { "" },
                    if cell.phantom { " phantom" } else { "" },
                    blocks.join(",")
                )
                .unwrap();
            }
            for cell in map.orphans() {
                let blocks: Vec<String> = cell.blocks.iter().map(|i| i.to_string()).collect();
                writeln!(out, "  orphan [{}]", blocks.join(",")).unwrap();
            }
        }
    }
    writeln!(out, "annotations {}", apps.len()).unwrap();
    for (n, app) in apps.iter().enumerate() {
        let range = match app.range {
            Some(r) => format!("{}..{}", r.start, r.end),
            None => "dangling".to_owned(),
        };
        writeln!(
            out,
            "annotation #{n} {range} {} {}",
            app.kind(),
            describe_payload(app)
        )
        .unwrap();
    }
    out
}

fn describe_block(block: &Block, ids: &BTreeMap<String, String>) -> String {
    let attrs: Vec<String> = block
        .attrs
        .iter()
        .map(
            |(key, value)| match value.as_str().and_then(|v| ids.get(v)) {
                Some(name) => format!("{key}={name}"),
                None => format!("{key}={value}"),
            },
        )
        .collect();
    format!(
        "{} [{}] {{{}}}",
        block.type_name,
        block.parents.join(","),
        attrs.join(",")
    )
}

fn describe_object(value: &proseframe::model::ObjectValue) -> String {
    use proseframe::model::ObjectValue;
    match value {
        ObjectValue::Scalar(v) => v.to_string(),
        ObjectValue::Map(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("{k}={}", describe_object(v)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        ObjectValue::List(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        ObjectValue::Text(text) => format!("text({text:?})"),
    }
}

fn describe_mark(mark: &Mark) -> String {
    if mark.attrs.is_empty() {
        return mark.name.clone();
    }
    let attrs: Vec<String> = mark
        .attrs
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    format!("{}{{{}}}", mark.name, attrs.join(","))
}

pub fn check(name: &str, golden_dir: &Path, doc: &Document) {
    let actual = dump(doc);
    let path = golden_dir.join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden_dir).unwrap();
        std::fs::write(&path, &actual).unwrap();
        eprintln!("golden: wrote {}", path.display());
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "golden: no recording for {name} at {} ({e}); record it with UPDATE_GOLDEN=1",
            path.display()
        )
    });
    if expected != actual {
        let out = std::env::temp_dir().join(format!("golden-{name}.actual.txt"));
        std::fs::write(&out, &actual).unwrap();
        let first = expected
            .lines()
            .zip(actual.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
        panic!(
            "golden mismatch for {name} (first differing line {}; actual written to {}):\n  expected: {:?}\n  actual:   {:?}",
            first + 1,
            out.display(),
            expected.lines().nth(first).unwrap_or(""),
            actual.lines().nth(first).unwrap_or("")
        );
    }
}
