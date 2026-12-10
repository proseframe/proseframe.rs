use proseframe::document::Kit;
use proseframe::engine::SurfaceConfig;
use proseframe::model::testing;
use proseframe::model::{Annotation, Block, BlockType, Expansion, Mark, Payload, Schema, builtin};
use proseframe::model::{Document, InstanceId};

use proseframe::view::theme::Color;

use crate::ink::{Colors, Palette};
use crate::{CALLOUT_BLOCK, COMMENT_KIND, DATE_FAMILY};

pub fn colors() -> Colors {
    Colors::host(
        Palette {
            highlight: Color::rgba(0xf3b52433),
            highlight_active: Color::rgba(0xf3b52466),
            ink: Color::rgba(0xb07714cc),
            ink_active: Color::rgb(0x8a5a06),
            marker_ring: Color::rgb(0xfbfaf7),
            pill: Color::rgba(0x1f5fa91f),
            pill_ink: Color::rgb(0x184a85),
            callout: Color::rgb(0xeef3fa),
            callout_bar: Color::rgb(0x1f5fa9),
        },
        Palette {
            highlight: Color::rgba(0xe0a83a26),
            highlight_active: Color::rgba(0xe0a83a4d),
            ink: Color::rgba(0xd7a244cc),
            ink_active: Color::rgb(0xf0bf5c),
            marker_ring: Color::rgb(0x191816),
            pill: Color::rgba(0x8ab4f833),
            pill_ink: Color::rgb(0xbcd4fb),
            callout: Color::rgb(0x232a33),
            callout_bar: Color::rgb(0x8ab4f8),
        },
    )
}

pub struct Reviewed {
    pub document: Document,
    pub comments: Vec<InstanceId>,
}

impl Reviewed {
    pub fn first(&self) -> InstanceId {
        self.comments.first().cloned().expect("a comment")
    }
}

pub fn kit(colors: Colors) -> Kit {
    let mut schema = Schema::builtin();
    for name in [builtin::BOLD, builtin::ITALIC] {
        let spec = schema.mark(name).expect("a built-in mark").clone();
        schema
            .replace_mark(spec.expansion(Expansion::None))
            .expect("the mark is the schema's own");
    }
    Kit::new(schema, SurfaceConfig::rich_text())
        .with(crate::feature(colors))
        .expect("the built-in schema has none of review's names")
}

pub fn reviewed_document() -> Reviewed {
    let plain: &[Mark] = &[];
    let mut doc = testing::fresh_with_schema(kit(colors()).schema().clone());
    let mut first = true;
    block(
        &mut doc,
        &mut first,
        BlockType::Heading { level: 2 },
        &[("Notes on the draft", plain)],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[
            ("The opening paragraph carries the argument, and it ", plain),
            ("carries it too far", &[Mark::flag(builtin::ITALIC)]),
            (
                " before the reader has been given anything to hold on to. Cut it back to the \
                 claim and the evidence.",
                plain,
            ),
        ],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[("Filed ~ and revised ~ since.", plain)],
    );
    let dated = doc.block_count() - 1;
    place_atoms(
        &mut doc,
        dated,
        &[(DATE_FAMILY, "12 March"), (DATE_FAMILY, "4 April")],
    );
    let at = doc.len();
    doc.split_block(at, Block::new(CALLOUT_BLOCK))
        .expect("the schema declares the block type");
    doc.insert(
        at + 1,
        "Check every figure against the record before this goes out.",
    )
    .expect("the callout takes text");
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[(
            "The closing section repeats the middle one almost word for word,",
            plain,
        )],
    );
    block(
        &mut doc,
        &mut first,
        BlockType::Paragraph,
        &[(
            "and a reader who reached it will have stopped reading by then.",
            plain,
        )],
    );

    let mut comments = Vec::new();
    let mut comment = |doc: &mut Document, block: usize, from: usize, to: usize, body: &str| {
        let start = doc.block(block).expect("the block is there").range.start + 1;
        let id = doc
            .annotate(
                start + from..start + to,
                &Annotation::new(COMMENT_KIND, Payload::new().with("body", body)),
            )
            .expect("the schema declares the comment kind");
        comments.push(id);
    };
    comment(&mut doc, 1, 4, 32, "Whose argument?");
    comment(&mut doc, 1, 12, 52, "This is the sentence to cut.");
    comment(&mut doc, 2, 0, 12, "Which filing?");
    let fourth = doc.block(4).expect("the block is there").range.start + 1;
    let fifth = doc.block(5).expect("the block is there").range.start + 1;
    let id = doc
        .annotate(
            fourth + 4..fifth + 30,
            &Annotation::new(
                COMMENT_KIND,
                Payload::new().with("body", "Merge these two."),
            ),
        )
        .expect("the schema declares the comment kind");
    comments.push(id);

    doc.take_changes();
    Reviewed {
        document: doc,
        comments,
    }
}

fn place_atoms(doc: &mut Document, index: usize, atoms: &[(&str, &str)]) {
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

fn block(doc: &mut Document, first: &mut bool, kind: BlockType, parts: &[(&str, &[Mark])]) {
    if *first {
        doc.set_block_type(0, kind).expect("the first block");
        *first = false;
    } else {
        doc.split_block(doc.len(), kind).expect("a new block");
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
    doc.insert(base, &text).expect("the block takes text");
    for (start, end, marks) in spans {
        for key in marks {
            doc.set_mark(base + start..base + end, key, true)
                .expect("a mark the schema knows");
        }
    }
}
