# Proseframe docs: the page tree

Planned 2026-10-11 from the research in `docs/proseframe-docs-research/`, the crate at `crates/proseframe` (0.2.0) and the archived crate docs. Every writer follows `docs/proseframe-docs-style.md`. Pages live under `crates/proseframe/docs/`; the home page is `crates/proseframe/README.md` and is not rewritten.

> **2026-10-23.** Each entry's list of symbols and source files is a list of facts to check, not a list of things to put on the page. Written out in full, those lists turned the concept pages into API inventories. The style guide decides what a page says. The word budgets and fixed section orders below no longer bind.

## Budget

| Section | Pages | Prose words | Code lines |
|---|---|---|---|
| Home (README, exists) | 1 | 600 | 15 |
| Getting started | 4 | 2,100 | 210 |
| Concepts | 9 | 6,000 | 240 |
| How-to guides | 8 | 4,150 | 370 |
| Integrations | 4 | 2,050 | 105 |
| Reference | 4 | 2,000 | 25 |
| Credits | 1 | 100 | 0 |
| Total | 31 | 17,000 | 965 |

The ProseMirror inventory asked for about 17,000 hand-written words in about 20 files, the TipTap inventory for about 17,000 in 24 to 34 pages. This tree is 17,000 words in 31 files: more pages and fewer words each, because the exemplary-docs report found both the 190-word and the 2,150-word page hard to use and asked for 300 to 900. The research's five example pages are how-to guides, since `crates/proseframe-examples` holds the runnable programs. There is no changelog page; `CHANGELOG.md` sits beside the crate.

## How to read a page entry

Each entry has five paragraphs in a fixed order: the promise sentence, the audience and the budget (prose words, code lines); the section headings in order, which writers use verbatim because other pages link to their anchors; what the page must contain, with pointers; the samples and how each is verified; what the page must not contain, and its links. Pointers are relative to `crates/proseframe/src/` unless they start with `docs/`, `tests/` or `examples/` (the latter is `crates/proseframe-examples/examples/`). An anchor is the GitHub slug of a heading: `concepts/documents.md#positions` is the heading "Positions" there.

## Getting started

### getting-started/README.md, "Getting started"

Pick the guide for the framework you have, and check two prerequisites. Every newcomer. 250 words, 10 lines.

Sections: Which guide to read; Before you start.

One sentence per guide saying when to pick it (GPUI, egui, no window yet, another framework). Rust versions from `crates/proseframe/Cargo.toml`: 1.90 for the defaults, 1.95 for `gpui-git`, `egui` and `yrs`. Used on macOS, untested elsewhere. The draft's "1.85" and its draft note go.

One `sh` line with `cargo add`. Verified against the manifest.

No concepts. Links: the three guides, `integrations/write-a-front-end.md`, `concepts/README.md`.

### getting-started/headless.md, "Try the editor without a window"

Build, edit, format and save a document from a plain Rust program, before you pick a framework. Evaluators, and anyone whose framework has no guide. 450 words, 40 lines.

Sections: Add the crate; Create a document and an editor; Type and format with commands; Read the result; Save the bytes; What you have now.

The complete program sits within the first 150 words (style rule 8): `Cargo.toml` plus `main.rs` with `proseframe::engine::{Editor, SurfaceConfig, Command}` and `proseframe::model::{Document, Mark, builtin}`; `Editor::new(SurfaceConfig::rich_text())`, `InsertText`, `SelectAll`, `ToggleFormat(Mark::flag(builtin::BOLD))`, reading `document().spans()`, `document_mut().save()?`. Say what the editor holds after each step. `save` needs the default `automerge` feature; `Document::in_memory()` cannot save.

All blocks `rust`, run as doctests; the program is one block with `fn main() -> Result<..>`.

No GPUI or egui types. Links: both framework guides, `concepts/documents.md`, `concepts/editor-and-commands.md`, `how-to/save-load-and-merge.md`.

### getting-started/gpui.md, "Add Proseframe to a GPUI app"

Put a working editor in your GPUI app: a document you can type into, format and save. GPUI developers. 800 words, 90 lines.

Sections: Which GPUI are you using; Create or open a document; Create the editor view; Put it in your layout; Save the document; Add a toolbar; Make it yours; What is next.

Keep the draft's compatibility table (Zed repository with `gpui-git`, crates.io 0.2 with `gpui`; screen readers and reduced motion only with `gpui-git`), the `[patch.crates-io]` line with `version = "0.2"` and why (manifest comment on the `gpui` dependency), and the "tested with" commit taken from the manifest. The complete view file follows the dependency block, before any fragment. Re-check each fact kept from the draft: fonts inherit from the surrounding element (`gpui/fonts.rs`, `examples/inherited_fonts.rs`); `EditorEvent::Changed` once per change, never for selection, focus, scrolling or styling, and `Failed`, `HeightChanged`, `Reveal` named in a sentence each (`gpui/view.rs`); `view.execute` then `cx.notify()`; `with_document_mut(|doc| doc.save())` is a `Result`; history is not saved; `set_themes`, `with_typography`, `set_typography`; read-only is `set_editable(false)` (the draft's field assignment is stale; `docs/audits/proseframe-audit-2026-10-01/API-CHANGES-0.2.md`, "Docs that show the old API"). Imports use module paths.

