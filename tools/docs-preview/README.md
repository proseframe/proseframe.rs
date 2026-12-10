# Docs preview

A small local site for reading the Proseframe documentation and suggesting
changes to it. Python 3 standard library only, no network at runtime.

## Run

From anywhere in the repository:

```sh
python3 tools/docs-preview/serve.py
```

Then open <http://127.0.0.1:8765/>. Options (paths are relative to the
repository root, whatever the current directory):

```
--docs         crates/proseframe/docs              markdown pages
--home         crates/proseframe/README.md         home page, first in the nav
--suggestions  docs/proseframe-docs-suggestions    where suggestions are saved
--port         8765
--host         127.0.0.1
```

## Reading and suggesting

The sidebar lists the home page, then the docs. If the docs root has a
`_nav.md` or `SUMMARY.md` (an mdBook-style nested bullet list of links), the
nav follows it; otherwise each directory lists its `README.md` first, then
its files alphabetically, then its subdirectories as collapsible sections. A
`README.md` at the docs root is shadowed by the home page.

In `_nav.md`, a star after a link (`- [Schema](concepts/schema.md) ★`) marks
a core page: one most readers reach, or one that most needs a human eye. The
sidebar shows the star next to the title. `- [Proseframe](README.md) ★` stars
the home page.

**Edit** opens the page's markdown next to a live preview. **Save as
suggestion** (or Cmd/Ctrl+S) writes your version to the suggestions
directory; the source files are never touched. A page with a suggestion shows
a dot in the nav and opens on your version, with a banner to show the
original, show the diff, or discard it. Saving text identical to the source
deletes the suggestion.

## Where suggestions land

Each suggestion is a full copy of the edited page at the mirrored path under
`docs/proseframe-docs-suggestions/`. For example, an edit to
`crates/proseframe/docs/getting-started/gpui.md` lands at
`docs/proseframe-docs-suggestions/getting-started/gpui.md`, and an edit to
the home page lands at `docs/proseframe-docs-suggestions/README.md`.

The suggestions directory is meant to be committed, so another agent can
review the suggestions against the source (for example with
`git diff --no-index crates/proseframe/docs docs/proseframe-docs-suggestions`,
or the `/api/diff?path=...` endpoint while the server runs).

## API

| Method | Path | Does |
|---|---|---|
| GET | `/` | App shell |
| GET | `/api/tree` | Nav tree: `{path, title, children, hasSuggestion}` per node; the home page is `README.md` with `home: true` |
| GET | `/api/page?path=…` | `{source, suggestion, title}`; `suggestion` is `null` when there is none |
| POST | `/api/suggest` | `{path, content}` → `{ok, hasSuggestion}`; content equal to the source deletes the suggestion |
| POST | `/api/discard` | `{path}` deletes the suggestion |
| GET | `/api/diff?path=…` | Unified diff, source → suggestion, as text |
| GET | `/api/config` | Repo-relative docs root and home page, used to resolve links |

Paths are relative to the docs root, must end in `.md`, and are refused if
they contain `..` or otherwise escape the docs or suggestions root.

## Vendored code

`vendor/marked.min.js` is [marked](https://github.com/markedjs/marked)
v15.0.12, MIT licensed (copyright 2011-2025 Christopher Jeffrey; the license
header is kept in the file). It was downloaded once from
`https://cdn.jsdelivr.net/npm/marked@15.0.12/marked.min.js`.
