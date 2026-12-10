# TipTap documentation inventory

Research for the Proseframe docs. Read-only survey of the official TipTap docs at tiptap.dev/docs, taken 2026-10-11.

## Method and caveats

I read the site's `llms.txt` page index, then fetched about 45 representative pages through the `.md` endpoint every page exposes. A small summarizing model returned heading lists, code-block counts and prose word counts. I did not count words with a tool, so treat every word count as plus or minus 25 percent and every code-line count as rough. Pages I did not fetch are estimated from siblings, and I say so where it matters. The markdown endpoint shows live demos as a link to `embed.tiptap.dev`, so I cannot say how demos look inline on the HTML page.

## 1. Structure

The top navigation has Docs, Guides, Examples and UI Components. Inside Docs, the sidebar groups products by feature. Only Editor is the open-source editor. The rest (AI Toolkit, Collaboration, Comments, Compare, Composable Docs, Conversion, Pages, Snapshots, Tracked Changes) are hosted products, each with its own `getting-started/overview`, so a reader never needs them to learn the editor.

### Editor section

| Group | Pages | Purpose |
|---|---|---|
| Getting started | 14 | Overview, install index, 9 framework installs, configure, styling, custom menus |
| Core concepts | 8 | Introduction, nodes and marks, schema, extensions, decorations, keyboard shortcuts, persistence, ProseMirror hand-off |
| API reference | 74 | Editor class, events, input and paste rules, decorations, node positions, utilities (7), commands (60) |
| Custom extensions | 15 | Create new (extension, node, mark), extend existing, node and mark views each in vanilla, React and Vue |
| Extensions catalog | 85 | 11 marks, 28 nodes, 42 "functionality" pages, 4 category overviews |
| Markdown | 17 | A separate package with install, API, advanced usage and four guides |
| Total | 213 | |

The install pages cover vanilla JavaScript, React, Next.js, Vue 3, Vue 2, Nuxt, Svelte, Alpine.js and PHP. Angular and Solid are community repositories with no official page. The commands reference is the largest group, with 55 one-command pages (5 content, 5 list, 28 node and mark, 13 selection, 4 loose) under an overview.

### Outside the editor section

| Section | Pages | Notes |
|---|---|---|
| Guides | 30 | 8 migrate-from-X, 2 upgrade, 3 decorations (one per framework), the rest topical |
| Examples | 25 | Index plus 9 basics, 9 advanced, 6 experiments |
| Collaboration | at least 14 | Install, authenticate, provider events, documents, snapshots, REST API, operations |
| Hocuspocus | 31 | Open-source Yjs server and provider: install, config, 8 server extensions, hooks, guides |
| UI components | about 80 | Prebuilt React toolbar and menu components plus a CLI |

### Extension page template

Every mark and node page follows one skeleton: Install, Settings, Commands, Keyboard shortcuts, Source code. Install is one `npm install` line. Settings and Commands get an H3 per item, a sentence and a snippet. Keyboard shortcuts is a three-column table (command, Windows/Linux, macOS). Source code links to the package folder. Heading's page states its input rule in one sentence: typing `#` at the start of a line makes a heading.

Pages with many options grow more H3s. The Table page has 8 settings and 18 commands, each a heading, a sentence and one line of code.

StarterKit is the bundle variant. It lists included extensions in three groups (11 nodes, 6 marks, 5 extensions), shows disabling one with `false`, and does not repeat per-extension options. It states "Tiptap does not allow two extensions with the same `name` property."

## 2. Volume

Counts are prose words excluding code, from the fetch summaries.

| Page type | Page | Prose words | Code blocks, lines |
|---|---|---|---|
| Overview | getting-started/overview | 400 to 450 | 0 |
| Framework install | React | 500 | 8, about 140 |
| Framework install | Vue 3, Svelte, vanilla JS | 350 to 400 | 5 to 6, 90 to 240 |
| Concept | Introduction | 350 | 1, 20 |
| Concept | Schema | 1,400 | about 30, about 250 |
| Concept | Persistence | 275 | 5, 59 |
| Extension | Bold, Heading | 150 | 5, 9 to 11 |
| Extension | Table | 350 to 400 | 22, 45 |
| Extension | StarterKit | 150 | 4, 55 |
| Command | setContent | 140 | 1, 30 |
| API reference | Editor class | 800 | 34, about 210 |
| API reference | Events | 120 plus a 12-row table | 4, 140 |
| Custom extension | Extension API | 1,400 to 1,500 | 31, 467 |
| Custom extension | Node API | 900 to 1,000 | 20, 170 |
| Guide | Performance, output formats, accessibility, upgrade, migration | 500 to 900 | 2 to 13, 14 to 217 |
| Example | Default text editor | about 50 | 0, demo link only |
| Collaboration | Collaboration extension | 350 | 6, 13 |
| Collaboration | Install (Cloud) | 700 | 7, 146 |
| Collaboration | Hocuspocus editing guide | 1,450 | 17, 210 |

