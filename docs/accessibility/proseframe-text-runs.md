# Proseframe: the editor's text for assistive technology

Fixes made on 2026-11-13 to the text runs Proseframe gives the platform.
Each defect was seen in the real accessibility tree of the running app.

## What was wrong, and what changed

1. **Runs were reported in the wrong place (GPUI).** The runs are laid out
   in the window's logical pixels. AccessKit's coordinates are device
   pixels: `accesskit_macos` divides every rectangle by the window's
   backing scale (`util.rs`, `to_ns_rect`), and GPUI writes its own nodes'
   bounds as logical times the scale factor (`gpui/src/element.rs`). So on
   a 2x display every run sat at half its place. In the source-coding
   story the editor was at 320,76 and its first run at 180,58, which is
   its real place, 360,116, halved. Now the GPUI front end scales each
   run's bounds, character positions and widths, and each named inline's
   bounds, by `Window::scale_factor()` (`accesskit_runs::node_rect`). The
   egui front end was already right. egui puts a `scale(pixels_per_point)`
   transform on its root node, so its nodes are in points, and it passes
   a scale of 1.
2. **Paragraphs ran together.** `accesskit_consumer`'s text model joins
   run values with nothing between them, ends a line at a run with no
   `next_on_line`, and ends a paragraph at a line end whose value ends with
   `\n`. Now each block's last run ends with a zero-width `\n`, except the
   last exposed block's (`TextRunNode::ends_paragraph`). That `\n` maps to
   the block's end, so the selection, `SetTextSelection`, word starts and
   character lengths stay exact. Soft-wrapped rows get nothing. The
   platform now reads `…lorem.\nSpeaker B…`. The invariant is in
   `crates/proseframe/src/view/a11y.rs`, "Line and paragraph ends".
3. **Zero-size empty runs.** These were block atoms: a rule, an image
   block, or Meaning's speaker label, which is a block atom before each
   turn. Each one got a run with no text and no width. A block atom now
   has no run. What it says belongs to its own node, for example a hosted
   element. A selection on it is reported at the start of the text after
   it. An empty paragraph keeps its run: a `\n` with the row's place and
   height (its width is 0) where a caret can sit.
4. **The editor's value read empty.** `accesskit_consumer` derives a
   value from the runs only for a single-line input
   (`node.rs`, `write_value`: `supports_text_ranges() && !is_multiline()`).
   A multiline input reads its value from the node. This was ours to set.
   Both front ends now set the node's value to `A11ySnapshot::text()`,
   which is the runs' values joined, while the editor is a text input.

## What each change costs the adapters

Checked in the code: `src/view/a11y.rs`, `src/view/accessible.rs`,
`src/accesskit_runs.rs`, `src/gpui/a11y.rs`, `src/gpui/view.rs` and
`src/egui/a11y.rs`.

| Change | Store adapters | Front-end adapters |
|---|---|---|
| Runs scaled to the platform's coordinates | None | Pass the window's scale to the shared mapping. GPUI: `push_children(builder, frame, scale)` takes a new argument. egui passes 1. A third-party front end that builds nodes from `text_runs_with_tables` multiplies bounds, character positions and widths itself when its platform uses device pixels. |
| Paragraph ends (`\n`, `ends_paragraph`) | None | Nothing to do: the runs carry it. `TextRunNode` has a new public field, so code that builds one with a struct literal sets `ends_paragraph`. |
| No run for a block atom | None | Nothing to do through `Bound::a11y_snapshot`. The public `text_runs` / `text_runs_with_tables` have no schema, so they still give a block atom an empty run. |
| The editor's value | None | Set the editor node's value to `A11ySnapshot::text()` while it is a text input. Both front ends do this in one line. |

No store trait, store adapter or document model code changed.

## Tests

- Shared runs: `crates/proseframe/tests/view/a11y_text.rs`.
- The real GPUI tree from the test window (`simulate_a11y_activation`,
  `debug_a11y_tree_json`): Meaning's `crates/editor-look/tests/a11y_tree.rs`, since
  only Meaning's GPUI fork can activate accessibility in a test window.
- What a platform reads, through `accesskit_consumer` 0.38: the egui
  suite (`tests/egui/a11y.rs`) and a GPUI unit test (`src/gpui/a11y.rs`).
- Meaning: `the_source_text_runs_lie_inside_the_source_editor` in
  `crates/storybook/src/composition_stories.rs`.

## Every block's text

