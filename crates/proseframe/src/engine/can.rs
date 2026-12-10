use crate::model::Document;

use crate::engine::blocks;
use crate::engine::command::{Command, Effect, Outcome};
use crate::engine::editor::{Editor, acts_on_gap_cursor};
use crate::engine::plugin::Request;
use crate::engine::selection::Selection;
use crate::engine::tables::{HeaderScope, keeps_cell_selection};

impl Editor {
    /// Whether [`Editor::execute`] would apply `cmd` -- answer
    /// [`Outcome::Applied`] -- here and now, **without applying it**:
    /// TipTap's `editor.can().<command>()`, and what a toolbar grays a
    /// button out by. `false` for everything `execute` answers
    /// [`Outcome::Rejected`] (with the same [`crate::engine::Rejection`] rules:
    /// nothing to undo, no list item that can sink, not in a table, ...)
    /// and for a command that would fail with an error.
    ///
    /// Nothing changes: not the document, its history, the selection,
    /// the stored marks or anything else the editor holds. A command a
    /// toolbar polls -- formatting and links, block types, lists, indent
    /// and outdent, lift, undo and redo, the table commands -- is
    /// answered by the first half of its own code, the part that decides
    /// before anything is written, in microseconds. Any other command,
    /// and a polled one in the few states its decision does not cover,
    /// is run by `execute` itself on a throwaway copy of the editor,
    /// which costs a copy of the document plus the command (see the
    /// crate README, "Performance").
    ///
    /// On a read-only document ([`crate::engine::Access::ReadOnly`]) the
    /// answer is `false` for every command whose effect writes or steps
    /// through history ([`Command::effect`]), and for a command whose
    /// effect is [`Effect::MovesOrWrites`] where it would write, so a
    /// button for a refused edit looks disabled.
    ///
    /// **Plugins** ([`crate::document::Plugin`]) are asked: `false` when one
    /// refuses the command ([`crate::document::Plugin::allows`]), and when
    /// one rewrites it ([`crate::document::Plugin::rewrite`]) the answer is
    /// the rewritten command's. A `can` asked from inside a plugin's
    /// question, a [`crate::engine::CommandSpec::decide`] or a command
    /// running inside another asks no plugin. Proseframe 0.2's
    /// [`crate::engine::EnginePlugin`]s are not asked: their
    /// `before_command` takes `&mut self`, and a question must not count
    /// as a command.
    ///
    /// A [`Command::Custom`] command registered with a
    /// [`crate::engine::CommandSpec::decide`] is answered by it. Any other
    /// runs on the copy, so one with effects outside the editor should
    /// check [`Editor::is_dry_run`] and answer before having them.
    /// "Applied" includes a command that runs and changes nothing
    /// (`ClearFormatting` over plain text, `UnsetLink` with no link),
    /// as TipTap's `can()` is `true` for those too.
    pub fn can(&self, cmd: &Command) -> bool {
        if let Command::Placed(placed) = cmd {
            return self
                .resolve_placed(placed)
                .is_ok_and(|resolved| self.can(&resolved));
        }
        if *cmd == Command::IndentListItemOrInsertTab {
            return self.can(&self.indent_or_tab());
        }
        if self.depth == 0 && !self.asking.get() && self.has_new_plugins() {
            let _asking = Asking::start(&self.asking);
            return self.can_asked(cmd);
        }
        self.can_unasked(cmd)
    }

    fn can_asked(&self, cmd: &Command) -> bool {
        if !self.access_allows(cmd) {
            return false;
        }
        if self.allowed(&Request::Command(cmd)).is_err() {
            return false;
        }
        match self.rewritten(cmd) {
            Some(Command::Placed(placed)) => self
                .resolve_placed(&placed)
                .is_ok_and(|resolved| self.can_unasked(&resolved)),
            Some(next) => self.can_unasked(&next),
            None => self.can_unasked(cmd),
        }
    }

    fn can_unasked(&self, cmd: &Command) -> bool {
        if !self.access_allows(cmd) {
            return false;
        }
        if let Command::Custom { name, args } = cmd
            && let Some(decide) = self.specs.get(name).and_then(|spec| spec.decision())
        {
            let _asking = Asking::start(&self.asking);
            return decide(self, args);
        }
        match self.decided(cmd) {
            Some(answer) => answer,
            None => self.can_on_scratch(cmd),
        }
    }

    fn access_allows(&self, cmd: &Command) -> bool {
        let effect = self.effect(cmd);
        !(self.access.refuses(effect)
            || (!self.access.is_writable()
                && matches!(effect, Effect::MovesOrWrites(_))
                && self.writes_here(cmd)))
    }

    /// Whether [`Editor::can`] answers `cmd` from the command's own
    /// decision, without copying the document. For tests and the
    /// performance note; the answer is the same either way.
    #[cfg(any(test, feature = "internals"))]
    #[doc(hidden)]
    #[cfg(any(test, feature = "internals"))]
    pub fn can_without_copy(&self, cmd: &Command) -> bool {
        self.decided(cmd).is_some()
    }

