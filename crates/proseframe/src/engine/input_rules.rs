//! Input rules: text patterns that rewrite themselves as they are typed.
//!
//! A direct port of TipTap's `core/src/InputRule.ts` and the four helpers
//! in `core/src/inputRules/`, with StarterKit's rule definitions and their
//! regexes. Run from [`crate::engine::Command::InsertText`] for a single typed
//! character when the surface enables them.
//!
//! # Where a rule may run at all
//!
//! `InputRule.ts`'s `run` refuses before it looks at any rule
//! (`InputRule.ts:105-118`):
//!
//! - never in a **code block** (`$from.parent.type.spec.code`);
//! - never **beside text carrying the code mark** (the node before or the
//!   node after the position the text went in). So no rule fires inside
//!   inline code, and none fires at the start of a paragraph whose first
//!   run is inline code.
//!
//! What each rule is shown is the block's text from its start to the
//! caret, the typed character included (`getTextContentFromNodes($from) +
//! text`). A match that would **span an inline atom** is skipped, as the
//! original skips a match across a leaf node whose text length is not its
//! document length.
//!
//! # The typed character is never inserted
//!
//! `run` is asked **before** the text goes in (`handleTextInput`), and a
//! rule that fires dispatches its own transaction *instead*: the rule's
//! handler works on the document without the typed character, over
//! `from - (match.length - text.length) .. to`. So here too: the rules
//! are matched against the text as it would read with the character in,
//! and a rule that fires makes its change in its place. That change is
//! one undo transaction, grouped like any other (`crate::model::undo`):
//! it joins the typing when its **first** step touches the last typed
//! character -- a closing delimiter's first half deleted, a block prefix
//! deleted -- and starts an undo step of its own when it does not (the
//! opening backtick of inline code, the node a horizontal rule puts in
//! front of the block). The steps are made in the handlers' order for
//! that reason.
//!
//! Rules are tried in order and the first that changes anything wins.
//!
//! # Inline containers
//!
//! Inside an inline container ([`crate::model::inline`]) the caret's
//! parent is the node, as `$from.parent` is in both references: a rule is
//! shown the node's own text, from after its open token, so `^` is the
//! node's start and `**y**` typed into an empty node is bold. No block
//! rule runs there (TipTap's `# ` and `> ` do nothing inside a node), and
//! no rule at all runs where a node holding the caret is of a type whose
//! rules stay out ([`crate::model::InlineSpec::rules_inside`]).
//!
//! From outside, a node reads as object characters, one per position it
//! takes, so no match crosses a token: `..` inside a node and `.` typed
//! just after it make no ellipsis. A departure: the reference's paragraph
//! text holds the node's content, and its rule rewrites text inside the
//! node from outside it (slice 0, §9).
//!
//! # The four kinds, and where each is valid
//!
//! TipTap's rules do not carry a list of places they may fire; each
//! asks the schema whether its own result is possible where the caret is,
//! and returns `null` when it is not. The flat model asks the same
//! question differently, and this is the mapping:
//!
//! | TipTap | here |
//! |---|---|
//! | `textblockTypeInputRule`: `$start.node(-1).canReplaceWith(..)` | the block is **retyped**; refused when the block **is a list item**, because a list item's own text block is the item (ProseMirror: `listItem`'s first child must be a `paragraph`) |
//! | `wrappingInputRule`: `findWrapping(blockRange, type)` | a container is **pushed on the parent chain**, or the block **becomes a list item**; refused when the block is a list item (same reason), and a list wrap is refused unless the block is of the schema's default type (`listItem` cannot hold a heading first) |
//! | `nodeInputRule` (no check at all) | the node block is inserted **in front of** the caret's block, inside the same containers; in a list item the item keeps an empty first block, as ProseMirror's insert fits one in |
//! | `markInputRule` | both delimiters go, the mark goes on what was between them, and the mark is removed from the stored set so the next character is plain |
//!
//! Two adjacent wrappers of one kind are one wrapper here, so
//! `wrappingInputRule`'s `canJoin` / `joinPredicate` step has nothing to
//! do.
//!
//! # StarterKit's rules, in StarterKit's order
//!
//! TipTap gives each extension its own input-rule plugin and runs the
//! plugins in the reverse of the order `StarterKit` adds the extensions
//! (`ExtensionManager.plugins`, all priorities default), so the order is:
//! strike, ordered list, italic, horizontal rule, heading, code block,
//! code, bullet list, blockquote, bold. The regexes are the extensions'
//! own, read at the pinned commit.
//!
//! # Typography
//!
//! `extension-typography` is **not** in StarterKit, so the neutral
//! configuration has no typography rules: [`InputRules::defaults`] is the
//! Markdown table alone. A host that wants curly quotes and dashes adds
//! [`InputRules::typography`] to the registry.
//!
//! # Registration
//!
//! None of the above is a special case: [`InputRules::defaults`]
//! *registers* the rules, and an application adds its own to the same list
//! with [`crate::document::Feature::input_rule`]. Every rule, built-in or not, gets the
//! same semantics — its change in the typed character's place, taken back
//! by the Backspace immediately after it (`undoInputRule`: the change
//! inverted and the typed text put in, as one more change), gated by
//! `SurfaceConfig::input_rules`, and (for a block rule) by
//! [`crate::model::BlockSpec::block_rules`] and the containers'
//! `rules_inside`.

