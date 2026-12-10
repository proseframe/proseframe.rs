//! Content as a value: blocks, their runs of text, marks and annotations.
//!
//! A [`Fragment`] is what a read hands out ([`crate::document::Read::fragment`]),
//! what code builds ([`Fragment::build`]), what copy and paste carry
//! ([`crate::engine::ClipboardPayload::fragment`]), what HTML turns into
//! (`crate::engine::from_html`), and what a new document starts with
//! ([`crate::document::Initial::content`]).
//!
//! **Atoms travel on the run.** An atom's mark covers exactly one
//! sentinel character and nothing else carries it, so the run holding an
//! atom is that one character: [`FragmentRun::atom`] says which, and
//! there are no offsets to keep in step. Writing it makes a *new* atom
//! with a fresh id and a copy of the metadata.
//!
//! **Inline containers travel as their tokens.** A node
//! ([`crate::model::inline`]) is its two boundary tokens with its content
//! between them, in the runs as in the model: each token's run is one
//! sentinel with a [`FragmentToken`] saying which node it bounds, its
//! role, and the node's attributes. A copy that cuts through a node holds
//! one of its tokens and not the other, so the fragment is **open** on
//! that side, as a ProseMirror slice is.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::atoms::SENTINEL;
use crate::model::{AttrValue, Block, DocumentId, Mark, Payload, TokenRole};

/// An inline atom inside a fragment: what it takes to make the same atom
/// again somewhere else, with a fresh id.
///
/// It sits **on the run** rather than at an offset, because an atom's
/// mark covers exactly one sentinel and no other character shares it: the
/// run carrying an atom is always that one character. So a fragment
/// carries its atoms structurally — nothing to keep in step when text
/// around them is added or dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentAtom {
    /// The schema's atomic mark family.
    pub family: String,
    /// The instance id the atom had **where it was copied from**, when it
    /// came from a document; `None` for one built from foreign HTML or by
    /// a plugin.
    ///
    /// It is information, never identity: a paste always mints a fresh
    /// id, so two pastes of one copy are two atoms. What it is for is the
    /// `data-atom-id` in the HTML, so an application can recognize where
    /// a citation came from.
    pub id: Option<String>,
    /// The metadata to copy onto the new atom.
    pub meta: Payload,
}

impl FragmentAtom {
    /// An atom of `family` with this metadata and no source id.
    pub fn new(family: impl Into<String>, meta: Payload) -> FragmentAtom {
        FragmentAtom {
            family: family.into(),
            id: None,
            meta,
        }
    }
}

impl FragmentAtom {
    /// The atom's fallback text: its `text` metadata, else the family
    /// name (`crate::model::atoms::fallback_text`). What a plain-text
    /// paste and a surface that does not take atoms get instead of the
    /// atom.
    pub fn fallback_text(&self) -> String {
        crate::model::atoms::fallback_text(&self.meta, &self.family)
    }
}

/// An inline container's boundary token inside a fragment
/// ([`FragmentRun::token`]): which node it bounds, which of its two
/// tokens it is, and what the node is.
///
/// Both tokens of a node carry the node's type, id and attributes, so a
/// fragment cut through the node still says what it was on the side it
/// holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentToken {
    /// The node's type: an inline container family of the schema.
    pub family: String,
    /// The instance id the node had where it was copied from (minted for
    /// one read from HTML that names none). It pairs a fragment's two
    /// tokens of one node. A paste keeps it when no token of that
    /// instance stands in the document (a cut and a paste, a paste into
    /// another document) and gives the pasted node a fresh one when one
    /// does (a copy and a paste), as for container instances.
    pub id: String,
    /// Which of the node's two tokens this is.
    pub role: TokenRole,
    /// The node's attributes.
    pub attrs: BTreeMap<String, AttrValue>,
}

/// A run of text with uniform formatting inside a [`FragmentBlock`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentRun {
    /// The text.
    pub text: String,
    /// Its formatting.
    pub formatting: BTreeSet<Mark>,
    /// The inline atom this run *is*, when it is one: then `text` is the
    /// single [`crate::model::atoms::SENTINEL`] character.
    pub atom: Option<FragmentAtom>,
    /// The inline container token this run *is*, when it is one: then
    /// `text` is the single [`crate::model::atoms::SENTINEL`] character,
    /// and `formatting` is the node's own (only a node of an
    /// [atom](crate::model::InlineSpec::atom) type carries any).
    pub token: Option<FragmentToken>,
    /// The **range annotations** covering this run, by their fragment id
    /// ([`Fragment::annotations`] says what each one is).
    ///
    /// Ids on the run and the payload beside it, exactly as the model
    /// stores an instance ([`crate::model::instances`]): an annotation
    /// covers a stretch of runs and there is nothing per-run to say
    /// about it.
    pub annotations: BTreeSet<String>,
}