Totals, with assumptions stated:

- Editor section excluding the catalog: 128 pages, about 40,000 words. I measured about 30 of them. Commands are assumed at 140 words each (about 7,700 words) and the 17 Markdown pages at 500 each.
- Extensions catalog: 85 pages, about 16,000 words at an average of 190.
- Guides: 30 pages, about 19,000 words.
- Collaboration and Hocuspocus: about 45 pages, about 20,000 words.
- Open-source material in total: about 95,000 words over roughly 350 pages, before UI components and hosted products.

## 3. What they document

Guide treatment, meaning prose that argues or sequences steps, goes to install, configuring, styling, persistence, output formats, performance, accessibility, upgrades, migrations and collaboration. Commands, events, editor settings, extension options and shortcuts are reference only.

Commands. One overview page explains execute, chain, chain inside custom commands, inline commands, dry run with `can()`, `try` and writing your own. It lists built-ins in four tables of name and one-line description. Each command also gets its own page (Parameters, Examples, about 140 words) that mostly repeats the table row.

Keyboard shortcuts and input rules. One concept page has four shortcut tables with 36 rows, and each extension page repeats its own rows. Customizing is one 20-line example. One input-rule page of about 460 words covers `markInputRule` and `nodeInputRule` with two 12-line examples and omits the text-block and wrapping helpers.

Schema, nodes and marks. A 185-word page gives the node versus mark difference. The 1,400-word schema page gives each node and mark property an H3 and a short snippet. Content expressions get one commented code block, not a grammar. A separate guide covers invalid-schema handling, and the FAQ warns that "content which does not conform to the schema WILL BE LOST."

Editor instance and events. The Editor page has an H3 per setting (14), method (15) and property (5), each with a sentence and a one-line example. No entry has a type signature. Events are a 12-row table plus three ways to listen (constructor option, `editor.on`, inside an extension).

Custom extensions. This is the deepest part, about 9,700 words over 15 pages by my estimate. The Extension API page has an H3 per hook (`addOptions`, `addStorage`, `addCommands`, `addInputRules`, `addProseMirrorPlugins`, `addGlobalAttributes` and more). Node and Mark pages do the same for schema options. "Extend existing" is about 950 words with 22 snippets.

Per-framework integration. TipTap has a framework-free core and thin packages per framework. Every install page has the same arc: create a project (optional), install three packages, write a component, add it to the app, next steps. React adds `EditorContext`, `useEditorState`, SSR and re-render performance. Vue shows three component styles, Svelte two syntaxes, and vanilla JS a CDN version. Framework variants recur in node views, mark views, drag handle and decorations guides, several of them copies with the framework swapped. The vanilla page states the stance in one line: "Tiptap is headless, so it doesn't ship with a built-in toolbar."

Collaboration. The editor-side extension page is small: three settings (`document`, `field`, `fragment`), two commands (`undo`, `redo`), a shortcut table, and a note to disable the built-in undo. It installs `yjs`, `y-protocols` and `@tiptap/y-tiptap` without explaining them. Yjs concepts are delegated, with about 270 words on "What is Y.js?" in the Hocuspocus overview. The output guide says Yjs "needs its stored change history to merge edits," so JSON alone cannot be the source of truth. The 1,450-word collaborative-editing guide covers providers (WebRTC, WebSocket, IndexedDB offline), carets, document names and schema updates.

The paid split is explicit. The Cloud install page needs a trial, a dashboard environment, a JWT and a private registry package. The open-source path (`@hocuspocus/provider`, `@hocuspocus/server`) has its own docs folder.

## 4. How they present code

Samples are short. Extension pages hold 5 to 22 blocks of 1 to 7 lines, usually one call or one option. Concept and API pages run 5 to 35 blocks of 3 to 25 lines. Complete files appear on install pages and a few guides, where a 25 to 65 line `Tiptap.tsx` is followed by the `App.tsx` that mounts it. Skeleton snippets with placeholder comments are common on extension-authoring pages. The vanilla page is the outlier, with a 170-line HTML file.

