//! HTML for the system clipboard: a serializer for fragment blocks and a
//! deliberately tolerant parser for what other applications put on the
//! pasteboard.
//!
//! This is the codec behind [`ClipboardPayload::html`](crate::engine::clipboard::ClipboardPayload::html).
//! It is pure and headless: `to_html` turns a slice of
//! [`FragmentBlock`]s into an HTML fragment, `from_html` turns an HTML
//! fragment back into blocks. Neither touches a `Document`, and neither
//! does any I/O, so both are cheap to test.
//!
//! # Why hand-rolled
//!
//! No dependency. A clipboard codec parses hostile, malformed input from
//! every application on the machine, so the less code and the fewer crates
//! in that path the better. What is here is a small tokenizer plus a
//! stack-based tree builder that understands exactly the subset an editor
//! needs; it is *not* an HTML5 conformance parser and does not try to be.
//! It has no recursion at all (the element stack is an explicit `Vec`), it
//! caps nesting, and it never panics: every operation on parsed input is
//! total.
//!
//! # Serializing
//!
//! Blocks map to the obvious elements: the schema's default block to
//! `<p>`, `heading` to `<h1>`..`<h6>` (the level is clamped into 1..=6),
//! a preformatted block to `<pre><code>`, a list item to `<li>`, and the
//! `blockquote` container to `<blockquote>`.
//!
//! A block's *parent chain* becomes the nesting: each list-item parent is
//! a `<ul>`/`<ol>` level and each container parent a `<blockquote>` (or a
//! `<div data-block-parent="…">` for a container without an element of
//! its own). Consecutive blocks share the levels they have in common, so
//! a deeper item opens a new list *inside the previous `<li>`*, a
//! shallower item closes lists, and a change of list kind at the same
//! level closes and reopens — the shape browsers, Word and Google Docs
//! emit, and the shape `from_html` expects, so the two are exact
//! inverses over block structure.
//!
//! **Types the elements cannot name.** A schema is open, so a block may
//! have a type no HTML element stands for. Such a block is written as
//! `<p data-block-type="callout">` (or `<pre data-block-type="…">` when
//! its spec is code-like), a list of such items as
//! `<ul data-item-type="…">`, and a container as
//! `<div data-block-parent="…">`. An
//! [instanced](crate::model::BlockSpec::instanced) container is
//! `<div data-block-parent="aside" data-container-id="7f3c"
//! data-attr-tone="warn">`: its type, its id, and (from a whole
//! [`Fragment`], [`to_html_fragment`]) its attributes; read back, it is
//! the chain entry `aside:7f3c` and a [`FragmentContainer`], and one
//! written without an id gets a fresh one. Attributes that the element does not
//! already carry (everything but a heading's `level`) are written as
//! `data-attr-<key>` and read back through the schema's [`AttrKind`], so
//! an integer attribute comes home an integer. Other applications ignore
//! all of it and see ordinary paragraphs and lists.
//!
//! Marks nest deterministically. A run's formatting is a `BTreeSet`, so it
//! is already in a fixed order ([`Mark`]'s `Ord`); the serializer
//! opens tags in that order and keeps a tag open across adjacent runs that
//! share a common prefix of it, closing and reopening only what changed.
//! Two fragments that are equal therefore serialize to byte-identical
//! strings — nothing here iterates a hash map.
//!
//! Output is a bare run of block elements: no wrapper, no doctype, no
//! `<html>` or `<body>`, and no whitespace between blocks (whitespace
//! between tags is meaningful inside `<pre>` and merely noise elsewhere).
//! Text is escaped for `&`, `<` and `>`, attribute values additionally for
//! `"`, so a document can never inject markup or break out of an
//! attribute. A literal newline inside a run is a hard line break and
//! becomes `<br>`, except inside `<pre><code>` where it stays a newline.
//!
//! # Parsing
//!
//! The parser's job is to survive Microsoft Word, Google Docs, Notion,
//! Apple Notes and every browser, none of which agree on anything.
//!
//! - **Noise is dropped before it can become text.** Comments, doctypes,
//!   processing instructions and the entire contents of `<style>`,
//!   `<script>` and `<title>` are skipped by the tokenizer. Word ships a
//!   multi-kilobyte `<style>` block of `mso-` rules on every copy; none of
//!   it may reach the document.
//! - **Word's conditional comments.** `<!--[if gte mso 9]><xml>…<![endif]-->`
//!   is one comment and disappears with the rest. The *paired* form Word
//!   uses around a manually rendered list bullet —
//!   `<!--[if !supportLists]-->·<!--[endif]-->` — is recognized as a pair,
//!   and the text between the two halves is suppressed rather than pasted
//!   as a literal `·`. The suppressed text is kept just long enough to
//!   tell a numbered list (`1.`, `a.`, `iv.`) from a bulleted one (`·`,
//!   `o`, `§`), because Word writes both as `<p class=MsoListParagraph
//!   style='mso-list:l0 level1 lfo1'>` and the glyph is the only clue.
//!   The downlevel-*revealed* spelling of the same pair,
//!   `<![if !supportLists]>…<![endif]>`, is not a comment at all and is
//!   recognized separately. `<o:p>` and friends are unknown elements and
//!   are unwrapped.
//! - **Google Docs' bold wrapper.** Docs wraps a copy in
//!   `<b style="font-weight:normal" id="docs-internal-guid-…">`. Inline
//!   styles are applied *after* the tag's own mark and can cancel it, so
//!   that `<b>` contributes no bold while a nested
//!   `<span style="font-weight:700">` still does. The same cancellation
//!   makes `font-style:normal` and `text-decoration:none` work inside an
//!   italic or underlined ancestor.
//! - **Alignment.** A block's `text-align` (in its `style`, or the legacy
//!   `align` attribute Word also writes:
//!   `<p class=MsoNormal align=center style='text-align:center'>`) becomes
//!   its [`Alignment`], and a block inside an aligned `<div>` or `<td>`
//!   takes the alignment from there, as CSS inherits it. `left` and
//!   `start` are the start, `right` and `end` the end. `justify` with
//!   `text-align-last: justify`, or Word's `text-justify:
//!   distribute-all-lines`, is [`Alignment::JustifyAll`]; any other
//!   `text-justify` (Word's `inter-ideograph`) is how a justified row is
//!   spread, not which rows, and is plain [`Alignment::Justify`]. Copy
//!   writes it back as `style="text-align:…"` on the block's own element,
//!   which Word, Google Docs and browsers read.
//! - **Language.** A block's `lang` (or `xml:lang`), or the one of the
//!   element around it, becomes its [`builtin::LANG`]; a `lang` on an
//!   inline element is not read. Copy writes it back as `lang` on the
//!   block's own element. A soft hyphen, raw or as `&shy;`, is kept, and
//!   copy writes it raw.
//! - **Tabs.** Word's `<span style='mso-tab-count:N'>` is N tabs, whatever
//!   spaces it holds; a tab inside an element set `white-space: pre` (or
//!   `pre-wrap`, or a browser's `Apple-tab-span`) is kept. Copy writes each
//!   tab as `<span style="white-space:pre;mso-tab-count:1">` around it.
//!   A block's `tab-stops:` style, or its class's (see the next item),
//!   (Word's left, center, right and decimal stops, at lengths in any CSS
//!   unit; bar and list stops are skipped) becomes its [`builtin::TAB_STOPS`], and copy writes it back in points.
//! - **Hanging indent.** A block's negative `text-indent`, Word's hanging
//!   indent, becomes its [`builtin::HANGING_INDENT`]: in its `style`, or
//!   in a class rule of a `<style>` block (`p.Entry {text-indent:
//!   -1.0in}`); its `tab-stops` are read from there too. Nothing else
//!   is read from a stylesheet. Its
//!   `margin-left` is not read, so a block set in further than it hangs
//!   keeps the hang and loses the rest. A Word list paragraph's hang is
//!   its marker's, which the list draws itself, and is not read. Copy
//!   writes the hang back as `margin-left` and a negative `text-indent`,
//!   both in points.
//! - **Unknown elements are unwrapped**, keeping their children, so
//!   `<html>`, `<body>`, `<o:p>` and whatever comes next cost nothing.
//!   Stray close tags are ignored, unclosed elements are closed
//!   automatically at their parent's end and at end of input.
//!
//! ## The whitespace rule
//!
//! Word and Google Docs pretty-print their markup, so the source is full
//! of newlines and indentation between tags that must not become text.
//! Outside `<pre>`, every run of whitespace (space, tab, newline, and
//! U+00A0 however it was spelled) collapses to a single space, leading
//! whitespace at the start of a block is dropped and trailing whitespace
//! at its end never gets written. Inside `<pre>` everything is kept
//! verbatim except that `\r\n` and `\r` become `\n`, one newline directly
//! after `<pre>` is dropped as the HTML parsing rules require (not one
//! after a `<code>` inside it, which is the code's own), and trailing
//! whitespace is trimmed off the end of the block.
//!
//! A `<br>` is a hard break and survives collapsing, but a run of breaks
//! at the very end of a block is dropped: `<p><br></p>` is how every
//! browser writes an intentionally blank paragraph, not a paragraph
//! containing a newline.
//!
//! ## What does not come back as it went
//!
//! A block that is *inside* a list item without being one — a
//! `paragraph within [unordered-list-item]` — is written after the
//! item's text in the item's `<li>` and reads back as it was. Written
//! without its item (a copy that starts inside it), it is
//! `<ul><li><p>…</p></li></ul>`, and that is what every browser and
//! editor writes for a wrapped item, so the parser reads it back as the
//! **item** rather than as a paragraph inside one. The trip is lossy in
//! that one direction on purpose: guessing "paragraph inside a list item"
//! from `<li><p>` would misread almost every real pasteboard.
//!
//! ## Emptiness
//!
//! A block that ends up with no text is dropped, so the indentation
//! between `</p>` and `<p>` does not become a paragraph. The exception is
//! an explicitly written and explicitly closed `<p>`, `<h1>`..`<h6>`,
//! `<blockquote>`, `<pre>` or `<li>` that contained no nested block: that
//! is an intentional blank line and is kept. A `<li>` holding nothing but
//! a nested `<ul>` is therefore structure, not an empty bullet, and
//! disappears. A `<li>` that opens with a rule (or another block atom)
//! or a table keeps its item, empty, as ProseMirror's parser gives a list
//! item the paragraph it opens with; unless the `<li>` opens the
//! clipboard, the item and its list close there and the node stands
//! after the list, as the reference's parser places it.
//!
//! # Round-tripping
//!
//! `from_html(&to_html(blocks)) == blocks` for every block type, every
//! mark, list depths and kinds in any arrangement, links, escaped text and
//! hard breaks. It is lossy in exactly three places, all documented on
//! `from_html`: a trailing hard break in a block, trailing whitespace in
//! a code block, and a run of whitespace inside text (which is collapsed).
//!
//! # Decisions where the brief was open
//!
//! - **Context wins over the tag** for `<p>` and `<div>`: inside a
//!   `<blockquote>` they become blockquote blocks, and the first one
//!   inside an `<li>` becomes the list item; one after it is a paragraph
//!   of the item, as ProseMirror's `li(p, p)`.
//!   `<blockquote><p>…</p></blockquote>` is how every web page writes a
//!   quotation, and it would otherwise arrive as a bare paragraph. A
//!   heading keeps its own type wherever it appears.
//! - **Generic containers** (`<section>`, `<dd>`, `<figcaption>` and
//!   friends) are treated exactly like `<div>`. A `<table>` is read as a
//!   table: its rows, its `<td>` and `<th>` cells and their spans, placed
//!   on a grid as prosemirror-tables' `computeMap` places them
//!   (`engine/NOTICE`). A table inside a cell is flattened into that
//!   cell's blocks, since a cell's blocks carry one table, row and column.
//! - **Word list paragraphs become list items.** Word does not write
//!   `<ul>`; it writes `<p class=MsoListParagraph style='mso-list:l0
//!   level2 lfo1'>`, so `mso-list` (or the class) makes a list item and
//!   `levelN` gives the depth. Without this a Word list pastes as a run of
//!   paragraphs with stray bullet characters in them.
//! - **An empty explicit block of any kind is kept**, not just an empty
//!   `<p>`, so that a blank heading or list item survives the round trip.
//! - **A `<code>` inside a code block still marks.** The `<code>`
//!   immediately inside a `<pre>` is transparent, but one nested inside
//!   *that* is a real inline mark, which is what lets a Code mark inside a
//!   code block round-trip. A monospace `font-family` inside a `<pre>`,
//!   however, is ignored: every code block carries one.
//! - **Link underlines are reported.** Google Docs writes
//!   `text-decoration:underline` on the span inside its `<a>`, so a pasted
//!   Docs link arrives with both a Link and an Underline mark. The style
//!   rules are applied as written rather than second-guessed; a caller
//!   that renders links underlined anyway may want to drop it.
//! - **Beyond the depth cap elements are unwrapped**, not discarded, so
//!   pathological nesting costs a bounded stack without losing any text.
//!
//! # Bounds
//!
//! Nesting deeper than 100 elements is unwrapped rather than tracked, so
//! 100 000 nested `<b>` tags cost a bounded stack and no text is lost.
//! Unterminated comments, attributes and `<style>` blocks consume the rest
//! of the input and stop. There is no recursion and no `unsafe`.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::model::atoms::TEXT_KEY;
use crate::model::{
    Alignment, AttrKind, AttrValue, Block, HangingIndent, ListMarker, ListStyle, Mark, ObjectValue,
    Payload, Schema, TabKind, TabStop, TabStops, TextDirection, TokenRole, UNKNOWN_MARK_ATTR,
    builtin,
};

use crate::engine::clipboard::{
    Fragment, FragmentAnnotation, FragmentAtom, FragmentBlock, FragmentContainer, FragmentRun,
    FragmentToken,
};
use crate::engine::paste_rules::{is_allowed_mark, is_allowed_uri};

const MAX_DEPTH: usize = 100;
const TAB_SPAN: &str = "<span style=\"white-space:pre;mso-tab-count:1\">\t</span>";

const VOID_TAGS: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

const RAW_TEXT_TAGS: [&str; 3] = ["style", "script", "title"];

const DIV_LIKE_TAGS: [&str; 16] = [
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "aside",
    "address",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "form",
    "fieldset",
    "center",
];

const MONOSPACE_FAMILIES: [&str; 7] = [
    "monospace",
    "courier",
    "consolas",
    "menlo",
    "monaco",
    "roboto mono",
    "source code pro",
];

/// One element an [`InstanceCodec`] writes for an atom: a tag, attributes and
/// text, escaped by this module when it is written out.
///
/// Built rather than spelled, because a codec's values are an atom's
/// metadata and nothing else has escaped them yet.
///
/// ```
/// # use proseframe::engine::html::AtomElement;
/// let cite = AtomElement::new("cite")
///     .attr("data-key", "ford21")
///     .text("(Ford 2021)");
/// assert_eq!(cite.to_html(), "<cite data-key=\"ford21\">(Ford 2021)</cite>");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtomElement {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    void: bool,
}

impl AtomElement {
    /// An element with a closing tag.
    pub fn new(tag: impl Into<String>) -> AtomElement {
        AtomElement {
            tag: tag.into(),
            ..AtomElement::default()
        }
    }

    /// A void element: no text, no closing tag (`<img>`, `<input>`).
    ///
    /// [`Self::text`] on one is **dropped when the element is written**:
    /// a void element has nowhere to put text. An atom whose fallback
    /// text has to survive the round trip needs [`Self::new`] and a
    /// closing tag, or an attribute of its own.
    pub fn void(tag: impl Into<String>) -> AtomElement {
        AtomElement {
            tag: tag.into(),
            void: true,
            ..AtomElement::default()
        }
    }

    /// One attribute. A key that is not a plain attribute name
    /// (lower-case letters, digits, `-`, `_`) is dropped, as the default
    /// spelling drops such a metadata key.
    #[must_use]
    pub fn attr(mut self, key: impl Into<String>, value: impl Into<String>) -> AtomElement {
        let key = key.into();
        if key.chars().all(is_attr_char) && !key.is_empty() {
            self.attrs.push((key, value.into()));
        }
        self
    }

    /// The element's text content, which a void element has none of:
    /// text set on one is kept here and dropped when it is written, and
    /// so is not what the atom reads back as.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> AtomElement {
        self.text = text.into();
        self
    }

    /// The element's tag.
    pub fn tag_name(&self) -> &str {
        &self.tag
    }

    fn writable(&self) -> bool {
        let mut chars = self.tag.chars();
        chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    }

    fn write_open(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.tag);
        for (key, value) in &self.attrs {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            write_attr(out, value);
            out.push('"');
        }
        out.push('>');
    }

    fn write(&self, out: &mut String) {
        self.write_open(out);
        if !self.void {
            write_text(out, &self.text, false);
            out.push_str("</");
            out.push_str(&self.tag);
            out.push('>');
        }
    }

    /// The element as HTML, everything escaped.
    pub fn to_html(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }
}

/// An application's HTML (and plain-text) spelling for one **family** of
/// inline atoms, which a feature puts on a document
/// ([`crate::document::Feature::codec`]).
///
/// The default spelling is the `<span data-atom>` this module writes and
/// reads, which round-trips any atom without the application saying
/// anything. A codec is for the two things that needs an application to
/// decide: emitting the element the rest of the world expects (`<cite
/// data-key>` rather than a span nobody styles), and *reading* an atom
/// out of foreign HTML that was never written here (a `<cite>` from a
/// reference manager, an `@mention` span from a chat app).
///
/// Every method has a default, so a codec implements only what it wants
/// to change. All of them are pure: nothing here touches a document.
pub trait InstanceCodec {
    /// The element to write for one of this family's atoms. `None` keeps
    /// the default `<span data-atom>`, which is what round-trips.
    ///
    /// An [`AtomElement`] rather than a string: the values a codec puts
    /// in an element come out of an atom's metadata, which came from a
    /// document, a paste or a plugin, and this module escapes them on
    /// the way out. A codec handing back its own markup would put
    /// whatever a metadata key held straight onto the clipboard.
    ///
    /// A codec that writes its own element is responsible for a
    /// [`Self::parse_html`] that reads it back, or the atom comes home as
    /// plain text.
    fn to_html(&self, _atom: &FragmentAtom) -> Option<AtomElement> {
        None
    }

