# Proseframe

## Hard boundaries

- **No private data**: Nothing from Meaning's research data, and no trace of it, ever lands here: not text, names, file names, renders or quotations in commit messages. Fixtures are general-purpose documents (`fixtures/documents/`) or invented text. `scripts/check-no-private-data.sh` guards this, and the pre-commit hook runs it.
- **Generic & opt-in**: Keep Meaning concepts out of the crates. New capabilities go behind a feature flag or an extension. `scripts/check-product-vocabulary.py` holds the line.
- **History stays fresh**: This repository never receives Meaning's git history.

## Working in this repo

- **Commit as you go**: Small commits with one intent each (`git commit -- <paths>`). Leave other uncommitted files alone, and check `git status` before deleting or reverting anything.
- **No code comments**: Enforced by the pre-commit hook (`scripts/install-hooks.sh` turns it on; `scripts/strip-comments.py` cleans comments up and its help lists the narrow allowlist).
- **Formatting**: Don't run `cargo fmt` on whole crates—only format files you created.
- **Attribution**: Code ported from ProseMirror or TipTap (MIT) must carry an attribution comment (license, copyright line, and source).
- **Adapter cost**: Prefer core-only changes; document what any addition costs store and front-end adapters (verified against the code).
- **Test quality**: A new component gets ≤ 10–15 behavior tests; never test animation choreography or styling constants; prefer table-driven tests over copy-pasted harnesses. `crates/proseframe/tests/engine/editing.rs` is the model for table-driven cases.
- **Builds & test running**: Never set `CARGO_TARGET_DIR`. Run targeted tests while working (`cargo test -p proseframe --features <the ones you touch>`).
- **Checks**: Run `ci/checks.sh worker` before finishing a change.
- **GPUI**: The workspace builds upstream Zed at the revision `crates/proseframe/Cargo.toml` names. Tests that need Meaning's patched Zed sit behind `gpui-fork-runs`, which no check here turns on; don't gate a test that way unless it calls an API only the fork has or measures a behavior only the fork has.