use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use crate::model::{Block, BlockContent, Mark, Range, Result, atoms, builtin};

use crate::engine::blocks;
use crate::engine::editor::Editor;
use crate::engine::segmentation;
use crate::engine::selection::Selection;

/// What a text replacement rule is shown: a character was just typed into
/// a block and sits immediately before the caret.
#[derive(Clone, Copy, Debug)]
pub struct TypedText<'a> {
    /// The character just typed.
    pub typed: char,
    /// The whole text of the caret's parent, `typed` included: its
    /// block's, or, inside an inline container, the node's
    /// ([module docs](self), "Inline containers").
    pub text: &'a str,
    /// The parent's text up to and including `typed`.
    pub before: &'a str,
    /// The caret's offset in `text`, in characters (just after `typed`).
    pub caret: usize,
}

/// What a text replacement rule does: swap the characters immediately
/// before the caret for something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// How many characters before the caret to remove, the typed one
    /// included (at least 1).
    pub replace: usize,
    /// What to put in their place.
    pub with: String,
}

impl Replacement {
    /// Replace `replace` characters with `with`.
    pub fn new(replace: usize, with: impl Into<String>) -> Replacement {
        Replacement {
            replace,
            with: with.into(),
        }
    }
}

type BlockFn = dyn Fn(&str) -> Option<Block>;

type TextFn = dyn Fn(&TypedText<'_>) -> Option<Replacement>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    Whitespace,
    NotTheDelimiter,
}

#[derive(Clone)]
enum RuleKind {
    Mark {
        delimiter: String,
        opening: Opening,
        mark: Mark,
    },
    Textblock(Rc<BlockFn>),
    Wrapping(Rc<BlockFn>),
    Node(Rc<BlockFn>),
    Text(Rc<TextFn>),
}

/// One registered input rule ([`InputRules`]).
#[derive(Clone)]
pub struct InputRule {
    name: String,
    kind: RuleKind,
}

impl InputRule {
    /// TipTap's `textblockTypeInputRule`: when the block's whole text up
    /// to the caret matches, `target` answers the type the block becomes.
    ///
    /// The block it returns names its type and attributes; the containers
    /// the block is already in survive, and any container the answer
    /// names is added on top (`crate::engine::blocks::applied`). The rule is
    /// refused where the schema could not hold the result: in a list
    /// item's own text block, and wherever the surface does not allow the
    /// block.
    pub fn textblock(
        name: impl Into<String>,
        target: impl Fn(&str) -> Option<Block> + 'static,
    ) -> InputRule {
        InputRule {
            name: name.into(),
            kind: RuleKind::Textblock(Rc::new(target)),
        }
    }

    /// TipTap's `wrappingInputRule`: `target` answers either a
    /// **container** type, which is pushed on the block's parent chain
    /// (`> ` in a quotation nests a second one), or a **list item** type,
    /// which the block becomes.
    ///
    /// Refused in a list item's own text block, and a list wrap is
    /// refused for a block that is not of the schema's default type (a
    /// list item cannot lead with a heading).
    pub fn wrapping(
        name: impl Into<String>,
        target: impl Fn(&str) -> Option<Block> + 'static,
    ) -> InputRule {
        InputRule {
            name: name.into(),
            kind: RuleKind::Wrapping(Rc::new(target)),
        }
    }

    /// TipTap's `nodeInputRule`: `target` answers a block put **in front
    /// of** the caret's block, inside the same containers. The caret
    /// stays with the text it was in.
    pub fn node(
        name: impl Into<String>,
        target: impl Fn(&str) -> Option<Block> + 'static,
    ) -> InputRule {
        InputRule {
            name: name.into(),
            kind: RuleKind::Node(Rc::new(target)),
        }
    }

