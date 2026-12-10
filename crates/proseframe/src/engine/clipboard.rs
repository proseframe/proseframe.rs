//! Clipboard payloads: plain text plus a structured form.
//!
//! [`ClipboardPayload::text`] is what goes to the system clipboard.
//! [`ClipboardPayload::fragment`] is the structured form the app keeps
//! alongside it: blocks with formatting, inline atoms and range
//! annotations. A plain-text paste
//! (no fragment, or a fragment from another app) splits on newlines into
//! paragraphs.
//!
//! **Atoms travel on the run.** An atom's mark covers exactly one
//! sentinel character and nothing else carries it, so the run holding an
//! atom is that one character: [`FragmentRun::atom`] says which, and
//! there are no offsets to keep in step. A paste makes a *new* atom with
//! a fresh id and a copy of the metadata, in the same document or in
//! another one, as long as the target schema knows the family.
//!
//! **Inline containers travel as their tokens.** A node
//! ([`crate::model::inline`]) is its two boundary tokens with its content
//! between them, in the runs as in the model: each token's run is one
//! sentinel with a [`FragmentToken`] saying which node it bounds, its
//! role, and the node's attributes. A copy that cuts through a node holds
//! one of its tokens and not the other, so the fragment is **open** on
//! that side, as a ProseMirror slice is: a close token with no open
//! before it is a node the copy starts inside, an open token with no
//! close after it one the copy ends inside. What a paste makes of such a
//! node is its type's [`crate::model::PasteOpen`]. A token whose node is
//! broken (`crate::model::inline`, "Broken tokens") is left out of a
//! copy.
//!
//! **HTML interchange.** [`ClipboardPayload::html`] carries the selection
//! as an HTML fragment (`crate::engine::html`), which is what other applications
//! read and write. Copy fills all three representations; paste prefers the
//! fragment, then the HTML, then the plain text.

use std::collections::BTreeMap;

pub(crate) use crate::model::fragment::{
    Fragment, FragmentAnnotation, FragmentAtom, FragmentBlock, FragmentContainer, FragmentRun,
    FragmentToken,
};
use crate::model::{Schema, TokenRole};

pub(crate) const DRAWN_RUN: &str = "\u{1}drawn";

impl FragmentRun {
    /// The run as plain text: an atom contributes its fallback text.
    pub fn plain_text(&self) -> String {
        crate::engine::html::AtomCodecs::with_none(|codecs| self.plain_text_with(codecs))
    }

