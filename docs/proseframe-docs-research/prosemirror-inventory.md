# ProseMirror documentation inventory

This report inventories the official ProseMirror documentation to calibrate how much a rich text editor library is expected to document. It ends with page and word targets for Proseframe.

## Method and caveats

I fetched each page as HTML and read it with WebFetch. I also saved the raw HTML and counted words with a small HTML parser. A word is a whitespace-separated token. Navigation, footer, script, and style text is excluded, as are headings. Text inside `pre` blocks counts as code. Everything else, including inline code spans, counts as prose.

The counts are approximate, within a few percent. Two further caveats apply. The reference counts include type signatures, which inflates its prose. The example pages embed a live demo whose sample document text is counted as prose, so their prose figures are upper bounds.

## Structure

The documentation lives under `/docs/`. The index page is 98 words and links to three main parts and a few extras.

| Part | Shape | Purpose |
|---|---|---|
| Front page | One page, about 415 words | Pitch, five feature blurbs, a live editor, funding note, links to forum and issue tracker |
| Library guide | One long page, 8 chapters, 34 subsections | Concepts and how they relate, read in order |
| Reference manual | One long page, 12 modules, 204 top-level items | Every exported name, per module, generated from source comments |
| Examples | Index of 13 pages | Task-sized demos, each with a live editor |
| Changelog | One page, 782 release entries | Per-package release notes, newest first |
| Blog posts, forum | External | Design rationale, collaboration algorithm, questions |

I requested `/docs/faq/` and got a 404. There is no FAQ, tutorial, troubleshooting, or migration page.

Guide chapters, in reading order, with one line each:

| Chapter | Subsections | Purpose |
|---|---|---|
| Introduction | My first editor, Transactions, Plugins, Commands, Content | Names the four core modules and builds a working editor in five steps |
| Documents | Structure, Identity and persistence, Data structures, Indexing, Slices, Changing | The immutable tree, positions, and slices |
| Schemas | Node types, Content expressions, Marks, Attributes, Serialization and parsing, Extending a schema | What a document may contain |
| Document transformations | Why, Steps, Transforms, Mapping, Rebasing | How edits are recorded, mapped, and replayed |
| The editor state | Selection, Transactions, Plugins | The state object and how it moves forward |
| The view component | Editable DOM, Data flow, Efficient updating, Props, Decorations, Node views | Showing a state and handling input in the browser |
| Commands | none | The command function shape, chaining, keymaps |
| Collaborative editing | Algorithm, The authority, The collab module | A central authority that rebases steps |

The guide tells the reader to take the chapters in order: "it is recommended to go through it in the order it is presented in, at least up to the view component section."

The reference is grouped as state (editor state, selection, plugin system), view (props, decorations), model (document structure, resolved positions, schema, DOM representation), and transform (steps, position mapping, transforms). It then lists commands, history, collab, keymap, inputrules, gapcursor, schema-basic, and schema-list as single sections.

The 13 examples are Basics, Dinos in the document, Friendly Markdown, Tooltip, Image upload, Schema from scratch, Writing your own menu, Foldable nodes, Embedded code editor, Linter, Editing footnotes, Track changes, and Collaborative editing. The index splits them into eight basic and five advanced.

## Volume

### Guide

| Chapter | Prose | Code | Total |
|---|---|---|---|
| Introduction | 1,067 | 299 | 1,366 |
| Documents | 1,838 | 231 | 2,069 |
| Schemas | 1,496 | 265 | 1,761 |
| Document transformations | 1,206 | 319 | 1,525 |
| The editor state | 973 | 342 | 1,315 |
| The view component | 1,768 | 761 | 2,529 |
| Commands | 611 | 111 | 722 |
| Collaborative editing | 572 | 327 | 899 |
| Total | 9,531 | 2,655 | 12,186 |

The mean chapter is about 1,500 words and the longest is 2,500. A typical subsection is 250 prose words and one code block.

### Reference

| Module | Words |
|---|---|
| prosemirror-model | 8,659 |
| prosemirror-view | 5,168 |
| prosemirror-transform | 3,786 |
| prosemirror-state | 3,269 |
| prosemirror-commands | 1,212 |
| prosemirror-schema-list | 747 |
| prosemirror-inputrules | 742 |
| prosemirror-collab | 322 |
| prosemirror-history | 318 |
| prosemirror-keymap | 275 |
| prosemirror-gapcursor | 250 |
| prosemirror-schema-basic | 80 |
| Total | 24,828 |

The page documents 741 members across 204 top-level items, about 33 words per member. It contains only three multi-line code blocks. The four core modules hold 21,000 of the 24,800 words.