impl FragmentRun {
    /// A run of text with formatting and no atom.
    pub fn new(text: impl Into<String>, formatting: BTreeSet<Mark>) -> FragmentRun {
        FragmentRun {
            text: text.into(),
            formatting,
            atom: None,
            token: None,
            annotations: BTreeSet::new(),
        }
    }

    /// A run that is one inline container token: the sentinel, with the
    /// node's own formatting.
    pub fn token(token: FragmentToken, formatting: BTreeSet<Mark>) -> FragmentRun {
        FragmentRun {
            text: SENTINEL.to_string(),
            formatting,
            atom: None,
            token: Some(token),
            annotations: BTreeSet::new(),
        }
    }

    /// A run that is one inline atom: the sentinel, with the formatting
    /// of the text it sits in.
    pub fn atom(atom: FragmentAtom, formatting: BTreeSet<Mark>) -> FragmentRun {
        FragmentRun {
            text: SENTINEL.to_string(),
            formatting,
            atom: Some(atom),
            token: None,
            annotations: BTreeSet::new(),
        }
    }

    /// This run with `annotations` covering it (builder style).
    #[must_use]
    pub fn annotated<I, T>(mut self, annotations: I) -> FragmentRun
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.annotations
            .extend(annotations.into_iter().map(Into::into));
        self
    }
}

/// One block of a fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentBlock {
    /// The block's type, parents and attributes. Ignored for the first
    /// block of a paste, which goes into the block the caret is in.
    pub block: Block,
    /// The runs, in order.
    pub runs: Vec<FragmentRun>,
}

impl FragmentBlock {
    /// The block's text, atoms as their sentinels: what goes into the
    /// document.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// True when any run of the block is an inline atom.
    pub fn has_atoms(&self) -> bool {
        self.runs.iter().any(|run| run.atom.is_some())
    }

    /// True when any run of the block is an inline container's token.
    pub fn has_tokens(&self) -> bool {
        self.runs.iter().any(|run| run.token.is_some())
    }

    /// Length in code points.
    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.chars().count()).sum()
    }

    /// True when the block holds no text.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A range annotation inside a fragment: what it is, not where it is.
///
/// Where it is, is on the runs ([`FragmentRun::annotations`]), keyed by
/// [`Self::id`] — the same split the model makes, and the reason an
/// annotation needs no offsets to keep in step when the text around it
/// changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentAnnotation {
    /// The kind: the schema's annotated mark family.
    pub kind: String,
    /// The id it has **inside this fragment**, which is what
    /// [`FragmentRun::annotations`] names. It is the source document's
    /// id when the fragment was copied from one; a paste always mints a
    /// fresh one, so this is information, never identity.
    pub id: String,
    /// Everything the annotation says.
    pub payload: Payload,
}

/// A container instance inside a fragment
/// ([`crate::model::BlockSpec::instanced`]): which one, and what its
/// attributes are. The blocks inside it name it in their chains as
/// `<name>:<id>`; what it holds lives beside the blocks, as an
/// annotation's payload does.
///
/// The id is the one it had where it was copied from. A paste keeps it
/// when no block of the document names that instance any more (a cut and
/// a paste, or a paste into another document) and gives the pasted one a
/// fresh id when one does (a copy and a paste), so a paste never makes
/// two nodes that are one: TipTap `UniqueID`'s rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentContainer {
    /// The container's type.
    pub name: String,
    /// The instance id.
    pub id: String,
    /// Its attributes.
    pub attrs: BTreeMap<String, AttrValue>,
}

impl FragmentContainer {
    /// The parent-chain entry the blocks inside it carry, `<name>:<id>`.
    pub fn entry(&self) -> String {
        format!("{}:{}", self.name, self.id)
    }
}