    /// Whether this element is one of the codec's atoms. Asked when the
    /// element **opens**, because the parser has to know before it starts
    /// collecting the text.
    fn claims(&self, _tag: &str, _attrs: &[(String, String)]) -> bool {
        false
    }

    /// The atom a claimed element stands for, given its text content.
    /// Asked when the element closes. `None` gives the element up and its
    /// text is kept as ordinary text.
    ///
    /// Also asked when the element **opens**, with the text empty, to
    /// tell an element that *is* an atom from one that wraps the
    /// document's own content: only the first may swallow what is
    /// inside it. So a codec whose atoms are a real element has to
    /// answer on the attributes alone — the text it is handed at close
    /// may fill in the fallback text, but it cannot be what decides.
    fn parse_html(
        &self,
        _tag: &str,
        _attrs: &[(String, String)],
        _text: &str,
    ) -> Option<FragmentAtom> {
        None
    }

    /// What the atom looks like on the plain-text clipboard. `None` keeps
    /// [`FragmentAtom::fallback_text`] (its `text` metadata, else the
    /// family name).
    fn plain_text(&self, _atom: &FragmentAtom) -> Option<String> {
        None
    }

    /// What one of this family's **inline container** nodes reads as on
    /// the plain-text clipboard, given what its content reads as
    /// ([`InlineText`]). `None` keeps the content alone, as ProseMirror's
    /// `textBetween` reads a node with content: no text of its own (slice
    /// 0 of `docs/tickets/proseframe-inline-containers.md`, §11). A node
    /// with chrome, a group of references written `(see Smith, 2020)`,
    /// gives its chrome here.
    fn inline_text(&self, _node: &InlineText<'_>) -> Option<String> {
        None
    }

    /// The element to **wrap** the content one of this family's range
    /// annotations covers. `None` keeps the default `<span
    /// data-annotation>`, which is what round-trips.
    ///
    /// The difference between an atom and a range annotation, said once:
    /// an atom *is* an element, an annotation goes *around* the
    /// document's own inline content. Only the element's tag and
    /// attributes are used; its text is not, because the covered content
    /// is written inside it.
    fn wrap(&self, _annotation: &FragmentAnnotation) -> Option<AtomElement> {
        None
    }

    /// The annotation a claimed element wraps. Asked when the element
    /// **opens** — unlike [`Self::parse_html`], because what it wraps is
    /// ordinary content the parser keeps reading. `None` gives the
    /// element up and its content is read as ordinary content.
    fn parse_wrap(&self, _tag: &str, _attrs: &[(String, String)]) -> Option<FragmentAnnotation> {
        None
    }
}

/// One inline container node as [`InstanceCodec::inline_text`] is asked
/// about it: its type and attributes, which of its tokens the copy holds,
/// and what its content reads as.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct InlineText<'a> {
    /// The node's type.
    pub family: &'a str,
    /// Its attributes.
    pub attrs: &'a BTreeMap<String, crate::model::AttrValue>,
    /// Whether the copy holds its open token: `false` when the copy
    /// starts inside the node.
    pub open: bool,
    /// Whether the copy holds its close token: `false` when the copy
    /// ends inside the node.
    pub close: bool,
    /// What the copy holds of its content, as plain text (nested nodes
    /// through their own codecs).
    pub content: &'a str,
    /// The type of the next inline container node after this one among
    /// its parent's children, text between skipped; `None` when none
    /// follows. A copy reads it from the document, so a copy that ends at
    /// this node's close token still knows whether another node comes
    /// next: a member's `; ` before the next member, and none after the
    /// last. A fragment read without its document (a stored one, one
    /// parsed from HTML) knows only what it holds.
    pub followed_by: Option<&'a str>,
}

/// The atom codecs one editor uses, by family, in registration order.
///
/// Order decides which codec gets a foreign element first
/// ([`InstanceCodec::claims`]); a family's own atoms always go to that
/// family's codec.
#[derive(Clone, Default)]
pub struct AtomCodecs {
    codecs: Vec<(String, Rc<dyn InstanceCodec>)>,
}

thread_local! {
    static NO_CODECS: AtomCodecs = AtomCodecs::none();
}

impl AtomCodecs {
    /// No codecs: every atom takes the default `<span data-atom>` form.
    pub fn none() -> AtomCodecs {
        AtomCodecs::default()
    }

    pub(crate) fn with_none<R>(f: impl FnOnce(&AtomCodecs) -> R) -> R {
        NO_CODECS.with(f)
    }

    /// Register a codec for a family, replacing any codec already there
    /// and answering it.
    pub fn set(
        &mut self,
        family: impl Into<String>,
        codec: Rc<dyn InstanceCodec>,
    ) -> Option<Rc<dyn InstanceCodec>> {
        let family = family.into();
        match self.codecs.iter_mut().find(|(name, _)| *name == family) {
            Some(slot) => Some(std::mem::replace(&mut slot.1, codec)),
            None => {
                self.codecs.push((family, codec));
                None
            }
        }
    }

    /// Forget a family's codec.
    pub fn remove(&mut self, family: &str) -> Option<Rc<dyn InstanceCodec>> {
        let i = self.codecs.iter().position(|(name, _)| name == family)?;
        Some(self.codecs.remove(i).1)
    }

    /// The codec for a family.
    pub fn get(&self, family: &str) -> Option<&Rc<dyn InstanceCodec>> {
        self.codecs
            .iter()
            .find(|(name, _)| name == family)
            .map(|(_, codec)| codec)
    }

    /// The registered families, in order.
    pub fn families(&self) -> Vec<&str> {
        self.codecs.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// True when nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.codecs.is_empty()
    }

    fn claiming<'a>(
        &'a self,
        tag: &'a str,
        attrs: &'a [(String, String)],
    ) -> impl Iterator<Item = &'a Rc<dyn InstanceCodec>> {
        self.codecs
            .iter()
            .map(|(_, codec)| codec)
            .filter(move |codec| codec.claims(tag, attrs))
    }

    /// The plain-text form of an atom: its codec's, else its fallback text.
    pub fn plain_text(&self, atom: &FragmentAtom) -> String {
        self.get(&atom.family)
            .and_then(|codec| codec.plain_text(atom))
            .unwrap_or_else(|| atom.fallback_text())
    }

    /// The plain-text form of an inline container node: its codec's, else
    /// its content's.
    pub fn inline_text(&self, node: &InlineText<'_>) -> String {
        self.get(node.family)
            .and_then(|codec| codec.inline_text(node))
            .unwrap_or_else(|| node.content.to_owned())
    }
}

impl std::fmt::Debug for AtomCodecs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.families()).finish()
    }
}

#[cfg(feature = "internals")]
/// Serialize fragment blocks as an HTML fragment for the system clipboard.
///
/// The result is a bare run of block elements with no wrapper, no doctype
/// and no whitespace between them. A block's parent chain is folded into
/// nested elements — a list item's list levels into `<ul>`/`<ol>`, a
/// container into `<blockquote>` or a `<div data-block-parent>` — and
/// adjacent blocks share the levels they have in common. Marks nest in a
/// fixed order and stay open across adjacent runs that share them, and
/// text and attribute values are escaped. The output is deterministic:
/// equal inputs give byte-identical strings.
///
/// `schema` decides which types are list items, which are preformatted
/// and which is the default block; every other type keeps its name in a
/// `data-block-type` attribute so it survives the round trip.
pub fn to_html(blocks: &[FragmentBlock], schema: &Schema) -> String {
    to_html_with(blocks, schema, &AtomCodecs::none())
}

#[cfg(feature = "internals")]
/// [`to_html`] with an application's [`InstanceCodec`]s, so an atom of a
/// registered family is written as the element that application's world
/// expects instead of the default `<span data-atom>`.
pub fn to_html_with(blocks: &[FragmentBlock], schema: &Schema, codecs: &AtomCodecs) -> String {
    write_html(blocks, schema, codecs, &BTreeMap::new(), &BTreeMap::new())
}

/// `to_html_with` over a whole [`Fragment`], so the range annotations
/// its runs name, and the attributes of the container instances its
/// chains name, can be written out.
///
/// The blocks-only forms cannot: a run carries an annotation's *id*, and
/// what the annotation is lives beside the blocks
/// ([`Fragment::annotations`]), as a container's attributes do
/// ([`Fragment::containers`]). They drop them rather than inventing
/// them. This is what `Copy` calls.
///
/// The first element carries a `data-proseframe` attribute, which says
/// the HTML is a copy out of a proseframe editor, as ProseMirror's copy
/// carries `data-pm-slice`: a paste of it runs no paste rules, so a `*`
/// that was text in the copy is text in the paste.
pub fn to_html_fragment(fragment: &Fragment, schema: &Schema, codecs: &AtomCodecs) -> String {
    let annotations: BTreeMap<&str, &FragmentAnnotation> = fragment
        .annotations
        .iter()
        .map(|a| (a.id.as_str(), a))
        .collect();
    let containers: BTreeMap<String, &FragmentContainer> =
        fragment.containers.iter().map(|c| (c.entry(), c)).collect();
    let mut out = write_html(&fragment.blocks, schema, codecs, &annotations, &containers);
    if out.starts_with('<')
        && let Some(end) = out[1..].find([' ', '>', '/']).map(|i| i + 1)
    {
        let value = if fragment.closed { CLOSED } else { "" };
        out.insert_str(end, &format!(" {ORIGIN_ATTR}=\"{value}\""));
    }
    out
}

const CLOSED: &str = "closed";

pub(crate) fn is_closed_html(html: &str) -> bool {
    let first = html.find('>').map_or(html, |end| &html[..end]);
    first.contains(&format!("{ORIGIN_ATTR}=\"{CLOSED}\""))
}

const ORIGIN_ATTR: &str = "data-proseframe";

pub(crate) const DRAWN_ATTR: &str = "data-proseframe-drawn";

pub(crate) fn is_editor_html(html: &str) -> bool {
    html.contains(ORIGIN_ATTR) || html.contains("data-pm-slice")
}

fn write_html(
    blocks: &[FragmentBlock],
    schema: &Schema,
    codecs: &AtomCodecs,
    annotations: &BTreeMap<&str, &FragmentAnnotation>,
    containers: &BTreeMap<String, &FragmentContainer>,
) -> String {
    let mut out = String::new();
    let mut open: Vec<Level> = Vec::new();
    let mut markers: Vec<Option<ListMarker>> = Vec::new();
    let directed = written_directions(schema, blocks);
    let blocks: &[FragmentBlock] = directed.as_deref().unwrap_or(blocks);
    let regrouped = grid_order(schema, blocks);
    let blocks: &[FragmentBlock] = regrouped.as_deref().unwrap_or(blocks);
    let shape = table_shape(schema, blocks);
    for block in blocks {
        if is_block_atom(schema, &block.block) {
            let want = want_levels(schema, &block.block, &shape);
            let shared = open
                .iter()
                .zip(want.iter())
                .take_while(|(a, b)| a == b)
                .count();
            while open.len() > shared {
                markers.pop();
                close_level(&mut out, &open.pop().expect("non-empty"), schema);
            }
            for level in want.iter().skip(shared) {
                let cell = matches!(level, Level::Cell(..)).then_some(&block.block);
                open_level(&mut out, level, schema, cell, containers);
                open.push(level.clone());
                markers.push(None);
            }
            write_block_atom(&mut out, &block.block);
            continue;
        }
        let item = is_list_item(schema, &block.block.type_name);
        let mut want = want_levels(schema, &block.block, &shape);
        if item {
            want.push(Level::List(block.block.type_name.clone()));
        }
        let shared = open
            .iter()
            .zip(want.iter())
            .take_while(|(a, b)| a == b)
            .count();
        while open.len() > shared {
            markers.pop();
            close_level(&mut out, &open.pop().expect("non-empty"), schema);
        }
        for (i, level) in want.iter().enumerate().skip(shared) {
            let carries = match level {
                Level::Cell(..) => true,
                Level::List(_) => item && i + 1 == want.len(),
                _ => false,
            };
            open_level(
                &mut out,
                level,
                schema,
                carries.then_some(&block.block),
                containers,
            );
            open.push(level.clone());
            markers.push(
                (carries && matches!(level, Level::List(_)))
                    .then(|| ListMarker::of(&block.block))
                    .flatten(),
            );
        }
        if item && shared == want.len() {
            out.push_str("</li><li");
            out.push_str(&item_attrs(
                schema,
                &block.block,
                markers.last().copied().flatten(),
                false,
            ));
            out.push('>');
        }
        if item {
            write_runs(&mut out, &block.runs, false, schema, codecs, annotations);
        } else {
            let (open_tag, close_tag) = block_tags(schema, &block.block);
            out.push_str(&open_tag);
            write_runs(
                &mut out,
                &block.runs,
                is_code_like(schema, &block.block),
                schema,
                codecs,
                annotations,
            );
            out.push_str(close_tag);
        }
    }
    while let Some(level) = open.pop() {
        close_level(&mut out, &level, schema);
    }
    out
}

pub(crate) const BLOCK_SEPARATOR: &str = "\n\n";

pub(crate) fn plain_text(
    blocks: &[FragmentBlock],
    schema: &Schema,
    codecs: &AtomCodecs,
    followers: Option<&crate::engine::clipboard::Followers>,
) -> String {
    let regrouped = grid_order(schema, blocks);
    let blocks: &[FragmentBlock] = regrouped.as_deref().unwrap_or(blocks);
    let shape = table_shape(schema, blocks);
    let table = blocks.first().and_then(|b| {
        schema.table_container(&b.block)?;
        b.block.cell_table()
    });
    let cells = table.is_some_and(|table| {
        blocks.iter().all(|b| {
            schema.table_container(&b.block).is_some() && b.block.cell_table() == Some(table)
        })
    });
    if !cells {
        return text_between(blocks, schema, codecs, followers, &shape);
    }
    let same_cell = |a: &FragmentBlock, b: &FragmentBlock| {
        (a.block.cell_row(), a.block.cell_col()) == (b.block.cell_row(), b.block.cell_col())
    };
    blocks
        .chunk_by(same_cell)
        .map(|cell| text_between(cell, schema, codecs, followers, &shape))
        .collect::<Vec<_>>()
        .join(BLOCK_SEPARATOR)
}