    /// A [`InputRule::textblock`] rule for one literal prefix and the
    /// space that completes it.
    pub fn block_prefix(name: impl Into<String>, prefix: &str, block: Block) -> InputRule {
        let prefix = prefix.to_owned();
        InputRule::textblock(name, move |before| {
            (trailing_space(before)? == prefix).then(|| block.clone())
        })
    }

    /// A [`InputRule::textblock`] rule shown the text before the caret
    /// with the completing space and any other trailing space trimmed.
    ///
    /// Kept for hosts that registered a rule this way; the built-in table
    /// uses the four TipTap kinds directly.
    pub fn prefix(
        name: impl Into<String>,
        target: impl Fn(&str) -> Option<Block> + 'static,
    ) -> InputRule {
        InputRule::textblock(name, move |before| {
            target(trailing_space(before)?.trim_end())
        })
    }

    /// TipTap's `markInputRule`: `delimiter` on both sides of the text,
    /// applied on the closing one, both delimiters removed, and the mark
    /// deliberately not left stored for the next character.
    ///
    /// The opening delimiter must stand at the start of the block or
    /// after whitespace (`(?:^|\s)`, which every StarterKit mark regex
    /// but `code`'s begins with), the delimited text must hold no
    /// delimiter character and must not be all whitespace.
    pub fn mark(name: impl Into<String>, delimiter: impl Into<String>, mark: Mark) -> InputRule {
        InputRule {
            name: name.into(),
            kind: RuleKind::Mark {
                delimiter: delimiter.into(),
                opening: Opening::Whitespace,
                mark,
            },
        }
    }

    /// [`InputRule::mark`] with the `code` extension's opening rule: any
    /// character but the delimiter's own may precede it, so `` some`x` ``
    /// fires where `some**x**` does not.
    pub fn code_mark(
        name: impl Into<String>,
        delimiter: impl Into<String>,
        mark: Mark,
    ) -> InputRule {
        InputRule {
            name: name.into(),
            kind: RuleKind::Mark {
                delimiter: delimiter.into(),
                opening: Opening::NotTheDelimiter,
                mark,
            },
        }
    }

    /// TipTap's `textInputRule`: shown every typed character with the
    /// block text around it, it answers what to put before the caret.
    pub fn text(
        name: impl Into<String>,
        replace: impl Fn(&TypedText<'_>) -> Option<Replacement> + 'static,
    ) -> InputRule {
        InputRule {
            name: name.into(),
            kind: RuleKind::Text(Rc::new(replace)),
        }
    }

    /// A text replacement rule for one literal pattern: when the text
    /// before the caret ends with `pattern`, that becomes `with`.
    pub fn replace(name: impl Into<String>, pattern: &str, with: &str) -> InputRule {
        let pattern = pattern.to_owned();
        let with = with.to_owned();
        let n = pattern.chars().count();
        InputRule::text(name, move |typed| {
            typed
                .before
                .ends_with(&pattern)
                .then(|| Replacement::new(n, with.clone()))
        })
    }

    /// The rule's name, for [`InputRules::remove`] and diagnostics.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Debug for InputRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.kind {
            RuleKind::Mark { .. } => "mark",
            RuleKind::Textblock(_) => "textblock",
            RuleKind::Wrapping(_) => "wrapping",
            RuleKind::Node(_) => "node",
            RuleKind::Text(_) => "text",
        };
        write!(f, "InputRule({} {kind})", self.name)
    }
}

/// The input rules one document runs, in the order they were registered.
///
/// A document starts with [`InputRules::defaults`] — StarterKit's table,
/// registered like any other rule — and each feature adds its own after
/// them ([`crate::document::Feature::input_rule`]).
#[derive(Clone, Default)]
pub struct InputRules {
    rules: Vec<InputRule>,
}

impl InputRules {
    /// No rules at all.
    pub fn none() -> InputRules {
        InputRules::default()
    }

