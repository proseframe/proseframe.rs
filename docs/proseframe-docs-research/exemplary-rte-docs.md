# What ProseMirror and TipTap teach about writing editor docs

This report reads both sites as writing. I downloaded the pages, counted words, headings and code blocks, and read the guide, concept, reference and example pages in full or in large part. Figures are from the pages as they stood on 2026-10-11.

## 1. The reading path

ProseMirror's guide is one page of about 10,850 words with 43 headings. Its first paragraph tells the reader how to use it: read in order, at least up to the view component. The first code appears about 400 words in, after a list of the four essential modules. The reader has "a basically working editor" about 1,050 words in, after five sections of 140 to 200 words each, and each section adds one thing to the same editor. A reader can finish that path in one sitting without leaving the page.

TipTap takes four pages. The docs home (about 550 words) and the Overview (about 470 words) contain no code. The Install page is a 100-word index of eleven frameworks. The React page opens with a shell command, and the first TipTap code arrives after roughly 1,400 words of reading. The promise on the first page is "Build a rich-text editor that fits your product with exactly the features you need." That is a claim about the product, and the page never says what the reader will have done by the end.

ProseMirror's path is shorter and more honest, but it assumes you stay on the page. TipTap's pages work alone, which suits agents, and its React page gives a complete, pasteable file. Proseframe can combine both: one complete first program early, then small additions.

## 2. Page anatomy

ProseMirror's guide sections run 100 to 670 words, with a median near 220. Headings stop at h3. Code is about 11% of the words. Each section opens with a plain statement of what it covers, and several close by naming what was left out.

TipTap pages range from 190 words (Nodes and Marks) to 2,150 words (Schema, with 36 headings down to h4). Concept pages are short and light on code. Task pages such as the React install are 40% code. Extension pages share one skeleton (Install, Settings, Commands, Keyboard shortcuts, Source code), which makes each easy to scan and each reliably complete. Every page ends with "Previously", "Next up" and "Was this page helpful?" links.

Pages are mostly self-contained in TipTap and mostly not in ProseMirror. ProseMirror's later sections lean on earlier ones, which is acceptable only because the guide is one scrollable page.

## 3. Explanation style

ProseMirror puts reasons before mechanics. The transforms section asks the question the reader is already asking:

> "Why can't we just mutate the document and be done with it?"

It answers with four short reasons (clarity, undo, collaboration, plugins) before it describes a single step. The same guide anchors unfamiliar ideas in something known, then says where the comparison stops. Nodes are "values, not stateful objects", explained through the number 3. The comparison does work, and the reader leaves with a rule they can apply.

It also states the cost of its design up front:

> "As such, this is more of a Lego set than a Matchbox car."

That sentence filters its own audience in one line. Compare it with TipTap's "Why pick Tiptap?" section, which lists benefits and filters no one.

TipTap's best explanation is the Schema page opening, which leads with the consequence and then gives the diagnostic:

> "This schema is very strict. You can't use any HTML element or attribute that is not defined in your schema."

It then shows that pasting `<strong>` without a handler yields plain text, and names the `contentError` event and `enableContentCheck` option that reveal it. TipTap's weaker concept pages summarize and link out. The Concepts introduction gives four lines each to Structure, State, Content and Extensions. The Nodes and Marks page is 190 words and restates, under the same "Differences" heading, what the Schema page says again.

## 4. Code samples

ProseMirror samples are fragments that build on each other. The first is five lines. Later ones begin with "(Omitted repeated imports)" and show only what changed. The reader assembles the whole editor in their head, which works because the pieces are small. Comments explain intent rather than syntax. In the dino example, "Brontosaurs are still the default dino." tells you a decision, not a line's effect.

TipTap samples are complete and repeated. The Editor Instance page has 34 code blocks, and many wrap one changed line in five or six identical import lines. The React page does one thing well by naming the file in a first-line comment (`// src/Tiptap.tsx`), so the reader never wonders where it goes. The Commands page does another thing well by showing the wrong form beside the right one with "Doesn't work:" and "Does work:" comments.

ProseMirror also narrates the state of the program between steps:

> "The editor isn't very usable yet. If you press enter, for example, nothing happens, because the core library has no opinion on what enter should do. We'll get to that in a moment."

That passage prevents a reader from thinking they made an error. Proseframe's steps should do the same.

## 5. Reference material