`toml` blocks; the complete view file is `rust,no_run` under `gpui-git`; fragments needing a `Window` or `Context` are `rust,ignore` excerpts of that file or of `examples/note_boxes.rs`, named before each.

One clause each on positions, stores and commands, no more. Links: `getting-started/README.md`, `concepts/stores.md`, `concepts/editor-and-commands.md#surface-configuration`, `how-to/build-a-toolbar.md`, `how-to/style.md`, `how-to/save-load-and-merge.md`, `reference/commands.md`.

### getting-started/egui.md, "Add Proseframe to an egui app"

Put a working editor in your egui app, with the experimental egui front end. egui developers. 600 words, 70 lines.

Sections: Experimental; Which egui are you using; Create or open a document; Create the editor widget; Put it in your layout; Save the document; Add a toolbar; Make it yours; What is next.

The experimental notice opens the page. `egui = "0.36"`, any 0.36 release (manifest comment). `EditorWidget::new(editor)`, `ui(ui)` every frame from app state, `autofocus`, `ui(..).changed()`, `execute`, `set_theme`, `set_editable(false)` (field assignments are stale), the a11y label. Limits where they bite: plain-text clipboard, so a paste of the widget's own copy loses formatting (`egui/clipboard.rs`); the text font is the embedded Noto Serif and cannot be chosen yet (`egui/fonts.rs`; `docs/proseframe-plan.md` item 10 "still open"); the host follows `ui.visuals().dark_mode` itself.

`toml` blocks; the complete `eframe::App` file is `rust,no_run` under `egui`; fragments are `rust,ignore` excerpts of it or of `examples/egui_view.rs`.

No GPUI compatibility talk, no concepts. Links as the GPUI guide, plus `integrations/write-a-front-end.md`.

## Concepts

Read in order. These pages define the vocabulary; every other page links to their anchors.

### concepts/README.md, "How Proseframe fits together"

Learn the five parts of Proseframe and the words the rest of these docs use. Every reader first. 700 words, 15 lines.

Sections: The five parts; One crate, several features; What is deliberately not here; Vocabulary; Where to go next.

The layering from `lib.rs` and the module docs: a store (`store/mod.rs`) holds one sequence of characters and block markers plus maps and lists; the model (`model/mod.rs`) makes a `Document` of it; the engine (`engine/mod.rs`) adds `Editor`, selection, commands, keymap, input rules and clipboard; the view (`view/mod.rs`) lays out, paints in document space and hosts extensions without a window; a front end (`gpui/mod.rs`, `egui/mod.rs`) adds window, shaping, clipboard, input method and accessibility. The feature table from `Cargo.toml` (`automerge` default, `yrs`, `gpui`, `gpui-git`, `egui`, `reflow`, `testing`) with the module each turns on. The honesty paragraph: no network sync (stores merge, nothing transports); no markdown import or export; no built-in syntax highlighting (a text color hook exists); the image block is a placeholder; the accessibility focus fix and the HTML pasteboard are macOS-only in GPUI; platforms other than macOS are untested. The vocabulary table is the style sheet's glossary, and the one place terms are defined.

One `rust` doctest of the imports a typical app makes.

No depth on any part. Links: every concept page, `reference/README.md`.

### concepts/documents.md, "Documents and positions"

Understand how a document is one sequence, how a position names a place in it, and how you read and change it. Anyone calling the model or writing an extension. 750 words, 30 lines.

Sections: One sequence; Positions; Blocks and markers; Ranges; Reading a document; Editing a document; Changes; Cursors; Metadata.

The ruler: one code point index, a marker is one position, index 0 is the root marker and never deleted (`model/mod.rs`; `store/mod.rs` "The ruler"); why it merges splits and joins correctly (`docs/proseframe-plan.md`, decision 1). `Range` is half-open. Marker shape `type`, `parents`, `attrs`, the Automerge ProseMirror bridge convention (`model/blocks.rs`). Reads come from the span cache: `spans`, `spans_in`, `text`, `blocks`, `block_at` (`model/spans.rs`). Each edit is one store change and one undo entry: `insert`, `delete`, `replace`, `split_block`, `join_block`, `set_block_type` (`model/document.rs`). `Change` and `take_changes`. Cursors are for persistence and undo, never per frame (`model/cursor.rs`). `DocumentId`, `meta`. Layout works in UTF-8 bytes per block (`model/encoding.rs`). Source once checked: the archive's "The model in six sentences" (`docs/archive/proseframe-docs-2026-09-25/editor-model/README.md`).

Two `rust` doctests: build two paragraphs and print positions; collect `take_changes` after an edit.

No schema rules, atoms or tables. Links: `concepts/schema.md`, `concepts/atoms-and-annotations.md`, `concepts/tables.md`, `concepts/undo-and-merging.md`, `concepts/stores.md`.

### concepts/schema.md, "Schema: blocks and marks"

