use std::path::PathBuf;

use proseframe::engine::Command;
use proseframe::view::theme::Theme;
use proseframe_review::ReviewExtension;
use proseframe_review::sample::{self, reviewed_document};

use crate::documents;
use crate::render::Surface;

pub struct Page {
    pub name: &'static str,
    pub what: &'static str,
    build: fn() -> Surface,
}

impl Page {
    pub fn surface(&self) -> Surface {
        (self.build)()
    }
}

pub fn default_output_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/editor-cosmic-pages")
}

pub fn every_page() -> Vec<Page> {
    vec![
        Page {
            name: "article-light",
            what: "the article fixture: prose, headings and lists, wrapped in the \
                   reading column",
            build: article_light,
        },
        Page {
            name: "article-dark",
            what: "the same page in the dark scheme",
            build: article_dark,
        },
        Page {
            name: "marks-light",
            what: "every mark, a list, a quote, a code block, inline atoms, \
                   and a multi-row selection over them",
            build: marks_light,
        },
        Page {
            name: "marks-dark",
            what: "the same document and selection in the dark scheme",
            build: marks_dark,
        },
        Page {
            name: "marks-2x",
            what: "the head of the marks document at 2x: glyphs cut at the \
                   device size, not blown up",
            build: marks_2x,
        },
        Page {
            name: "block-atoms-light",
            what: "the horizontal rule and the image placeholder, the two \
                   block atoms, with a caret in the paragraph below",
            build: block_atoms_light,
        },
        Page {
            name: "table-light",
            what: "a table with a header row and a cell selection, and the \
                   caret inside the head cell",
            build: table_light,
        },
        Page {
            name: "table-dark",
            what: "the same table in the dark scheme",
            build: table_dark,
        },
        Page {
            name: "atom-row-edge-light",
            what: "an inline atom at the right edge of a row: one chip on \
                   one row, the rule the layout states and this shaper has \
                   to join cosmic-text's rows to keep",
            build: atom_at_a_row_edge,
        },
        Page {
            name: "review-light",
            what: "an outside extension drawing on the page: overlapping \
                   comments with a wash and a squiggly underline, a marker \
                   per comment in the right margin, a hovered comment drawn \
                   stronger, two inline date pills and a callout panel",
            build: review_light,
        },
        Page {
            name: "review-2x",
            what: "the head of the same page at 2x: the extension's \
                   rectangles are logical pixels like everything else",
            build: review_2x,
        },
        Page {
            name: "composition-light",
            what: "marked text under an IME composition, underlined at the \
                   row's foot, with the caret",
            build: composition_light,
        },
    ]
}

pub fn page(name: &str) -> Option<Page> {
    every_page().into_iter().find(|p| p.name == name)
}

fn article(theme: Theme) -> Surface {
    Surface::new(
        documents::article(),
        crate::reading_shaper(),
        theme,
        (480.0, 620.0),
    )
}

fn article_light() -> Surface {
    article(Theme::light())
}

fn article_dark() -> Surface {
    article(Theme::dark())
}

fn marks(theme: Theme, size: (f32, f32), scale: f32) -> Surface {
    let mut surface = Surface::new(
        documents::marks_document(),
        crate::reading_shaper(),
        theme,
        size,
    );
    surface.set_scale(scale);
    let start = block_text_start(&mut surface, 0) + 6;
    let end = block_text_start(&mut surface, 1) + 120;
    select(&mut surface, start, end);
    surface
}

fn marks_light() -> Surface {
    marks(Theme::light(), (480.0, 700.0), 1.0)
}

fn marks_dark() -> Surface {
    marks(Theme::dark(), (480.0, 700.0), 1.0)
}

fn marks_2x() -> Surface {
    marks(Theme::light(), (480.0, 260.0), 2.0)
}

fn block_atoms_light() -> Surface {
    let mut surface = Surface::new(
        documents::marks_document(),
        crate::reading_shaper(),
        Theme::light(),
        (480.0, 420.0),
    );
    let last = surface.bind(|b| b.editor.document().block_count()) - 1;
    let at = block_text_start(&mut surface, last) + 4;
    select(&mut surface, at, at);
    surface.reveal_caret();
    surface
}

fn table(theme: Theme) -> Surface {
    let mut surface = Surface::new(
        documents::table_document(),
        crate::reading_shaper(),
        theme,
        (480.0, 420.0),
    );
    surface.bind(|b| {
        let doc = b.editor.document();
        let id = doc
            .tables()
            .first()
            .cloned()
            .expect("the document has a table");
        let cell_start = |row: usize, col: usize| {
            let index = doc
                .table(&id)
                .and_then(|map| map.cell_at(row, col)?.first_block())
                .expect("a stored cell");
            doc.block(index).expect("a block").range.start + 1
        };
        let (anchor, head) = (cell_start(1, 0), cell_start(2, 1));
        b.editor
            .execute(Command::SelectCells { anchor, head })
            .expect("the cells are in one table");
    });
    surface
}

fn table_light() -> Surface {
    table(Theme::light())
}

fn table_dark() -> Surface {
    table(Theme::dark())
}

fn composition_light() -> Surface {
    let mut surface = Surface::new(
        documents::marks_document(),
        crate::reading_shaper(),
        Theme::light(),
        (480.0, 300.0),
    );
    let at = block_text_start(&mut surface, 1) + 12;
    select(&mut surface, at, at);
    surface.bind(|b| {
        b.editor
            .begin_composition()
            .expect("a collapsed selection can start a composition");
        b.editor
            .update_composition("compositing", 11)
            .expect("marked text replaces the marked range");
    });
    surface
}

fn review(theme: Theme, size: (f32, f32), scale: f32) -> Surface {
    let sample = reviewed_document();
    let first = sample.first();
    let mut surface = Surface::new(sample.document, crate::reading_shaper(), theme, size);
    surface.set_scale(scale);
    let mut typography = surface.layout.typography().clone();
    typography.padding = 40.0;
    surface.layout.set_typography(typography);
    surface.add_feature(proseframe_review::feature(sample::colors()));
    surface
        .extension_mut::<ReviewExtension>()
        .expect("the feature made one for the view")
        .set_hovered(Some(first));
    surface
}

fn review_light() -> Surface {
    review(Theme::light(), (480.0, 560.0), 1.0)
}

fn review_2x() -> Surface {
    review(Theme::light(), (480.0, 260.0), 2.0)
}

fn block_text_start(surface: &mut Surface, block: usize) -> usize {
    surface.bind(|b| {
        b.editor
            .document()
            .block(block)
            .expect("the block is in the document")
            .range
            .start
            + 1
    })
}

fn select(surface: &mut Surface, from: usize, to: usize) {
    surface.bind(|b| {
        b.editor
            .execute(Command::MoveTo {
                pos: from,
                extend: false,
            })
            .expect("a position in the document");
        if to != from {
            b.editor
                .execute(Command::MoveTo {
                    pos: to,
                    extend: true,
                })
                .expect("a position in the document");
        }
    });
}

fn atom_at_a_row_edge() -> Surface {
    Surface::new(
        documents::atom_at_a_row_edge(),
        crate::reading_shaper(),
        Theme::light(),
        (170.0, 140.0),
    )
}
