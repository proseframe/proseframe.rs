# Working in `crates/proseframe`

- **Generic & opt-in**: Keep Meaning concepts out of `crates/proseframe`. New capabilities go behind a feature flag or extension.
- **Checks**: Run `ci/checks.sh worker` before finishing a Proseframe change.
- **Attribution**: Code ported from ProseMirror or TipTap (MIT) must carry an attribution comment (license, copyright line, and source).
- **Adapter cost**: Prefer core-only changes; document what any addition costs store and front-end adapters (verified against the code).