fn text_between(
    blocks: &[FragmentBlock],
    schema: &Schema,
    codecs: &AtomCodecs,
    followers: Option<&crate::engine::clipboard::Followers>,
    shape: &TableShape,
) -> String {
    let mut out = String::new();
    let mut open: Vec<Level> = Vec::new();
    for (n, block) in blocks.iter().enumerate() {
        let atom = is_block_atom(schema, &block.block);
        let item = !atom && is_list_item(schema, &block.block.type_name);
        let mut want = want_levels(schema, &block.block, shape);
        if item {
            want.push(Level::List(block.block.type_name.clone()));
        }
        let shared = open
            .iter()
            .zip(want.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let mut starts: usize = want[shared..].iter().map(Level::nodes).sum();
        if item && shared == want.len() {
            starts += 1;
        }
        starts += 1;
        if n > 0 {
            out.push_str(&BLOCK_SEPARATOR.repeat(starts));
        }
        open = want;
        if !atom {
            out.push_str(&block.plain_text_in(codecs, followers));
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Level {
    List(String),
    Container(String),
    Table(String),
    Section(bool),
    Row(String),
    Cell(String, String, bool),
}

impl Level {
    fn nodes(&self) -> usize {
        match self {
            Level::List(_) => 2,
            Level::Section(_) => 0,
            Level::Container(_) | Level::Table(_) | Level::Row(_) | Level::Cell(..) => 1,
        }
    }
}

fn want_levels(schema: &Schema, block: &Block, shape: &TableShape) -> Vec<Level> {
    let mut out = Vec::new();
    for name in &block.parents {
        if schema.parent_spec(name).is_some_and(|spec| spec.table)
            && let (Some(table), Some(row), Some(col)) =
                (block.cell_table(), block.cell_row(), block.cell_col())
        {
            let cell = (row.to_owned(), col.to_owned());
            out.push(Level::Table(table.to_owned()));
            out.push(Level::Section(
                shape.thead.contains(&(table.to_owned(), row.to_owned())),
            ));
            out.push(Level::Row(row.to_owned()));
            let header = shape.headers.get(&cell).copied().unwrap_or(false);
            out.push(Level::Cell(cell.0, cell.1, header));
            continue;
        }
        out.push(level_of(schema, name));
    }
    out
}

fn grid_order(schema: &Schema, blocks: &[FragmentBlock]) -> Option<Vec<FragmentBlock>> {
    use crate::model::tablemap::{StoredCell, TableInput, TableMap};

    let mut cells: BTreeMap<String, Vec<StoredCell>> = BTreeMap::new();
    for (index, block) in blocks.iter().enumerate() {
        if schema.table_container(&block.block).is_none() {
            continue;
        }
        let (Some(table), Some(row), Some(col)) = (
            block.block.cell_table(),
            block.block.cell_row(),
            block.block.cell_col(),
        ) else {
            continue;
        };
        cells.entry(table.to_owned()).or_default().push(StoredCell {
            row: row.to_owned(),
            col: col.to_owned(),
            rowspan: block.block.cell_rowspan(),
            colspan: block.block.cell_colspan(),
            header: block.block.cell_header(),
            blocks: vec![index],
        });
    }
    if cells.is_empty() {
        return None;
    }
    let maps: BTreeMap<String, TableMap> = cells
        .iter()
        .filter_map(|(table, cells)| {
            let grid = crate::model::tablemap::place_cells(cells, crate::model::MAX_TABLE_CELLS)?;
            let cols: Vec<String> = (0..grid.width)
                .map(|_| crate::model::tables::new_axis_id())
                .collect();
            let cells = grid
                .cells
                .iter()
                .map(|cell| StoredCell {
                    row: grid.rows[cell.row].clone(),
                    col: cols[cell.col].clone(),
                    rowspan: cell.rowspan,
                    colspan: cell.colspan,
                    header: cell.header,
                    blocks: cell.blocks.clone(),
                })
                .collect();
            let input = TableInput {
                rows: grid.rows,
                cols,
                widths: BTreeMap::new(),
                cells,
            };
            Some((table.clone(), TableMap::build(&input)))
        })
        .collect();

    let mut out: Vec<FragmentBlock> = Vec::with_capacity(blocks.len());
    let mut written = vec![false; blocks.len()];
    for (index, block) in blocks.iter().enumerate() {
        if written[index] {
            continue;
        }
        let table = (schema.table_container(&block.block).is_some())
            .then(|| block.block.cell_table())
            .flatten();
        let (Some(table), Some(map)) = (table, table.and_then(|t| maps.get(t))) else {
            written[index] = true;
            out.push(block.clone());
            continue;
        };
        for row in 0..map.height() {
            for col in 0..map.width() {
                let Some(cell) = map.cell_at(row, col) else {
                    continue;
                };
                if (cell.rect.top, cell.rect.left) != (row, col) {
                    continue;
                }
                if cell.blocks.is_empty() {
                    out.push(phantom_cell(schema, &block.block, table, cell, map));
                    continue;
                }
                for &i in &cell.blocks {
                    if !written[i] {
                        written[i] = true;
                        out.push(blocks[i].clone());
                    }
                }
            }
        }
        for (i, other) in blocks.iter().enumerate() {
            if !written[i] && other.block.cell_table() == Some(table) {
                written[i] = true;
                out.push(other.clone());
            }
        }
    }
    Some(out)
}

fn phantom_cell(
    schema: &Schema,
    sibling: &Block,
    table: &str,
    cell: &crate::model::tablemap::Cell,
    map: &crate::model::tablemap::TableMap,
) -> FragmentBlock {
    let mut block = Block::new(schema.default_block_name())
        .with_parents(sibling.parents.clone())
        .with_attr(crate::model::TABLE_ATTR, table)
        .with_attr(crate::model::ROW_ATTR, map.rows()[cell.rect.top].clone())
        .with_attr(crate::model::COL_ATTR, map.cols()[cell.rect.left].clone());
    if cell.header {
        block = block.with_attr(crate::model::HEADER_ATTR, true);
    }
    FragmentBlock {
        block,
        runs: Vec::new(),
    }
}

#[derive(Default)]
struct TableShape {
    thead: BTreeSet<(String, String)>,
    headers: BTreeMap<(String, String), bool>,
}

fn table_shape(schema: &Schema, blocks: &[FragmentBlock]) -> TableShape {
    let mut order: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut shape = TableShape::default();
    let mut all_header: BTreeMap<(String, String), bool> = BTreeMap::new();
    for block in blocks {
        if schema.table_container(&block.block).is_none() {
            continue;
        }
        let (Some(table), Some(row), Some(col)) = (
            block.block.cell_table(),
            block.block.cell_row(),
            block.block.cell_col(),
        ) else {
            continue;
        };
        let header = *shape
            .headers
            .entry((row.to_owned(), col.to_owned()))
            .or_insert_with(|| block.block.cell_header());
        let key = (table.to_owned(), row.to_owned());
        let rows = order.entry(table.to_owned()).or_default();
        if !rows.iter().any(|r| r == row) {
            rows.push(row.to_owned());
        }
        all_header
            .entry(key)
            .and_modify(|seen| *seen = *seen && header)
            .or_insert(header);
    }
    for (table, rows) in order {
        for row in rows {
            let key = (table.clone(), row);
            if all_header.get(&key) != Some(&true) {
                break;
            }
            shape.thead.insert(key);
        }
    }
    shape
}

fn level_of(schema: &Schema, name: &str) -> Level {
    if is_list_item(schema, name) {
        Level::List(name.to_owned())
    } else {
        Level::Container(name.to_owned())
    }
}

fn is_list_item(schema: &Schema, name: &str) -> bool {
    list_style(schema, name).is_some()
}

fn list_style(schema: &Schema, name: &str) -> Option<ListStyle> {
    schema.parent_spec(name).and_then(|spec| spec.list)
}

fn is_code_like(schema: &Schema, block: &Block) -> bool {
    schema
        .block(&block.type_name)
        .is_some_and(|spec| spec.code_like)
}

fn open_level(
    out: &mut String,
    level: &Level,
    schema: &Schema,
    item: Option<&Block>,
    containers: &BTreeMap<String, &FragmentContainer>,
) {
    match level {
        Level::List(name) => {
            let ordered = list_style(schema, name) == Some(ListStyle::Number);
            let (tag, implied) = if ordered {
                ("<ol", builtin::ORDERED_ITEM)
            } else {
                ("<ul", builtin::BULLET_ITEM)
            };
            out.push_str(tag);
            if name != implied {
                out.push_str(" data-item-type=\"");
                write_attr(out, name);
                out.push('"');
            }
            if let Some(item) = item {
                out.push_str(&list_attrs(item, ordered));
            }
            out.push_str("><li");
            if let Some(item) = item {
                out.push_str(&item_attrs(schema, item, ListMarker::of(item), true));
            }
            out.push('>');
        }
        Level::Container(name) if name == builtin::BLOCKQUOTE => out.push_str("<blockquote>"),
        Level::Container(entry) => match schema.container_instance(entry) {
            Some((name, id)) => {
                out.push_str("<div data-block-parent=\"");
                write_attr(out, name);
                out.push_str("\" data-container-id=\"");
                write_attr(out, id);
                out.push('"');
                if let Some(container) = containers.get(entry) {
                    out.push_str(&data_attr_map(&container.attrs));
                }
                out.push('>');
            }
            None => {
                out.push_str("<div data-block-parent=\"");
                write_attr(out, entry);
                out.push_str("\">");
            }
        },
        Level::Table(_) => out.push_str("<table>"),
        Level::Section(true) => out.push_str("<thead>"),
        Level::Section(false) => out.push_str("<tbody>"),
        Level::Row(_) => out.push_str("<tr>"),
        Level::Cell(_, _, header) => {
            let cell = item.expect("a cell level is opened by its first block");
            out.push_str(if *header { "<th" } else { "<td" });
            for (key, value) in [
                ("colspan", cell.cell_colspan()),
                ("rowspan", cell.cell_rowspan()),
            ] {
                if value > 1 {
                    out.push_str(&format!(" {key}=\"{value}\""));
                }
            }
            if let Some(width) = cell.int_attr(crate::model::tables::WIDTH_ATTR) {
                out.push_str(&format!(" data-colwidth=\"{width}\""));
            }
            out.push_str(&data_attrs(cell, &[]));
            out.push('>');
        }
    }
}

fn close_level(out: &mut String, level: &Level, schema: &Schema) {
    match level {
        Level::List(name) => {
            out.push_str("</li>");
            out.push_str(if list_style(schema, name) == Some(ListStyle::Number) {
                "</ol>"
            } else {
                "</ul>"
            });
        }
        Level::Container(name) if name == builtin::BLOCKQUOTE => out.push_str("</blockquote>"),
        Level::Container(_) => out.push_str("</div>"),
        Level::Table(_) => out.push_str("</table>"),
        Level::Section(true) => out.push_str("</thead>"),
        Level::Section(false) => out.push_str("</tbody>"),
        Level::Row(_) => out.push_str("</tr>"),
        Level::Cell(_, _, header) => out.push_str(if *header { "</th>" } else { "</td>" }),
    }
}

fn block_tags(schema: &Schema, block: &Block) -> (String, &'static str) {
    let name = block.type_name.as_str();
    if name == builtin::HEADING {
        let level = block.int_attr("level").unwrap_or(1).clamp(1, 6);
        let attrs = block_attrs(block, &["level"]);
        let open = format!("<h{level}{attrs}>");
        return (
            open,
            match level {
                2 => "</h2>",
                3 => "</h3>",
                4 => "</h4>",
                5 => "</h5>",
                6 => "</h6>",
                _ => "</h1>",
            },
        );
    }
    let named = |implied: &str| {
        if name == implied {
            String::new()
        } else {
            let mut out = String::from(" data-block-type=\"");
            write_attr(&mut out, name);
            out.push('"');
            out
        }
    };
    if is_code_like(schema, block) {
        let attrs = data_attrs(block, &["language"]);
        let mut code = String::from("<code");
        if let Some(language) = block.str_attr("language").filter(|l| !l.is_empty()) {
            code.push_str(" class=\"language-");
            write_attr(&mut code, language);
            code.push('"');
        }
        code.push('>');
        (
            format!("<pre{}{attrs}>{code}", named(builtin::CODE_BLOCK)),
            "</code></pre>",
        )
    } else {
        let attrs = block_attrs(block, &[]);
        (
            format!("<p{}{attrs}>", named(schema.default_block_name())),
            "</p>",
        )
    }
}

fn is_block_atom(schema: &Schema, block: &Block) -> bool {
    crate::engine::blocks::is_atom(schema, block)
}

fn write_block_atom(out: &mut String, block: &Block) {
    if block.type_name == builtin::IMAGE {
        out.push_str("<img src=\"");
        write_attr(out, block.str_attr("src").unwrap_or(""));
        out.push('"');
        if let Some(alt) = block.str_attr("alt") {
            out.push_str(" alt=\"");
            write_attr(out, alt);
            out.push('"');
        }
        for key in ["width", "height"] {
            if let Some(value) = block.int_attr(key).filter(|v| *v > 0) {
                out.push_str(&format!(" {key}=\"{value}\""));
            }
        }
        out.push_str(&data_attrs(block, &["src", "alt", "width", "height"]));
        out.push('>');
        return;
    }
    out.push_str("<hr");
    if block.type_name != builtin::HORIZONTAL_RULE {
        out.push_str(" data-block-type=\"");
        write_attr(out, &block.type_name);
        out.push('"');
    }
    out.push_str(&data_attrs(block, &[]));
    out.push('>');
}

fn write_atom(out: &mut String, atom: &FragmentAtom, codecs: &AtomCodecs) {
    if let Some(element) = codecs
        .get(&atom.family)
        .and_then(|c| c.to_html(atom))
        .filter(AtomElement::writable)
    {
        element.write(out);
        return;
    }
    out.push_str("<span data-atom=\"");
    write_attr(out, &atom.family);
    out.push('"');
    if let Some(id) = &atom.id {
        out.push_str(" data-atom-id=\"");
        write_attr(out, id);
        out.push('"');
    }
    for (key, value) in atom.meta.scalars() {
        if !key.chars().all(is_attr_char) {
            continue;
        }
        out.push_str(" data-attr-");
        out.push_str(key);
        out.push_str("=\"");
        write_attr(out, &value.to_string());
        out.push_str("\" data-atom-type-");
        out.push_str(key);
        out.push_str("=\"");
        out.push_str(kind_name(value));
        out.push('"');
    }
    if atom.meta.text().is_none() {
        out.push_str(" data-atom-fallback=\"family\"");
    }
    out.push('>');
    write_text(out, &atom.fallback_text(), false);
    out.push_str("</span>");
}

fn kind_name(value: &AttrValue) -> &'static str {
    match value {
        AttrValue::Str(_) => "str",
        AttrValue::Int(_) => "int",
        AttrValue::Bool(_) => "bool",
    }
}

fn written_directions(schema: &Schema, blocks: &[FragmentBlock]) -> Option<Vec<FragmentBlock>> {
    let reads = |block: &FragmentBlock| {
        let stored = block.block.attr(builtin::DIR);
        let wanted = match TextDirection::of(&block.block) {
            TextDirection::Auto
                if !is_code_like(schema, &block.block)
                    && crate::model::direction::first_strong_is_rtl(&block.text()) =>
            {
                Some(TextDirection::Auto)
            }
            TextDirection::Auto => None,
            other => Some(other),
        };
        (stored.cloned(), wanted.map(AttrValue::from))
    };
    if blocks.iter().all(|block| {
        let (stored, wanted) = reads(block);
        stored == wanted
    }) {
        return None;
    }
    Some(
        blocks
            .iter()
            .map(|block| {
                let mut block = block.clone();
                match reads(&block).1 {
                    Some(value) => block.block.attrs.insert(builtin::DIR.to_owned(), value),
                    None => block.block.attrs.remove(builtin::DIR),
                };
                block
            })
            .collect(),
    )
}

fn writes_rtl(block: &Block) -> bool {
    matches!(
        TextDirection::of(block),
        TextDirection::Rtl | TextDirection::Auto
    ) && block.attr(builtin::DIR).is_some()
}

fn dir_attr(block: &Block) -> &'static str {
    match (block.attr(builtin::DIR).is_some(), TextDirection::of(block)) {
        (false, _) => "",
        (true, TextDirection::Ltr) => " dir=\"ltr\"",
        (true, TextDirection::Auto) => " dir=\"rtl\" data-attr-dir=\"auto\"",
        (true, _) => " dir=\"rtl\"",
    }
}

fn block_attrs(block: &Block, skip: &[&str]) -> String {
    let mut out = data_attrs(block, skip);
    out.push_str(&lang_attr(block));
    out.push_str(dir_attr(block));
    out.push_str(&style_attr(&[
        alignment_style(block),
        &tab_stops_style(block),
        &hanging_indent_style(block),
    ]));
    out
}

fn points(pixels: f32) -> String {
    let points = format!("{:.3}", pixels * 0.75);
    let points = points.trim_end_matches('0').trim_end_matches('.');
    format!("{points}pt")
}

fn hanging_indent_style(block: &Block) -> String {
    let hang = HangingIndent::of(block).pixels();
    if hang == 0.0 {
        return String::new();
    }
    let hang = points(hang);
    format!("margin-left:{hang};text-indent:-{hang}")
}

fn tab_stops_style(block: &Block) -> String {
    let stops = TabStops::of(block);
    if stops.stops().is_empty() {
        return String::new();
    }
    let mut out = String::from("tab-stops:");
    for (i, stop) in stops.stops().iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let kind = match stop.kind {
            TabKind::Center => "center ",
            TabKind::End => "right ",
            TabKind::Decimal => "decimal ",
            _ => "",
        };
        out.push_str(kind);
        out.push_str(&points(stop.position));
    }
    out
}

fn lang_attr(block: &Block) -> String {
    match block.str_attr(builtin::LANG).filter(|tag| !tag.is_empty()) {
        Some(tag) => {
            let mut out = String::from(" lang=\"");
            write_attr(&mut out, tag);
            out.push('"');
            out
        }
        None => String::new(),
    }
}

fn list_attrs(item: &Block, ordered: bool) -> String {
    let mut out = String::new();
    if ordered && let Some(start) = item.int_attr(builtin::START) {
        out.push_str(&format!(" start=\"{start}\""));
    }
    if let Some(marker) = ListMarker::of(item) {
        out.push_str(&format!(" type=\"{}\"", html_list_type(marker)));
        out.push_str(&style_attr(&[&format!(
            "list-style-type:{}",
            marker.stored()
        )]));
    }
    out
}

fn item_attrs(schema: &Schema, item: &Block, list: Option<ListMarker>, first: bool) -> String {
    let mut out = data_attrs(item, &[]);
    out.push_str(&lang_attr(item));
    out.push_str(dir_attr(item));
    if !first && let Some(value) = item.int_attr(builtin::START) {
        out.push_str(&format!(" value=\"{value}\""));
    }
    let own = ListMarker::of(item);
    let own = (own != list)
        .then(|| {
            let style = schema.block(&item.type_name)?.list?;
            Some(ListMarker::shown(style, schema.list_depth(item), item))
        })
        .flatten()
        .map(|marker| format!("list-style-type:{}", marker.stored()));
    out.push_str(&style_attr(&[
        alignment_style(item),
        &tab_stops_style(item),
        &hanging_indent_style(item),
        own.as_deref().unwrap_or(""),
    ]));
    out
}

fn html_list_type(marker: ListMarker) -> &'static str {
    match marker {
        ListMarker::LowerAlpha => "a",
        ListMarker::UpperAlpha => "A",
        ListMarker::LowerRoman => "i",
        ListMarker::UpperRoman => "I",
        ListMarker::Disc => "disc",
        ListMarker::Circle => "circle",
        ListMarker::Square => "square",
        _ => "1",
    }
}

fn style_attr(declarations: &[&str]) -> String {
    let declarations: Vec<&str> = declarations
        .iter()
        .copied()
        .filter(|d| !d.is_empty())
        .collect();
    if declarations.is_empty() {
        return String::new();
    }
    format!(" style=\"{}\"", declarations.join(";"))
}

fn data_attrs(block: &Block, skip: &[&str]) -> String {
    let mut out = String::new();
    for (key, value) in &block.attrs {
        if crate::model::tables::is_cell_attr(key)
            || [
                builtin::ALIGN,
                builtin::LANG,
                builtin::DIR,
                builtin::TAB_STOPS,
                builtin::HANGING_INDENT,
                builtin::START,
                builtin::MARKER,
            ]
            .contains(&key.as_str())
        {
            continue;
        }
        if skip.contains(&key.as_str()) || !key.chars().all(is_attr_char) {
            continue;
        }
        out.push_str(" data-attr-");
        out.push_str(key);
        out.push_str("=\"");
        write_attr(&mut out, &value.to_string());
        out.push('"');
    }
    out
}

fn data_attr_map(attrs: &BTreeMap<String, AttrValue>) -> String {
    let mut out = String::new();
    for (key, value) in attrs {
        if !key.chars().all(is_attr_char) {
            continue;
        }
        out.push_str(" data-attr-");
        out.push_str(key);
        out.push_str("=\"");
        write_attr(&mut out, &value.to_string());
        out.push('"');
    }
    out
}

fn is_attr_char(ch: char) -> bool {
    ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_'
}