Live demos live on `embed.tiptap.dev`. Extension pages carry one "Interactive demo" link, and example pages are about 50 words around a demo.

The API reference is headings plus prose. Settings, methods and properties each get an H3, a sentence and a snippet. Tables appear only for events, shortcuts, props and a few parameter lists, with no type signatures.

Many packages are handled by bundles. Install pages ask for three packages (`@tiptap/react`, `@tiptap/pm`, `@tiptap/starter-kit`). Each extension page then repeats its own `npm install`, and StarterKit, ListKit, TableKit and TextStyleKit exist to avoid that. The same install line, shortcut table and "Source code" link appear on dozens of pages.

The fetch summaries also reported drift, which I did not verify. The Node API page uses `Mark.create` in some node examples, and the persistence page names `useEffect` while its code uses `useMemo`. More pages mean more places for copies to diverge.

## 5. Web-specific versus transferable

| Content | Transfers to Rust | Why |
|---|---|---|
| Nodes, marks, schema, content expressions | Yes | The document model is the product |
| Commands, chaining, dry run, transactions | Yes | Same semantics |
| Extension hooks (options, storage, commands, shortcuts, input and paste rules) | Yes | The extension story |
| Events, decorations, node positions | Yes | Same ideas |
| Persistence, invalid-schema handling, accessibility principles | Yes | Store-shaped, but the rules carry over |
| Collaboration extension settings (document, field, own undo) | Yes | Maps onto a store choice |
| Install flows, npm, CDN, SSR, Next, Nuxt | No | Cargo features replace them |
| `parseHTML`, `renderHTML`, `HTMLAttributes`, CSS, Tailwind | No | DOM only |
| React re-render performance, spellcheck, XSS notes | No | Browser only |
| WebRTC and WebSocket providers, JWT tokens, registry access | No | Transport and billing |
| UI component kit, CLI, hosted product docs | No | Separate products |

## 6. Implications for Proseframe

TipTap's volume comes from three multipliers Proseframe lacks. It has nine install pages where Proseframe has three, 55 command pages and 85 extension pages that are mostly one table row each, and it triples framework-specific guides. Proseframe can cover the same ground in about one tenth of the pages.

### Target size

Aim for 30 pages (range 24 to 34) and about 17,000 words (range 13,000 to 21,000), roughly one fifth of TipTap's open-source words. The five pages already written total about 2,800 words.

| Group | Pages | Words per page | Group total |
|---|---|---|---|
| Home and getting started (written) | 5 | 250 to 900 | 2,800 |
| Concepts: document model, marks and blocks, commands, selection and positions, stores, front ends | 6 | 250 to 900 | 3,500 |
| Feature pages for blocks and marks with real options | 7 | 120 to 400 | 2,000 |
| Reference tables: commands, shortcuts and input rules, events, config | 4 | 300 to 1,000 | 2,500 |
| Guides | 6 | 500 to 1,000 | 4,000 |
| Stores: per store, conformance | 3 | 400 to 900 | 1,800 |
| Total | 31 | | about 16,600 |

Hand-write no type signatures. Rustdoc covers them, and TipTap's own Editor page has none.

### Feature page template

Borrow the extension template, about 150 words and five blocks. Replace Install with how to turn the feature on, since Proseframe is one crate with Cargo features.

1. One sentence on what it does.
2. How to turn it on, one snippet.
3. Options, one H3 each with a sentence, the default and a snippet.
4. Commands, one H3 each with a one-line call.
5. Keyboard shortcuts, a table with macOS and Windows/Linux columns.
6. Input rules, a sentence or short table. TipTap buries these in prose, so give them a row.
7. Stored shape, naming the node or mark types a store sees.
8. Source link.

Do not give a page to bold, italic, underline, strikethrough or code. One "Marks" page with a row per mark (command, shortcut, input rule, stored name) replaces five TipTap pages in under 400 words. Spend a page only where there are options or surprising behavior, such as tables, links, lists, code blocks and headings.

### Front-end page template

Borrow the React and Vue install shape: requirements, the Cargo feature (one TOML block), one complete file, placing it in a layout, reading editor state to drive a toolbar, long-document performance, known gaps, next steps. Keep each page at 400 to 900 words with at most 3 code blocks and 70 lines of Rust. The existing GPUI page at 850 words is at the top of that range. Show a complete file once and fragments after it.

### Stores