    fn decided(&self, cmd: &Command) -> Option<bool> {
        if self.composition.is_some() {
            return None;
        }
        if self.depth == 0 && self.normalized_selection().is_some() {
            return None;
        }
        if self.selection.cells().is_some() && !keeps_cell_selection(cmd) {
            return None;
        }
        if matches!(self.selection, Selection::Gap { .. }) && !acts_on_gap_cursor(cmd) {
            return Some(false);
        }
        use Command::*;
        Some(match cmd {
            ToggleFormat(mark) => {
                self.decide_toggle_format(mark).is_ok()
                    && !(self.toggle_format_writes() && self.doc.validate_mark(mark).is_err())
            }
            ClearFormatting => self.decide_clear_formatting().is_ok(),
            MoveNode { node, to } => self.can_move(&[*node], *to),
            MoveNodes { nodes, to } => self.can_move(nodes, *to),
            SetLink { href } => self.decide_set_link(href).is_ok(),
            UnsetLink => self.decide_unset_link().is_ok(),
            ToggleLink { href } => self.decide_toggle_link(href).is_ok(),
            SetAlignment(_) => self.decide_set_alignment().is_ok(),
            SetTextDirection(_) => self.decide_set_direction().is_ok(),
            SetListNumbering(numbering) => self.decide_list_numbering(*numbering).is_ok(),
            SetListMarker(marker) => self.decide_list_marker(*marker).is_ok(),
            SetBlockType(block) => self.block_type_gate(block).is_ok(),
            ToggleBlockType(block) => return self.decide_toggle_block_type(block),
            ToggleList(item_type) => return self.decide_toggle_list(item_type),
            Lift => matches!(self.decide_lift(), Ok(Ok(_))),
            IndentListItem => matches!(self.decide_indent(), Ok(Ok(_))),
            OutdentListItem => matches!(self.decide_outdent(), Ok(Ok(_))),
            Undo => !self.doc.in_undo_group() && self.doc.can_undo(),
            Redo => !self.doc.in_undo_group() && self.doc.can_redo(),
            InsertTable { rows, cols, .. } => self.decide_insert_table(*rows, *cols).is_ok(),
            AddRowBefore | AddRowAfter | AddColumnBefore | AddColumnAfter => {
                self.decide_table_rect().is_ok()
            }
            DeleteRow => self.decide_delete_row().is_ok(),
            DeleteColumn => self.decide_delete_column().is_ok(),
            DeleteTable => self.decide_delete_table().is_ok(),
            MergeCells => self.decide_merge_cells().is_ok(),
            SplitCell => self.decide_split_cell().is_ok(),
            ToggleHeaderRow => self.decide_toggle_header(HeaderScope::Row).is_ok(),
            ToggleHeaderColumn => self.decide_toggle_header(HeaderScope::Column).is_ok(),
            ToggleHeaderCell => self.decide_toggle_header(HeaderScope::Cell).is_ok(),
            GoToNextCell => self.decide_go_to_next_cell(true).is_ok(),
            GoToPreviousCell => self.decide_go_to_next_cell(false).is_ok(),
            _ => return None,
        })
    }

    fn toggle_format_writes(&self) -> bool {
        if self.cell_selection().is_some() {
            return self
                .selected_cell_ranges()
                .iter()
                .any(|r| !self.clipped_runs(*r).is_empty());
        }
        let range = self.selection.range();
        !range.is_empty() && !self.clipped_runs(range).is_empty()
    }

    fn decide_toggle_block_type(&self, wanted: &crate::model::Block) -> Option<bool> {
        if blocks::is_list_item(self.doc.schema(), wanted) {
            return self.decide_toggle_list(&wanted.type_name);
        }
        if self.block_type_gate(wanted).is_err() {
            return Some(false);
        }
        let Some(wrapper) = wanted.parents.last() else {
            return Some(true);
        };
        let span = self.block_span_of(self.selection.range());
        if !self.wrap_active_over(span, wrapper) {
            return Some(self.wrap_fits_selection());
        }
        let tree = self.tree();
        if tree
            .lift_target(&self.selected_block_range(&tree))
            .is_none()
        {
            return Some(false);
        }
        None
    }

    fn decide_toggle_list(&self, item_type: &str) -> Option<bool> {
        use crate::engine::editing::ListBranch;
        match self.toggle_list_branch(item_type) {
            Err(_) => Some(false),
            Ok(ListBranch::Lift) => Some(match self.list_items_to_lift() {
                None => false,
                Some(items) => {
                    matches!(
                        self.would_retype_any(&items, crate::engine::editing::lifted_item),
                        Ok(true)
                    )
                }
            }),
            Ok(ListBranch::Retype(_)) => Some(true),
            Ok(ListBranch::Wrap) => None,
        }
    }

    fn can_on_scratch(&self, cmd: &Command) -> bool {
        let doc: Document = self.doc.scratch_copy();
        let mut scratch = Editor {
            doc,
            selection: self.selection.clone(),
            stored_marks: self.stored_marks.clone(),
            composition: self.composition.clone(),
            config: self.config.clone(),
            now_ms: self.now_ms,
            last_input_rule: self.last_input_rule.clone(),
            commit_may_join: self.commit_may_join,
            composition_undo_start: self.composition_undo_start,
            composition_restore: self.composition_restore.clone(),
            ends_before_edit: None,
            custom: self.custom.clone(),
            plugins: Vec::new(),
            input_rules: self.input_rules.clone(),
            atom_codecs: self.atom_codecs.clone(),
            depth: 0,
            nested_changes: Vec::new(),
            placing_later: false,
            near: std::cell::RefCell::new(None),
            dry_run: true,
            hiding: std::rc::Rc::new(self.hiding.detached()),
            bound: self.bound.clone(),
            drawn_stored: false,
            access: self.access,
            specs: self.specs.clone(),
            asking: std::cell::Cell::new(true),
            composition_since: None,
            author: self.author.clone(),
        };
        matches!(scratch.execute(cmd.clone()), Ok(Outcome::Applied(_)))
    }
}

struct Asking<'a> {
    flag: &'a std::cell::Cell<bool>,
    was: bool,
}

impl<'a> Asking<'a> {
    fn start(flag: &'a std::cell::Cell<bool>) -> Asking<'a> {
        Asking {
            was: flag.replace(true),
            flag,
        }
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.flag.set(self.was);
    }
}
