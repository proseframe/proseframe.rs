# Proseframe docs: the style guide

This guide is for anyone writing or editing the pages under `crates/proseframe/docs/`, people and agents alike. It replaces the 28-rule style sheet of 2026-10-11. Those rules were too rigid and taught the wrong lessons. The pages followed them exactly and still read like an API listing. This guide has fewer rules and more examples, and the examples come from Dawson's own edits. When a rule and the examples disagree, follow the examples.

## Who the docs are for

The reader is a Rust developer who wants a rich-text editor in their app. They know Rust and probably their UI framework. They don't know how Proseframe is built, and they don't need to. Many of them will read the home page and a guide, then point a coding agent at the rest.

When they finish a page, the reader should:

1. **Feel they understand the idea.** They can explain what a document, a store or the view is to a colleague, because the page told them in a straightforward, friendly way.
2. **Feel they could use it.** They know which two or three calls to make, and they have code that works.

We are explaining the concepts and the APIs people need to work with the crate. We are not explaining the codebase to someone who will maintain it. That belongs in code comments and the repository's own docs. Ask of every paragraph: does this help the reader understand something they need, or use something they need? If it only describes how Proseframe works inside, cut it, or shrink it to the one sentence that explains a behavior the reader will see.

## Voice

Write like a colleague who knows the crate well, sitting next to the reader. Be friendly, direct and concrete. Contractions are fine. "You" is the reader, and "we" is the people who make Proseframe ("We built Proseframe to behave like ProseMirror and TipTap").

**Start from what the reader already knows, then name the type.** Describe the thing in the reader's words first. The Rust name comes second, and the internals only if they matter.

> Before: A store holds one sequence of characters and block markers, the marks over it, and named maps and lists beside it. It also gives a feed of what changed, stable cursors and a version to compare.
>
> After: A **document** is your content as Proseframe understands it: paragraphs, headings, lists, and formatted text. [...] Every document has a **document store** underneath it, which holds the working copy of the document's content. The store keeps the text, its formatting, and the data that goes with them, and it tracks what changed after each edit.

**Say what a thing is for, and what it isn't for.** One clear boundary teaches more than a list of responsibilities.

> Before: The engine adds the `Editor`: a document plus a selection, stored marks, commands, a keymap, input rules and the clipboard. It knows nothing about lines or pixels.
>
> After: The **editor** wraps a document and handles everything about the act of editing it: where the cursor or selection is, what typing does, keyboard shortcuts, commands like bolding or italicizing text, and what copying and pasting do to the content. It knows nothing about how the document looks.

**Use real examples of real things.** "The input method for languages like Japanese", "whether that's a server, peer-to-peer or a cloud folder", "Markdown-style shortcuts like `**bold**` and `# Heading`". A concrete example lands faster than a precise category.

**Vary the rhythm.** Mix short sentences with longer ones that carry a fact and its condition. A page where every sentence carries three facts is tiring, even when every fact is true. Give a section a sentence about why the reader would care before the details.

## What to leave out

- **Lists of every method.** Name the calls the reader makes and link the type on docs.rs for the rest. A paragraph like "`spans` gives..., `spans_in` returns..., `text` returns..., `marks_at` returns..." belongs in rustdoc, not in a concept page.
- **Mechanism the reader can't see.** Caches, scan costs and internal module names stay out unless they change what the reader should do. "Cursors are slow to resolve, so don't use them every frame" stays. "Reads come from a span cache the document keeps current after every edit" goes.
- **Internal words too early.** "Sequence", "block marker", "replica" and "side object" are real terms, and some pages need them. Introduce each one when the reader first needs it, in plain words, and not before.
- **Boilerplate around samples.** No "Change X to see Y", no "imports omitted", no "This page left out...". Say what a sample does in a natural sentence. After it, say what happens only if that isn't obvious from the code.

> Before: This program types a sentence, makes it bold and saves it. Change the sentence to your own text.
>
> After: This example types a sentence, makes it bold, and saves it. Then it prints a paragraph marker, the sentence with one mark, and the size of the saved document in bytes.

## Page shapes

Each page has one job. The modes below are a guide, not a template. Sections don't need fixed names or a fixed order.

**Getting started (tutorials).** Build the program up one step at a time. Each step adds a little code and says what the reader has now. Don't open with the whole file. If the complete file helps, put it at the end. Guide the reader through choices with them, not at them.

> After: Now that you've lined up Proseframe with your chosen version of GPUI, you're ready to add a Proseframe view to your app.
>
> After: Next, create a `struct` for the `EditorView`'s pane. The example calls it `NotesPane` but you can name it whatever you like.