TipTap spends 350 words on the editor-side extension and defers CRDT concepts to Yjs. Proseframe's stores are a core feature, so give them three pages, but copy the split. One section list per store (what it is, how to enable it, what it guarantees, known gaps), one shared page for the conformance cases, and links to Automerge and Yrs for theory.

### Leave out

- Per-command pages. One table of up to 55 rows does the job, as TipTap's overview already does.
- Per-mark pages for trivial marks.
- Migration guides from many editors. Keep one page of 500 to 900 words mapping ProseMirror and TipTap names to Proseframe names.
- Framework-by-framework copies of the same guide.
- Install, SSR, CSS, Tailwind, TypeScript, spellcheck and XSS pages.
- A changelog page, since `CHANGELOG.md` exists.
- An examples gallery, since an `examples/` directory exists.
- A UI component kit, unless Proseframe ships one.

### Keep, in priority order

1. A concept page that defines node, mark, schema and command in under 400 words with one example, as TipTap's introduction does at 350.
2. A commands table with chain and dry-run semantics, about 700 words.
3. A custom node and mark guide of 900 to 1,500 words. TipTap's Extension and Node API pages total about 2,400 words and 640 code lines, which shows where authors spend time.
4. An events table of 12 or fewer rows with one registration example.
5. Persistence and the stored format, 275 to 900 words.
6. One accessibility page of 500 to 600 words that states Proseframe's real screen reader limits, as TipTap's gotchas list does.

## Sources

- https://tiptap.dev/docs
- https://tiptap.dev/docs/llms.txt
- https://tiptap.dev/docs/editor/getting-started/overview
- https://tiptap.dev/docs/editor/getting-started/install
- https://tiptap.dev/docs/editor/getting-started/install/react.md
- https://tiptap.dev/docs/editor/getting-started/install/vue3.md
- https://tiptap.dev/docs/editor/getting-started/install/svelte.md
- https://tiptap.dev/docs/editor/getting-started/install/vanilla-javascript.md
- https://tiptap.dev/docs/editor/getting-started/configure.md
- https://tiptap.dev/docs/editor/getting-started/style-editor.md
- https://tiptap.dev/docs/editor/core-concepts/introduction.md
- https://tiptap.dev/docs/editor/core-concepts/schema.md
- https://tiptap.dev/docs/editor/core-concepts/nodes-and-marks.md
- https://tiptap.dev/docs/editor/core-concepts/keyboard-shortcuts.md
- https://tiptap.dev/docs/editor/core-concepts/persistence.md
- https://tiptap.dev/docs/editor/core-concepts/prosemirror.md
- https://tiptap.dev/docs/editor/api/editor.md
- https://tiptap.dev/docs/editor/api/events.md
- https://tiptap.dev/docs/editor/api/commands.md
- https://tiptap.dev/docs/editor/api/commands/content/set-content.md
- https://tiptap.dev/docs/editor/api/input-rules.md
- https://tiptap.dev/docs/editor/api/decorations.md
- https://tiptap.dev/docs/editor/extensions/overview.md
- https://tiptap.dev/docs/editor/extensions/marks/bold.md
- https://tiptap.dev/docs/editor/extensions/nodes/heading.md
- https://tiptap.dev/docs/editor/extensions/nodes/table.md
- https://tiptap.dev/docs/editor/extensions/functionality/starterkit.md
- https://tiptap.dev/docs/editor/extensions/functionality/collaboration.md
- https://tiptap.dev/docs/editor/extensions/custom-extensions/create-new.md
- https://tiptap.dev/docs/editor/extensions/custom-extensions/create-new/extension.md
- https://tiptap.dev/docs/editor/extensions/custom-extensions/create-new/node.md
- https://tiptap.dev/docs/editor/extensions/custom-extensions/extend-existing.md
- https://tiptap.dev/docs/editor/extensions/custom-extensions/node-views/react.md
- https://tiptap.dev/docs/guides/performance.md
- https://tiptap.dev/docs/guides/output-json-html.md
- https://tiptap.dev/docs/guides/faq.md
- https://tiptap.dev/docs/guides/accessibility.md
- https://tiptap.dev/docs/guides/upgrade-tiptap-v2.md
- https://tiptap.dev/docs/guides/migrate-from-slate.md
- https://tiptap.dev/docs/examples/basics/default-text-editor.md
- https://tiptap.dev/docs/collaboration/getting-started/overview.md
- https://tiptap.dev/docs/collaboration/getting-started/install.md
- https://tiptap.dev/docs/hocuspocus/getting-started/overview.md
- https://tiptap.dev/docs/hocuspocus/guides/collaborative-editing.md