#[derive(Clone, PartialEq, Eq)]
enum Open<'a> {
    Annotation(&'a FragmentAnnotation, &'a str),
    Mark(&'a Mark),
}

fn write_runs(
    out: &mut String,
    runs: &[FragmentRun],
    pre: bool,
    schema: &Schema,
    codecs: &AtomCodecs,
    annotations: &BTreeMap<&str, &FragmentAnnotation>,
) {
    if runs.iter().any(|run| run.token.is_some()) {
        let tree = crate::engine::clipboard::inline_tree(runs);
        write_level(out, runs, &tree, pre, schema, codecs, annotations);
        return;
    }
    write_flat_runs(out, runs, pre, schema, codecs, annotations);
}

fn write_level(
    out: &mut String,
    runs: &[FragmentRun],
    level: &[crate::engine::clipboard::RunNode<'_>],
    pre: bool,
    schema: &Schema,
    codecs: &AtomCodecs,
    annotations: &BTreeMap<&str, &FragmentAnnotation>,
) {
    use crate::engine::clipboard::RunNode;
    let mut k = 0;
    while k < level.len() {
        match &level[k] {
            RunNode::Run(first) => {
                let mut last = *first;
                while let Some(RunNode::Run(next)) = level.get(k + 1) {
                    last = *next;
                    k += 1;
                }
                write_flat_runs(out, &runs[*first..=last], pre, schema, codecs, annotations);
            }
            RunNode::Inline {
                token,
                open,
                close,
                children,
            } => {
                let own = open.or(*close).map(|i| &runs[i].formatting);
                let marks: Vec<&Mark> = own.into_iter().flatten().collect();
                for mark in &marks {
                    mark_open(out, mark, schema);
                }
                out.push_str("<span data-inline=\"");
                write_attr(out, &token.family);
                out.push_str("\" data-inline-id=\"");
                write_attr(out, &token.id);
                out.push('"');
                match (open, close) {
                    (None, Some(_)) => out.push_str(" data-inline-cut=\"start\""),
                    (Some(_), None) => out.push_str(" data-inline-cut=\"end\""),
                    _ => {}
                }
                out.push_str(&data_attr_map(&token.attrs));
                out.push('>');
                write_level(out, runs, children, pre, schema, codecs, annotations);
                out.push_str("</span>");
                for mark in marks.iter().rev() {
                    out.push_str(mark_close(mark));
                }
            }
        }
        k += 1;
    }
}

fn write_flat_runs(
    out: &mut String,
    runs: &[FragmentRun],
    pre: bool,
    schema: &Schema,
    codecs: &AtomCodecs,
    annotations: &BTreeMap<&str, &FragmentAnnotation>,
) {
    let tags: BTreeMap<&str, String> = annotations
        .iter()
        .map(|(id, annotation)| (*id, wrap_tag(annotation, codecs)))
        .collect();
    let mut extent: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (i, run) in runs.iter().enumerate() {
        for id in &run.annotations {
            extent
                .entry(id.as_str())
                .and_modify(|(_, last)| *last = i)
                .or_insert((i, i));
        }
    }
    let mut open: Vec<Open<'_>> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        let mut ids: Vec<&str> = run.annotations.iter().map(String::as_str).collect();
        ids.sort_by_key(|id| {
            let (first, last) = extent.get(id).copied().unwrap_or((0, 0));
            (first, std::cmp::Reverse(last), *id)
        });
        let mut wanted: Vec<Open<'_>> = ids
            .into_iter()
            .filter_map(|id| {
                let annotation = annotations.get(id).copied()?;
                Some(Open::Annotation(annotation, tags.get(id)?))
            })
            .collect();
        wanted.extend(run.formatting.iter().map(Open::Mark));
        let shared = open
            .iter()
            .zip(wanted.iter())
            .take_while(|(a, b)| a == b)
            .count();
        while open.len() > shared {
            match open.pop() {
                Some(Open::Mark(mark)) => out.push_str(mark_close(mark)),
                Some(Open::Annotation(_, tag)) => close_tag(out, tag),
                None => break,
            }
        }
        for item in &wanted[shared..] {
            match item {
                Open::Mark(mark) => mark_open(out, mark, schema),
                Open::Annotation(annotation, _) => write_annotation_open(out, annotation, codecs),
            }
            open.push(item.clone());
        }
        match &run.atom {
            Some(atom) => write_atom(out, atom, codecs),
            None if run
                .annotations
                .contains(crate::engine::clipboard::DRAWN_RUN) =>
            {
                out.push_str("<span ");
                out.push_str(DRAWN_ATTR);
                out.push_str("=\"\">");
                write_text(out, &run.text, pre);
                out.push_str("</span>");
            }
            None => write_text(out, &run.text, pre),
        }
    }
    while let Some(item) = open.pop() {
        match item {
            Open::Mark(mark) => out.push_str(mark_close(mark)),
            Open::Annotation(_, tag) => close_tag(out, tag),
        }
    }
}

fn wrap_tag(annotation: &FragmentAnnotation, codecs: &AtomCodecs) -> String {
    codecs
        .get(&annotation.kind)
        .and_then(|c| c.wrap(annotation))
        .filter(AtomElement::writable)
        .map(|element| element.tag_name().to_owned())
        .unwrap_or_else(|| "span".to_owned())
}

fn close_tag(out: &mut String, tag: &str) {
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

fn write_annotation_open(out: &mut String, annotation: &FragmentAnnotation, codecs: &AtomCodecs) {
    if let Some(element) = codecs
        .get(&annotation.kind)
        .and_then(|c| c.wrap(annotation))
        .filter(AtomElement::writable)
    {
        element.write_open(out);
        return;
    }
    out.push_str("<span data-annotation=\"");
    write_attr(out, &annotation.kind);
    out.push_str("\" data-annotation-id=\"");
    write_attr(out, &annotation.id);
    out.push('"');
    for (key, value) in annotation.payload.scalars() {
        if !key.chars().all(is_attr_char) {
            continue;
        }
        out.push_str(" data-attr-");
        out.push_str(key);
        out.push_str("=\"");
        write_attr(out, &value.to_string());
        out.push_str("\" data-annotation-type-");
        out.push_str(key);
        out.push_str("=\"");
        out.push_str(kind_name(value));
        out.push('"');
    }
    out.push('>');
}

fn mark_open(out: &mut String, mark: &Mark, schema: &Schema) {
    if let Some(tag) = simple_tag(&mark.name) {
        out.push('<');
        out.push_str(tag);
        out.push('>');
        return;
    }
    if mark.name == builtin::SMALL_CAPS && mark.attrs.is_empty() {
        out.push_str("<span style=\"font-variant:small-caps\">");
        return;
    }
    if mark.name == builtin::LINK {
        let href = mark
            .str_attr("href")
            .filter(|href| is_allowed_uri(href, schema.link_protocols()));
        out.push_str("<a href=\"");
        write_attr(out, href.unwrap_or(""));
        out.push_str("\">");
        return;
    }
    out.push_str("<span data-mark-key=\"");
    write_attr(out, &mark.name);
    out.push('"');
    if let Some((key, value)) = mark.attrs.iter().next() {
        if key != UNKNOWN_MARK_ATTR {
            out.push_str(" data-mark-attr=\"");
            write_attr(out, key);
            out.push('"');
        }
        out.push_str(" data-mark-value=\"");
        write_attr(out, &value.to_string());
        out.push('"');
    }
    out.push('>');
}

fn mark_close(mark: &Mark) -> &'static str {
    match simple_tag(&mark.name) {
        Some("strong") => "</strong>",
        Some("em") => "</em>",
        Some("u") => "</u>",
        Some("s") => "</s>",
        Some("sup") => "</sup>",
        Some("sub") => "</sub>",
        Some(_) => "</code>",
        None if mark.name == builtin::LINK => "</a>",
        None => "</span>",
    }
}

fn simple_tag(name: &str) -> Option<&'static str> {
    match name {
        builtin::BOLD => Some("strong"),
        builtin::ITALIC => Some("em"),
        builtin::UNDERLINE => Some("u"),
        builtin::STRIKETHROUGH => Some("s"),
        builtin::SUPERSCRIPT => Some("sup"),
        builtin::SUBSCRIPT => Some("sub"),
        builtin::CODE => Some("code"),
        _ => None,
    }
}

fn write_text(out: &mut String, text: &str, pre: bool) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' if !pre => out.push_str("<br>"),
            '\t' if !pre => out.push_str(TAB_SPAN),
            _ => out.push(ch),
        }
    }
}

fn write_attr(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

#[derive(Debug)]
enum Token<'a> {
    Text(&'a str),
    Open {
        tag: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    Close(String),
    StyleSheet(&'a str),
    ConditionalStart,
    ConditionalEnd,
}

struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    fn new(src: &'a str) -> Tokenizer<'a> {
        Tokenizer { src, pos: 0 }
    }

    fn at(&self, at: usize) -> Option<u8> {
        self.src.as_bytes().get(at).copied()
    }

    fn matches(&self, at: usize, needle: &str) -> bool {
        self.src
            .get(at..at + needle.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(needle))
    }

    fn find_from(&self, from: usize, needle: &str) -> Option<usize> {
        self.src
            .get(from..)
            .and_then(|s| s.find(needle).map(|i| i + from))
    }

    fn find_ci(&self, from: usize, needle: &str) -> Option<usize> {
        let mut at = from;
        while at < self.src.len() {
            if self.matches(at, needle) {
                return Some(at);
            }
            at += 1;
        }
        None
    }

    fn next_token(&mut self) -> Option<Token<'a>> {
        loop {
            let start = self.pos;
            match self.at(start) {
                None => return None,
                Some(b'<') => {
                    if self.matches(start, "<!--") {
                        if let Some(token) = self.comment() {
                            return Some(token);
                        }
                        continue;
                    }
                    if self.matches(start, "<![endif]") {
                        self.pos = self.find_from(start, ">").map_or(self.src.len(), |i| i + 1);
                        return Some(Token::ConditionalEnd);
                    }
                    if self.matches(start, "<![if") {
                        self.pos = self.find_from(start, ">").map_or(self.src.len(), |i| i + 1);
                        return Some(Token::ConditionalStart);
                    }
                    if self.matches(start, "<!") || self.matches(start, "<?") {
                        self.pos = self
                            .find_from(start + 2, ">")
                            .map_or(self.src.len(), |i| i + 1);
                        continue;
                    }
                    if self.matches(start, "</") {
                        return self.close_tag();
                    }
                    if self.at(start + 1).is_some_and(|b| b.is_ascii_alphabetic()) {
                        if let Some(token) = self.open_tag() {
                            return Some(token);
                        }
                        continue;
                    }
                    self.pos = start + 1;
                    return Some(Token::Text(self.src.get(start..start + 1).unwrap_or("")));
                }
                Some(_) => {
                    let end = self.find_from(start, "<").unwrap_or(self.src.len());
                    self.pos = end;
                    return Some(Token::Text(self.src.get(start..end).unwrap_or("")));
                }
            }
        }
    }

    fn comment(&mut self) -> Option<Token<'a>> {
        let body = self.pos + 4;
        for close in [">", "->"] {
            if self.matches(body, close) {
                self.pos = body + close.len();
                return None;
            }
        }
        let end = self.find_from(body, "-->");
        let content = match end {
            Some(end) => self.src.get(body..end).unwrap_or(""),
            None => self.src.get(body..).unwrap_or(""),
        };
        self.pos = end.map_or(self.src.len(), |i| i + 3);
        let trimmed = content.trim();
        if trimmed.eq_ignore_ascii_case("[endif]") {
            return Some(Token::ConditionalEnd);
        }
        if trimmed.starts_with("[if") && trimmed.ends_with(']') && !trimmed.contains('>') {
            return Some(Token::ConditionalStart);
        }
        None
    }

    fn close_tag(&mut self) -> Option<Token<'a>> {
        let start = self.pos + 2;
        let end = self.find_from(start, ">");
        let raw = match end {
            Some(end) => self.src.get(start..end).unwrap_or(""),
            None => self.src.get(start..).unwrap_or(""),
        };
        self.pos = end.map_or(self.src.len(), |i| i + 1);
        let name = raw
            .trim()
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.is_empty() {
            return None;
        }
        Some(Token::Close(name))
    }

    fn open_tag(&mut self) -> Option<Token<'a>> {
        let mut at = self.pos + 1;
        let name_start = at;
        while let Some(byte) = self.at(at) {
            if byte.is_ascii_whitespace() || byte == b'>' || byte == b'/' {
                break;
            }
            at += 1;
        }
        let tag = self
            .src
            .get(name_start..at)
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        let mut closed = false;
        loop {
            while self.at(at).is_some_and(|b| b.is_ascii_whitespace()) {
                at += 1;
            }
            match self.at(at) {
                None => break,
                Some(b'>') => {
                    at += 1;
                    closed = true;
                    break;
                }
                Some(b'/') => {
                    self_closing = true;
                    at += 1;
                    continue;
                }
                Some(_) => {}
            }
            let key_start = at;
            while let Some(byte) = self.at(at) {
                if byte.is_ascii_whitespace() || byte == b'=' || byte == b'>' || byte == b'/' {
                    break;
                }
                at += 1;
            }
            let key = self
                .src
                .get(key_start..at)
                .unwrap_or("")
                .to_ascii_lowercase();
            while self.at(at).is_some_and(|b| b.is_ascii_whitespace()) {
                at += 1;
            }
            let mut value = String::new();
            if self.at(at) == Some(b'=') {
                at += 1;
                while self.at(at).is_some_and(|b| b.is_ascii_whitespace()) {
                    at += 1;
                }
                match self.at(at) {
                    Some(quote @ (b'"' | b'\'')) => {
                        at += 1;
                        let value_start = at;
                        while self.at(at).is_some_and(|b| b != quote) {
                            at += 1;
                        }
                        value = decode_entities(self.src.get(value_start..at).unwrap_or(""));
                        at = (at + 1).min(self.src.len());
                    }
                    _ => {
                        let value_start = at;
                        while let Some(byte) = self.at(at) {
                            if byte.is_ascii_whitespace() || byte == b'>' {
                                break;
                            }
                            at += 1;
                        }
                        value = decode_entities(self.src.get(value_start..at).unwrap_or(""));
                    }
                }
            }
            if !key.is_empty() {
                attrs.push((key, value));
            }
        }
        self.pos = at;
        if RAW_TEXT_TAGS.contains(&tag.as_str()) {
            let close = format!("</{tag}");
            let end = self.find_ci(self.pos, &close);
            let content = self
                .src
                .get(self.pos..end.unwrap_or(self.src.len()))
                .unwrap_or("");
            self.pos = match end {
                Some(end) => self.find_from(end, ">").map_or(self.src.len(), |i| i + 1),
                None => self.src.len(),
            };
            return (tag == "style").then_some(Token::StyleSheet(content));
        }
        if tag.is_empty() || !closed {
            return None;
        }
        Some(Token::Open {
            tag,
            attrs,
            self_closing,
        })
    }
}

fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(rest.get(..amp).unwrap_or(""));
        let after = rest.get(amp + 1..).unwrap_or("");
        let name = after
            .bytes()
            .take(11)
            .position(|b| b == b';')
            .and_then(|end| after.get(..end).map(|name| (name, end)));
        match name.and_then(|(name, end)| entity_char(name).map(|ch| (ch, end))) {
            Some((ch, end)) => {
                out.push(ch);
                rest = after.get(end + 1..).unwrap_or("");
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity_char(name: &str) -> Option<char> {
    let named = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "shy" => '\u{ad}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "hellip" => '\u{2026}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "bull" => '\u{2022}',
        "middot" => '\u{b7}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse::<u32>().ok()?,
            };
            return Some(numeric_char(code));
        }
    };
    Some(named)
}

