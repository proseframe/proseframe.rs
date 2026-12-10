use std::rc::Rc;

use crate::view::a11y::{
    A11yChild, ExposedBlock, InlineA11yNode, InlineSpan, RunPosition, Source, TextRunNode,
    document_end, exposed_text, selection_runs_at,
};
use crate::view::control::{self, Response};
use crate::view::extension::InputOwner;
use crate::view::front_end::{Bound, FrontEnd};
use crate::view::ime;
use crate::view::layout::{BlockLayout, SpokenBlock};

/// What the editor's node says about itself to assistive technology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A11yNode {
    /// A multiline text input while the document may be edited, which is
    /// what makes a selection announceable at all; a plain document
    /// otherwise.
    pub text_input: bool,
    /// Marked read-only while the extensions own input. An editable view
    /// stays a text input then, so assistive technology keeps reading it
    /// and announcing the selection they set.
    pub read_only: bool,
    /// Offers the edit actions (`ReplaceSelectedText`, `SetValue`): only
    /// while the view accepts input, which is when it takes them.
    pub accepts_edits: bool,
}

impl FrontEnd {
    /// What the editor's node says about itself, as things stand.
    pub fn a11y_node(&self) -> A11yNode {
        A11yNode {
            text_input: self.editable && self.is_text_input(),
            read_only: self.input == InputOwner::Extensions,
            accepts_edits: self.accepts_input(),
        }
    }
}

/// One frame of the editor's node for assistive technology: its runs, the
/// named inlines over them, and the selection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct A11ySnapshot {
    /// Every visual row of the laid-out blocks, with its geometry in the
    /// adapter's coordinates, and every line of the other blocks, with
    /// none ([`crate::adapter::front_end::a11y`], "Blocks that are not laid out"), each
    /// with its place in a table, in reading order: a row is cut into more
    /// than one where a named inline starts or ends ([`InlineA11yNode`]).
    pub runs: Vec<TextRunNode>,
    /// The inline containers whose views name them
    /// ([`crate::extension::inline::InlineNodeView::accessible_name`]) that have
    /// a character in `runs`, in document order: each an element of its
    /// own over its runs.
    pub inlines: Vec<InlineA11yNode>,
    /// The editor node's children in reading order: every run that is in
    /// no named inline, and each outermost named inline at the place of
    /// its first run. Every run is in exactly one children list, this one
    /// or an inline's.
    pub children: Vec<A11yChild>,
    /// The selection as positions in `runs`, anchor first: only for a
    /// text input ([`A11yNode::text_input`]), and only while there is a
    /// run.
    pub selection: Option<(RunPosition, RunPosition)>,
}

impl A11ySnapshot {
    /// The text as a platform reads it from the runs: their values
    /// joined, a `\n` between blocks ([`crate::adapter::front_end::a11y`], "Line and
    /// paragraph ends"). What a front end gives the editor's node as its
    /// value while it is a text input: AccessKit derives a value from the
    /// runs only for a single-line input (`accesskit_consumer`'s
    /// `Node::write_value`), so a multiline one with none reads empty to
    /// the platform's value attribute while its ranges read the text.
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.value.as_str()).collect()
    }
}

