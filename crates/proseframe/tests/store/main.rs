//! proseframe's integration tests: the store suites, as one test binary.
//! Each store is a module, behind its feature: `memory` (the in-memory
//! store's conformance), `automerge`, `yrs`, and `load_robustness` (both
//! adapters loading damaged saves). Run one with
//! `cargo test -p proseframe --features automerge,yrs --test store <store>::`.
//!
//! None of them reads `PROSEFRAME_STORE`: they name their stores. CI runs
//! this binary once, with the setting naming no store (ci/checks.sh,
//! UNREAD_STORE), and leaves it out of the runs on one store at a time.
//!
//! The suites share one process and run on parallel threads, so none may
//! set process-wide state (an environment variable, a global setting, the
//! font builder, the allocator). A suite that has to is a binary of its
//! own, declared in `Cargo.toml`. One exception: `yrs::conformance` turns
//! on the Yrs adapter's cache check (`store::yrs::set_cache_check`), which
//! changes no answer and only adds a check after every write.

#[cfg(feature = "yrs")]
#[path = "../engine/common/isolated.rs"]
mod isolated;

mod pinned;

#[path = "../support/mod.rs"]
mod support;

#[cfg(any(feature = "automerge", feature = "yrs"))]
mod saves;

#[cfg(any(feature = "automerge", feature = "yrs"))]
#[macro_use]
mod conformance;

mod memory;

#[cfg(feature = "automerge")]
mod automerge;

#[cfg(feature = "yrs")]
mod yrs;

#[cfg(all(feature = "automerge", feature = "yrs"))]
mod load_robustness;

#[cfg(all(feature = "automerge", feature = "yrs"))]
mod untrusted;