**Concepts (explanations).** Each section answers one question a reader would ask. Explain the idea in plain words, show the API that carries it, then one small sample if it helps. Design reasons are welcome here when they explain behavior the reader will meet, such as why undo survives a merge. `concepts/README.md` (Dawson's version) is the model page.

**How-to guides.** Open with the goal. Assume the reader is competent, give the steps, and allow forks ("If your toolbar also shows headings, ..."). Link out for background instead of teaching it.

**Reference.** Dry, complete and exact is right here. Tables, every command, every key binding. This is where the full lists live, so the other pages don't have to carry them.

**Openings.** There's no fixed opening sentence. Start with what the thing is or what the reader will build, in your own words.

> Before: Build, edit, format and save a document from a plain Rust program, before you pick a framework. An editor works without a window.
>
> After: Proseframe can work headlessly. This guide shows how to write a program that runs Proseframe commands, reads the resulting text, and saves the document to bytes.

## Asides, lists and emphasis

- **Use an aside for a detail worth keeping that breaks the flow**, such as a workaround, a version quirk or a "you might wonder". Write it as a GitHub alert, which GitHub and the preview tool both render as a callout:

  ```text
  > [!TIP]
  > Keep `version = "0.2"` on the patch line. Zed's repository also holds a
  > lint fixture named `gpui`, and without the version Cargo finds two.
  ```

  Use `[!NOTE]` for background, `[!TIP]` for help, and `[!WARNING]` for something that loses data or breaks a build. Keep asides rare, at most one or two a page.
- **Bold lead-ins** ending in a period are good for a short run of parallel items, as in "What your app brings": "**Saving and syncing.** Proseframe gives you a document's bytes and can merge one copy into another." Don't put bold labels with colons on single sentences.
- **Bold a term** where the page defines it ("A **document** is..."), and nowhere else.
- When a mistake is common, show the wrong form beside the right one with `// Does not work` and `// Works` comments.

## Being honest about limits

Say a limit where the reader will hit it, in plain words, with what to do instead: "The in-memory store can't save. Turn on `automerge` if you need to save to bytes." Don't use a set formula. The big limits (no network sync, no Markdown import or export, no built-in syntax highlighting, images are placeholders, some accessibility pieces are macOS-only, Windows is untested) are gathered once in "What your app brings" on `concepts/README.md`, in terms of what the app does instead.

Only `yrs` and `egui` are called experimental. No other page talks about project status.

## Words

- **One name for one thing.** Use the terms in the glossary below. Plain words come first when the reader meets a term, and the glossary word follows.
- **Adapters.** Proseframe has store adapters (Automerge, Yrs, and the built-in in-memory store) and front-end adapters (GPUI, egui). Write "front-end adapter" for Proseframe's connector, and "adapter" once the context is clear. Plain "front end" means the app's own UI.
- **Short, everyday words.** "Use", not "utilize". Never "simply", "easy" or "just" in a step.
- **Punctuation.** Prefer periods to semicolons. Avoid em dashes. Parentheses are fine for a short gloss, such as "CRDTs (Conflict-free Replicated Data Types)".
- **The unslop skill** (`~/.claude/skills/unslop/SKILL.md`) still applies for AI vocabulary, filler and hedging. Its punctuation absolutes don't apply here: parentheses and a colon before an example are fine.
- US spelling. No ticket codes, phase names, internal dates, agent instructions or Meaning product vocabulary on any page.

### Glossary

| Term | Means |
|---|---|
| document | a `Document`: your content, read as blocks and text, on a store |
| store, document store | the working copy under a document, behind the `Store` trait. Not a file format |
| store adapter | a `Store` implementation for a storage library (Automerge, Yrs) |
| block, block marker | a paragraph-level unit, and the character-sized element that starts it |
| position | a code point index into the document, block markers counted |
| offset | a code point index within one block's text |
| range | a half-open pair of positions, `start..end` |
| mark | formatting over a range. Not "format" or "style" |
| schema | the block types, mark types and attributes a document may hold |
| editor | the `Editor`: a document plus its selection, commands and keymap |
| selection, caret | the `Selection`, and a collapsed one. Not "cursor" for the caret |
| cursor | a `Cursor`: a stable reference to a place, for saving and undo |
| command | a `Command`. You "run" one, never "dispatch" it |
| surface | one editing area, configured by a `SurfaceConfig` |
| input rule | text rewritten as you type it, such as `# ` becoming a heading |
| engine plugin, view extension | a hook on commands (`EnginePlugin`), and a feature that draws or handles input in the view (`Extension`) |
| view | the framework-neutral layer that lays out, hit-tests and paints |
| front-end adapter | the GPUI or egui connector, or one you write |
| merge, replica | combining two copies of a document, and such a copy |

## Code samples

These rules keep every sample true, and they stay strict.

- **Every sample runs.** The pages compile as doctests in `crates/proseframe-docs-tests`. A `rust` block is complete and its assertions hold. `rust,no_run` is for a complete GPUI or egui file. `rust,ignore` is only for a fragment that can't compile alone, and it must be a verbatim excerpt of a complete sample on the same page or of a file in `crates/proseframe-examples/examples/`. Every fenced block carries a language tag (`rust`, `rust,no_run`, `rust,ignore`, `toml`, `sh` or `text`), because an untagged block compiles as Rust.
- **Features are visible.** Nothing in `proseframe` is on by default. If a sample needs a feature, the page shows the reader turning it on in its `Cargo.toml` block, and the sample wraps itself in hidden lines, `# #[cfg(feature = "automerge")] {` and `# }`. The harness also runs with no features, which catches a sample that quietly needs one.
- **Hide setup, never the point.** Hide setup lines with a leading `# `, never the line the paragraph is about.
- **Real paths.** Use `proseframe::engine::..`, `proseframe::model::..`, `proseframe::view::..`, `proseframe::store::..`, `proseframe::gpui::..` and `proseframe::egui::..`.
- **Short blocks.** A block has at most 30 lines, and most should be under 12. Split a long program into steps, as in the getting-started guides.
- **Name the file** in a first-line comment of a complete sample (`// src/main.rs`).
- **Comment the surprise, not the syntax.**
- **Synthetic content.** Sample text is plain English about neutral things like a trip or a meeting note. Never use anything from `fixtures/transcripts/`, which holds private research data.
- **Placeholders** use angle brackets and say where the value comes from: `rev = "<the Zed commit your app uses>"`.
- **Link a public item** to docs.rs the first time a page mentions it. Don't paste type signatures into prose.
- **Keep anchors working.** Other pages link to headings. If you rename a heading, fix every link to it.

Run the harness from the repository root with a target directory of your own, and delete that directory when your branch merges:

```sh
CARGO_TARGET_DIR=/tmp/pf-docs-<name> cargo test -p proseframe-docs-tests --doc
```
