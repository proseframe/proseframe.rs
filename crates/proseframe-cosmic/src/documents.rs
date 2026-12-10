use proseframe::adapter::store::Store;
use proseframe::document::{Backend, Profile, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::model::testing;
use proseframe::model::{
    AttrValue, Block, BlockType, Document, Expansion, Fragment, Mark, MarkSpec, Payload, Schema,
    builtin,
};
use proseframe::store::StoreError;

pub(crate) struct Kept(pub(crate) Box<dyn Store>);

impl Backend for Kept {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(self.0.clone_with_new_actor())
    }
}

pub(crate) fn adopt(document: Document) -> proseframe::Document<Kept> {
    let profile = Profile::new(
        "cosmic",
        document.schema().clone(),
        SurfaceConfig::rich_text(),
    );
    let kept = Kept(document.store().clone_with_new_actor());
    proseframe::Document::adopt(kept, document, profile, Session::new("cosmic"))
        .expect("a document under a handle of its own store and schema")
}

pub struct Sample {
    pub schema: Schema,
    pub content: Fragment,
}

pub fn sample(document: Document) -> Sample {
    let schema = document.schema().clone();
    let content = adopt(document)
        .read(|read| read.fragment(&read.everything()))
        .expect("no call on the document is running")
        .expect("the whole document is a range of it");
    Sample { schema, content }
}

#[cfg(feature = "automerge")]
pub fn article() -> Document {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/documents/article.automerge");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Document::load(&bytes).expect("the fixture is an automerge document")
}

pub fn marks_document() -> Document {
    let plain: &[Mark] = &[];
    let link = Mark::with_attr(builtin::LINK, "href", "https://example.com");
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    for name in [
        builtin::BOLD,
        builtin::ITALIC,
        builtin::UNDERLINE,
        builtin::STRIKETHROUGH,
        builtin::CODE,
        builtin::LINK,
    ] {
        let spec = schema.mark(name).expect("a built-in mark").clone();
        schema
            .replace_mark(spec.expansion(Expansion::None))
            .expect("the mark is the schema's own");
    }
    let mut doc = testing::fresh_with_schema(schema);
    let mut first = true;
    block(
        &mut doc,
        &mut first,
        BlockType::Heading { level: 1 },
        &[("Every mark", plain)],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[
            ("Plain, then ", plain),
            ("bold", &[Mark::flag(builtin::BOLD)]),
            (", ", plain),
            ("italic", &[Mark::flag(builtin::ITALIC)]),
            (", ", plain),
            (
                "bold italic",
                &[Mark::flag(builtin::BOLD), Mark::flag(builtin::ITALIC)],
            ),
            (", ", plain),
            ("underlined", &[Mark::flag(builtin::UNDERLINE)]),
            (", ", plain),
            ("struck through", &[Mark::flag(builtin::STRIKETHROUGH)]),
            (", ", plain),
            ("inline code", &[Mark::flag(builtin::CODE)]),
            (", and ", plain),
            ("a link", std::slice::from_ref(&link)),
            (
                ", then a long tail of ordinary words so that the paragraph wraps over several rows.",
                plain,
            ),
        ],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::bullet(0),
        &[
            ("A bullet with ", plain),
            ("code", &[Mark::flag(builtin::CODE)]),
        ],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Blockquote,
        &[
            ("A quotation with ", plain),
            ("emphasis", &[Mark::flag(builtin::ITALIC)]),
        ],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::CodeBlock,
        &[(
            "fn main() {\n    println!(\"the whole block is monospace\");\n}",
            plain,
        )],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[(
            "Inline atoms: ~ wrote this section, and one at the end: ~",
            plain,
        )],
    );
    let index = doc.block_count() - 1;
    place_atoms(
        &mut doc,
        index,
        &[("mention", "the surveyor"), ("mention", "the north ridge")],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[(
            "A break beside an atom: ~ sits before the break,\nand this line comes after it.",
            plain,
        )],
    );
    let index = doc.block_count() - 1;
    place_atoms(&mut doc, index, &[("mention", "the parish survey")]);
    let end = doc.len();
    let _ = doc.split_block(end, Block::new(builtin::HORIZONTAL_RULE));
    let end = doc.len();
    let _ = doc.split_block(
        end,
        Block::new(builtin::IMAGE)
            .with_attr("src", "cat.png")
            .with_attr("alt", "a placeholder image")
            .with_attr("height", 120_i64),
    );
    let end = doc.len();
    let _ = doc.split_block(end, Block::new(builtin::PARAGRAPH));
    let _ = doc.insert(doc.len(), "The last paragraph.");
    doc.take_changes();
    doc
}