    /// StarterKit's rules, in the order TipTap runs them (see the module
    /// documentation). **No typography**: `extension-typography` is not
    /// in StarterKit, and a host that wants it adds
    /// [`InputRules::typography`].
    pub fn defaults() -> InputRules {
        let mut rules = InputRules::none();
        rules.add(InputRule::mark(
            "strike",
            "~~",
            Mark::flag(builtin::STRIKETHROUGH),
        ));
        rules.add(InputRule::wrapping("ordered-list", ordered_list_rule));
        rules.add(InputRule::mark(
            "italic-star",
            "*",
            Mark::flag(builtin::ITALIC),
        ));
        rules.add(InputRule::mark(
            "italic-underscore",
            "_",
            Mark::flag(builtin::ITALIC),
        ));
        rules.add(InputRule::node("horizontal-rule", horizontal_rule_rule));
        rules.add(InputRule::textblock("heading", heading_rule));
        rules.add(InputRule::textblock("code-block-backtick", |before| {
            code_block_rule(before, "```")
        }));
        rules.add(InputRule::textblock("code-block-tilde", |before| {
            code_block_rule(before, "~~~")
        }));
        rules.add(InputRule::code_mark("code", "`", Mark::flag(builtin::CODE)));
        rules.add(InputRule::wrapping("bullet-list", bullet_list_rule));
        rules.add(InputRule::wrapping("blockquote", blockquote_rule));
        rules.add(InputRule::mark(
            "bold-star",
            "**",
            Mark::flag(builtin::BOLD),
        ));
        rules.add(InputRule::mark(
            "bold-underscore",
            "__",
            Mark::flag(builtin::BOLD),
        ));
        rules
    }

    /// The typography rules, which no reference configuration has and
    /// which a host therefore switches on for itself: `"` and `'` become
    /// curly quotes (opening after whitespace, a bracket or the block
    /// start, closing otherwise); `--` becomes an en dash and a further
    /// `-` an em dash; `...` becomes an ellipsis.
    ///
    /// Registered *after* the Markdown table, so `---` is a horizontal
    /// rule before it is an em dash, exactly as it is in TipTap with
    /// Typography installed.
    pub fn typography() -> Vec<InputRule> {
        vec![
            InputRule::text("smart-double-quote", |t| {
                (t.typed == '"').then(|| {
                    Replacement::new(
                        1,
                        if segmentation::quote_opens_at(t.text, t.caret - 1) {
                            "\u{201C}"
                        } else {
                            "\u{201D}"
                        },
                    )
                })
            }),
            InputRule::text("smart-single-quote", |t| {
                (t.typed == '\'').then(|| {
                    Replacement::new(
                        1,
                        if segmentation::quote_opens_at(t.text, t.caret - 1) {
                            "\u{2018}"
                        } else {
                            "\u{2019}"
                        },
                    )
                })
            }),
            InputRule::replace("em-dash", "---", "\u{2014}"),
            InputRule::replace("em-dash-after-en", "\u{2013}-", "\u{2014}"),
            InputRule::replace("en-dash", "--", "\u{2013}"),
            InputRule::replace("ellipsis", "...", "\u{2026}"),
        ]
    }

    /// [`InputRules::defaults`] with [`InputRules::typography`] after it:
    /// what a host that wants curly quotes and dashes starts from.
    pub fn with_typography() -> InputRules {
        let mut rules = InputRules::defaults();
        rules.add_typography();
        rules
    }

    /// Append the typography rules to this registry.
    pub fn add_typography(&mut self) -> &mut InputRules {
        for rule in InputRules::typography() {
            self.add(rule);
        }
        self
    }

    /// Append a rule (tried after everything already registered).
    pub fn add(&mut self, rule: InputRule) -> &mut InputRules {
        self.rules.push(rule);
        self
    }

    /// Put a rule first, ahead of the built-ins.
    pub fn add_first(&mut self, rule: InputRule) -> &mut InputRules {
        self.rules.insert(0, rule);
        self
    }

    /// Remove the rule with this name.
    pub fn remove(&mut self, name: &str) -> Option<InputRule> {
        let i = self.rules.iter().position(|r| r.name == name)?;
        Some(self.rules.remove(i))
    }

    /// The registered names, in order.
    pub fn names(&self) -> Vec<&str> {
        self.rules.iter().map(|r| r.name.as_str()).collect()
    }

    /// True when nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// How many rules are registered.
    pub fn len(&self) -> usize {
        self.rules.len()
    }
}

impl fmt::Debug for InputRules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.rules.iter()).finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InputRuleUndo {
    pub(crate) caret: usize,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) text: String,
}

enum Fired {
    Retype {
        block: usize,
        from: usize,
        to: usize,
        target: Block,
    },
    Node {
        block: usize,
        from: usize,
        to: usize,
        node: Block,
    },
    Mark {
        open: usize,
        delim: usize,
        at: usize,
        to: usize,
        mark: Mark,
    },
    Text {
        from: usize,
        to: usize,
        with: String,
    },
}