Built on 2026-11-14 from Meaning's `docs/accessibility/whole-text-study.md`,
option B, as decided in Meaning's `docs/accessibility/decisions.md`, "Reading".

While a screen reader is connected, `Bound::a11y_snapshot` has every
block's runs. A laid-out block's runs are as above. Any other block's runs
are made from its text alone, with no geometry: one line per hard break,
cut at 255 characters, and a `\n` at its paragraph's end. They are made
once per block and kept until the block's text changes. With no screen
reader connected, neither front end calls the snapshot, so nothing is
made.

- **The same characters.** `DocumentLayout::block_text` is the text half
  of a block's layout, split out of `layout_block_as`: the runs from the
  document, an atom's fallback text, a token's view's text, the drawn runs
  spliced in, and what is hidden. A layout shapes what it returns. A block
  that is not laid out is read from it without a shaper (`SpokenBlock`,
  `src/view/layout/spoken.rs`). The runs of both are built by one function
  over the same fields (`view::a11y::Source`), so a block reads the same
  characters at the same indices either way.
- **What drops the kept text.** A change naming the block, a change to
  what is hidden or drawn in it, a change to an object it shows (an atom,
  an inline node's attributes), and `invalidate_all` (typography, views,
  renderers). A width, scale, box or list-number change keeps it.
  `DocumentLayout::spoken_blocks_built` counts what is made.
- **Geometry is optional.** `TextRunNode::geometry` is an
  `Option<RunGeometry>` (positions, widths and bounds together), and
  `InlineA11yNode::bounds` an `Option`. The shared macro clears the three
  properties when there is none. AccessKit then answers no rectangles for
  a range that touches such a run, and a hit test lands on its first
  character. Setting empty lists instead panics AccessKit on a range
  inside the run.
- **One rule changed for the laid-out runs.** An inline placeholder is
  read when it asks for room (`Placeholder::extent` above 0). It used to
  be read when the row gave it at least one placeholder character, which
  depends on the font.
- **The selection is where it is.** Both ends are always in the runs. An
  end in a block with no run (a block atom, a block hidden with nothing in
  its place) still stands at the start of the text after it.
- **A screen reader's selection reveals the caret.** A selection set
  through `SetTextSelection` in a block that is not laid out moves the
  caret there, and the next frame lays the block out.
- **`ScrollIntoView` on a run** (`A11yRequest::ScrollIntoView`) reveals
  that run's text and leaves the selection alone. The Windows adapter
  sends it for a text range, to the run the range starts or ends in.
- **The reveal settles.** The study assumed a reveal lands on its target.
  It did not when the target was far into blocks with estimated heights:
  the blocks it landed among measured taller and pushed the target off the
  page (⌘↓ in a 150-paragraph document stopped about twenty blocks short).
  The frame now reveals the same caret or range again after laying out
  where it scrolled, up to eight rounds (`Reveal::settle`).
- **A block's first run keeps its node** when the block is laid out: its
  id is built from the block's key, row 0 and chunk 0 either way. Its
  other runs change, because one line becomes rows.

### What each addition costs the adapters

Checked in the code: `src/view/layout.rs`, `src/view/layout/spoken.rs`,
`src/view/a11y.rs`, `src/view/accessible.rs`, `src/view/reveal.rs`,
`src/view/frame.rs`, `src/accesskit_runs.rs`, `src/gpui/view.rs`,
`src/egui/a11y.rs` and `src/egui/widget.rs`.

| Addition | Store adapters | Front-end adapters |
|---|---|---|
| The text half (`block_text`), kept per block (`SpokenBlock`), counted (`spoken_blocks_built`) | None. It reads `block_runs`, `atom_meta` and the inline nodes, which every store already serves. | None |
| Every block's runs in `Bound::a11y_snapshot`, which now takes `&mut self` | None | None for GPUI and egui, which call it once a frame behind their screen reader switch. A caller holding a `Bound` by shared reference takes it mutably. |
| `TextRunNode::geometry: Option<RunGeometry>` in place of `character_positions`, `character_widths` and `bounds`; `InlineA11yNode::bounds: Option<Rect>` | None | GPUI and egui: the shared macros leave unset geometry unset; egui gives a run with no geometry an empty `Ui` rectangle. A third-party front end that builds nodes from a `TextRunNode` gets a compile error at the moved fields, and must leave the properties unset when there is no geometry. |
| A placeholder read when it asks for room | None | None |
| No selection clamped to a window | None | None |
| A screen reader's selection reveals the caret | None | None |
| `A11yRequest::ScrollIntoView(run)` | None | GPUI: listens for `ScrollIntoView` on each run's node every frame, in the element's paint (`Window::on_a11y_action`), and hands it to `EditorView::a11y_scroll_into_view`. No GPUI patch. egui: takes the request when it is aimed at one of its run nodes. A third-party front end routes its platform's `ScrollIntoView` on a run to it; one that matches `A11yRequest` exhaustively gets a compile error. |
| The reveal settles (`Reveal::settle`) | None | None |
| `TestHost::a11y_snapshot_unlaid` (test support) | None | None |
| `benches/whole_text.rs` | None | None |