fn numeric_char(code: u32) -> char {
    let windows_1252 = match code {
        0x80 => Some('\u{20ac}'),
        0x82 => Some('\u{201a}'),
        0x83 => Some('\u{192}'),
        0x84 => Some('\u{201e}'),
        0x85 => Some('\u{2026}'),
        0x86 => Some('\u{2020}'),
        0x87 => Some('\u{2021}'),
        0x88 => Some('\u{2c6}'),
        0x89 => Some('\u{2030}'),
        0x8a => Some('\u{160}'),
        0x8b => Some('\u{2039}'),
        0x8c => Some('\u{152}'),
        0x8e => Some('\u{17d}'),
        0x91 => Some('\u{2018}'),
        0x92 => Some('\u{2019}'),
        0x93 => Some('\u{201c}'),
        0x94 => Some('\u{201d}'),
        0x95 => Some('\u{2022}'),
        0x96 => Some('\u{2013}'),
        0x97 => Some('\u{2014}'),
        0x98 => Some('\u{2dc}'),
        0x99 => Some('\u{2122}'),
        0x9a => Some('\u{161}'),
        0x9b => Some('\u{203a}'),
        0x9c => Some('\u{153}'),
        0x9e => Some('\u{17e}'),
        0x9f => Some('\u{178}'),
        _ => None,
    };
    match windows_1252 {
        Some(ch) => ch,
        None if code == 0 => char::REPLACEMENT_CHARACTER,
        None => char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Simple {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Superscript,
    Subscript,
    SmallCaps,
    Code,
}

#[derive(Clone, Debug)]
enum Effect {
    Set(Mark),
    Clear(Simple),
}

fn simple_of(mark: &Mark) -> Option<Simple> {
    if !mark.attrs.is_empty() {
        return None;
    }
    match mark.name.as_str() {
        builtin::BOLD => Some(Simple::Bold),
        builtin::ITALIC => Some(Simple::Italic),
        builtin::UNDERLINE => Some(Simple::Underline),
        builtin::STRIKETHROUGH => Some(Simple::Strikethrough),
        builtin::SUPERSCRIPT => Some(Simple::Superscript),
        builtin::SUBSCRIPT => Some(Simple::Subscript),
        builtin::SMALL_CAPS => Some(Simple::SmallCaps),
        builtin::CODE => Some(Simple::Code),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FrameKind {
    Block,
    List(String),
    Container(String),
    Table(usize),
    Section,
    Cell,
    Inline,
}

#[derive(Debug)]
struct TableParse {
    id: String,
    rows: Vec<String>,
    cols: BTreeMap<usize, String>,
    above: Vec<(usize, usize, usize)>,
    below: Vec<(usize, usize, usize)>,
    next: usize,
    cursor: usize,
    cells: Vec<(usize, usize, usize, usize)>,
    start: usize,
}

impl TableParse {
    fn new(start: usize) -> TableParse {
        TableParse {
            id: crate::model::TableId::new().as_str().to_owned(),
            rows: Vec::new(),
            cols: BTreeMap::new(),
            above: Vec::new(),
            below: Vec::new(),
            next: 0,
            cursor: 0,
            cells: Vec::new(),
            start,
        }
    }

    fn open_row(&mut self) {
        let mut below = std::mem::take(&mut self.below);
        below.extend_from_slice(&self.above[self.next..]);
        let row = self.rows.len();
        below.retain(|&(_, _, until)| until > row);
        self.above = below;
        self.next = 0;
        self.cursor = 0;
        self.rows.push(fresh_html_id());
    }

    fn place(&mut self, colspan: usize, rowspan: usize) -> (usize, usize) {
        let row = self.rows.len() - 1;
        let mut col = self.cursor;
        while let Some(&segment) = self.above.get(self.next) {
            if segment.0 > col {
                break;
            }
            col = col.max(segment.1);
            self.below.push(segment);
            self.next += 1;
        }
        let room = self.above.get(self.next).map_or(usize::MAX, |s| s.0 - col);
        let colspan = colspan.min(room);
        let right = col + colspan;
        if rowspan > 1 {
            self.below.push((col, right, row + rowspan));
        }
        self.cursor = right;
        self.cols.entry(col).or_insert_with(fresh_html_id);
        self.cells.push((row, col, rowspan, colspan));
        (col, colspan)
    }
}

fn number_attr(attrs: &[(String, String)], name: &str) -> Option<i64> {
    attr(attrs, name)?.trim().parse().ok()
}

fn fresh_html_id() -> String {
    crate::model::tables::new_axis_id()
}

#[derive(Debug)]
struct Frame {
    tag: String,
    align: Option<Aligned>,
    lang: Option<String>,
    dir: Option<TextDirection>,
    kind: FrameKind,
    tabs: TabText,
    effects: Vec<Effect>,
    annotation: Option<String>,
    inline: Option<FragmentToken>,
    saw_item: bool,
    kept_before: usize,
    item_closed: bool,
    list: ListFrame,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TabText {
    #[default]
    Collapsed,
    Kept,
    Counted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    Child,
    End,
}

#[derive(Debug)]
struct OpenBlock {
    block: Block,
    runs: Vec<FragmentRun>,
    explicit: bool,
    last_space: bool,
    pending_breaks: usize,
    break_marks: BTreeSet<Mark>,
    strip_newline: bool,
    mso_list: Option<String>,
    starts_cell: bool,
    physical: Option<Alignment>,
}

impl OpenBlock {
    fn new(block: Block, explicit: bool) -> OpenBlock {
        OpenBlock {
            block,
            runs: Vec::new(),
            explicit,
            last_space: false,
            pending_breaks: 0,
            break_marks: BTreeSet::new(),
            strip_newline: false,
            mso_list: None,
            starts_cell: false,
            physical: None,
        }
    }

    fn settle_direction(&mut self, schema: &Schema) {
        let text: String = self.runs.iter().map(|run| run.text.as_str()).collect();
        let redundant = match TextDirection::of(&self.block) {
            TextDirection::Auto => true,
            TextDirection::Ltr => !crate::model::direction::first_strong_is_rtl(&text),
            _ => false,
        };
        if redundant {
            self.block.attrs.remove(builtin::DIR);
        }
        let Some(physical) = self.physical else {
            return;
        };
        let rtl = TextDirection::of(&self.block)
            .is_rtl_paragraph(is_code_like(schema, &self.block), &text);
        if !rtl || !crate::engine::blocks::takes_alignment(schema, &self.block) {
            return;
        }
        match physical {
            Alignment::End => self.block.attrs.remove(builtin::ALIGN),
            _ => self
                .block
                .attrs
                .insert(builtin::ALIGN.to_owned(), Alignment::End.into()),
        };
    }

    fn is_inline_container(&self) -> bool {
        self.explicit || !self.runs.is_empty()
    }
}

#[derive(Debug)]
struct PendingAtom {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    formatting: BTreeSet<Mark>,
    native: bool,
    nested: usize,
}

struct Parser<'a> {
    schema: &'a Schema,
    codecs: &'a AtomCodecs,
    blocks: Vec<FragmentBlock>,
    stack: Vec<Frame>,
    open: Option<OpenBlock>,
    pre_depth: usize,
    suppress: usize,
    marker: String,
    atom: Option<PendingAtom>,
    drawn: Option<usize>,
    annotations: Vec<FragmentAnnotation>,
    containers: Vec<FragmentContainer>,
    tables: Vec<TableParse>,
    cell: Option<(Block, bool)>,
    element_align: Option<Aligned>,
    element_lang: Option<String>,
    element_tabs: Option<TabStops>,
    element_hang: Option<HangingIndent>,
    class_styles: BTreeMap<String, String>,
    element_dir: Option<TextDirection>,
    word_lists: BTreeMap<(String, usize), ListMarker>,
    counted: PastedCount,
}

#[derive(Clone, Debug, Default)]
struct PastedCount {
    counters: crate::model::list::ListCounters,
    numbered: Vec<Option<u32>>,
    blocks: usize,
}

impl PastedCount {
    fn take(&mut self, schema: &Schema, block: &Block) {
        let Some(style) = schema.block(&block.type_name).and_then(|spec| spec.list) else {
            self.counters.clear();
            return;
        };
        let depth = schema.list_depth(block);
        let numbering = crate::model::ListNumbering::of(block);
        let count = self.count(style, depth, numbering);
        if style == ListStyle::Number {
            if self.numbered.len() <= depth {
                self.numbered.resize(depth + 1, None);
            }
            self.numbered[depth] = Some(count);
        }
    }

    fn count(
        &mut self,
        style: ListStyle,
        depth: usize,
        numbering: crate::model::ListNumbering,
    ) -> u32 {
        let before = self.numbered.get(depth).copied().flatten();
        let item = crate::model::list::CountedItem {
            style,
            depth,
            numbering,
        };
        self.counters.count(item, || before)
    }

    fn would_count(&self, depth: usize, numbering: crate::model::ListNumbering) -> u32 {
        self.clone().count(ListStyle::Number, depth, numbering)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ListFrame {
    start: Option<i64>,
    marker: Option<ListMarker>,
}

#[cfg(feature = "internals")]
/// Parse an HTML fragment from the system clipboard into fragment blocks.
/// Returns an empty vector when nothing usable was found.
///
/// Everything the parser accepts, and everything it deliberately drops, is
/// described in the module documentation. In short: block structure
/// (tables, rules and images included), the inline marks, links, nested
/// lists and hard breaks survive; stylesheets, scripts, comments, colors,
/// sizes, alignment and every other presentational attribute do not.
///
/// The round trip with [`to_html`] is exact except that a hard break at
/// the very end of a block is dropped (that is a blank-line filler in
/// every browser), trailing whitespace in a code block is trimmed, and a
/// run of whitespace inside text collapses to a single space.
///
/// This never panics and never recurses, whatever it is given.
///
/// The answer is a [`Fragment`]: its blocks, the range annotations its
/// runs name and the container instances its chains name. It goes into a
/// document with [`crate::document::Edit::insert_fragment`], or starts one
/// with [`crate::document::Initial::content`].
pub fn from_html(html: &str, schema: &Schema) -> Fragment {
    from_html_with(html, schema, &AtomCodecs::none())
}

#[cfg(feature = "internals")]
/// [`from_html`] with an application's [`InstanceCodec`]s, so an element only
/// that application recognizes (`<cite data-key>`, a mention span from a
/// chat app) becomes an inline atom instead of plain text.
pub fn from_html_with(html: &str, schema: &Schema, codecs: &AtomCodecs) -> Fragment {
    let (blocks, annotations, containers) = from_html_fragment(html, schema, codecs);
    Fragment {
        source: crate::model::DocumentId::new(),
        blocks,
        annotations,
        containers,
        closed: is_closed_html(html),
    }
}

crate::model::pub_for_internals_item! {
    /// [`from_html_with`]'s three parts: the blocks, the range annotations
    /// and the container instances.
    ///
    /// The blocks' runs name the annotations ([`FragmentRun::annotations`])
    /// and their chains the instances, and these are what each one is. This
    /// is what `Paste` calls.
    pub fn from_html_fragment(
        html: &str,
        schema: &Schema,
        codecs: &AtomCodecs,
    ) -> (
        Vec<FragmentBlock>,
        Vec<FragmentAnnotation>,
        Vec<FragmentContainer>,
    ) {
        let mut parser = Parser {
            schema,
            codecs,
            blocks: Vec::new(),
            stack: Vec::new(),
            open: None,
            pre_depth: 0,
            suppress: 0,
            marker: String::new(),
            atom: None,
            drawn: None,
            annotations: Vec::new(),
            containers: Vec::new(),
            tables: Vec::new(),
            cell: None,
            element_align: None,
            element_dir: None,
            element_lang: None,
            element_tabs: None,
            element_hang: None,
            class_styles: BTreeMap::new(),
            word_lists: BTreeMap::new(),
            counted: PastedCount::default(),
        };
        let mut tokenizer = Tokenizer::new(html);
        while let Some(token) = tokenizer.next_token() {
            parser.token(token);
        }
        let annotations = std::mem::take(&mut parser.annotations);
        let containers = std::mem::take(&mut parser.containers);
        (parser.finish(), annotations, containers)
    }
}

impl Parser<'_> {
    fn token(&mut self, token: Token<'_>) {
        match token {
            Token::Text(raw) => self.text(raw),
            Token::Open {
                tag,
                attrs,
                self_closing,
            } => self.open_element(&tag, &attrs, self_closing),
            Token::Close(tag) => self.close_element(&tag),
            Token::StyleSheet(sheet) => read_class_styles(sheet, &mut self.class_styles),
            Token::ConditionalStart => {
                self.suppress += 1;
                self.marker.clear();
            }
            Token::ConditionalEnd => {
                self.suppress = self.suppress.saturating_sub(1);
                if self.suppress == 0 {
                    self.apply_marker();
                }
            }
        }
    }

    fn finish(mut self) -> Vec<FragmentBlock> {
        if self.atom.is_some() {
            self.close_atom();
        }
        while !self.stack.is_empty() {
            self.pop_frame();
        }
        self.finish_block(Finish::End);
        self.blocks
    }

    fn text(&mut self, raw: &str) {
        if raw.is_empty() || self.drawn.is_some() {
            return;
        }
        let decoded = decode_entities(raw);
        self.decoded_text(&decoded);
    }

    fn decoded_text(&mut self, decoded: &str) {
        if decoded.is_empty() {
            return;
        }
        if let Some(atom) = self.atom.as_mut() {
            for ch in decoded.chars() {
                if is_space(ch) {
                    if !atom.text.ends_with(' ') && !atom.text.is_empty() {
                        atom.text.push(' ');
                    }
                } else {
                    atom.text.push(ch);
                }
            }
            return;
        }
        if self.suppress > 0 {
            if self.marker.len() < 32 {
                self.marker.push_str(decoded);
            }
            return;
        }
        let tabs = self.tab_text();
        if tabs == TabText::Counted {
            return;
        }
        let pre = self.pre_depth > 0;
        if self.open.is_none() {
            if !pre && decoded.chars().all(is_space) {
                return;
            }
            self.open_implicit_block();
        }
        let formatting = self.active_marks();
        let annotations = self.active_annotations();
        let Some(block) = self.open.as_mut() else {
            return;
        };
        let mut piece = String::new();
        if pre {
            let mut chars = decoded.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == '\r' {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    piece.push('\n');
                } else {
                    piece.push(ch);
                }
            }
            if block.strip_newline {
                block.strip_newline = false;
                if let Some(rest) = piece.strip_prefix('\n') {
                    piece = rest.to_owned();
                }
            }
        } else {
            if block.pending_breaks > 0 {
                let breaks = "\n".repeat(block.pending_breaks);
                let marks = std::mem::take(&mut block.break_marks);
                block.pending_breaks = 0;
                block.last_space = true;
                push_run(&mut block.runs, breaks, marks, annotations.clone());
            }
            let mut started = !block.runs.is_empty();
            for ch in decoded.chars() {
                if ch == '\t' && tabs == TabText::Kept {
                    piece.push(ch);
                    block.last_space = true;
                    started = true;
                    continue;
                }
                if is_space(ch) {
                    if started && block.pending_breaks == 0 && !block.last_space {
                        piece.push(' ');
                        block.last_space = true;
                    }
                    continue;
                }
                piece.push(ch);
                block.last_space = false;
                started = true;
            }
        }
        if piece.is_empty() {
            return;
        }
        push_run(&mut block.runs, piece, formatting, annotations);
    }

    fn element_hanging_indent(
        &self,
        attrs: &[(String, String)],
        style: &str,
    ) -> Option<HangingIndent> {
        if word_list_level(attrs, style).is_some() {
            return None;
        }
        let indent = self.styled(attrs, style, "text-indent")?;
        let hang = HangingIndent::from(-css_pixels(indent)?);
        (hang.pixels() > 0.0).then_some(hang)
    }

    fn styled<'s>(
        &'s self,
        attrs: &'s [(String, String)],
        style: &'s str,
        name: &str,
    ) -> Option<&'s str> {
        style_value(style, name).or_else(|| {
            attr(attrs, "class")?
                .split_whitespace()
                .rev()
                .find_map(|class| {
                    style_value(self.class_styles.get(&class.to_ascii_lowercase())?, name)
                })
        })
    }

    fn tab_text(&self) -> TabText {
        self.stack
            .iter()
            .rev()
            .map(|frame| frame.tabs)
            .find(|tabs| *tabs != TabText::Collapsed)
            .unwrap_or_default()
    }

    fn push_tabs(&mut self, count: usize) {
        if count == 0 || self.suppress > 0 || self.pre_depth > 0 {
            return;
        }
        if self.open.is_none() {
            self.open_implicit_block();
        }
        let formatting = self.active_marks();
        let annotations = self.active_annotations();
        if let Some(block) = self.open.as_mut() {
            block.last_space = true;
            push_run(&mut block.runs, "\t".repeat(count), formatting, annotations);
        }
    }

    fn flush_breaks(&mut self, swallow_space: bool) {
        let annotations = self.active_annotations();
        let Some(block) = self.open.as_mut() else {
            return;
        };
        if block.pending_breaks == 0 {
            return;
        }
        let breaks = "\n".repeat(block.pending_breaks);
        let marks = std::mem::take(&mut block.break_marks);
        block.pending_breaks = 0;
        block.last_space = swallow_space;
        push_run(&mut block.runs, breaks, marks, annotations);
    }

    fn hard_break(&mut self) {
        if self.suppress > 0 {
            return;
        }
        if self.pre_depth > 0 {
            self.text("\n");
            return;
        }
        if self.open.is_none() {
            self.open_implicit_block();
        }
        let marks = self.active_marks();
        if let Some(block) = self.open.as_mut() {
            trim_trailing(&mut block.runs, &TRAILING_SPACE);
            block.last_space = false;
            if block.pending_breaks == 0 {
                block.break_marks = marks;
            }
            block.pending_breaks += 1;
        }
    }

    fn active_annotations(&self) -> BTreeSet<String> {
        self.stack
            .iter()
            .filter_map(|frame| frame.annotation.clone())
            .collect()
    }

    fn active_marks(&self) -> BTreeSet<Mark> {
        let mut marks = BTreeSet::new();
        for frame in &self.stack {
            for effect in &frame.effects {
                match effect {
                    Effect::Set(mark) => {
                        if let Some(spec) = self.schema.mark(&mark.name) {
                            marks.retain(|kept: &Mark| !spec.excludes.contains(&kept.name));
                        }
                        marks.insert(mark.clone());
                    }
                    Effect::Clear(simple) => {
                        marks.retain(|mark| simple_of(mark) != Some(*simple));
                    }
                }
            }
        }
        marks
    }

    fn chain(&self) -> (Vec<String>, Option<usize>) {
        let cell_table = self
            .stack
            .iter()
            .rposition(|frame| frame.kind == FrameKind::Cell)
            .and_then(|cell| {
                self.stack[..cell]
                    .iter()
                    .rposition(|frame| matches!(frame.kind, FrameKind::Table(_)))
            });
        let mut names = Vec::new();
        let mut lists: Vec<usize> = Vec::new();
        for (at, frame) in self.stack.iter().enumerate() {
            match &frame.kind {
                FrameKind::List(item) => {
                    lists.push(names.len());
                    names.push(item.clone());
                }
                FrameKind::Container(name) => names.push(name.clone()),
                FrameKind::Table(_) if cell_table == Some(at) => {
                    if let Some(spec) = self.schema.blocks().find(|spec| spec.table) {
                        names.push(spec.name.clone());
                    }
                }
                FrameKind::Block if frame.item_closed => {
                    if let Some(level) = lists.pop() {
                        names.remove(level);
                    }
                }
                FrameKind::Table(_)
                | FrameKind::Block
                | FrameKind::Section
                | FrameKind::Cell
                | FrameKind::Inline => {}
            }
        }
        (names, lists.last().copied())
    }

    fn innermost_li(&self) -> Option<&Frame> {
        self.stack
            .iter()
            .rev()
            .find(|frame| {
                frame.kind != FrameKind::Inline && !DIV_LIKE_TAGS.contains(&frame.tag.as_str())
            })
            .filter(|frame| frame.tag == "li")
    }

    fn item_block(&self) -> Block {
        let (mut names, list) = self.chain();
        match list {
            Some(at) => {
                let name = names.remove(at);
                Block::new(name).with_parents(names)
            }
            None => Block::new(builtin::BULLET_ITEM),
        }
    }

    fn context_block(&self) -> Block {
        let (names, list) = self.chain();
        if self.pre_depth > 0 {
            return Block::new(builtin::CODE_BLOCK).with_parents(names);
        }
        let item_closed = self.innermost_li().is_some_and(|li| li.item_closed);
        if !item_closed && !names.is_empty() && list == Some(names.len() - 1) {
            let item = self.item_block();
            if !self.item_has_text(&item) {
                return item;
            }
        }
        Block::new(self.schema.default_block_name()).with_parents(names)
    }

    fn item_has_text(&self, item: &Block) -> bool {
        let Some(li) = self.innermost_li() else {
            return false;
        };
        let is_item =
            |block: &Block| block.type_name == item.type_name && block.parents == item.parents;
        self.open
            .as_ref()
            .is_some_and(|open| is_item(&open.block) && !open.runs.is_empty())
            || self
                .blocks
                .get(li.kept_before..)
                .is_some_and(|kept| kept.iter().any(|kept| is_item(&kept.block)))
    }

    fn keep_empty_item(&mut self) {
        let item = self.item_block();
        let open_item = self.open.as_ref().is_some_and(|open| {
            open.runs.is_empty()
                && open.block.type_name == item.type_name
                && open.block.parents == item.parents
        });
        if !open_item || self.innermost_li().is_none() || self.item_has_text(&item) {
            return;
        }
        let open_left = self.blocks.is_empty();
        if let Some(open) = self.open.as_mut() {
            open.explicit = true;
        }
        self.finish_block(Finish::End);
        if open_left {
            return;
        }
        let Some(li) = self.stack.iter().rposition(|frame| frame.tag == "li") else {
            return;
        };
        self.stack[li].item_closed = true;
        if let Some(list) = self.stack[..li]
            .iter_mut()
            .rev()
            .find(|frame| matches!(frame.kind, FrameKind::List(_)))
        {
            list.kind = FrameKind::List(builtin::BULLET_ITEM.to_owned());
        }
    }

    fn container_entry(&mut self, attrs: &[(String, String)]) -> String {
        let name = attr(attrs, "data-block-parent").unwrap_or("").to_owned();
        let Some(spec) = self
            .schema
            .block(&name)
            .filter(|spec| spec.instanced && spec.content == crate::model::BlockContent::Container)
        else {
            return name;
        };
        let id = attr(attrs, "data-container-id")
            .filter(|id| !id.is_empty() && !id.contains(':'))
            .map_or_else(
                || crate::model::ContainerId::new(name.clone()).id().to_owned(),
                str::to_owned,
            );
        let mut values = BTreeMap::new();
        for (key, value) in attrs {
            let Some(key) = key.strip_prefix("data-attr-") else {
                continue;
            };
            let Some(attr) = spec.attr_spec(key) else {
                continue;
            };
            let value = match &attr.kind {
                AttrKind::Int { .. } => value.parse::<i64>().map(AttrValue::Int).ok(),
                AttrKind::Bool => value.parse::<bool>().map(AttrValue::Bool).ok(),
                _ => Some(AttrValue::Str(value.clone())),
            };
            if let Some(value) = value.filter(|v| attr.check(v).is_ok()) {
                values.insert(key.to_owned(), value);
            }
        }
        let container = FragmentContainer {
            name,
            id,
            attrs: values,
        };
        let entry = container.entry();
        if !self.containers.iter().any(|c| c.entry() == entry) {
            self.containers.push(container);
        }
        entry
    }

    fn container_child(&self, container: &str) -> Block {
        let (mut names, _) = self.chain();
        names.push(container.to_owned());
        Block::new(self.schema.default_block_name()).with_parents(names)
    }

    fn start_block(&mut self, block: Block, explicit: bool) {
        self.finish_block(Finish::Child);
        self.open = Some(self.open_block(block, explicit));
    }

    fn inherited_align(&self) -> Option<Aligned> {
        self.stack.iter().rev().find_map(|frame| frame.align)
    }

    fn inherited_dir(&self) -> Option<TextDirection> {
        self.stack.iter().rev().find_map(|frame| frame.dir)
    }

    fn inherited_lang(&self) -> Option<&str> {
        self.stack
            .iter()
            .rev()
            .find_map(|frame| frame.lang.as_deref())
    }

    fn aligned(&self, mut block: Block) -> Block {
        let lang = self
            .element_lang
            .as_deref()
            .or_else(|| self.inherited_lang())
            .map(|tag| AttrValue::Str(tag.to_owned()));
        if let Some(lang) = lang
            && !block.attrs.contains_key(builtin::LANG)
            && crate::engine::blocks::takes_attr(self.schema, &block, builtin::LANG, &lang)
        {
            block.attrs.insert(builtin::LANG.to_owned(), lang);
        }
        let dir = self.element_dir.or_else(|| self.inherited_dir());
        if let Some(dir) = dir.filter(|d| *d != TextDirection::Auto)
            && !block.attrs.contains_key(builtin::DIR)
            && crate::engine::blocks::takes_direction(self.schema, &block)
        {
            block.attrs.insert(builtin::DIR.to_owned(), dir.into());
        }
        if let Some(stops) = self.element_tabs.as_ref() {
            let stops = AttrValue::from(stops);
            if !block.attrs.contains_key(builtin::TAB_STOPS)
                && crate::engine::blocks::takes_attr(
                    self.schema,
                    &block,
                    builtin::TAB_STOPS,
                    &stops,
                )
            {
                block.attrs.insert(builtin::TAB_STOPS.to_owned(), stops);
            }
        }
        if let Some(hang) = self.element_hang.as_ref() {
            let hang = AttrValue::from(hang);
            if !block.attrs.contains_key(builtin::HANGING_INDENT)
                && crate::engine::blocks::takes_attr(
                    self.schema,
                    &block,
                    builtin::HANGING_INDENT,
                    &hang,
                )
            {
                block.attrs.insert(builtin::HANGING_INDENT.to_owned(), hang);
            }
        }
        let align = self.element_align.or_else(|| self.inherited_align());
        if let Some(align) = align.filter(|a| a.alignment != Alignment::Start)
            && !block.attrs.contains_key(builtin::ALIGN)
            && crate::engine::blocks::takes_alignment(self.schema, &block)
        {
            block
                .attrs
                .insert(builtin::ALIGN.to_owned(), align.alignment.into());
        }
        block
    }

    fn open_block(&mut self, block: Block, explicit: bool) -> OpenBlock {
        let starts_cell = self.cell.as_ref().is_some_and(|(_, first)| *first);
        let explicit_align = block.attrs.contains_key(builtin::ALIGN);
        let block = self.aligned(block);
        let physical = self
            .element_align
            .or_else(|| self.inherited_align())
            .filter(|a| a.physical && !explicit_align)
            .map(|a| a.alignment);
        let mut open = OpenBlock::new(self.in_cell(block), explicit);
        open.starts_cell = starts_cell;
        open.physical = physical;
        open
    }

    fn open_implicit_block(&mut self) {
        self.close_stray_list();
        let block = self.context_block();
        self.open = Some(self.open_block(block, false));
    }

    fn in_cell(&mut self, mut block: Block) -> Block {
        let Some((cell, first)) = self.cell.as_mut() else {
            return block;
        };
        for key in crate::model::tables::REQUIRED_CELL_ATTRS {
            if let Some(value) = cell.attr(key) {
                block.attrs.insert(key.to_owned(), value.clone());
            }
        }
        if *first {
            *first = false;
            for key in [
                crate::model::ROWSPAN_ATTR,
                crate::model::COLSPAN_ATTR,
                crate::model::HEADER_ATTR,
                crate::model::tables::WIDTH_ATTR,
            ] {
                if let Some(value) = cell.attr(key) {
                    block.attrs.insert(key.to_owned(), value.clone());
                }
            }
        }
        block
    }

    fn finish_block(&mut self, reason: Finish) {
        self.suppress = 0;
        if self.open.as_ref().is_some_and(|b| b.pending_breaks > 1) {
            if let Some(block) = self.open.as_mut() {
                block.pending_breaks -= 1;
            }
            self.flush_breaks(true);
        }
        let Some(mut block) = self.open.take() else {
            return;
        };
        block.settle_direction(self.schema);
        let mut runs = block.runs;
        trim_trailing(&mut runs, &TRAILING_SPACE);
        if crate::engine::blocks::is_code_like(self.schema, &block.block) {
            trim_trailing(&mut runs, &TRAILING_SPACE_AND_NEWLINES);
        }
        if runs.is_empty() && !(reason == Finish::End && block.explicit) {
            if block.starts_cell
                && let Some((_, first)) = self.cell.as_mut()
            {
                *first = true;
            }
            return;
        }
        self.blocks.push(FragmentBlock {
            block: block.block,
            runs,
        });
    }

    fn open_element(&mut self, tag: &str, attrs: &[(String, String)], self_closing: bool) {
        if let Some(depth) = self.drawn.as_mut() {
            if tag == "span" && !self_closing {
                *depth += 1;
            }
            return;
        }
        if tag == "span" && !self_closing && attr(attrs, DRAWN_ATTR).is_some() {
            self.drawn = Some(0);
            return;
        }
        if let Some(atom) = self.atom.as_mut() {
            if atom.tag == tag && !self_closing && !VOID_TAGS.contains(&tag) {
                atom.nested += 1;
            }
            return;
        }
        if let Some(block) = self.open.as_mut() {
            block.strip_newline = false;
        }
        if tag != "br" {
            self.flush_breaks(true);
        }
        match tag {
            "br" => {
                self.hard_break();
                return;
            }
            "hr" => {
                let name = attr(attrs, "data-block-type")
                    .filter(|n| !n.is_empty())
                    .unwrap_or(builtin::HORIZONTAL_RULE);
                let mut block = Block::new(name);
                self.apply_block_data(&mut block, attrs);
                if !self.push_block_atom(block) {
                    self.finish_block(Finish::Child);
                }
                return;
            }
            "img" => {
                let src = attr(attrs, "src").unwrap_or("");
                if self.in_inline_content() {
                    if is_decorative_image(attrs) {
                        return;
                    }
                    if !src.is_empty() && self.schema.atomic_mark(builtin::IMAGE).is_some() {
                        let mut meta = Payload::new().with("src", src);
                        if let Some(alt) = attr(attrs, "alt").filter(|a| !a.is_empty()) {
                            meta.insert(TEXT_KEY, alt);
                        }
                        for key in ["width", "height"] {
                            if let Some(n) = attr(attrs, key).and_then(|v| v.parse::<i64>().ok()) {
                                meta.insert(key, n);
                            }
                        }
                        self.push_inline_atom(FragmentAtom::new(builtin::IMAGE, meta));
                        return;
                    }
                }
                let mut block = Block::new(builtin::IMAGE).with_attr("src", src);
                if let Some(alt) = attr(attrs, "alt") {
                    block = block.with_attr("alt", alt);
                }
                for key in ["width", "height"] {
                    if let Some(n) = attr(attrs, key).and_then(|v| v.parse::<i64>().ok()) {
                        block = block.with_attr(key, n);
                    }
                }
                self.apply_block_data(&mut block, attrs);
                if !src.is_empty() {
                    self.push_block_atom(block);
                }
                return;
            }
            _ => {}
        }
        let annotation = self.annotation_element(tag, attrs).map(|annotation| {
            let id = annotation.id.clone();
            if !self.annotations.iter().any(|a| a.id == id) {
                self.annotations.push(annotation);
            }
            id
        });
        if annotation.is_none()
            && let Some(atom) = self.atom_element(tag, attrs)
        {
            self.atom = Some(atom);
            if self_closing || VOID_TAGS.contains(&tag) {
                self.close_atom();
            }
            return;
        }
        if VOID_TAGS.contains(&tag) {
            return;
        }
        if self.stack.len() >= MAX_DEPTH {
            return;
        }
        let style = attr(attrs, "style").unwrap_or("");
        let parent_is_pre = self.stack.last().is_some_and(|frame| frame.tag == "pre");
        let mut effects = tag_effects(tag, attrs, parent_is_pre, self.schema);
        let mut from_style = Vec::new();
        style_effects(style, &mut from_style);
        if tag == "pre" || self.pre_depth > 0 {
            from_style.retain(
                |effect| !matches!(effect, Effect::Set(mark) if mark.name == builtin::CODE),
            );
        }
        effects.append(&mut from_style);
        let inherited = self.inherited_align();
        let align = element_alignment(tag, attrs, style).or(inherited);
        self.element_align = align;
        let inherited_lang = self.inherited_lang().map(str::to_owned);
        let lang = element_language(attrs).or_else(|| inherited_lang.clone());
        self.element_lang = lang.clone();
        let inherited_dir = self.inherited_dir();
        let dir = element_direction(attrs, style).or(inherited_dir);
        self.element_dir = dir;
        self.element_tabs = self.styled(attrs, style, "tab-stops").and_then(tab_stops);
        self.element_hang = self.element_hanging_indent(attrs, style);
        let kind = self.begin_structure(tag, attrs, style);
        self.element_tabs = None;
        self.element_hang = None;
        let tabs = tab_text(attrs, style);
        if let TabText::Counted = tabs {
            self.push_tabs(tab_count(style));
        }
        let (align, lang, dir) = if kind == FrameKind::Inline {
            (inherited, inherited_lang, inherited_dir)
        } else {
            (align, lang, dir)
        };
        let inline = self.inline_element(tag, attrs).and_then(|(token, cut)| {
            if cut != Some("start") {
                self.push_token(token.clone(), TokenRole::Open);
            }
            (cut != Some("end")).then_some(token)
        });
        self.element_align = None;
        self.element_lang = None;
        self.element_dir = None;
        let list = match kind {
            FrameKind::List(_) => ListFrame {
                start: number_attr(attrs, "start"),
                marker: list_marker(attrs, style),
            },
            _ => ListFrame::default(),
        };
        self.stack.push(Frame {
            tag: tag.to_owned(),
            align,
            lang,
            dir,
            kind,
            tabs,
            effects,
            annotation,
            inline,
            saw_item: false,
            kept_before: self.blocks.len(),
            item_closed: false,
            list,
        });
        if self_closing {
            self.pop_frame();
        }
    }

    fn close_stray_list(&mut self) {
        let Some(index) = self
            .stack
            .iter()
            .rposition(|f| !matches!(f.kind, FrameKind::Inline))
        else {
            return;
        };
        let FrameKind::List(item) = self.stack[index].kind.clone() else {
            return;
        };
        let saw_item = self.stack[index].saw_item;
        while self.stack.len() > index {
            self.pop_frame();
        }
        if saw_item {
            return;
        }
        self.finish_block(Finish::Child);
        let (names, _) = self.chain();
        let block = self.in_cell(Block::new(item).with_parents(names));
        self.blocks.push(FragmentBlock {
            block,
            runs: Vec::new(),
        });
    }

    fn opens_a_block(tag: &str, attrs: &[(String, String)]) -> bool {
        matches!(
            tag,
            "table"
                | "thead"
                | "tbody"
                | "tfoot"
                | "caption"
                | "tr"
                | "td"
                | "th"
                | "p"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "blockquote"
                | "pre"
        ) || DIV_LIKE_TAGS.contains(&tag)
            || attr(attrs, "data-block-parent").is_some_and(|name| !name.is_empty())
    }

    fn begin_structure(&mut self, tag: &str, attrs: &[(String, String)], style: &str) -> FrameKind {
        if !matches!(tag, "li" | "ul" | "ol" | "menu" | "dir") && Self::opens_a_block(tag, attrs) {
            self.close_stray_list();
        }
        match tag {
            "table" => {
                if self.cell.is_some() || self.schema.blocks().all(|spec| !spec.table) {
                    self.finish_block(Finish::Child);
                    return FrameKind::Section;
                }
                self.keep_empty_item();
                self.finish_block(Finish::Child);
                self.tables.push(TableParse::new(self.blocks.len()));
                return FrameKind::Table(self.tables.len() - 1);
            }
            "thead" | "tbody" | "tfoot" | "caption" | "colgroup" | "col" => {
                self.finish_block(Finish::Child);
                return FrameKind::Section;
            }
            "tr" => {
                self.finish_block(Finish::Child);
                if let Some(index) = self.open_table() {
                    self.tables[index].open_row();
                }
                return FrameKind::Section;
            }
            "td" | "th" => {
                self.finish_block(Finish::Child);
                self.cell = self.open_cell(tag == "th", attrs).map(|c| (c, true));
                return FrameKind::Cell;
            }
            _ => {}
        }
        match tag {
            "p" => {
                match word_list_level(attrs, style) {
                    Some(depth) => {
                        let (mut names, _) = self.chain();
                        names.extend(
                            std::iter::repeat_n(builtin::BULLET_ITEM, depth as usize)
                                .map(str::to_owned),
                        );
                        let item = Block::new(builtin::BULLET_ITEM).with_parents(names);
                        self.start_block(item, true);
                        if let Some(block) = self.open.as_mut() {
                            block.mso_list = Some(word_list_id(style));
                        }
                    }
                    None => {
                        let mut block = self.context_block();
                        self.apply_block_data(&mut block, attrs);
                        self.start_block(block, true);
                    }
                }
                FrameKind::Block
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = tag.as_bytes().get(1).map_or(1, |b| b - b'0');
                let (names, _) = self.chain();
                let mut block = Block::new(builtin::HEADING)
                    .with_parents(names)
                    .with_attr("level", level);
                self.apply_block_data(&mut block, attrs);
                self.start_block(block, true);
                FrameKind::Block
            }
            "blockquote" => {
                let inside = self.container_child(builtin::BLOCKQUOTE);
                self.start_block(inside, true);
                FrameKind::Container(builtin::BLOCKQUOTE.to_owned())
            }
            "pre" => {
                let (names, _) = self.chain();
                let mut block = Block::new(builtin::CODE_BLOCK).with_parents(names);
                self.apply_block_data(&mut block, attrs);
                self.start_block(block, true);
                if let Some(block) = self.open.as_mut() {
                    block.strip_newline = true;
                }
                self.pre_depth += 1;
                FrameKind::Block
            }
            "li" => {
                let mut list = ListFrame::default();
                if let Some(frame) = self
                    .stack
                    .iter_mut()
                    .rev()
                    .find(|f| !matches!(f.kind, FrameKind::Inline))
                    && matches!(frame.kind, FrameKind::List(_))
                {
                    list = ListFrame {
                        start: frame.list.start.filter(|_| !frame.saw_item),
                        marker: frame.list.marker,
                    };
                    frame.saw_item = true;
                }
                let mut item = self.item_block();
                self.apply_block_data(&mut item, attrs);
                let own = ListFrame {
                    start: number_attr(attrs, "value"),
                    marker: list_marker(attrs, style),
                };
                self.apply_list_attrs(
                    &mut item,
                    own.start.or(list.start),
                    own.marker.or(list.marker),
                );
                self.start_block(item, true);
                FrameKind::Block
            }
            "ul" | "menu" | "dir" => {
                self.finish_block(Finish::Child);
                FrameKind::List(item_type(attrs, builtin::BULLET_ITEM))
            }
            "ol" => {
                self.finish_block(Finish::Child);
                FrameKind::List(item_type(attrs, builtin::ORDERED_ITEM))
            }
            "code" if self.stack.last().is_some_and(|frame| frame.tag == "pre") => {
                if let Some(block) = self.open.as_mut()
                    && let Some(language) = attr(attrs, "class")
                        .and_then(|class| {
                            class
                                .split_ascii_whitespace()
                                .find_map(|name| name.strip_prefix("language-"))
                        })
                        .filter(|language| !language.is_empty())
                    && block.block.type_name.as_str() == builtin::CODE_BLOCK
                {
                    block
                        .block
                        .attrs
                        .insert("language".to_owned(), AttrValue::Str(language.to_owned()));
                }
                FrameKind::Inline
            }
            _ if attr(attrs, "data-block-parent").is_some_and(|name| !name.is_empty()) => {
                let name = self.container_entry(attrs);
                let inside = self.container_child(&name);
                self.start_block(inside, false);
                FrameKind::Container(name)
            }
            _ if DIV_LIKE_TAGS.contains(&tag) => {
                let block = self.context_block();
                self.start_block(block, false);
                FrameKind::Block
            }
            _ => FrameKind::Inline,
        }
    }

    fn close_element(&mut self, tag: &str) {
        if VOID_TAGS.contains(&tag) {
            return;
        }
        if let Some(depth) = self.drawn {
            if tag == "span" {
                self.drawn = depth.checked_sub(1);
            }
            return;
        }
        if let Some(atom) = self.atom.as_mut() {
            if atom.tag == tag {
                if atom.nested > 0 {
                    atom.nested -= 1;
                    return;
                }
                self.close_atom();
                return;
            }
            if !self.stack.iter().any(|frame| frame.tag == tag) {
                return;
            }
            self.close_atom();
        }
        let Some(index) = self.stack.iter().rposition(|frame| frame.tag == tag) else {
            return;
        };
        while self.stack.len() > index {
            self.pop_frame();
        }
    }

    fn pop_frame(&mut self) {
        let cell_chain = self
            .stack
            .last()
            .is_some_and(|frame| frame.kind == FrameKind::Cell)
            .then(|| self.chain().0);
        let Some(frame) = self.stack.pop() else {
            return;
        };
        if frame.tag == "pre" {
            self.pre_depth = self.pre_depth.saturating_sub(1);
        }
        if frame.kind == FrameKind::Inline {
            self.flush_breaks(false);
        }
        if let Some(token) = frame.inline {
            self.push_token(token, TokenRole::Close);
        }
        if frame.kind != FrameKind::Inline {
            self.finish_block(Finish::End);
        }
        if frame.kind == FrameKind::Cell
            && let Some((cell, first)) = self.cell.take()
            && first
        {
            let block = Block::new(self.schema.default_block_name())
                .with_parents(cell_chain.unwrap_or_default());
            self.cell = Some((cell, true));
            let block = self.in_cell(block);
            self.cell = None;
            self.blocks.push(FragmentBlock {
                block,
                runs: Vec::new(),
            });
        }
        if let FrameKind::Table(index) = frame.kind {
            self.close_table(index);
        }
    }

    fn close_table(&mut self, index: usize) {
        let table = &self.tables[index];
        let height = table.rows.len();
        let mut rows: Vec<usize> = table.cells.iter().map(|cell| cell.0).collect();
        rows.dedup();
        let cols: Vec<usize> = table.cols.keys().copied().collect();
        let within = |starts: &[usize], from: usize, to: usize| -> usize {
            starts.partition_point(|&s| s < to) - starts.partition_point(|&s| s < from)
        };
        let spans: BTreeMap<(&str, &str), (usize, usize)> = table
            .cells
            .iter()
            .map(|&(row, col, rowspan, colspan)| {
                let bottom = (row + rowspan).min(height);
                (
                    (table.rows[row].as_str(), table.cols[&col].as_str()),
                    (
                        within(&rows, row, bottom),
                        within(&cols, col, col + colspan),
                    ),
                )
            })
            .collect();
        let id = table.id.clone();
        let mut strays: Vec<FragmentBlock> = Vec::new();
        let mut cells: Vec<FragmentBlock> = Vec::new();
        for mut block in self.blocks.split_off(table.start) {
            if block.block.cell_table() != Some(id.as_str()) {
                strays.push(block);
                continue;
            }
            let key = (
                block.block.cell_row().unwrap_or_default(),
                block.block.cell_col().unwrap_or_default(),
            );
            if let Some(&(rowspan, colspan)) = spans.get(&key)
                && (block.block.attr(crate::model::ROWSPAN_ATTR).is_some()
                    || block.block.attr(crate::model::COLSPAN_ATTR).is_some())
            {
                let attrs = &mut block.block.attrs;
                for (key, span) in [
                    (crate::model::ROWSPAN_ATTR, rowspan),
                    (crate::model::COLSPAN_ATTR, colspan),
                ] {
                    if span > 1 {
                        attrs.insert(key.to_owned(), AttrValue::Int(span as i64));
                    } else {
                        attrs.remove(key);
                    }
                }
            }
            cells.push(block);
        }
        self.blocks.append(&mut strays);
        self.blocks.append(&mut cells);
    }

    fn open_table(&self) -> Option<usize> {
        self.stack.iter().rev().find_map(|frame| match frame.kind {
            FrameKind::Table(index) => Some(index),
            _ => None,
        })
    }

    fn open_cell(&mut self, header: bool, attrs: &[(String, String)]) -> Option<Block> {
        let index = self.open_table()?;
        let colspan = number_attr(attrs, "colspan")
            .unwrap_or(1)
            .clamp(1, 1000)
            .unsigned_abs() as usize;
        let rowspan = number_attr(attrs, "rowspan")
            .unwrap_or(1)
            .clamp(1, 1000)
            .unsigned_abs() as usize;
        let table = &mut self.tables[index];
        if table.rows.is_empty() {
            table.open_row();
        }
        let row = table.rows.len() - 1;
        let (col, colspan) = table.place(colspan, rowspan);
        let width = match attr(attrs, "colwidth") {
            Some(value) => value
                .split(',')
                .next()
                .and_then(|w| w.trim().parse::<i64>().ok()),
            None => number_attr(attrs, "data-colwidth"),
        }
        .filter(|w| *w > 0)
        .map(|w| w.min(crate::model::tables::MAX_COLUMN_WIDTH));
        let mut cell = Block::new(self.schema.default_block_name())
            .with_attr(crate::model::TABLE_ATTR, table.id.clone())
            .with_attr(crate::model::ROW_ATTR, table.rows[row].clone())
            .with_attr(crate::model::COL_ATTR, table.cols[&col].clone());
        if rowspan > 1 {
            cell = cell.with_attr(crate::model::ROWSPAN_ATTR, rowspan as i64);
        }
        if colspan > 1 {
            cell = cell.with_attr(crate::model::COLSPAN_ATTR, colspan as i64);
        }
        if header {
            cell = cell.with_attr(crate::model::HEADER_ATTR, true);
        }
        if let Some(width) = width {
            cell = cell.with_attr(crate::model::tables::WIDTH_ATTR, width);
        }
        Some(cell)
    }

    fn push_block_atom(&mut self, block: Block) -> bool {
        if !is_block_atom(self.schema, &block) {
            return false;
        }
        self.keep_empty_item();
        let (names, _) = self.chain();
        self.finish_block(Finish::Child);
        let block = self.in_cell(block.with_parents(names));
        self.blocks.push(FragmentBlock {
            block,
            runs: Vec::new(),
        });
        true
    }

    fn annotation_element(
        &self,
        tag: &str,
        attrs: &[(String, String)],
    ) -> Option<FragmentAnnotation> {
        if tag == "span"
            && let Some(kind) = attr(attrs, "data-annotation")
            && self.schema.annotation_mark(kind).is_some()
        {
            return Some(FragmentAnnotation {
                kind: kind.to_owned(),
                id: attr(attrs, "data-annotation-id")
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("wrap-{}", self.annotations.len())),
                payload: read_payload(attrs, "data-annotation-type-"),
            });
        }
        self.codecs
            .claiming(tag, attrs)
            .filter_map(|codec| codec.parse_wrap(tag, attrs))
            .find(|annotation| self.schema.annotation_mark(&annotation.kind).is_some())
    }

    fn atom_element(&self, tag: &str, attrs: &[(String, String)]) -> Option<PendingAtom> {
        let native = tag == "span"
            && attr(attrs, "data-atom").is_some_and(|family| {
                !family.is_empty() && self.schema.atomic_mark(family).is_some()
            });
        if !native
            && !self.codecs.claiming(tag, attrs).any(|codec| {
                codec
                    .parse_html(tag, attrs, "")
                    .is_some_and(|atom| self.schema.atomic_mark(&atom.family).is_some())
            })
        {
            return None;
        }
        Some(PendingAtom {
            tag: tag.to_owned(),
            attrs: attrs.to_vec(),
            text: String::new(),
            formatting: self.active_marks(),
            native,
            nested: 0,
        })
    }

    fn close_atom(&mut self) {
        let Some(pending) = self.atom.take() else {
            return;
        };
        let text = pending.text.trim().to_owned();
        let atom = self
            .codecs
            .claiming(&pending.tag, &pending.attrs)
            .filter_map(|codec| codec.parse_html(&pending.tag, &pending.attrs, &text))
            .find(|atom| self.schema.atomic_mark(&atom.family).is_some())
            .or_else(|| {
                pending
                    .native
                    .then(|| native_atom(&pending.attrs, &text))
                    .flatten()
            });
        match atom {
            Some(atom) => {
                let formatting = pending.formatting;
                self.push_inline_atom_with(atom, formatting);
            }
            None if !text.is_empty() => self.decoded_text(&text),
            None => {}
        }
    }

    fn in_inline_content(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(OpenBlock::is_inline_container)
    }

    fn inline_element(
        &self,
        tag: &str,
        attrs: &[(String, String)],
    ) -> Option<(FragmentToken, Option<&'static str>)> {
        if tag != "span" {
            return None;
        }
        let family = attr(attrs, "data-inline")?;
        let spec = self.schema.inline(family)?;
        let id = attr(attrs, "data-inline-id")
            .filter(|id| !id.is_empty() && !id.contains(':'))
            .map_or_else(
                || crate::model::InstanceId::new(family).instance().to_owned(),
                str::to_owned,
            );
        let mut values = BTreeMap::new();
        for (key, value) in attrs {
            let Some(key) = key.strip_prefix("data-attr-") else {
                continue;
            };
            let Some(attr) = spec.attr_spec(key) else {
                continue;
            };
            let value = match &attr.kind {
                AttrKind::Int { .. } => value.parse::<i64>().map(AttrValue::Int).ok(),
                AttrKind::Bool => value.parse::<bool>().map(AttrValue::Bool).ok(),
                _ => Some(AttrValue::Str(value.clone())),
            };
            if let Some(value) = value.filter(|v| attr.check(v).is_ok()) {
                values.insert(key.to_owned(), value);
            }
        }
        let cut = match attr(attrs, "data-inline-cut") {
            Some("start") => Some("start"),
            Some("end") => Some("end"),
            _ => None,
        };
        let token = FragmentToken {
            family: family.to_owned(),
            id,
            role: TokenRole::Open,
            attrs: values,
        };
        Some((token, cut))
    }

    fn push_token(&mut self, mut token: FragmentToken, role: TokenRole) {
        if self.open.is_none() {
            self.open_implicit_block();
        }
        token.role = role;
        let formatting = self.active_marks();
        let annotations = self.active_annotations();
        if let Some(block) = self.open.as_mut() {
            block.pending_breaks = 0;
            block
                .runs
                .push(FragmentRun::token(token, formatting).annotated(annotations));
        }
    }

    fn push_inline_atom(&mut self, atom: FragmentAtom) {
        let formatting = self.active_marks();
        self.push_inline_atom_with(atom, formatting);
    }

    fn push_inline_atom_with(&mut self, atom: FragmentAtom, formatting: BTreeSet<Mark>) {
        if self.open.is_none() {
            self.open_implicit_block();
        }
        let annotations = self.active_annotations();
        if let Some(block) = self.open.as_mut() {
            block.last_space = false;
            block.pending_breaks = 0;
            block
                .runs
                .push(FragmentRun::atom(atom, formatting).annotated(annotations));
        }
    }

    fn apply_marker(&mut self) {
        let glyph = std::mem::take(&mut self.marker);
        let Some((list, mut item)) = self
            .open
            .as_ref()
            .and_then(|block| Some((block.mso_list.clone()?, block.block.clone())))
        else {
            return;
        };
        let ordered = is_ordered_marker(&glyph);
        if ordered {
            item.type_name = builtin::ORDERED_ITEM.to_owned();
        }
        let depth = self.schema.list_depth(&item);
        self.word_lists
            .retain(|(id, level), _| *id != list || *level <= depth);
        if ordered {
            self.number_word_item(&mut item, &glyph, (list, depth));
        } else {
            self.apply_list_attrs(&mut item, None, Some(word_bullet(&glyph)));
        }
        if let Some(block) = self.open.as_mut() {
            block.block = item;
        }
    }

    fn number_word_item(&mut self, item: &mut Block, glyph: &str, key: (String, usize)) {
        use crate::model::ListNumbering;
        let depth = key.1;
        let seen = self.word_lists.get(&key).copied();
        let Some((marker, number)) = word_number(glyph, seen) else {
            return;
        };
        for block in &self.blocks[self.counted.blocks..] {
            self.counted.take(self.schema, &block.block);
        }
        self.counted.blocks = self.blocks.len();
        let continues =
            seen.is_some() && self.counted.would_count(depth, ListNumbering::Continue) == number;
        if self.counted.would_count(depth, ListNumbering::Counted) != number {
            if continues {
                item.attrs
                    .insert(builtin::CONTINUE.to_owned(), AttrValue::Bool(true));
            } else {
                self.apply_list_attrs(item, Some(i64::from(number)), None);
            }
        }
        self.apply_list_attrs(item, None, Some(marker));
        self.word_lists.insert(key, marker);
    }

    fn apply_list_attrs(&self, item: &mut Block, start: Option<i64>, marker: Option<ListMarker>) {
        let Some(spec) = self.schema.block(&item.type_name) else {
            return;
        };
        let continued = item.attrs.contains_key(builtin::CONTINUE);
        let depth = self.schema.list_depth(item);
        let marker = marker.filter(|marker| {
            spec.list
                .is_none_or(|style| *marker != ListMarker::shown(style, depth, &Block::new("")))
        });
        let mut take = |key: &str, value: AttrValue| {
            if spec
                .attr_spec(key)
                .is_some_and(|attr| attr.check(&value).is_ok())
            {
                item.attrs.insert(key.to_owned(), value);
            }
        };
        if let Some(marker) = marker {
            take(builtin::MARKER, marker.into());
        }
        if let Some(start) = start.filter(|_| !continued) {
            take(builtin::START, AttrValue::Int(start));
        }
    }

    fn apply_block_data(&self, block: &mut Block, attrs: &[(String, String)]) {
        if let Some(name) = attr(attrs, "data-block-type").filter(|name| !name.is_empty()) {
            block.type_name = name.to_owned();
        }
        let spec = self.schema.block(&block.type_name);
        for (key, value) in attrs {
            let Some(key) = key.strip_prefix("data-attr-") else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            let kind = spec
                .and_then(|spec| spec.attr_spec(key))
                .map(|attr| &attr.kind);
            let value = match kind {
                Some(AttrKind::Int { .. }) => value
                    .parse::<i64>()
                    .map(AttrValue::Int)
                    .unwrap_or_else(|_| AttrValue::Str(value.clone())),
                Some(AttrKind::Bool) => value
                    .parse::<bool>()
                    .map(AttrValue::Bool)
                    .unwrap_or_else(|_| AttrValue::Str(value.clone())),
                _ => AttrValue::Str(value.clone()),
            };
            block.attrs.insert(key.to_owned(), value);
        }
    }
}

fn is_decorative_image(attrs: &[(String, String)]) -> bool {
    if attr(attrs, "role") == Some("presentation") {
        return true;
    }
    let size = |key: &str| attr(attrs, key).and_then(|v| v.parse::<i64>().ok());
    matches!((size("width"), size("height")), (Some(w), Some(h)) if w <= 2 && h <= 2)
}

fn native_atom(attrs: &[(String, String)], text: &str) -> Option<FragmentAtom> {
    let family = attr(attrs, "data-atom").filter(|f| !f.is_empty())?;
    let mut meta = read_payload(attrs, "data-atom-type-");
    let fallback_only = attr(attrs, "data-atom-fallback").is_some();
    if meta.text().is_none() && !text.is_empty() && !fallback_only {
        meta.insert(TEXT_KEY, text);
    }
    Some(FragmentAtom {
        family: family.to_owned(),
        id: attr(attrs, "data-atom-id")
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        meta,
    })
}

fn read_payload(attrs: &[(String, String)], kind_prefix: &str) -> Payload {
    let mut payload = Payload::new();
    for (key, value) in attrs {
        let Some(key) = key.strip_prefix("data-attr-") else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        let kind = attr(attrs, &format!("{kind_prefix}{key}"));
        payload.insert(key, read_value(value, kind));
    }
    payload
}

fn read_value(value: &str, kind: Option<&str>) -> ObjectValue {
    match kind {
        Some("str") => ObjectValue::Scalar(AttrValue::Str(value.to_owned())),
        Some("int") => match value.parse::<i64>() {
            Ok(n) => ObjectValue::Scalar(AttrValue::Int(n)),
            Err(_) => ObjectValue::Scalar(AttrValue::Str(value.to_owned())),
        },
        Some("bool") => ObjectValue::Scalar(AttrValue::Bool(value == "true")),
        _ => guess_value(value),
    }
}

fn guess_value(value: &str) -> ObjectValue {
    ObjectValue::Scalar(AttrValue::guess(value))
}

fn item_type(attrs: &[(String, String)], implied: &str) -> String {
    attr(attrs, "data-item-type")
        .filter(|name| !name.is_empty())
        .unwrap_or(implied)
        .to_owned()
}

fn push_run(
    runs: &mut Vec<FragmentRun>,
    text: String,
    formatting: BTreeSet<Mark>,
    annotations: BTreeSet<String>,
) {
    if text.is_empty() {
        return;
    }
    match runs.last_mut() {
        Some(run)
            if run.atom.is_none()
                && run.token.is_none()
                && run.formatting == formatting
                && run.annotations == annotations =>
        {
            run.text.push_str(&text)
        }
        _ => runs.push(FragmentRun::new(text, formatting).annotated(annotations)),
    }
}

const TRAILING_SPACE: [char; 3] = [' ', '\t', '\r'];

const TRAILING_SPACE_AND_NEWLINES: [char; 4] = ['\n', ' ', '\t', '\r'];

fn trim_trailing(runs: &mut Vec<FragmentRun>, chars: &[char]) {
    while let Some(run) = runs.last_mut() {
        while run.text.ends_with(chars) {
            run.text.pop();
        }
        if run.text.is_empty() {
            runs.pop();
        } else {
            break;
        }
    }
}

fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\r' | '\n' | '\u{c}')
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn tag_effects(
    tag: &str,
    attrs: &[(String, String)],
    parent_is_pre: bool,
    schema: &Schema,
) -> Vec<Effect> {
    match tag {
        "b" | "strong" => vec![Effect::Set(Mark::flag(builtin::BOLD))],
        "i" | "em" => vec![Effect::Set(Mark::flag(builtin::ITALIC))],
        "u" | "ins" => vec![Effect::Set(Mark::flag(builtin::UNDERLINE))],
        "s" | "strike" | "del" => vec![Effect::Set(Mark::flag(builtin::STRIKETHROUGH))],
        "sup" => vec![Effect::Set(Mark::flag(builtin::SUPERSCRIPT))],
        "sub" => vec![Effect::Set(Mark::flag(builtin::SUBSCRIPT))],
        "code" | "tt" | "kbd" | "samp" if !parent_is_pre => {
            vec![Effect::Set(Mark::flag(builtin::CODE))]
        }
        "a" => match attr(attrs, "href").map(str::trim).filter(|h| !h.is_empty()) {
            Some(href) if is_allowed_uri(href, schema.link_protocols()) => {
                vec![Effect::Set(Mark::with_attr(builtin::LINK, "href", href))]
            }
            _ => Vec::new(),
        },
        "span" => match attr(attrs, "data-mark-key").filter(|key| !key.is_empty()) {
            Some(name) => {
                let mark = match attr(attrs, "data-mark-value") {
                    Some(value) => Mark::with_attr(
                        name,
                        attr(attrs, "data-mark-attr").unwrap_or(UNKNOWN_MARK_ATTR),
                        value,
                    ),
                    None => Mark::flag(name),
                };
                if is_allowed_mark(&mark, schema) {
                    vec![Effect::Set(mark)]
                } else {
                    Vec::new()
                }
            }
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn style_value<'a>(style: &'a str, name: &str) -> Option<&'a str> {
    style.split(';').rev().find_map(|declaration| {
        let (key, value) = declaration.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().trim_end_matches("!important").trim())
    })
}

const MOST_TABS: usize = 64;

fn tab_count(style: &str) -> usize {
    style_value(style, "mso-tab-count")
        .and_then(|n| n.parse::<usize>().ok())
        .map_or(1, |n| n.min(MOST_TABS))
}

fn tab_text(attrs: &[(String, String)], style: &str) -> TabText {
    if style_value(style, "mso-tab-count").is_some() {
        return TabText::Counted;
    }
    let apple = attr(attrs, "class").is_some_and(|class| {
        class
            .split_whitespace()
            .any(|c| c.eq_ignore_ascii_case("apple-tab-span"))
    });
    let pre = style_value(style, "white-space").is_some_and(|value| {
        ["pre", "pre-wrap", "break-spaces"]
            .iter()
            .any(|kept| value.eq_ignore_ascii_case(kept))
    });
    if apple || pre {
        TabText::Kept
    } else {
        TabText::Collapsed
    }
}

fn css_pixels(length: &str) -> Option<f32> {
    let length = length.trim().to_ascii_lowercase();
    let split = length
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(length.len());
    let (number, unit) = length.split_at(split);
    let number: f32 = number.parse().ok()?;
    let per = match unit {
        "in" => 96.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "px" | "" => 1.0,
        _ => return None,
    };
    Some(number * per)
}

const CLASSED_BLOCK_TAGS: [&str; 10] = ["", "p", "li", "div", "h1", "h2", "h3", "h4", "h5", "h6"];

const CLASS_PROPERTIES: [&str; 2] = ["text-indent", "tab-stops"];

fn read_class_styles(sheet: &str, styles: &mut BTreeMap<String, String>) {
    let mut sheet = sheet.replace("<!--", " ").replace("-->", " ");
    while let Some(open) = sheet.find("/*") {
        let close = sheet[open + 2..]
            .find("*/")
            .map_or(sheet.len(), |at| open + 2 + at + 2);
        sheet.replace_range(open..close, " ");
    }
    for rule in sheet.split('}') {
        let Some((selectors, body)) = rule.split_once('{') else {
            continue;
        };
        let selectors = selectors.trim();
        if selectors.starts_with('@') {
            continue;
        }
        let kept: String = CLASS_PROPERTIES
            .iter()
            .filter_map(|name| Some(format!("{name}:{};", style_value(body, name)?)))
            .collect();
        if kept.is_empty() {
            continue;
        }
        for selector in selectors.split(',') {
            let Some(last) = selector.split_whitespace().last() else {
                continue;
            };
            let Some((tag, class)) = last.split_once('.') else {
                continue;
            };
            let tag = tag.to_ascii_lowercase();
            if CLASSED_BLOCK_TAGS.contains(&tag.as_str())
                && !class.is_empty()
                && class
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
            {
                styles
                    .entry(class.to_ascii_lowercase())
                    .or_default()
                    .push_str(&kept);
            }
        }
    }
}

fn tab_stops(value: &str) -> Option<TabStops> {
    let mut kind = Some(TabKind::Start);
    let mut stops = Vec::new();
    for word in value.split_whitespace() {
        match word.to_ascii_lowercase().as_str() {
            "left" | "start" => kind = Some(TabKind::Start),
            "center" => kind = Some(TabKind::Center),
            "right" | "end" => kind = Some(TabKind::End),
            "decimal" => kind = Some(TabKind::Decimal),
            "bar" | "list" => kind = None,
            other => {
                if let Some(position) = css_pixels(other) {
                    if let Some(kind) = kind {
                        stops.push(TabStop { position, kind });
                    }
                    kind = Some(TabKind::Start);
                }
            }
        }
    }
    let stops = TabStops::from(stops);
    (!stops.stops().is_empty()).then_some(stops)
}

fn element_language(attrs: &[(String, String)]) -> Option<String> {
    let tag = attr(attrs, "lang")
        .or_else(|| attr(attrs, "xml:lang"))?
        .trim();
    let valid = !tag.is_empty()
        && tag.len() <= 35
        && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    valid.then(|| tag.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Aligned {
    alignment: Alignment,
    physical: bool,
}

impl Aligned {
    fn logical(alignment: Alignment) -> Aligned {
        Aligned {
            alignment,
            physical: false,
        }
    }
}

fn element_direction(attrs: &[(String, String)], style: &str) -> Option<TextDirection> {
    let from_style = style.split(';').rev().find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        (name.trim().eq_ignore_ascii_case("direction"))
            .then(|| value.trim().trim_end_matches("!important").trim())
            .and_then(TextDirection::from_stored)
            .filter(|d| *d != TextDirection::Auto)
    });
    from_style.or_else(|| attr(attrs, "dir").and_then(TextDirection::from_stored))
}

fn element_alignment(tag: &str, attrs: &[(String, String)], style: &str) -> Option<Aligned> {
    if tag == "center" {
        return Some(Aligned::logical(Alignment::Center));
    }
    let mut align = None;
    let mut last_spread = false;
    let mut distribute = false;
    for declaration in style.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let value = value
            .trim()
            .trim_end_matches("!important")
            .trim()
            .to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "text-align" => align = css_alignment(&value).or(align),
            "text-align-last" => last_spread = value == "justify",
            "text-justify" => distribute = value.starts_with("distribute-all-lines"),
            _ => {}
        }
    }
    let legacy = || {
        (!matches!(tag, "table" | "img" | "hr" | "caption"))
            .then(|| attr(attrs, "align").and_then(css_alignment))
            .flatten()
    };
    let align = align.or_else(legacy)?;
    Some(match align.alignment {
        Alignment::Justify if last_spread || distribute => Aligned::logical(Alignment::JustifyAll),
        _ => align,
    })
}