Learn what a document may hold and how each block type and mark behaves. Anyone adding a block or mark, or restricting a surface. 800 words, 35 lines.

Sections: Why a schema; The built-in schema; Block specs; Nesting and parent chains; Mark specs; Mark expansion; Instanced families; Unknown types; Link protocols.

`Schema::builtin` names from the `builtin` consts in `model/schema.rs`. `BlockSpec::text`, `atom`, `container` and the switches `enter`, `enter_on_empty`, `backspace_at_start`, `list`, `rules_inside`, `block_rules`, `code_like`, `can_be_parent`, `attr`. Containers have no marker, list items do; the parent-chain invariant (`model/repair.rs`). `MarkSpec::flag`, `with_attr`, `expansion`, `inclusive`, `exitable`, `keep_on_split`, `excludes`, `instanced`, `annotated`, `atomic`; `Expansion` and `Document::configure_expansion` (`model/marks.rs`). Unknown block or mark types are readable and editable but never reshaped (`engine/blocks.rs`, `UNKNOWN_MARK_ATTR`). `add_link_protocol`. Say which marks are inclusive by default; the code mark follows TipTap (inclusive, exitable).

One `rust` doctest: a schema with one custom block and one custom mark, opened with `Document::in_memory_with_schema` (mention `with_schema` for Automerge).

No renderer or input rule walkthrough. Links: `concepts/documents.md#blocks-and-markers`, `concepts/atoms-and-annotations.md`, `how-to/custom-blocks-and-atoms.md`, `how-to/formatting-and-shortcuts.md`.

### concepts/atoms-and-annotations.md, "Inline atoms, block atoms and annotations"

Understand the three things a document holds beside running text and why none is lost in a merge. Feature authors. 500 words, 30 lines.

Sections: Instances; Inline atoms; Block atoms; Annotations; Dangling instances; Payloads and side objects.

An instance is one mark named `family:id` plus a side object of the same name (`model/mod.rs`, `model/atoms.rs`); the sentinel U+FFFC; `insert_atom`, `atom`, `atoms_at`, `remove_atom`. Block atoms are blocks with `BlockContent::Atom` (`horizontal-rule`, `image`; drawn by `view/block_atoms.rs`, the image is a placeholder). Annotations are `annotated` families with `annotate`, `annotation`, `annotations_at`, `remove_annotation`, `Payload` (`model/annotations.rs`). Dangling means the mark covers nothing and the payload stays until removed. Side objects (`model/objects.rs`) and why they are not a per-family registry.

The doctests in `model/atoms.rs` and `model/annotations.rs`, trimmed, as `rust` blocks (hide the `cfg` line).

No drawing. Links: `concepts/schema.md#instanced-families`, `how-to/custom-blocks-and-atoms.md`, `how-to/annotations-extension.md`, `concepts/undo-and-merging.md`.

### concepts/tables.md, "Tables"

Understand how a table is ordinary blocks plus a grid, and what that gives you for free. Anyone showing or editing tables. 500 words, 20 lines.

Sections: Cells are blocks; The grid; Merged cells; Cell selection; Table commands; What a table cannot do yet.

Cells carry `table`, `row`, `col` attributes inside a `table` container (`model/tables.rs`); the side object `table:<id>` with `rows`, `cols` and `widths`; `TableMap` is derived and never written back, with phantom cells and orphans (`model/tablemap.rs`); `rowspan`, `colspan`; `Selection::Cells` (`engine/tables.rs`); name only `InsertTable`, `GoToNextCell` and `MergeCells`, the rest is `reference/commands.md#tables`; prosemirror-tables attribution in one sentence. Limits to re-verify before stating: no row or column moving, nested tables flatten on paste, no per-cell alignment or background, no gestures beyond Tab and column-edge drag (`docs/proseframe-known-shortcomings.md` against `engine/tables.rs`, `engine/cell_paste.rs`, `view/tables.rs`).

One `rust` doctest: `Command::InsertTable`, then read the `TableMap`.

Selection kinds only as far as cells. Links: `concepts/documents.md#blocks-and-markers`, `concepts/editor-and-commands.md#selection-kinds`, `reference/commands.md#tables`.

### concepts/editor-and-commands.md, "The editor, selection and commands"

Learn what an editor holds, how a command runs, and how to ask what a command would do. Everyone who drives the editor from code. 900 words, 40 lines.

Sections: The editor; Selection kinds; Stored marks; Commands and outcomes; Can and active; Surface configuration; Keystrokes and the keymap; Input and paste rules; Plugins.

`Editor` owns a `Document`, a `Selection`, stored marks, an optional composition and a `SurfaceConfig` (`engine/mod.rs`). `Selection::{Text, Node, Cells, All, Gap}` with the ProseMirror class each ports (`engine/selection.rs`). Stored marks clear on any selection move. `Command` is one enum; `execute` answers `Outcome::Applied` or `Outcome::Rejected(Rejection)`, never a panic for a disallowed command (`engine/command.rs`, `engine/config.rs`). `can` shares its decision code with `execute` (`engine/can.rs`); `is_mark_active` and `is_block_active` are the functions the toggles use (`engine/active.rs`). `SurfaceConfig::rich_text` and the narrowing builders; the `Rejection` names. `Keystroke` strings, `mod`, `Platform`, `Keymap::defaults`, layers (`engine/keymap.rs`); `handle_key` inserts unbound printable keys. Input rules run from `InsertText` for one typed character, StarterKit's table, typography opt-in (`engine/input_rules.rs`); paste rules (`engine/paste_rules.rs`). A `Plugin` is asked before a command or composition runs, writes follow-ups inside its undo entry, and does not see direct model edits (`engine/plugin.rs`, `document/plugin.rs`).