/// The structured clipboard form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment {
    /// The document the fragment was copied from, so a plugin's
    /// [`on_paste`](crate::document::Plugin::on_paste) can tell a paste within
    /// one document from a paste between two (and, say, drop an
    /// annotation kind that only means something where it was made).
    pub source: DocumentId,
    /// The blocks, at least one.
    pub blocks: Vec<FragmentBlock>,
    /// The range annotations covering the copied text, in the order
    /// [`Contents::annotations`](crate::model::Contents::annotations) answers — document order,
    /// then by id — and not necessarily one per id in the runs: an id the runs do not carry is
    /// dropped on paste. The runs say which text each one covers.
    pub annotations: Vec<FragmentAnnotation>,
    /// The container instances the blocks' chains name, with their
    /// attributes, sorted by entry. An instance the chains name and this
    /// does not list is pasted with its attributes at their defaults.
    pub containers: Vec<FragmentContainer>,
    /// The blocks are **one whole node**, as a node selection of a
    /// container copies it (ProseMirror's `NodeSelection.content()`, a
    /// slice open at neither end): their chains start at the node, and a
    /// paste puts the node whole beside the caret's block
    /// (`replaceSelectionWith`), rather than giving the first block's
    /// text to the caret's block as a slice of text does.
    pub closed: bool,
}

impl Fragment {
    /// One container instance by its parent-chain entry (`<name>:<id>`).
    pub fn container(&self, entry: &str) -> Option<&FragmentContainer> {
        self.containers.iter().find(|c| c.entry() == entry)
    }

    /// One annotation by its fragment id.
    pub fn annotation(&self, id: &str) -> Option<&FragmentAnnotation> {
        self.annotations.iter().find(|a| a.id == id)
    }

    /// Every inline container token in the fragment, in order.
    pub fn tokens(&self) -> impl Iterator<Item = &FragmentToken> {
        self.blocks
            .iter()
            .flat_map(|b| b.runs.iter())
            .filter_map(|r| r.token.as_ref())
    }

    /// Every inline atom in the fragment, in order.
    pub fn atoms(&self) -> impl Iterator<Item = &FragmentAtom> {
        self.blocks
            .iter()
            .flat_map(|b| b.runs.iter())
            .filter_map(|r| r.atom.as_ref())
    }
}

impl Fragment {
    /// Build a fragment in code, block by block:
    ///
    /// ```
    /// use proseframe::model::Fragment;
    ///
    /// let content = Fragment::build(|f| {
    ///     f.heading(1, "Frost dates");
    ///     f.paragraph().text("We planted ").bold("late").text(" this year.");
    /// });
    /// assert_eq!(content.blocks.len(), 2);
    /// ```
    ///
    /// A fragment built with no block holds one empty paragraph.
    pub fn build(f: impl FnOnce(&mut FragmentBuilder)) -> Fragment {
        let mut builder = FragmentBuilder::default();
        f(&mut builder);
        builder.finish()
    }
}

/// What [`Fragment::build`] hands its closure: adds blocks in order, and
/// the annotations their runs carry.
#[derive(Debug, Default)]
pub struct FragmentBuilder {
    blocks: Vec<RunsBuilder>,
    annotations: Vec<FragmentAnnotation>,
    tables: usize,
}

impl FragmentBuilder {
    /// A new block of `kind`, empty until its runs are added.
    pub fn block(&mut self, kind: impl Into<Block>) -> &mut RunsBuilder {
        let index = self.blocks.len();
        self.blocks.push(RunsBuilder {
            block: kind.into(),
            runs: Vec::new(),
        });
        &mut self.blocks[index]
    }

    /// A new paragraph.
    pub fn paragraph(&mut self) -> &mut RunsBuilder {
        self.block(crate::model::BlockType::Paragraph)
    }

    /// A new heading of `level` holding `text`.
    pub fn heading(&mut self, level: u8, text: &str) -> &mut RunsBuilder {
        self.block(crate::model::BlockType::Heading { level })
            .text(text)
    }

