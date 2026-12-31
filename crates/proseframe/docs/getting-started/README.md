# Getting started

Choose a guide for your framework and check its requirements before adding Proseframe.

Proseframe is one crate, `proseframe`, with a feature for each front-end adapter and each document store. The getting-started guides show how to type, format and save a document. [How Proseframe fits together](../concepts/README.md) explains the words the guides use.

## Which guide to read

- [Try the editor without a window](headless.md) to see what the editor does from a plain Rust program, before you pick a framework or when yours has no adapter yet.
- [Add Proseframe to a GPUI app](gpui.md) if your app uses GPUI. The GPUI adapter is the one the core team maintains.
- [Add Proseframe to an egui app](egui.md) if your app uses egui. The egui adapter is experimental. The core team does not actively develop it, and contributors are welcome to take it on.
- [Write a front-end adapter](../integrations/write-a-front-end.md) if your app uses another framework. Proseframe handles layout and editing; you connect its shaping, drawing and input traits to your framework.

## Before you start

Rust 1.90 or newer builds the crate with no feature on, and with `automerge`. The `egui` and `yrs` features need Rust 1.95 and the `gpui` feature needs Rust 1.100, because the releases they build on do. GPUI follows the latest stable Rust.

Proseframe is developed on macOS, and its test suites run on macOS and Linux. Nobody has tried it on Windows yet.

Add the crate, then turn on the feature your guide names:

```sh
cargo add proseframe
```