impl Editor {
    pub(crate) fn apply_input_rules(
        &mut self,
        typed: char,
        range: Range,
    ) -> Result<Option<InputRuleUndo>> {
        let Some(fired) = self.match_input_rule(typed, range) else {
            return Ok(None);
        };
        let joins = self.blocks_touched(range).len() > 1;
        match fired {
            Fired::Retype {
                block,
                from,
                to,
                target,
            } => {
                self.grouped(|ed| {
                    if from < to {
                        ed.doc.delete(from..to)?;
                    }
                    if joins {
                        ed.doc.adopt_orphans(from)?;
                    }
                    ed.retype_block(block, target)?;
                    Ok(())
                })?;
                self.stored_marks = None;
                self.move_selection(Selection::caret(from));
            }
            Fired::Node {
                block,
                from,
                to,
                node,
            } => {
                self.insert_rule_node(block, from, to, node, joins)?;
                self.stored_marks = None;
            }
            Fired::Mark {
                open,
                delim,
                at,
                to,
                mark,
            } => {
                let text_start = open + delim;
                let text_end = at + 1 - delim;
                let after = Range::new(open, open + (text_end - text_start));
                self.grouped(|ed| {
                    if text_end < to {
                        ed.doc.delete(text_end..to)?;
                    }
                    if joins {
                        ed.doc.adopt_orphans(text_end)?;
                    }
                    ed.doc.delete(open..text_start)?;
                    ed.doc.set_mark(after, &mark, true)
                })?;
                self.stored_marks = None;
                self.move_selection(Selection::caret(after.end));
                let mut stored: BTreeSet<Mark> =
                    self.insertion_marks(Range::new(after.end, after.end));
                stored.remove(&mark);
                self.stored_marks = Some(stored);
            }
            Fired::Text { from, to, with } => {
                let wanted = self.insertion_marks(Range::new(from, to));
                let end = from + with.chars().count();
                self.grouped(|ed| {
                    if from < to {
                        ed.doc.replace(from..to, &with)?;
                    } else {
                        ed.doc.insert(from, &with)?;
                    }
                    if joins {
                        ed.doc.adopt_orphans(from)?;
                    }
                    ed.reconcile_marks(Range::new(from, end), &wanted)
                })?;
                self.stored_marks = None;
                self.move_selection(Selection::caret(end));
            }
        }
        Ok(Some(InputRuleUndo {
            caret: self.selection.head(),
            from: range.start,
            to: range.end,
            text: typed.to_string(),
        }))
    }

    fn insert_rule_node(
        &mut self,
        index: usize,
        from: usize,
        to: usize,
        node: Block,
        joins: bool,
    ) -> Result<()> {
        let info = self.doc.block(index).expect("the caret's block");
        let item = blocks::is_list_item(self.doc.schema(), &info.block);
        let mut rest = if item {
            let mut rest = blocks::default_block(self.doc.schema());
            rest.parents = info.block.parents.clone();
            rest.parents.push(info.block.type_name.clone());
            rest
        } else {
            blocks::continuation(&info.block)
        };
        rest = blocks::keep_cell(self.doc.schema(), &info.block, rest);
        let mut node = node;
        node.parents = rest.parents.clone();
        let node = blocks::keep_cell(self.doc.schema(), &info.block, node);
        let text = if item { from + 2 } else { from + 1 };
        self.grouped(|ed| {
            ed.doc.split_block(from, rest.clone())?;
            if item {
                ed.doc.split_block(from + 1, rest)?;
                ed.retype_block(index + 1, node)?;
            } else {
                ed.retype_block(index, node)?;
            }
            if from < to {
                ed.doc.delete(text..text + (to - from))?;
            }
            if joins {
                ed.doc.adopt_orphans(text)?;
            }
            Ok(())
        })?;
        self.move_selection(Selection::caret(text));
        Ok(())
    }