### Examples

| Example | Prose | Code | Code lines |
|---|---|---|---|
| Basics | 345 | 179 | 22 |
| Dinos | 222 | 532 | 67 |
| Markdown | 185 | 295 | 42 |
| Tooltip | 349 | 332 | 37 |
| Image upload | 359 | 528 | 58 |
| Schema from scratch | 747 | 679 | 104 |
| Menu | 529 | 457 | 59 |
| Foldable nodes | 435 | 700 | 80 |
| Code editor | 680 | 1,170 | 145 |
| Linter | 373 | 892 | 107 |
| Footnotes | 461 | 912 | 121 |
| Track changes | 275 | 753 | 81 |
| Collab | 150 | 0 | 0 |
| Total | about 5,100 | 7,429 | 923 |

The average example is 390 prose words plus 570 code words in four blocks.

### Totals

| Part | Words |
|---|---|
| Guide | 12,200 |
| Reference | 24,800 |
| Examples | 12,500 |
| Front page, docs index, examples index | 730 |
| Changelog | 26,200 |

Hand-written teaching material, meaning the guide and the examples, is about 24,700 words. The reference is generated, and the changelog grows with every release.

## What they document

The guide gives full treatment to the document model, schemas, transforms and mapping, state and selection, plugins, decorations, node views, commands, and collaboration. That is the whole core.

Several packages get reference treatment only. The guide never mentions input rules, the gap cursor, the drop cursor, the basic schema, or list schema helpers in a chapter. Undo history gets one paragraph and one code block in the introduction. Keymaps appear in the introduction and the commands chapter. The menu, markdown, and drop cursor packages are not in the reference page at all, and the Basics example links them to their repositories. I did not read those repository READMEs.

The guide assumes the reader knows JavaScript modules and bundling, the browser DOM, and React-style props. It says so by comparison. A document is "a lot like the browser DOM, in that it is recursive and tree-shaped." Props are "a useful, if somewhat vague, term taken from React." It links out to Redux, React, and MDN for these.

Some things are deliberately left out or handed off.

- The introduction presents `prosemirror-example-setup` as "meant more as an example than as a production-level library" and tells readers to replace it with custom code.
- Node views are the escape hatch, and the guide says how they display "is entirely up to you."
- Production concerns for collaboration, such as discarding old steps and asynchronous transport, get one closing paragraph and a pointer to the collab demo source.
- There is no performance, accessibility, testing, or input-method chapter. Support questions go to the forum.

## How they present code

Guide samples are short fragments. The 43 blocks have a median of 7 non-blank lines and 25 words, a mean of 8.7 lines, and a maximum of 26. Repeated imports are marked with a comment such as "Omitted repeated imports." The samples build on one another within a chapter and are not standalone programs. The guide has no embedded demos.

Example pages are the runnable side. Each embeds a live editor, but the code shown is still fragments that assume page elements such as `#content` and `#editor` and a bundler with the npm packages installed. Blocks run 5 to 30 lines, most around 10. The two largest examples, the code editor and footnotes, run to about 145 and 120 lines across 8 blocks. The collab example shows no code and links to its source repository.

The reference is generated. Doc comments are extracted from the source with getdocs, and builddocs turns that output into HTML, per a forum answer from the author. The builddocs README says the tool "transforms code documented with getdocs-style doc comments into HTML." With a template, the build complains when the documented items and the template placeholders do not match, so a new export cannot be silently left out.

Cross-linking is dense in one direction. The guide holds 188 links to the reference, 140 of them unique, about one per 65 words. The reference links back to guide sections only 10 times, and its introduction says "For more introductory material, please see the guide." Examples link to the reference for a spec type and to a guide section for commands, and little else.

## Web-specific and transferable

| Topic | Where it appears | Verdict |
|---|---|---|
| Editable DOM, contenteditable behavior | Guide, 250 words | Web only |
| Efficient DOM updating, selection sync | Guide, 204 words | Web only |
| Node views and mark views | Guide 860 words, reference 820 | Web only in mechanism. The idea of custom rendering for a node transfers. |
| DOM parsing and serialization | Guide 457 words, reference about 1,850 | Web only. A native port needs clipboard and export formats instead. |
| Event handling props, DOM event map | Reference, part of 1,700 words | Mostly web only |
| Document model, fragments, slices, positions | Guide 2,069 words, reference about 3,800 | Transferable |
| Schema, content expressions, marks, attributes | Guide about 1,200 words, reference about 2,800 | Transferable |
| Steps, transforms, mapping, rebasing | Guide 1,525 words, reference 3,786 | Transferable |
| State, transactions, selection | Guide 1,315 words, reference 3,269 | Transferable |
| Commands, keymaps | Guide 722 words, reference about 1,500 | Transferable |
| Plugins, plugin state | Guide about 550 words, reference about 730 | Transferable |
| Decorations | Guide 514 words | Concept transfers, rendering differs |
| History | One guide paragraph, reference 318 | Transferable |
| Input rules | Reference 742 | Transferable |
| Collaboration | Guide 899, reference 322 | Transferable |