impl Bound<'_> {
    /// This frame's runs and selection: every block's, those of `blocks` —
    /// the laid-out blocks in document space, as a frame returned them
    /// ([`crate::extension::frame::Prepared::blocks`]) — with their geometry,
    /// placed at `origin`, the adapter's coordinates of document `(0, 0)`,
    /// and every other block's from its text alone, made once and kept
    /// until it changes ([`crate::adapter::front_end::a11y`], "Blocks that are not laid
    /// out"). A front end calls it only while a screen reader is
    /// connected: with none, no block's text is made.
    ///
    /// The selection is the first installed extension's reading position
    /// when one has one
    /// ([`crate::extension::Extension::accessible_selection`]), else
    /// the one the input method is told about too
    /// ([`crate::adapter::front_end::ImeQuery::Selected`]): the anchor
    /// cell's text while a cell
    /// selection is up.
    ///
    /// The text of a node the presentation collapses
    /// ([`crate::view::presentation`]) stays in the runs, in reading order
    /// between its neighbors, its bounds where the node is placed out of
    /// the flow (at the place it collapsed to): a gesture's collapse is not
    /// an edit. AccessKit has no property that says a node is being moved,
    /// so nothing marks it.
    pub fn a11y_snapshot(
        &mut self,
        blocks: &[(usize, (f32, f32), Rc<BlockLayout>)],
        origin: (f32, f32),
    ) -> A11ySnapshot {
        let placed: Vec<(usize, (f32, f32), Rc<BlockLayout>)> = self
            .layout
            .with_collapsed(blocks)
            .iter()
            .map(|(i, (x, y), layout)| (*i, (origin.0 + x, origin.1 + y), Rc::clone(layout)))
            .collect();
        let doc = self.editor.document();
        self.layout.ask_every_block_left(doc);
        let count = self.layout.block_count();
        let mut laid: Vec<Option<usize>> = vec![None; count];
        for (n, (index, _, _)) in placed.iter().enumerate() {
            if let Some(at) = laid.get_mut(*index) {
                *at = Some(n);
            }
        }
        let spoken: Vec<Option<Rc<SpokenBlock>>> = laid
            .iter()
            .enumerate()
            .map(|(index, laid)| laid.is_none().then(|| self.layout.spoken(doc, index)))
            .collect();
        let exposed: Vec<ExposedBlock<'_>> = (0..count)
            .map(|index| match (laid[index], &spoken[index]) {
                (Some(n), _) => ExposedBlock::Laid(index, placed[n].1, &placed[n].2),
                (None, Some(spoken)) => ExposedBlock::Text(index, spoken),
                (None, None) => unreachable!("a block not laid out has its text"),
            })
            .collect();
        let layout = &*self.layout;
        let named = |_: usize, block: &Source<'_>| -> Vec<InlineSpan> {
            block
                .open_tokens()
                .filter_map(|token| {
                    let laid = token.node.clone()?;
                    let (name, role) = layout.inline_accessible(doc, &token.id)?;
                    Some(InlineSpan {
                        id: token.id.clone(),
                        laid,
                        name,
                        role,
                    })
                })
                .collect()
        };
        let atom = |block: &BlockLayout| {
            doc.schema()
                .block(&block.block.type_name)
                .is_some_and(|spec| spec.content == crate::model::BlockContent::Atom)
        };
        let text = exposed_text(
            &exposed,
            |block| layout.cell_position(block),
            |block| layout.marker_text(doc.schema(), block),
            named,
            atom,
        );
        let runs = text.runs;
        let selection = if self.core.a11y_node().text_input {
            let reported = self
                .core
                .extensions
                .iter()
                .find_map(|extension| extension.accessible_selection());
            let (anchor, head) = if let Some(range) = reported {
                let end = doc.len();
                (
                    crate::engine::drawn::TextEnd::at(range.start.min(end)),
                    crate::engine::drawn::TextEnd::at(range.end.min(end)),
                )
            } else {
                let selection = ime::reported_selection(self.editor);
                match &selection {
                    crate::engine::Selection::Text { .. } => self.editor.selection_ends(),
                    _ => (
                        crate::engine::drawn::TextEnd::at(selection.anchor()),
                        crate::engine::drawn::TextEnd::at(selection.head()),
                    ),
                }
            };
            let at = |end: crate::engine::drawn::TextEnd| {
                let (block, offset) = layout.locate_position(end.pos);
                let inner = if layout.block_start(block) + 1 + offset == end.pos {
                    end.inner
                } else {
                    0
                };
                (block, offset, inner)
            };
            selection_runs_at(&runs, at(anchor), at(head))
        } else {
            None
        };
        A11ySnapshot {
            runs,
            inlines: text.inlines,
            children: text.children,
            selection,
        }
    }
}

/// One request from assistive technology, with its positions in the runs
/// the platform was last given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A11yRequest<'a> {
    /// Select from `anchor` to `focus` (AccessKit's `SetTextSelection`).
    SetSelection {
        /// Where the selection starts.
        anchor: RunPosition,
        /// Where it ends, which is where the caret goes.
        focus: RunPosition,
    },
    /// Replace the selection with this text, as typing or pasting it
    /// would (`ReplaceSelectedText`).
    ReplaceSelection(&'a str),
    /// Make this the editor's whole text, a paragraph per line, with the
    /// caret at its end (`SetValue`).
    SetValue(&'a str),
    /// Scroll this run's text into view, which lays its block out for the
    /// next frame: AccessKit's `ScrollIntoView` on a run node, which the
    /// Windows adapter sends for a text range's `ScrollIntoView`. The
    /// selection stays where it is.
    ScrollIntoView(usize),
}

impl Bound<'_> {
    crate::model::pub_for_internals! {
        fn a11y_request(&mut self, runs: &[TextRunNode], request: A11yRequest<'_>) -> Response {
            let accepts_input = self.core.accepts_input();
            let response = match request {
                A11yRequest::SetSelection { anchor, focus } => {
                    let position =
                        |p: RunPosition| document_end(runs, p.run, p.character_index, self.layout);
                    let (Some(anchor), Some(focus)) = (position(anchor), position(focus)) else {
                        return Response::ignored();
                    };
                    control::set_selection_from_a11y_at(self.parts(), anchor, focus)
                }
                A11yRequest::ReplaceSelection(text) => {
                    control::replace_from_a11y(self.parts(), accepts_input, text)
                }
                A11yRequest::SetValue(text) => {
                    control::set_value_from_a11y(self.parts(), accepts_input, text)
                }
                A11yRequest::ScrollIntoView(run) => {
                    let position = |index| document_end(runs, run, index, self.layout);
                    let len = runs.get(run).map_or(0, |run| run.char_len);
                    let (Some(start), Some(end)) = (position(0), position(len)) else {
                        return Response::ignored();
                    };
                    self.core
                        .reveal
                        .range(crate::model::Range::new(start.pos, end.pos));
                    Ok(Response {
                        redraw: true,
                        ..Response::default()
                    })
                }
            };
            self.responded(response)
        }
    }
}