    fn match_input_rule(&self, typed: char, range: Range) -> Option<Fired> {
        let (from, to) = (range.start, range.end);
        let block = self.caret_block(from);
        let schema = self.doc.schema();
        let parent = if schema.has_inlines() {
            let around = self.doc.inline_at(from);
            if around.iter().any(|node| {
                schema
                    .inline(node.family())
                    .is_some_and(|spec| !spec.rules_inside)
            }) {
                return None;
            }
            around.into_iter().next()
        } else {
            None
        };
        let text_start = parent
            .as_ref()
            .map_or(block.range.start + 1, |node| node.open + 1);
        let own = self.doc.block_text(block.index).unwrap_or_default();
        let mut chars: Vec<char> = own
            .chars()
            .skip(text_start - (block.range.start + 1))
            .take(from - text_start)
            .collect();
        self.mask_inline_nodes(&mut chars, text_start);
        chars.push(typed);
        let off = chars.len();
        let end_block = self.caret_block(to);
        let end_start = end_block.range.start + 1;
        let mut after: Vec<char> = self
            .doc
            .block_text(end_block.index)
            .unwrap_or_default()
            .chars()
            .skip(to - end_start)
            .collect();
        if let Some(node) = &parent {
            after.truncate(node.close.saturating_sub(to));
        }
        self.mask_inline_nodes(&mut after, to);
        let before: String = chars.iter().collect();
        let text = format!("{before}{}", after.iter().collect::<String>());
        if blocks::is_code_like(schema, &block.block) || self.code_beside(from, &block) {
            return None;
        }
        let block_rules = parent.is_none() && blocks::takes_block_rules(schema, &block.block);
        let is_item = blocks::is_list_item(schema, &block.block);

        for rule in &self.input_rules.rules {
            match &rule.kind {
                RuleKind::Mark {
                    delimiter,
                    opening,
                    mark,
                } => {
                    if !self.config.formatting
                        || !delimiter.ends_with(typed)
                        || schema.mark(&mark.name).is_none()
                    {
                        continue;
                    }
                    let Some(open) = mark_match(&chars, delimiter, *opening) else {
                        continue;
                    };
                    if spans_atom(&chars, open) {
                        continue;
                    }
                    return Some(Fired::Mark {
                        open: text_start + open,
                        delim: delimiter.chars().count(),
                        at: from,
                        to,
                        mark: mark.clone(),
                    });
                }
                RuleKind::Textblock(find) if block_rules => {
                    if is_item || spans_atom(&chars, 0) {
                        continue;
                    }
                    let Some(target) = find(&before) else {
                        continue;
                    };
                    let target = blocks::applied(schema, &block.block, &target);
                    if self.doc.validate_block(&target).is_err()
                        || !self.config.allows_block(&target)
                    {
                        continue;
                    }
                    return Some(Fired::Retype {
                        block: block.index,
                        from: text_start,
                        to,
                        target,
                    });
                }
                RuleKind::Wrapping(find) if block_rules => {
                    if is_item || spans_atom(&chars, 0) {
                        continue;
                    }
                    let Some(wrapper) = find(&before) else {
                        continue;
                    };
                    let Some(target) = self.wrapped(&block.block, wrapper) else {
                        continue;
                    };
                    if self.doc.validate_block(&target).is_err()
                        || !self.config.allows_block(&target)
                    {
                        continue;
                    }
                    return Some(Fired::Retype {
                        block: block.index,
                        from: text_start,
                        to,
                        target,
                    });
                }
                RuleKind::Node(find) if block_rules => {
                    if spans_atom(&chars, 0) {
                        continue;
                    }
                    let Some(node) = find(&before) else {
                        continue;
                    };
                    let mut placed = node.clone();
                    placed.parents = block.block.parents.clone();
                    if is_item {
                        placed.parents.push(block.block.type_name.clone());
                    }
                    if self.doc.validate_block(&placed).is_err()
                        || !self.config.allows_block(&placed)
                    {
                        continue;
                    }
                    return Some(Fired::Node {
                        block: block.index,
                        from: text_start,
                        to,
                        node,
                    });
                }
                RuleKind::Text(replace) => {
                    let typed_text = TypedText {
                        typed,
                        text: &text,
                        before: &before,
                        caret: off,
                    };
                    let Some(replacement) = replace(&typed_text) else {
                        continue;
                    };
                    if replacement.replace == 0 || replacement.replace > off {
                        continue;
                    }
                    if spans_atom(&chars, off - replacement.replace) {
                        continue;
                    }
                    return Some(Fired::Text {
                        from: from + 1 - replacement.replace,
                        to,
                        with: replacement.with,
                    });
                }
                _ => {}
            }
        }
        None
    }

    fn mask_inline_nodes(&self, chars: &mut [char], start: usize) {
        if !self.doc.schema().has_inlines() {
            return;
        }
        let mut k = 0;
        while k < chars.len() {
            let opened = self
                .doc
                .inline_token_at(start + k)
                .filter(|token| token.paired && token.role == crate::model::TokenRole::Open)
                .and_then(|token| self.doc.inline(&token.id));
            match opened {
                Some(node) => {
                    let end = (node.close + 1 - start).min(chars.len());
                    for c in &mut chars[k..end] {
                        *c = atoms::SENTINEL;
                    }
                    k = end;
                }
                None => k += 1,
            }
        }
    }