    /// A new table, its rows and cells added in `build`:
    ///
    /// ```
    /// use proseframe::model::Fragment;
    ///
    /// let content = Fragment::build(|f| {
    ///     f.table(|t| {
    ///         t.row(|r| {
    ///             r.header(|c| {
    ///                 c.paragraph().text("Plot");
    ///             });
    ///             r.header(|c| {
    ///                 c.paragraph().text("Frost date");
    ///             });
    ///         });
    ///         t.row(|r| {
    ///             r.cell(|c| {
    ///                 c.paragraph().text("North bed");
    ///             });
    ///             r.cell(|c| {
    ///                 c.paragraph().text("May 3");
    ///             });
    ///         });
    ///     });
    /// });
    /// assert_eq!(content.blocks.len(), 4);
    /// ```
    ///
    /// Each cell is the blocks it holds, one empty paragraph when it adds
    /// none. Cells fill a row left to right, around the slots that
    /// earlier rows' spans cover, as the cells of an HTML table do. The
    /// table is written as a pasted one is, and under the table
    /// container of the built-in schema.
    pub fn table(&mut self, build: impl FnOnce(&mut TableBuilder)) -> &mut FragmentBuilder {
        self.tables += 1;
        let mut table = TableBuilder {
            id: format!("t{}", self.tables),
            rows: 0,
            cells: 0,
            blocks: Vec::new(),
        };
        build(&mut table);
        self.blocks.extend(table.blocks);
        self
    }

    /// An annotation the runs can carry ([`RunsBuilder::annotated`]). Each
    /// call is a new annotation; written into a document, it gets a fresh
    /// id there.
    pub fn annotation(&mut self, annotation: crate::model::Annotation) -> FragmentAnnotationKey {
        let id = format!("a{}", self.annotations.len() + 1);
        self.annotations.push(FragmentAnnotation {
            kind: annotation.kind,
            id: id.clone(),
            payload: annotation.payload,
        });
        FragmentAnnotationKey(id)
    }

    fn finish(self) -> Fragment {
        let mut blocks: Vec<FragmentBlock> = self
            .blocks
            .into_iter()
            .map(|b| FragmentBlock {
                block: b.block,
                runs: b.runs,
            })
            .collect();
        if blocks.is_empty() {
            blocks.push(FragmentBlock {
                block: crate::model::BlockType::Paragraph.into(),
                runs: Vec::new(),
            });
        }
        Fragment {
            source: DocumentId::new(),
            blocks,
            annotations: self.annotations,
            containers: Vec::new(),
            closed: false,
        }
    }
}

/// The rows of one table being built ([`FragmentBuilder::table`]).
#[derive(Debug)]
pub struct TableBuilder {
    id: String,
    rows: usize,
    cells: usize,
    blocks: Vec<RunsBuilder>,
}

impl TableBuilder {
    /// A new row, its cells added in `build`.
    pub fn row(&mut self, build: impl FnOnce(&mut RowBuilder)) -> &mut TableBuilder {
        self.rows += 1;
        let row = format!("r{}", self.rows);
        let mut row = RowBuilder { table: self, row };
        build(&mut row);
        self
    }
}

/// The cells of one table row being built ([`TableBuilder::row`]).
#[derive(Debug)]
pub struct RowBuilder<'a> {
    table: &'a mut TableBuilder,
    row: String,
}

impl RowBuilder<'_> {
    /// A new cell, its blocks added in `build`.
    pub fn cell(&mut self, build: impl FnOnce(&mut CellBuilder)) -> &mut Self {
        self.push(false, build)
    }

    /// A new header cell (`<th>`), its blocks added in `build`.
    pub fn header(&mut self, build: impl FnOnce(&mut CellBuilder)) -> &mut Self {
        self.push(true, build)
    }

    fn push(&mut self, header: bool, build: impl FnOnce(&mut CellBuilder)) -> &mut Self {
        self.table.cells += 1;
        let mut cell = CellBuilder {
            blocks: Vec::new(),
            rowspan: 1,
            colspan: 1,
            width: None,
        };
        build(&mut cell);
        if cell.blocks.is_empty() {
            cell.paragraph();
        }
        let col = format!("c{}", self.table.cells);
        let (rowspan, colspan, width) = (cell.rowspan, cell.colspan, cell.width);
        for (n, mut block) in cell.blocks.into_iter().enumerate() {
            let mut attrs = Block::new(block.block.type_name.clone())
                .with_parents([crate::model::builtin::TABLE])
                .with_attr(crate::model::TABLE_ATTR, self.table.id.as_str())
                .with_attr(crate::model::ROW_ATTR, self.row.as_str())
                .with_attr(crate::model::COL_ATTR, col.as_str());
            attrs.attrs.extend(block.block.attrs);
            if rowspan > 1 {
                attrs = attrs.with_attr(crate::model::ROWSPAN_ATTR, rowspan);
            }
            if colspan > 1 {
                attrs = attrs.with_attr(crate::model::COLSPAN_ATTR, colspan);
            }
            if header {
                attrs = attrs.with_attr(crate::model::HEADER_ATTR, true);
            }
            if let Some(width) = width.filter(|_| n == 0) {
                attrs = attrs.with_attr(crate::model::tables::WIDTH_ATTR, width);
            }
            block.block = attrs;
            self.table.blocks.push(block);
        }
        self
    }
}