fn css_alignment(value: &str) -> Option<Aligned> {
    let value = value.trim().to_ascii_lowercase();
    let physical = matches!(
        value.as_str(),
        "left" | "-webkit-left" | "right" | "-webkit-right"
    );
    let alignment = match value.as_str() {
        "left" | "start" | "-webkit-left" => Alignment::Start,
        "center" | "middle" | "-webkit-center" => Alignment::Center,
        "right" | "end" | "-webkit-right" => Alignment::End,
        "justify" => Alignment::Justify,
        "justify-all" | "distribute" => Alignment::JustifyAll,
        _ => return None,
    };
    Some(Aligned {
        alignment,
        physical,
    })
}

fn alignment_style(block: &Block) -> &'static str {
    match Alignment::of(block) {
        Alignment::Center => "text-align:center",
        Alignment::End if writes_rtl(block) => "text-align:left",
        Alignment::End => "text-align:right",
        Alignment::Justify => "text-align:justify",
        Alignment::JustifyAll => {
            "text-align:justify;text-align-last:justify;text-justify:distribute-all-lines"
        }
        _ => "",
    }
}

fn style_effects(style: &str, out: &mut Vec<Effect>) {
    if style.is_empty() {
        return;
    }
    for declaration in style.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        match name.as_str() {
            "font-weight" => match weight_is_bold(&value) {
                Some(true) => out.push(Effect::Set(Mark::flag(builtin::BOLD))),
                Some(false) => out.push(Effect::Clear(Simple::Bold)),
                None => {}
            },
            "font-style" => match value.as_str() {
                "italic" | "oblique" => out.push(Effect::Set(Mark::flag(builtin::ITALIC))),
                "normal" => out.push(Effect::Clear(Simple::Italic)),
                _ => {}
            },
            "text-decoration" | "text-decoration-line" => {
                if value.contains("none") {
                    out.push(Effect::Clear(Simple::Underline));
                    out.push(Effect::Clear(Simple::Strikethrough));
                }
                if value.contains("underline") {
                    out.push(Effect::Set(Mark::flag(builtin::UNDERLINE)));
                }
                if value.contains("line-through") {
                    out.push(Effect::Set(Mark::flag(builtin::STRIKETHROUGH)));
                }
            }
            "font-variant" | "font-variant-caps" => match value.as_str() {
                "small-caps" => out.push(Effect::Set(Mark::flag(builtin::SMALL_CAPS))),
                "normal" => out.push(Effect::Clear(Simple::SmallCaps)),
                _ => {}
            },
            "vertical-align" => match value.as_str() {
                "super" => out.push(Effect::Set(Mark::flag(builtin::SUPERSCRIPT))),
                "sub" => out.push(Effect::Set(Mark::flag(builtin::SUBSCRIPT))),
                "baseline" => {
                    out.push(Effect::Clear(Simple::Superscript));
                    out.push(Effect::Clear(Simple::Subscript));
                }
                _ => {}
            },
            "font-family"
                if MONOSPACE_FAMILIES
                    .iter()
                    .any(|family| value.contains(family)) =>
            {
                out.push(Effect::Set(Mark::flag(builtin::CODE)));
            }
            _ => {}
        }
    }
}