pub fn table_document() -> Document {
    let plain: &[Mark] = &[];
    let mut doc = testing::fresh();
    let mut first = true;
    block(
        &mut doc,
        &mut first,
        BlockType::Heading { level: 2 },
        &[("A table", plain)],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[(
            "A paragraph before the table, long enough to wrap in the column.",
            plain,
        )],
    );
    let table = doc.insert_table(doc.len(), 3, 3).unwrap();
    let cells: Vec<(usize, usize, proseframe::model::tablemap::CellRef)> = {
        let map = doc.table(&table).expect("a table");
        let mut cells = Vec::new();
        for row in 0..3 {
            for col in 0..3 {
                if let Some(cell) = map.cell_at(row, col) {
                    cells.push((row, col, cell.cell.clone()));
                }
            }
        }
        cells
    };
    for (row, col, cell) in &cells {
        let index = {
            let map = doc.table(&table).expect("a table");
            map.cell_at(*row, *col).and_then(|c| c.first_block())
        };
        let Some(index) = index else { continue };
        let at = doc.block(index).expect("a stored cell").range.start + 1;
        let text = if *row == 0 {
            format!("Header {}", col + 1)
        } else {
            format!("Row {} column {}", row + 1, col + 1)
        };
        doc.insert(at, &text).unwrap();
        if *row == 0 {
            doc.set_cell_attr(&table, cell, "header", AttrValue::Bool(true))
                .unwrap();
        }
    }
    let at = doc.len();
    doc.split_block(at, BlockType::Paragraph).unwrap();
    doc.insert(at + 1, "A paragraph after the table.").unwrap();
    doc.take_changes();
    doc
}

pub fn atom_at_a_row_edge() -> Document {
    let plain: &[Mark] = &[];
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    let mut first = true;
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[("before ~ after the atom", plain)],
    );
    let index = doc.block_count() - 1;
    place_atoms(&mut doc, index, &[("mention", "a name")]);
    doc.take_changes();
    doc
}

pub fn place_atoms(doc: &mut Document, index: usize, atoms: &[(&str, &str)]) {
    let info = doc.block(index).expect("the block was just added");
    let text = doc.block_text(index).unwrap_or_default();
    let spots: Vec<usize> = text
        .chars()
        .enumerate()
        .filter(|(_, ch)| *ch == '~')
        .map(|(i, _)| info.range.start + 1 + i)
        .collect();
    for (k, pos) in spots.iter().enumerate().rev() {
        let (family, label) = atoms[k.min(atoms.len() - 1)];
        doc.delete(*pos..*pos + 1).expect("the marker is there");
        doc.insert_atom(*pos, family, &Payload::new().with("text", label))
            .expect("the schema declares every family used here");
    }
}

pub fn block(doc: &mut Document, first: &mut bool, kind: BlockType, parts: &[(&str, &[Mark])]) {
    if *first {
        doc.set_block_type(0, kind).unwrap();
        *first = false;
    } else {
        doc.split_block(doc.len(), kind).unwrap();
    }
    let base = doc.len();
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut offset = 0;
    for (part, marks) in parts {
        let chars = part.chars().count();
        spans.push((offset, offset + chars, *marks));
        offset += chars;
        text.push_str(part);
    }
    doc.insert(base, &text).unwrap();
    for (start, end, marks) in spans {
        for key in marks {
            doc.set_mark(base + start..base + end, key, true).unwrap();
        }
    }
}