    fn wrapped(&self, block: &Block, wrapper: Block) -> Option<Block> {
        let schema = self.doc.schema();
        if blocks::is_list_item(schema, &wrapper) {
            if block.type_name != schema.default_block_name() {
                return None;
            }
            let mut target = wrapper;
            target.parents = block.parents.clone();
            return Some(blocks::keep_cell(schema, block, target));
        }
        let container = blocks::spec(schema, &wrapper)
            .filter(|spec| spec.content == BlockContent::Container)?;
        let mut target = block.clone();
        target.parents.push(container.name.clone());
        Some(blocks::keep_cell(schema, block, target))
    }

    fn code_beside(&self, from: usize, block: &crate::model::PositionedBlock) -> bool {
        let text = block.text_range();
        let before = from
            .checked_sub(1)
            .filter(|p| *p >= text.start && *p < text.end);
        let after = (from < text.end).then_some(from);
        [before, after].into_iter().flatten().any(|p| {
            self.doc
                .marks_at(p)
                .iter()
                .any(|mark| mark.name == builtin::CODE)
        })
    }
}

fn spans_atom(before: &[char], start: usize) -> bool {
    before
        .get(start..before.len().saturating_sub(1))
        .is_some_and(|span| span.contains(&atoms::SENTINEL))
}

fn trailing_space(before: &str) -> Option<&str> {
    let last = before.chars().next_back()?;
    last.is_whitespace()
        .then(|| &before[..before.len() - last.len_utf8()])
}

fn heading_rule(before: &str) -> Option<Block> {
    let hashes = trailing_space(before)?;
    let level = hashes.len();
    ((1..=6).contains(&level) && hashes.bytes().all(|b| b == b'#'))
        .then(|| Block::new(builtin::HEADING).with_attr("level", level as u8))
}

fn code_block_rule(before: &str, fence: &str) -> Option<Block> {
    let language = trailing_space(before)?.strip_prefix(fence)?;
    if !language.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let block = Block::new(builtin::CODE_BLOCK);
    Some(if language.is_empty() {
        block
    } else {
        block.with_attr("language", language)
    })
}

fn horizontal_rule_rule(before: &str) -> Option<Block> {
    let matched = before == "---"
        || before == "\u{2014}-"
        || trailing_space(before).is_some_and(|rest| rest == "___" || rest == "***");
    matched.then(|| Block::new(builtin::HORIZONTAL_RULE))
}

fn bullet_list_rule(before: &str) -> Option<Block> {
    let rest = trailing_space(before)?;
    let bullet = rest.trim_start_matches(char::is_whitespace);
    matches!(bullet, "-" | "+" | "*").then(|| Block::new(builtin::BULLET_ITEM))
}

fn ordered_list_rule(before: &str) -> Option<Block> {
    let digits = trailing_space(before)?.strip_suffix('.')?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| Block::new(builtin::ORDERED_ITEM))
}

fn blockquote_rule(before: &str) -> Option<Block> {
    let rest = trailing_space(before)?;
    (rest.trim_start_matches(char::is_whitespace) == ">").then(|| Block::new(builtin::BLOCKQUOTE))
}