fn weight_is_bold(value: &str) -> Option<bool> {
    match value {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        _ => value.parse::<u32>().ok().map(|weight| weight >= 600),
    }
}

fn word_list_level(attrs: &[(String, String)], style: &str) -> Option<u8> {
    let style = style.to_ascii_lowercase();
    let class = attr(attrs, "class").unwrap_or("").to_ascii_lowercase();
    let listed = style.contains("mso-list:") || class.contains("msolistparagraph");
    if !listed {
        return None;
    }
    let level = style
        .find("level")
        .and_then(|at| style.get(at + 5..))
        .map(|rest| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|digits| digits.parse::<u32>().ok())
        .unwrap_or(1);
    Some(level.saturating_sub(1).min(255) as u8)
}

fn word_list_id(style: &str) -> String {
    let style = style.to_ascii_lowercase();
    style
        .find("lfo")
        .and_then(|at| style.get(at + 3..))
        .map(|rest| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .unwrap_or_default()
}

fn list_marker(attrs: &[(String, String)], style: &str) -> Option<ListMarker> {
    let from_style = style.split(';').find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        let name = name.trim().to_ascii_lowercase();
        if name != "list-style-type" && name != "list-style" {
            return None;
        }
        value
            .split_ascii_whitespace()
            .find_map(|word| css_list_marker(&word.to_ascii_lowercase()))
    });
    from_style.or_else(|| {
        attr(attrs, "type").and_then(|kind| match kind.trim() {
            "1" => Some(ListMarker::Decimal),
            "a" => Some(ListMarker::LowerAlpha),
            "A" => Some(ListMarker::UpperAlpha),
            "i" => Some(ListMarker::LowerRoman),
            "I" => Some(ListMarker::UpperRoman),
            other => css_list_marker(&other.to_ascii_lowercase()),
        })
    })
}