ProseMirror's reference is one page of about 22,000 words, organized by module, with a class heading, then members. Each member is a signature in a code span followed by one paragraph, with parameters nested under it. The best entries state behavior and defaults:

> "Dispatch a transaction. Will call `dispatchTransaction` when given, and otherwise defaults to applying the transaction to the current state and calling `updateState` with the result."

The worst say nothing, such as `dispatchEvent`, whose entire description is "Used for testing." Entries almost never carry examples, because the guide does. Linking is lopsided. The guide links to the reference 188 times and the reference links back to the guide about 10 times. IDs are stable and readable (`state.EditorState.apply`), so deep links survive.

TipTap's reference mixes forms. The Commands page ends with tables of command name and half a sentence, such as "Insert a node or an HTML string at a specific position." Arguments are not in the table. The list also sits at the end of a 1,200-word page, so a reader looking for it scrolls past the how-to first. Settings pages such as Editor Instance do better: one heading per option, a sentence, a default, and a sample. Extension pages show "Default: `[1, 2, 3, 4, 5, 6]`" in the same place every time.

## 6. Honesty and limits

ProseMirror is direct about what will go wrong. Of mutating shared nodes it says "this is not supported, and will cause things to break, because they are almost always shared between multiple data structures. So be careful!" It gives the reason and the consequence in one sentence. The collaboration section closes by saying what the example omits (real network channels and trimming the step list). The guide also says of its `prosemirror-example-setup` package that it is "meant more as an example than as a production-level library", which tells the reader which code to replace.

ProseMirror's changelog is per package and dated, and it uses a "Breaking changes" heading that gives the old name, the new name and how long the old one keeps working. It is one page of about 27,700 words.

TipTap flags new features inline with "(New in v3)", labels experimental features ("Experimental feature; the API may change"), and ships a v2 to v3 guide with diff-formatted before and after imports. Those are good. The weakness is that product tiers leak into the open-source docs. Cloud, Pro and trial copy sit beside the MIT-licensed parts, so a reader has to work out which words apply to them.

## 7. Navigation and findability

ProseMirror has three docs entry points (guide, reference, examples), no search box and a "Contents" toggle. Its strength is the stable anchor. A reader or agent who knows the symbol name can guess the URL fragment. It has no llms.txt (404).

TipTap has a grouped sidebar, Cmd-K search, "Copy markdown" and "Ask AI" buttons on each page, and a markdown copy at the same URL with `.md` appended. It also serves `/llms.txt` (5 KB) and `/docs/llms.txt` (141 KB, 773 lines, one line per page with a description). For an agent, that index is the single most useful navigation device either site has. A line such as "[How to upgrade Tiptap v2 to v3](...): Upgrade your Tiptap v2 project to version 3" lets an agent choose a page without opening ten.

## 8. Anti-patterns, by page

- TipTap Overview has a "Why pick Tiptap?" section and a 30-day trial block with a "Start trial" button before any code. Marketing inside docs costs the reader time on every visit.
- TipTap Install is a 100-word page of eleven links. Its "Next up" link goes to Vanilla JavaScript, because it follows sidebar order and not the reader's path.
- TipTap React has a "New: React Composable API" callout in the middle of the tutorial and an "Alternative: Composable React API" section at the end, so one pitch appears twice. Its prose says "If you use the `EditorProvider`", the code defines `EditorContext.Provider`, and the next line warns that the hook "won't work if you use the `useEditor` hook", which is the hook the sample uses. A reader cannot tell which is wrong.
- TipTap Commands opens with "a ton of commands" and detours with "I know, that sounds crazy, but let's look at an example". Both are filler.
- TipTap Nodes and Marks is 190 words and duplicated on Schema. Schema is 2,150 words with 36 headings.
- TipTap Editor Instance repeats imports in 34 samples.
- ProseMirror's Introduction spends a paragraph explaining what a bundler is. The reader of an editor guide does not need it.
- ProseMirror's guide is one 10,850-word page with no search, so an agent given the URL has to ingest all of it to answer one question.
- Some ProseMirror reference entries only restate the signature.

## 9. Style guide for Proseframe's docs

Page shape

1. Write one page per concept or task, between 300 and 900 words, because TipTap's 190-word and 2,150-word pages are both hard to use.
2. Open each page with one or two sentences saying what the reader will have or know by the end, as the ProseMirror guide and the TipTap React page do.
3. Keep each page readable alone by restating the names it needs in a clause and linking, because agents read single pages and TipTap's `.md` endpoints encourage that.
4. Never ship a page that only links onward, and where a hub is needed give each link a sentence on when to pick it, since TipTap's Install page is 100 words of bare links.
5. Close with what the page left out and the one next page worth reading, not a list of five links.

