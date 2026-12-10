//! What an adapter builds on: a document store ([`store`]) or a GUI
//! toolkit's front end ([`front_end`]). An app needs none of it; an app
//! picks a shipped store and front end and works through
//! [`crate::Document`] and the toolkit's view.

pub mod front_end;
pub mod store;