Three `rust` doctests: narrow a surface and get a `Rejection` (from `engine/config.rs`); `can` for a toolbar state; bind a key in a pushed layer.

No full command or binding lists. Links: `reference/commands.md`, `reference/keymap-and-input-rules.md`, `how-to/build-a-toolbar.md`, `how-to/formatting-and-shortcuts.md`, `concepts/tables.md#cell-selection`.

### concepts/undo-and-merging.md, "Undo, history and merging"

Understand why undo survives a merge, how edits group, and what collaboration means in Proseframe. Anyone saving or merging. 650 words, 30 lines.

Sections: Selective undo; Grouping; History and the clock; Merging; Repair after a merge; What collaboration means here.

The journal and inverses by element identity, the three concurrency rules (`model/undo.rs`). Grouping is prosemirror-history's rule, time and adjacency: `set_time_ms`, `set_group_window_ms`, `set_history_depth`, `begin_undo_group`, `close_history` (`model/document.rs`). Front ends supply the clock (`view/clock.rs`). History is in memory only. `merge`, `fork`, `Capabilities` (`store/socket.rs`). Each undo restores what its owner deleted, so two replicas undoing the same deletion bring the text back twice (`docs/audits/proseframe-audit-2026-10-01/README.md`, decision 4). The six malformed shapes a merge can make and the repair written on open and after merge, outside undo (`model/repair.rs`). Merge through `view.merge(peer)` or `widget.merge(peer)` so the layout follows. No transport: the application moves bytes between replicas.

One `rust` doctest: fork, edit both, merge, undo across the merge (from `examples/session.rs`; `automerge`).

No store internals. Links: `concepts/stores.md`, `how-to/save-load-and-merge.md`, `concepts/documents.md#changes`.

### concepts/stores.md, "Stores"

Choose where your documents live and know what each store can and cannot do. Anyone picking a store. 600 words, 25 lines.

Sections: The socket; Capabilities; The three stores; Choosing a store; Moving between stores; Writing your own.

`Store` is a trait over one sequence, marks, maps and lists, a change feed, cursors and a version (`store/socket.rs`). `Capabilities`: merge, fork, save, history. One table of the three stores: Automerge (default feature; `Document::new`, `load`, `with_schema`; merge, fork, save), in-memory (always built; `in_memory`; no merge or save; `MemoryStore::with_history`), Yrs (experimental; feature `yrs`; own layout; does not read y-prosemirror documents). `Document::with_store` for any store; `copy_to` between stores (`model/copy.rs`); `Document::capabilities`.

One `rust` doctest on the in-memory store checking `capabilities()`; one `rust` block with `copy_to` under `automerge`.

No per-store detail beyond the table, no method-by-method trait. Links: `integrations/automerge.md`, `integrations/yrs.md`, `integrations/write-a-store.md`, `concepts/undo-and-merging.md#merging`.

### concepts/view-and-front-ends.md, "The view and front ends"

Understand what the framework-neutral view does and what a front end adds, so you know where a feature belongs. Extension authors and front end contributors. 600 words, 15 lines.

Sections: What the view is; Layout and virtualization; Shaping; Painting; The front end state; Theme and typography; View extensions; Hidden text; Fitting content; What a front end adds.

One short paragraph each: document space and the geometry contracts (`view/layout.rs`); only blocks near the viewport are shaped; `Shaper` and `ShapeRequest` (`view/shaper.rs`); `paint::steps`, `paint::run`, the frame order (`view/paint.rs`, `view/frame.rs`); `FrontEnd` (`view/front_end.rs`); `Theme` and `Typography` as host style data with plain defaults; `Extension`, `Layer`, `Slot`, `Canvas`, `Host`, `Bundle`, `BlockRenderer`, `InlineRenderer`, `TextColors`, `InputOwner` (`view/extension.rs`); `HiddenText` (`engine/hidden.rs`) and the `reflow` feature; `Sizing::FitContent` (`view/fit.rs`); the five things a front end implements and the four it calls (`view/mod.rs`); left to right only, said once.

One `rust` doctest: `TestHost` installs an empty bundle and draws a frame (`testing`).

No walkthroughs. Links: `integrations/write-a-front-end.md`, `how-to/annotations-extension.md`, `how-to/style.md`, `how-to/hide-text.md`, `how-to/fit-to-content.md`.

## How-to guides

One task each, with a result a test or an example proves. Sample documents are synthetic.

### how-to/build-a-toolbar.md, "Build a toolbar"