Headings

6. Write headings in sentence case as the thing or task a reader would search for, stop at h3, and avoid pitch questions like "Why pick Tiptap?".
7. Give every page of the same kind the same sections in the same order, as TipTap's extension pages do.

Samples

8. Put the first complete program, `Cargo.toml` and source file, in the first 150 words of the first page, because TipTap's reader waits about 1,400 words and ProseMirror's about 400.
9. Name the file in a first-line comment for every complete sample, as TipTap's React page does.
10. After the first program, show only what changes and say "imports omitted", as ProseMirror does, instead of repeating import blocks in 34 samples.
11. Comment on the decision or the surprise, not the syntax, as in ProseMirror's dino example.
12. When a mistake is common, put the wrong form next to the right form with "Doesn't work" and "Does work" comments, as TipTap's Commands page does.
13. After each step, say what the editor does now, including when it does little, as ProseMirror does after its first editor.

Explanation

14. Give the problem or question before the mechanism, then the reasons in short sentences, as in ProseMirror's "Why?" section.
15. Explain a new idea with one comparison the reader already knows and say where it stops fitting.
16. Define each term once, in a vocabulary table, and use that word everywhere, because TipTap's prose and code disagree on "EditorProvider" and "EditorContext.Provider".

Reference

17. Write each symbol as a signature, a paragraph of what it does, its default, and the edge case, as ProseMirror's `dispatch` entry does, and never write "Used for testing."
18. Use tables for enumerable options (name, type, default, effect) and paragraphs where behavior needs explaining.
19. Give every public symbol a stable anchor, link to it from the guide on first use, and link back from the reference to the explaining page, because ProseMirror links 188 one way and 10 the other.

Limits and tone

20. Put each limit where the reader will hit it, with the symptom and how to detect it, as TipTap's Schema page does with `contentError`.
21. Say what is unsupported and what breaks, in one sentence with the reason, as ProseMirror does for mutating nodes.
22. Mark stability and the version an item arrived in on the page that documents it, and write breaking changes as old and new pairs.
23. Keep sales copy, trial banners and "why pick us" out of docs pages, since the homepage owns that job and TipTap's Overview shows the cost of mixing them.
24. Cut jokes and asides, such as "I know, that sounds crazy", because they add words and no facts.
25. Publish a markdown copy of each page and an index file with one described line per page, which TipTap does and ProseMirror lacks.

## Notes on the current Proseframe drafts

The GPUI page already follows several rules. It opens with what the reader will have (rule 2), gives the reason the GPUI versions must match, and states a limit where the reader hits it ("Undo history isn't saved with the document", rule 20). Three things break the rules above. The getting-started pages contain 17 `TODO` links (8 each in `gpui.md` and `egui.md`, 1 in `other-frameworks.md`), and three "Draft note" blockquotes are visible to readers. The GPUI page also puts the dependency options ahead of any editor code (rule 8), and its "Make it yours" list uses bold labels.

## Sources

- https://prosemirror.net/docs/
- https://prosemirror.net/docs/guide/
- https://prosemirror.net/docs/ref/
- https://prosemirror.net/docs/changelog/
- https://prosemirror.net/examples/
- https://prosemirror.net/examples/basic/
- https://prosemirror.net/examples/dino/
- https://prosemirror.net/llms.txt (404)
- https://tiptap.dev/docs
- https://tiptap.dev/docs/editor/getting-started/overview
- https://tiptap.dev/docs/editor/getting-started/install
- https://tiptap.dev/docs/editor/getting-started/install/react
- https://tiptap.dev/docs/editor/core-concepts/introduction
- https://tiptap.dev/docs/editor/core-concepts/schema
- https://tiptap.dev/docs/editor/core-concepts/extensions
- https://tiptap.dev/docs/editor/core-concepts/nodes-and-marks
- https://tiptap.dev/docs/editor/api/commands
- https://tiptap.dev/docs/editor/api/editor
- https://tiptap.dev/docs/editor/extensions/nodes/heading
- https://tiptap.dev/docs/editor/extensions/functionality/starterkit
- https://tiptap.dev/docs/guides/upgrade-tiptap-v2.md
- https://tiptap.dev/llms.txt
- https://tiptap.dev/docs/llms.txt