No store trait, store adapter or document model code changed.

### Tests

- The same characters laid out and not, for wrapped rows, a line past one
  run's length, a hard break, an empty paragraph and a rule, an inline
  atom, named inlines, drawn runs and a preview, hidden text with a
  placeholder, a band, and a table; the whole text at the top and at the
  end, and every character's index unchanged as scrolling lays blocks
  out; a selection into text not laid out; a block's text made once and
  again only for the block an edit changed; a screen reader's selection
  and `ScrollIntoView` bringing text on screen:
  `tests/view/a11y_text.rs`.
- The reveal settling: `tests/view/reveal.rs`.
- Through `accesskit_consumer`: the platform's whole text, a range across
  laid and unlaid text answering without a panic, a paragraph not laid
  out as one line, `ScrollIntoView` on a run node, and nothing made with no
  screen reader: `tests/egui/a11y.rs`.
- GPUI's test window: the editor's value is the whole text, only
  laid-out runs are placed, `ScrollIntoView` on a run node, and nothing
  made with no screen reader: Meaning's `crates/editor-look/tests/a11y_tree.rs`.

### Measurements

`cargo bench -p proseframe --features egui --bench whole_text`, one run,
optimized (the bench profile, as the study's numbers are), at 04900b05, on
AC power with the display on. The study's synthetic interview shape: 1,500
blocks, 32,726 invented words, 207,305 characters, a 640 px column, the
monospace stand-in shaper. Medians of 40 rounds.

| | Built | The study's estimate for option B |
|---|---|---|
| Runs | 1,929 (37 laid out) | 1,891 |
| Text and position arrays | 0.46 MB | about 0.4 MB |
| First snapshot, making every block's text | 5.3 ms, once | 3.6 ms |
| The snapshot, each frame | 0.47 ms | not counted |
| Building the tree update | 0.35 ms | 0.56 ms with the diff |
| AccessKit's diff | 0.14 ms | (above) |
| GPUI's copy of the update | 0.20 ms | 0.27 ms |
| First update when a screen reader connects | 0.64 ms | 1.1 ms |
| A screen reader question (the whole string, the line of an index, a position) | 0.05 to 0.10 ms | 0.06 to 0.29 ms |
| A keystroke's frame | 0.39 ms; no block's text made again over 40 keystrokes | |

So a frame with a screen reader connected costs about 1.2 ms of
Proseframe and AccessKit work (snapshot, tree, diff, copy), against about
0.05 ms of runs and a tree of 37 runs before. That is a little over the
budget of about 1 ms. The study did not count the snapshot itself: it
clones each kept run into the frame's list, about half the new cost, and
is where to cut next (shared runs instead of copies). Not measured: GPUI's
own bookkeeping per node, the `ScrollIntoView` listener the GPUI view
registers on each run node each frame, and the macOS adapter's event step.

With no screen reader connected nothing is added, which is proved by a
count rather than a time: no block's text is made (`tests/egui/a11y.rs`). A keystroke making no block's text again, and a
peer's edit far below making one, are proved the same way
(`tests/view/a11y_text.rs`).

The study asked for the bench as an example in `proseframe-examples`.
It is in `crates/proseframe/benches/`, where the repository's rules keep
measurements.

## Still open

The rows of the editor's overscan, the blocks laid out just past the
viewport, lie past the editor's box, where their clipped text really is.
The platform marks them offscreen. They are not clamped into the box,
because that would move their characters off their text. The gaps in
`docs/proseframe-known-shortcomings.md` that remain: no per-run
formatting, the selection clamped to the caret's block, and no heading,
list or paragraph roles. A speaker label and any other block atom still
has no run.

What only listening can settle goes to the screen reader in a virtual
machine and to a session with someone who uses one daily: the checks at
the end of Meaning's `docs/accessibility/whole-text-study.md`.