Drive formatting buttons that show the right state and gray out when a command cannot run. App developers. 500 words, 35 lines.

Sections: What a button needs to know; Read the state; Check what is possible; Run the command; Headings, lists and links; Restrict what a surface allows; Test it without a window.

`is_mark_active`, `is_block_active`, `can`, `execute` through the view or widget, `cx.notify()` on GPUI; `ToggleLink` answering `Rejection::NoLinkTarget` so the app prompts and sends `SetLink` (`engine/keymap.rs`, the `mod-k` comment); `SurfaceConfig` narrowing for a comment box.

One `rust` doctest driving a headless `Editor` through a button's queries; one `rust,ignore` GPUI fragment from `examples/note_boxes.rs`.

No command list. Links: `concepts/editor-and-commands.md#can-and-active`, `reference/commands.md`, `reference/keymap-and-input-rules.md`.

### how-to/custom-blocks-and-atoms.md, "Add custom blocks and inline atoms"

Add a block type and an inline atom family the editor has never heard of, and draw them. Feature authors. 750 words, 70 lines.

Sections: Declare the block; Give it behavior; Draw it; Declare an atom family; Insert and read atoms; Draw atoms; Copy and paste them as HTML; Check it headless.

`Schema::add_block` with a `BlockSpec` and its switches; `BlockRenderer` registered by type name (`view/extension.rs`; `examples/document_view.rs` `--custom-blocks`); `MarkSpec::flag(..).atomic()`; `Command::InsertAtom`; `InlineRenderer`; `InstanceCodec` and `register_atom_codec` for HTML (`engine/html.rs`); the fallback-text rule on paste (`engine/paste.rs`); `TestHost` to check what was drawn.

`rust` doctests for the schema and the insertion; the renderer sample is `rust` under `testing`, drawn into `TestHost`.

No restating instances. Links: `concepts/schema.md#block-specs`, `concepts/atoms-and-annotations.md#inline-atoms`, `concepts/view-and-front-ends.md#view-extensions`.

### how-to/formatting-and-shortcuts.md, "Add a mark, a shortcut, an input rule and a command"

Add a highlight mark with a key binding, a typing shortcut and a custom command, through the seams the built-ins use. Feature authors. 700 words, 60 lines.

Sections: Declare the mark; Bind a key; Add an input rule; Register a custom command; Intercept commands with a plugin; Add a paste transformer; What the built-ins do.

`Schema::add_mark`; `Keymap::bind` on a pushed layer and `pop_layer`; `InputRule::mark`; `InputRules::typography` opt-in; `register_command` and `Command::Custom`; `Plugin::allows` and `Plugin::rewrite`; `on_copy`, `on_paste`; questions read and `after_edit` writes (`document/plugin.rs`). Point at `tests/engine_plugins.rs`, one plugin over every seam.

`rust` doctests per step; the plugin is one block of about 25 lines.

No mark or expansion definitions. Links: `concepts/schema.md#mark-specs`, `concepts/editor-and-commands.md#plugins`, `reference/keymap-and-input-rules.md`.

### how-to/annotations-extension.md, "Draw comments with a view extension"

Add a comment annotation kind, paint it under the text, react to clicks, color text from outside, and test it without a window. Feature authors. 650 words, 70 lines.

Sections: Declare the kind; Annotate a range; Paint under the text; See pointer events first; Color text from outside; Install it as a bundle; Test with the test host; Where extensions stop.

`MarkSpec::flag("comment").annotated()`; `Command::Annotate`; `Extension` with `slots`, `prepaint` through `Host`, `paint` into `Canvas` on `Layer::BelowSelection` and the other layers; `Handled::Consumed`; `InputOwner`; `TextColors` as the syntax-highlighting hook; `Bundle`; `TestHost::draw` and `Drawn`. The editor keeps focus, scrolling and the accessibility tree (`view/extension.rs`). Name `crates/proseframe-review` as the complete extension and `examples/egui_view.rs --review` as its window.

`rust` doctests on `TestHost` (`testing`), adapted from `view/test_host.rs`.

No atoms. Links: `concepts/atoms-and-annotations.md#annotations`, `concepts/view-and-front-ends.md#view-extensions`, `how-to/custom-blocks-and-atoms.md`.

### how-to/save-load-and-merge.md, "Save, load and merge documents"

Save a document to bytes, open it again, autosave on change, and merge another replica's edits into a live view. App developers. 500 words, 40 lines.

Sections: Save and load; Autosave on change; Fork a replica; Merge into a live view; Undo after a merge; Move a document to another store; What is not saved.

`save`, `Document::load`; `EditorEvent::Changed` and `changed()`; `fork`; `view.merge(&mut peer)`, `widget.merge`; the repair on open and after merge; `copy_to`; history not saved; no transport. A corrupt Automerge file is refused by `load` (`store/automerge/mod.rs`; `tests/store_load_robustness.rs`).

One `rust` doctest: save, load, fork, edit both, merge (`automerge`); `rust,ignore` GPUI and egui fragments from the getting-started files.

No selective-undo explanation. Links: `concepts/undo-and-merging.md`, `concepts/stores.md#moving-between-stores`, `integrations/automerge.md`.