fn css_list_marker(name: &str) -> Option<ListMarker> {
    match name {
        "lower-latin" => Some(ListMarker::LowerAlpha),
        "upper-latin" => Some(ListMarker::UpperAlpha),
        other => ListMarker::from_stored(other),
    }
}

fn word_bullet(glyph: &str) -> ListMarker {
    match glyph.trim() {
        "o" | "\u{25E6}" | "\u{25CB}" => ListMarker::Circle,
        "\u{A7}" | "\u{25AA}" | "\u{25A0}" | "\u{F0A7}" => ListMarker::Square,
        _ => ListMarker::Disc,
    }
}

fn word_number(glyph: &str, seen: Option<ListMarker>) -> Option<(ListMarker, u32)> {
    let glyph = glyph.trim();
    let head = glyph
        .strip_suffix('.')
        .or_else(|| glyph.strip_suffix(')'))?
        .trim();
    let read = |marker: ListMarker| read_number(marker, head).map(|n| (marker, n));
    if let Some(found) = seen.and_then(read) {
        return Some(found);
    }
    if head.chars().all(|c| c.is_ascii_digit()) {
        return read(ListMarker::Decimal);
    }
    let lower = head.chars().all(|c| c.is_ascii_lowercase());
    let roman = head.len() > 1 || head.eq_ignore_ascii_case("i");
    let (roman_marker, alpha_marker) = if lower {
        (ListMarker::LowerRoman, ListMarker::LowerAlpha)
    } else {
        (ListMarker::UpperRoman, ListMarker::UpperAlpha)
    };
    roman
        .then(|| read(roman_marker))
        .flatten()
        .or_else(|| read(alpha_marker))
}

fn read_number(marker: ListMarker, head: &str) -> Option<u32> {
    match marker {
        ListMarker::Decimal => head.parse().ok(),
        ListMarker::LowerAlpha | ListMarker::UpperAlpha => {
            let first = if marker == ListMarker::LowerAlpha {
                b'a'
            } else {
                b'A'
            };
            head.bytes().try_fold(0u32, |value, byte| {
                let place = byte.checked_sub(first).filter(|p| *p < 26)?;
                value.checked_mul(26)?.checked_add(u32::from(place) + 1)
            })
        }
        ListMarker::LowerRoman | ListMarker::UpperRoman => {
            let number = (1..=3999).find(|n| {
                let text = ListMarker::UpperRoman.text(*n);
                text[..text.len() - 1].eq_ignore_ascii_case(head)
            })?;
            let cased = ListMarker::LowerRoman.text(number);
            let lower = head.chars().all(|c| c.is_ascii_lowercase());
            (lower == (marker == ListMarker::LowerRoman) || cased.len() == 1).then_some(number)
        }
        _ => None,
    }
}

fn is_ordered_marker(marker: &str) -> bool {
    let marker = marker.trim();
    let Some(head) = marker
        .strip_suffix('.')
        .or_else(|| marker.strip_suffix(')'))
    else {
        return false;
    };
    let head = head.trim();
    if head.is_empty() {
        return false;
    }
    head.chars().all(|ch| ch.is_ascii_digit())
        || (head.len() <= 3 && head.chars().all(|ch| ch.is_ascii_alphabetic()))
}