/// The blocks of one table cell being built ([`RowBuilder::cell`]).
#[derive(Debug)]
pub struct CellBuilder {
    blocks: Vec<RunsBuilder>,
    rowspan: i64,
    colspan: i64,
    width: Option<i64>,
}

impl CellBuilder {
    /// A new block of `kind` in the cell, empty until its runs are added.
    pub fn block(&mut self, kind: impl Into<Block>) -> &mut RunsBuilder {
        let index = self.blocks.len();
        self.blocks.push(RunsBuilder {
            block: kind.into(),
            runs: Vec::new(),
        });
        &mut self.blocks[index]
    }

    /// A new paragraph in the cell.
    pub fn paragraph(&mut self) -> &mut RunsBuilder {
        self.block(crate::model::BlockType::Paragraph)
    }

    /// A new heading of `level` in the cell, holding `text`.
    pub fn heading(&mut self, level: u8, text: &str) -> &mut RunsBuilder {
        self.block(crate::model::BlockType::Heading { level })
            .text(text)
    }

    /// The cell spans `rows` rows (at least one).
    pub fn rowspan(&mut self, rows: usize) -> &mut CellBuilder {
        self.rowspan = i64::try_from(rows.max(1)).unwrap_or(i64::MAX);
        self
    }

    /// The cell spans `cols` columns (at least one).
    pub fn colspan(&mut self, cols: usize) -> &mut CellBuilder {
        self.colspan = i64::try_from(cols.max(1)).unwrap_or(i64::MAX);
        self
    }

    /// The width, in pixels, of the column the cell starts in.
    pub fn width(&mut self, pixels: i64) -> &mut CellBuilder {
        self.width = Some(pixels);
        self
    }
}

/// One annotation of a fragment being built, for the runs that carry it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FragmentAnnotationKey(String);

/// The runs of one block being built ([`FragmentBuilder::block`]).
#[derive(Debug)]
pub struct RunsBuilder {
    block: Block,
    runs: Vec<FragmentRun>,
}

impl RunsBuilder {
    /// Plain text.
    pub fn text(&mut self, text: &str) -> &mut RunsBuilder {
        self.marked(text, &[])
    }

    /// Bold text.
    pub fn bold(&mut self, text: &str) -> &mut RunsBuilder {
        self.marked(text, &[Mark::flag(crate::model::schema::builtin::BOLD)])
    }

    /// Italic text.
    pub fn italic(&mut self, text: &str) -> &mut RunsBuilder {
        self.marked(text, &[Mark::flag(crate::model::schema::builtin::ITALIC)])
    }

    /// Text with these marks.
    pub fn marked(&mut self, text: &str, marks: &[Mark]) -> &mut RunsBuilder {
        if !text.is_empty() {
            self.runs
                .push(FragmentRun::new(text, marks.iter().cloned().collect()));
        }
        self
    }

    /// Text that `annotation` covers. Runs carrying one key, in one block
    /// or across blocks, are one annotation.
    pub fn annotated(
        &mut self,
        annotation: &FragmentAnnotationKey,
        text: &str,
    ) -> &mut RunsBuilder {
        if !text.is_empty() {
            self.runs
                .push(FragmentRun::new(text, BTreeSet::new()).annotated([annotation.0.clone()]));
        }
        self
    }

    /// An inline atom.
    pub fn atom(&mut self, atom: FragmentAtom) -> &mut RunsBuilder {
        self.runs.push(FragmentRun::atom(atom, BTreeSet::new()));
        self
    }

    /// A run made by hand.
    pub fn run(&mut self, run: FragmentRun) -> &mut RunsBuilder {
        self.runs.push(run);
        self
    }
}