### how-to/style.md, "Style the editor"

Set the editor's colors, fonts and sizes to match your app. App developers. 350 words, 30 lines.

Sections: Colors; Fonts in GPUI; Fonts in egui; Sizes and spacing; Dark mode; Everything is style data.

`Theme`, `MarkColors`, `set_themes` and `effective_theme` on GPUI, `set_theme` on egui; fonts inherit from the surrounding element (`examples/inherited_fonts.rs`) and naming a family in `Typography` stops that; egui's fixed Noto Serif; the main `Typography` groups, not every field; defaults are deliberately plain (`view/typography.rs`).

One `rust` doctest building a `Typography` and a `Theme`; one `rust,ignore` fragment from `examples/inherited_fonts.rs`.

No field-by-field list. Links: `concepts/view-and-front-ends.md#theme-and-typography`, both getting-started guides.

### how-to/fit-to-content.md, "Fit the editor to its content"

Make a note box or chat input that grows with its text and stops at a maximum. App developers. 350 words, 30 lines.

Sections: Fill or fit; Set a minimum and maximum; Follow the height; Keep the caret in view; Submit on Enter; Short documents only.

`Sizing::FitContent`, `FitContent` min and max, `EditorEvent::HeightChanged` and `Reveal`, `set_empty_hint`, an extension that sees Enter before the keymap (`examples/note_boxes.rs`), and the limit that every block is shaped up front (`view/fit.rs`, "Meant for short documents").

`rust,ignore` fragments from `examples/note_boxes.rs`; one `rust` doctest measuring a fitted height with `view::fit::measure` or `TestHost`.

No layout internals. Links: `concepts/view-and-front-ends.md#fitting-content`, `how-to/hide-text.md`.

### how-to/hide-text.md, "Hide text and fold sections"

Leave words or whole sections out of the view without changing the document, and animate the change. App developers. 350 words, 35 lines.

Sections: Who decides what is hidden; Hide annotated words; Fold a section; Tell the editor it changed; Animate the reflow; What hidden text does to editing.

`HiddenText`, `HideAnnotations`, `HiddenRange::folded` and `omitted`, `Placeholder`, `Editor::set_hidden_text`, `rehide`, `set_reflow` behind `reflow`, the editing rules (`engine/hidden.rs`, "What hidden text does"; `examples/hidden_text.rs`, `examples/reflow_motion.rs`).

One `rust` doctest installing `HideAnnotations` on a headless editor and reading what is visible; `rust,ignore` fragments from `examples/hidden_text.rs`.

No motion tuning. Links: `concepts/view-and-front-ends.md#hidden-text`, `concepts/atoms-and-annotations.md#annotations`.

## Integrations

### integrations/write-a-front-end.md, "Write a front end"

Connect a framework Proseframe has no front end for by implementing five things and calling four. Framework contributors. 750 words, 40 lines. Replaces `getting-started/other-frameworks.md`, moved with `git mv`.

Sections: What is already done; The five things you implement; The four calls you make; The order to work in; Test it without a window; The two front ends to copy from; Tell us.

The lists from `view/mod.rs` "Writing an adapter" and `gpui/mod.rs`: `Shaper`, `Painter`, `paint::Hooks`, `Pasteboard`, the platform objects (element, focus, input method on `view/ime.rs`, accessibility nodes from `view/a11y.rs`); `frame::prepare`, `paint::run`, `control::Controller`, `blink`; `FrontEnd::bind` and the `MyWidget` sample in `view/front_end.rs`; the shaped-line facts from `docs/proseframe-plan.md` phase B; `view::test_host`; the archive's "The order to work in" (`docs/archive/proseframe-docs-2026-09-25/editor-view/ADAPTERS.md`) checked against the current API; egui's pattern for a clipboard the framework pushes (`egui/clipboard.rs`).

The `MyWidget` doctest from `view/front_end.rs` as a `rust` block.

No GPUI or egui setup. Links: `concepts/view-and-front-ends.md`, `getting-started/egui.md`, `how-to/annotations-extension.md#test-with-the-test-host`.

### integrations/automerge.md, "The Automerge store"

Know what the default store guarantees, how its files are laid out, and what to watch for. App developers saving or merging. 350 words, 20 lines.

Sections: What it is; Turn it on; Guarantees; Layout of a saved document; Known behaviors; Debug builds.

Feature `automerge`, on by default; the constructors; code point text encoding; identities are Automerge's own; the layout `id`, `content`, `meta`, `objects` (`model/document.rs`); markers readable by the Automerge ProseMirror bridge; merge refuses a `copy_to` copy with `StoreError::Mismatch`; `load` refuses corrupt bytes; debug builds are slow and `set_built_without_debug_assertions` exists (`store/automerge/mod.rs`; the archive's `editor-store-automerge/README.md` "Automerge and debug builds", re-verified).

One `rust` doctest: `new`, `save`, `load`.

No general merging. Links: `concepts/stores.md`, `concepts/undo-and-merging.md#merging`, `how-to/save-load-and-merge.md`.

### integrations/yrs.md, "The Yrs store (experimental)"