fn mark_match(before: &[char], delimiter: &str, opening: Opening) -> Option<usize> {
    let marker = delimiter.chars().next()?;
    let d = delimiter.chars().count();
    if before.len() < 2 * d + 1 {
        return None;
    }
    let close = before.len() - d;
    if !before[close..].iter().all(|&c| c == marker) {
        return None;
    }
    let mut start = close;
    while start > 0 && before[start - 1] != marker {
        start -= 1;
    }
    if start == close || start < d {
        return None;
    }
    if !before[start - d..start].iter().all(|&c| c == marker) {
        return None;
    }
    let open = start - d;
    if before[start..close].iter().all(|c| c.is_whitespace()) {
        return None;
    }
    match opening {
        Opening::Whitespace => {
            if open > 0 && !before[open - 1].is_whitespace() {
                return None;
            }
        }
        Opening::NotTheDelimiter => {
            if open > 0 && before[open - 1] == marker {
                return None;
            }
        }
    }
    Some(open)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(level: u8) -> Option<Block> {
        Some(Block::new(builtin::HEADING).with_attr("level", level))
    }

    #[test]
    fn block_patterns() {
        assert_eq!(heading_rule("# "), heading(1));
        assert_eq!(heading_rule("### "), heading(3));
        assert_eq!(heading_rule("###### "), heading(6));
        assert_eq!(heading_rule("####### "), None);
        assert_eq!(heading_rule("#"), None);
        assert_eq!(
            code_block_rule("``` ", "```"),
            Some(Block::new(builtin::CODE_BLOCK))
        );
        assert_eq!(
            code_block_rule("```js ", "```"),
            Some(Block::new(builtin::CODE_BLOCK).with_attr("language", "js"))
        );
        assert_eq!(
            code_block_rule("~~~ ", "~~~"),
            Some(Block::new(builtin::CODE_BLOCK))
        );
        assert_eq!(code_block_rule("```JS ", "```"), None);
        assert_eq!(
            bullet_list_rule("- "),
            Some(Block::new(builtin::BULLET_ITEM))
        );
        assert_eq!(
            bullet_list_rule("+ "),
            Some(Block::new(builtin::BULLET_ITEM))
        );
        assert_eq!(
            ordered_list_rule("12. "),
            Some(Block::new(builtin::ORDERED_ITEM))
        );
        assert_eq!(ordered_list_rule(". "), None);
        assert_eq!(ordered_list_rule("a. "), None);
        assert_eq!(blockquote_rule("> "), Some(Block::new(builtin::BLOCKQUOTE)));
        assert_eq!(
            horizontal_rule_rule("---"),
            Some(Block::new(builtin::HORIZONTAL_RULE))
        );
        assert_eq!(
            horizontal_rule_rule("\u{2014}-"),
            Some(Block::new(builtin::HORIZONTAL_RULE))
        );
        assert_eq!(horizontal_rule_rule("___"), None);
        assert_eq!(
            horizontal_rule_rule("___ "),
            Some(Block::new(builtin::HORIZONTAL_RULE))
        );
        assert_eq!(
            horizontal_rule_rule("*** "),
            Some(Block::new(builtin::HORIZONTAL_RULE))
        );
        assert_eq!(heading_rule("some # "), None);
        assert_eq!(horizontal_rule_rule("some ---"), None);
    }

    fn fired(before: &str) -> Option<(usize, usize, Mark)> {
        let chars: Vec<char> = before.chars().collect();
        let rules: [(&str, Opening, Mark); 6] = [
            (
                "~~",
                Opening::Whitespace,
                Mark::flag(builtin::STRIKETHROUGH),
            ),
            ("*", Opening::Whitespace, Mark::flag(builtin::ITALIC)),
            ("_", Opening::Whitespace, Mark::flag(builtin::ITALIC)),
            ("`", Opening::NotTheDelimiter, Mark::flag(builtin::CODE)),
            ("**", Opening::Whitespace, Mark::flag(builtin::BOLD)),
            ("__", Opening::Whitespace, Mark::flag(builtin::BOLD)),
        ];
        rules.into_iter().find_map(|(delimiter, opening, mark)| {
            mark_match(&chars, delimiter, opening)
                .map(|open| (open, delimiter.chars().count(), mark.clone()))
        })
    }

    #[test]
    fn mark_rules_fire_on_the_closing_delimiter() {
        let bold = Mark::flag(builtin::BOLD);
        assert_eq!(fired("**bold**"), Some((0, 2, bold.clone())));
        assert_eq!(fired("__bold__"), Some((0, 2, bold.clone())));
        assert_eq!(
            fired("~~gone~~"),
            Some((0, 2, Mark::flag(builtin::STRIKETHROUGH)))
        );
        assert_eq!(fired("*it*"), Some((0, 1, Mark::flag(builtin::ITALIC))));
        assert_eq!(fired("_it_"), Some((0, 1, Mark::flag(builtin::ITALIC))));
        assert_eq!(fired("`x`"), Some((0, 1, Mark::flag(builtin::CODE))));
        assert_eq!(fired("say **now**"), Some((4, 2, bold)));
    }

    #[test]
    fn mark_rules_stay_out_of_the_way() {
        assert_eq!(fired("**bold*"), None);
        assert_eq!(fired("**"), None);
        assert_eq!(fired("****"), None);
        assert_eq!(fired("** **"), None);
        assert_eq!(fired("* a *"), Some((0, 1, Mark::flag(builtin::ITALIC))));
        assert_eq!(fired("some**bo**"), None);
        assert_eq!(fired("some*it*"), None);
        assert_eq!(fired("snake_case_"), None);
        assert_eq!(fired("some`x`"), Some((4, 1, Mark::flag(builtin::CODE))));
        assert_eq!(fired("a `b` `c`").map(|f| f.0), Some(6));
        assert_eq!(fired("``x`"), None);
        assert_eq!(fired("*"), None);
        assert_eq!(fired("- a *"), None);
    }
}
