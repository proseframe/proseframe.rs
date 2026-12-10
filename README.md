# Proseframe

A framework-agnostic, collaboration-ready rich text editor for native Rust
applications. The published crate is [`crates/proseframe`](crates/proseframe);
its [README](crates/proseframe/README.md) and [guide](crates/proseframe/docs)
say what it does and how to use it.

## What's here

| Path | What it is |
| --- | --- |
| `crates/proseframe` | The editor: document model, stores, engine, view, and the GPUI and egui front ends |
| `crates/proseframe-cosmic` | A cosmic-text shaper and PNG renderer, and the golden-image tests (not published) |
| `crates/proseframe-review` | Review comments as an extension, a proof of the extension API (not published) |
| `crates/proseframe-examples` | The GPUI and egui example windows and the `document_text` tool (not published) |
| `crates/proseframe-docs-tests` | Compiles every guide page's samples (not published) |
| `fixtures/` | The public test documents and the Noto fonts |
| `docs/` | Design notes and the docs plan |

## Checks

```sh
ci/setup.sh --system-deps   # once: dependencies, and GPUI's system libraries
scripts/install-hooks.sh    # once: the pre-commit hook
ci/checks.sh worker         # before finishing a change
ci/checks.sh --list         # every step and group
```

## GPUI

The workspace builds GPUI from upstream Zed at the revision
`crates/proseframe/Cargo.toml` names, unpatched. A few tests need APIs or
behavior that only Meaning's patched Zed has (superellipse corners, the
painted scene, simulated accessibility activation, per-view modality
redraws); they compile only with the `gpui-fork-runs` feature, which needs
that fork, so the checks here leave them out.

## License

MIT or Apache-2.0, at your option.