Know what the experimental Yrs store can do, what it costs, and what it does not read. Contributors and Yjs users. 350 words, 15 lines.

Sections: Experimental; Turn it on; What passes; What it costs; What it does not do; Contributing.

The status paragraph (built to prove the socket, not actively developed, contributors welcome); feature `yrs`; `Document::with_store(Box::new(YrsStore::new()), schema)`; passes the conformance cases and the suites under `PROSEFRAME_STORE=yrs`; the costs in `store/yrs/mod.rs` (save size, merge walks the text, typing pays a position walk, `abandon` restores copies under new ids); the Yrs 0.28 mark-dropping bug worked around in the adapter; its own layout, so it does not read y-prosemirror `XmlFragment` documents. The upstream issue is drafted and unfiled; link nothing.

One `rust` doctest under `yrs`.

Never "supported". Links: `concepts/stores.md`, `integrations/write-a-store.md`.

### integrations/write-a-store.md, "Write a store"

Put your own document store behind the socket and prove it with the conformance cases. Store contributors. 600 words, 30 lines.

Sections: What a store must present; The trait by group; Capabilities you may lack; The change feed; Run the conformance cases; Run the editor suites on your store; What stays above the socket.

The ruler; the trait groups in `store/socket.rs` (sequence, marks, objects, cursors, versions and actors, transactions and the change feed, capabilities); `Patch` and running coordinates (`store/patch.rs`); `Scalar` and `Value` (`store/value.rs`); `Capabilities` and `Unsupported`; `store::testing::all` and `random_scripts` (`store/testing.rs`); `model::testing` and `PROSEFRAME_STORE`; tables, atoms and undo live above the socket. Source: the archive's `editor-store/README.md` "The trait, by group", re-verified.

One `rust` block under `testing` running `store::testing::all` on `MemoryStore`, the harness a new store copies.

No method signatures. Links: `concepts/stores.md#the-socket`, `integrations/yrs.md`, docs.rs `store::Store`.

## Reference

### reference/README.md, "Reference"

Find the API on docs.rs and the tables that are easier to read than rustdoc. Everyone. 150 words, 10 lines.

Sections: The API on docs.rs; Tables in these docs; Feature flags.

The docs.rs URL pattern; docs.rs builds with `gpui`, `egui`, `yrs` and `reflow` but not `gpui-git` (`Cargo.toml`, `[package.metadata.docs.rs]`); the module map in one table; links to the three tables.

One `sh` line for `cargo doc --open --features ...`.

No concepts. Links: the three table pages, `concepts/README.md`.

### reference/commands.md, "Commands"

Every command the editor runs, in one table per group, with what each needs and when it is rejected. Toolbar and shortcut authors. 650 words, 10 lines.

Sections: How to read this table; Text; Blocks and lists; Formatting and links; Atoms and annotations; Tables; Selection and movement; History and clipboard; Custom; Rejections.

One row per `Command` variant in `engine/command.rs` (name, payload in words, effect, usual key) and one per `Rejection` in `engine/config.rs`, read from the enums, with the count stated under the first heading. Note that `MoveTo`, `SelectNode`, `ClickGap`, `TableArrow`, `CodeBlockArrow`, `GapArrow` and `CaptureArrow` carry layout answers the view computes.

One `rust` doctest: `execute` and a match on `Outcome`.

No command model. Links: `concepts/editor-and-commands.md#commands-and-outcomes`, `reference/keymap-and-input-rules.md`, docs.rs `engine::Command`.

### reference/keymap-and-input-rules.md, "Keyboard shortcuts and input rules"

Every default key binding and every typing shortcut, for Mac and for other platforms. Users of the editor and anyone rebinding keys. 650 words, 5 lines.

Sections: Default keymap; Keys the view handles; Input rules; Paste rules; Changing the defaults.

A table generated from `Keymap::defaults(Platform::Mac)` and `defaults(Platform::Other)` through `Keymap::bindings()` (action, Mac, Windows and Linux); the keys the view owns (`view/input.rs`: up, down, page up and down, home, end, the Mac row keys); the input rules from `InputRules::defaults` in StarterKit's order with pattern and result (`engine/input_rules.rs`); typography rules as opt-in; the paste rules (`engine/paste_rules.rs`); rules never run in a code block or beside inline code. The page says the table was generated and from which function.

The generating program as a `rust` doctest that asserts the row count.

No layers in depth. Links: `concepts/editor-and-commands.md#keystrokes-and-the-keymap`, `how-to/formatting-and-shortcuts.md`, `reference/commands.md`.

## Credits

### credits.md, "Credits"

Who Proseframe owes its behavior and its fonts to, and under what licenses. 100 words.

Sections: Ported code; Fonts; License.

The attribution in `crates/proseframe/NOTICE` as prose (the ProseMirror packages and prosemirror-tables, TipTap, the Automerge ProseMirror bridge's marker convention, gpui-kit's table properties in the egui front end); Noto Serif under the SIL Open Font License, embedded for egui; MIT or Apache 2.0; made with the help of coding agents.

No samples. Links: the two license files.