    /// The run's plain text, an atom through its family's codec. A token
    /// alone reads as nothing: what a node reads as is its block's
    /// ([`FragmentBlock::plain_text_with`]).
    pub fn plain_text_with(&self, codecs: &crate::engine::html::AtomCodecs) -> String {
        match (&self.atom, &self.token) {
            (Some(atom), _) => codecs.plain_text(atom),
            (None, Some(_)) => String::new(),
            (None, None) => self.text.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum RunNode<'a> {
    Run(usize),
    Inline {
        token: &'a FragmentToken,
        open: Option<usize>,
        close: Option<usize>,
        children: Vec<RunNode<'a>>,
    },
}

pub(crate) fn inline_tree(runs: &[FragmentRun]) -> Vec<RunNode<'_>> {
    let mut stack: Vec<(usize, Vec<RunNode<'_>>)> = Vec::new();
    let mut top: Vec<RunNode<'_>> = Vec::new();
    let token_of = |i: usize| runs[i].token.as_ref().expect("a token's run");
    for (i, run) in runs.iter().enumerate() {
        let Some(token) = &run.token else {
            match stack.last_mut() {
                Some((_, children)) => children.push(RunNode::Run(i)),
                None => top.push(RunNode::Run(i)),
            }
            continue;
        };
        match token.role {
            TokenRole::Open => stack.push((i, Vec::new())),
            TokenRole::Close => {
                let same = |open: &usize| {
                    let open = token_of(*open);
                    open.id == token.id && open.family == token.family
                };
                match stack.iter().rposition(|(open, _)| same(open)) {
                    Some(at) => {
                        while stack.len() > at + 1 {
                            let (open, children) = stack.pop().expect("deeper than `at`");
                            let node = RunNode::Inline {
                                token: token_of(open),
                                open: Some(open),
                                close: None,
                                children,
                            };
                            stack.last_mut().expect("`at` is below").1.push(node);
                        }
                        let (open, children) = stack.pop().expect("found at `at`");
                        let node = RunNode::Inline {
                            token,
                            open: Some(open),
                            close: Some(i),
                            children,
                        };
                        match stack.last_mut() {
                            Some((_, siblings)) => siblings.push(node),
                            None => top.push(node),
                        }
                    }
                    None => {
                        let level = match stack.last_mut() {
                            Some((_, children)) => children,
                            None => &mut top,
                        };
                        let children = std::mem::take(level);
                        level.push(RunNode::Inline {
                            token,
                            open: None,
                            close: Some(i),
                            children,
                        });
                    }
                }
            }
        }
    }
    while let Some((open, children)) = stack.pop() {
        let node = RunNode::Inline {
            token: token_of(open),
            open: Some(open),
            close: None,
            children,
        };
        match stack.last_mut() {
            Some((_, siblings)) => siblings.push(node),
            None => top.push(node),
        }
    }
    top
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Followers(BTreeMap<(String, String), String>);

impl Followers {
    pub(crate) fn of(doc: &crate::model::Document) -> Followers {
        let key =
            |id: &crate::model::InstanceId| (id.family().to_owned(), id.instance().to_owned());
        let mut next = BTreeMap::new();
        let mut last = BTreeMap::new();
        for node in doc.inline_nodes() {
            let level = (node.block, node.parent.as_ref().map(key));
            if let Some(before) = last.insert(level, key(&node.id)) {
                next.insert(before, node.family().to_owned());
            }
        }
        Followers(next)
    }

    fn of_token(&self, token: &FragmentToken) -> Option<&str> {
        self.0
            .get(&(token.family.clone(), token.id.clone()))
            .map(String::as_str)
    }
}

fn tree_text(
    runs: &[FragmentRun],
    nodes: &[RunNode<'_>],
    codecs: &crate::engine::html::AtomCodecs,
    followers: Option<&Followers>,
    out: &mut String,
) {
    for (k, node) in nodes.iter().enumerate() {
        match node {
            RunNode::Run(i) => out.push_str(&runs[*i].plain_text_with(codecs)),
            RunNode::Inline {
                token,
                open,
                close,
                children,
            } => {
                let mut content = String::new();
                tree_text(runs, children, codecs, followers, &mut content);
                let followed_by = match followers {
                    Some(followers) => followers.of_token(token),
                    None => nodes[k + 1..].iter().find_map(|n| match n {
                        RunNode::Inline { token, .. } => Some(token.family.as_str()),
                        RunNode::Run(_) => None,
                    }),
                };
                out.push_str(&codecs.inline_text(&crate::engine::html::InlineText {
                    family: &token.family,
                    attrs: &token.attrs,
                    open: open.is_some(),
                    close: close.is_some(),
                    content: &content,
                    followed_by,
                }));
            }
        }
    }
}

impl FragmentBlock {
    /// The block's text with each atom replaced by its fallback text:
    /// what a plain-text copy shows and what a surface that does not
    /// take atoms is given.
    pub fn plain_text(&self) -> String {
        crate::engine::html::AtomCodecs::with_none(|codecs| self.plain_text_with(codecs))
    }

    /// The block's plain text, atoms through their families' codecs, and
    /// each inline container node through its family's
    /// ([`crate::engine::html::InstanceCodec::inline_text`]): by default
    /// a node reads as what it holds and its tokens as nothing, as
    /// ProseMirror's `textBetween` reads a node with content.
    pub fn plain_text_with(&self, codecs: &crate::engine::html::AtomCodecs) -> String {
        self.plain_text_in(codecs, None)
    }

    pub(crate) fn plain_text_in(
        &self,
        codecs: &crate::engine::html::AtomCodecs,
        followers: Option<&Followers>,
    ) -> String {
        if !self.has_tokens() {
            return self
                .runs
                .iter()
                .map(|run| run.plain_text_with(codecs))
                .collect();
        }
        let mut out = String::new();
        tree_text(
            &self.runs,
            &inline_tree(&self.runs),
            codecs,
            followers,
            &mut out,
        );
        out
    }
}

impl Fragment {
    /// The fragment as plain text, each atom shown as its fallback text
    /// rather than as a sentinel nobody else can read. Blocks are
    /// separated as [`Fragment::plain_text_with`] says.
    pub fn plain_text(&self, schema: &Schema) -> String {
        crate::engine::html::AtomCodecs::with_none(|codecs| self.plain_text_with(schema, codecs))
    }

    /// The fragment as plain text, each atom through its family's codec
    /// ([`crate::engine::html::InstanceCodec::plain_text`], falling back to
    /// [`FragmentAtom::fallback_text`]).
    ///
    /// Blocks are separated as TipTap's `clipboardTextSerializer`
    /// separates them: an empty line (two newlines) before every block
    /// node that starts after the first text, so a list item, which is a
    /// list item holding a paragraph there, writes two empty lines and
    /// each level of nesting more; a cell selection's cells are joined by
    /// one empty line. The rule, and how the parent chains stand for the
    /// reference's tree, is `crate::engine::html::plain_text`'s. The `schema`
    /// says which types are list items, tables and block atoms.
    ///
    /// The one implementation: what `Copy` puts on the clipboard is this,
    /// with the editor's schema and registry, so a codec cannot change
    /// the plain text in one place and not the other. `Copy` also tells
    /// each inline container node what follows it in the document
    /// ([`crate::engine::html::InlineText::followed_by`]), which a
    /// fragment alone knows only for what it holds.
    pub fn plain_text_with(
        &self,
        schema: &Schema,
        codecs: &crate::engine::html::AtomCodecs,
    ) -> String {
        crate::engine::html::plain_text(&self.blocks, schema, codecs, None)
    }

    pub(crate) fn plain_text_from(
        &self,
        schema: &Schema,
        codecs: &crate::engine::html::AtomCodecs,
        doc: &crate::model::Document,
    ) -> String {
        let followers = self
            .blocks
            .iter()
            .any(FragmentBlock::has_tokens)
            .then(|| Followers::of(doc));
        crate::engine::html::plain_text(&self.blocks, schema, codecs, followers.as_ref())
    }
}

/// What copy produces and paste consumes.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ClipboardPayload {
    /// Plain text ([`Fragment::plain_text_with`]: an empty line between
    /// blocks, more where wrappers open).
    pub text: String,
    /// The structured form, when the payload came from this app.
    pub fragment: Option<Fragment>,
    /// The selection as an HTML fragment, for other applications: what
    /// copy puts on the system clipboard beside the text, and what paste
    /// falls back to when there is no [`Self::fragment`].
    /// See [`crate::engine::html`].
    pub html: Option<String>,
}

impl ClipboardPayload {
    /// A plain-text payload, as from the system clipboard.
    pub fn plain(text: impl Into<String>) -> ClipboardPayload {
        ClipboardPayload {
            text: text.into(),
            fragment: None,
            html: None,
        }
    }

    /// True when there is nothing to paste.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
            && self.fragment.is_none()
            && self.html.as_ref().is_none_or(|h| h.is_empty())
    }
}