About 1,800 guide words, roughly 15 percent, are DOM-only. The clearly DOM-only part of the reference is about 2,700 words, and with the DOM-facing halves of `EditorView` and `EditorProps` it reaches about 5,000, or 20 percent. The rest is concept material a native port must also explain.

## Implications for Proseframe

ProseMirror's guide is the best size guide, because it covers the same concepts. Proseframe replaces the DOM view chapter with front ends and adds stores. The existing README is 602 words and getting-started is 2,237 words across four pages, which already matches ProseMirror's front page and introduction in scale.

### What to document, in order

1. Home and getting started, which exist.
2. A guide of eight pages in ProseMirror's order (documents, schema, transforms, state, commands, plugins, collaboration), with the view chapter replaced by one on how a front end drives the editor. Stores have no ProseMirror counterpart, so they share a page with collaboration.
3. A small examples set.
4. A short reference overview that points at rustdoc.
5. One changelog.

### Targets

| Part | Pages | Words per page | Total words |
|---|---|---|---|
| Home and getting started | 5 (exist) | 220 to 850 | 2,800 |
| Guide | 8 | 900 to 1,400 | 9,000 to 9,500 |
| Examples | 5 | 250 to 450 prose plus 30 to 80 code lines | 4,000 including code |
| Reference overview | 1 | 400 to 600 | 600 |
| Changelog | 1 | 30 to 60 per release | grows |
| Total hand-written | about 20 files | | about 16,500 to 17,000 |

That is about two thirds of ProseMirror's 24,700 hand-written teaching words. The web-only 1,800 words are gone and the example set is smaller.

Suggested guide pages and sizes in words are overview and mental model 900, documents and schema 1,400, transactions, steps and mapping 1,300, selection and state 1,000, commands, keymaps and input rules 1,200, plugins and history 1,000, stores and collaboration 1,300, and front ends 1,200.

### Rules that keep volume down

- Split any page over 1,500 words. ProseMirror's longest chapter, the view component at 2,500 words, has six subsections and is the one most worth splitting.
- Keep code blocks to 12 lines or fewer, with a median near 7, and two to four per page. Show fragments in the guide and put anything longer than 30 lines in an example.
- Do not hand-write a reference. ProseMirror's reference is generated and runs about 33 words per member. Doc comments on public items at 25 to 40 words, with an example only where the call is not obvious, match that coverage.
- Link from the guide to rustdoc at about one link per 100 words, and from each rustdoc module back to its guide page.
- Skip an FAQ, troubleshooting page, and per-feature pages for history, keymaps, input rules, and lists. ProseMirror covers these in reference text only, and the guide never mentions input rules.
- Give input methods, accessibility, and testing one paragraph of 100 to 150 words each. ProseMirror's guide has none of them, but the Proseframe README advertises the first two.

Five example pages are enough. Candidates are a custom node, a custom mark or schema, a command with a keymap, an input rule, and swapping a store or merging two replicas. These map to ProseMirror's Dinos, Schema, Basics, and Collab examples, and getting-started already covers the Basics case.

## Sources

- https://prosemirror.net/
- https://prosemirror.net/docs/
- https://prosemirror.net/docs/guide/
- https://prosemirror.net/docs/ref/
- https://prosemirror.net/docs/changelog/
- https://prosemirror.net/docs/ref/version/
- https://prosemirror.net/examples/
- https://prosemirror.net/examples/basic/
- https://prosemirror.net/examples/dino/
- https://prosemirror.net/examples/markdown/
- https://prosemirror.net/examples/tooltip/
- https://prosemirror.net/examples/upload/
- https://prosemirror.net/examples/schema/
- https://prosemirror.net/examples/menu/
- https://prosemirror.net/examples/fold/
- https://prosemirror.net/examples/codemirror/
- https://prosemirror.net/examples/lint/
- https://prosemirror.net/examples/footnote/
- https://prosemirror.net/examples/track/
- https://prosemirror.net/examples/collab/
- https://discuss.prosemirror.net/t/what-is-prosemirror-using-for-generating-javascript-documentation/1328
- https://github.com/marijnh/builddocs
- crates/proseframe/README.md and crates/proseframe/docs/getting-started/*.md in this repository