## Claims to verify against the code

Nothing below is published without a check on the day of writing.

- The Zed commit "tested with": `crates/proseframe/Cargo.toml` says `0a514d7ef59c6357878a244fdf8365d03c504767`, `crates/proseframe-examples/Cargo.toml` pins `0a514d7ef59c6357878a244fdf8365d03c504767`. Run `crates/check-gpui-versions.sh` or ask the owner.
- Rust versions: 1.90 default, 1.88 without default features, 1.95 for `gpui-git`, `egui`, `yrs` (`crates/check-msrv.sh`).
- "Experimental" applies to `yrs` and `egui` only; `reflow` is off by default but not experimental.
- Platform claims: the accessibility forwarder and the HTML pasteboard are macOS-only (the `cfg(target_os = "macos")` dependencies); right-to-left text is unsupported in both front ends; nothing beyond macOS has been run.
- egui: plain-text clipboard only; fonts fixed to the embedded Noto Serif; any 0.36 release.
- Table and view limits from `docs/proseframe-known-shortcomings.md` (2026-09-19), most fixed since: no scrollbar, no table gestures beyond Tab and edge drag, nested tables flatten on paste, no move row or column, no per-cell alignment, links not clickable, inline code wrapping mid-word.
- The code mark is inclusive and exitable; the link mark's expansion (`model/schema.rs`).
- Undo history is not saved; each undo restores its owner's deletion.
- Every command, rejection, binding and input rule in the tables, generated from the code.
- No performance number anywhere without the command and date; the archive's numbers are from September 2026.

## README proposals

Surgical only, for the owner to approve; writers apply none.

1. The `Cargo.toml` sample says `version = "0.1"`; the crate is 0.2.0. Change to `"0.2"`.
2. The Rust sample imports `proseframe::{Editor, SurfaceConfig}`, which `lib.rs` does not re-export. Either add `pub use engine::{Command, Editor, SurfaceConfig}` and `pub use model::{Document, Mark, builtin}` to `lib.rs`, as `API-CHANGES-0.2.md` suggests, or change the sample to module paths. The docs use module paths either way.
3. The feature table omits `reflow`. Add one row.
4. The contributing link points at a `CONTRIBUTING.md` that does not exist yet.
5. The Getting Started link assumes `proseframe.rs/getting-started` maps to `docs/getting-started/README.md`; keep it and tell whoever builds the site.

## The existing drafts

`getting-started/README.md` becomes the hub above. `gpui.md` and `egui.md` keep their steps and lose TODO links, draft notes, stale field assignments, old import paths and the unchecked `save()`; the complete file moves ahead of the fragments. `other-frameworks.md` moves to `integrations/write-a-front-end.md` with `git mv` and is rewritten from the view module docs.

## Writer batches

Four batches with no file in common. Each is one brief a writer runs alone, on its own branch from master, in its own `CARGO_TARGET_DIR`, deleted when the branch merges. Every writer reads the style sheet and this tree, uses the titles and anchors fixed here, and reads the pages of the batches it depends on if they exist.

Batch A, the model: `concepts/README.md`, `concepts/documents.md`, `concepts/schema.md`, `concepts/atoms-and-annotations.md`, `concepts/tables.md`, `credits.md`, and the harness crate `crates/proseframe-docs-tests` exactly as the style sheet specifies. Depends on nothing. Defines the glossary table and the anchors the others link to; it merges first where possible, but nobody waits for it.

Batch B, the engine and reference: `concepts/editor-and-commands.md`, `concepts/undo-and-merging.md`, `concepts/stores.md`, `concepts/view-and-front-ends.md`, `reference/README.md`, `reference/commands.md`, `reference/keymap-and-input-rules.md`. Depends on A's anchors. Generates the two tables from the code.

Batch C, getting started and app how-tos: `getting-started/README.md`, `getting-started/headless.md`, `getting-started/gpui.md`, `getting-started/egui.md`, `how-to/build-a-toolbar.md`, `how-to/save-load-and-merge.md`, `how-to/style.md`, `how-to/fit-to-content.md`, `how-to/hide-text.md`. Depends on A and B anchors. Does not touch `other-frameworks.md`. Settles the Zed commit question before the GPUI guide.

Batch D, extending and integrating: `how-to/custom-blocks-and-atoms.md`, `how-to/formatting-and-shortcuts.md`, `how-to/annotations-extension.md`, `integrations/write-a-front-end.md` (the `git mv`), `integrations/automerge.md`, `integrations/yrs.md`, `integrations/write-a-store.md`. Depends on A and B anchors.

Until A's harness crate is on master, B to D verify with the style sheet's `/tmp` copy of the same crate. After all four merge, one short pass runs the preview tool, follows every sidebar link, and runs the harness over the whole tree. Adding `proseframe-docs-tests` to `ci/checks.sh` is the owner's call, not a batch's.

## Open questions for the owner

- Which Zed commit the GPUI guide names as tested.
- Root re-exports (README proposal 2) or a changed sample.
- Whether `CONTRIBUTING.md` exists before the docs publish.
- Whether the harness crate joins `ci/checks.sh`.
