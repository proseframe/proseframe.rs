#![allow(unreachable_pub, dead_code, unused_imports)]

mod autoscroll;
mod change_notification;
mod drawn_edits;
mod drawn_runs;
mod fit_content;
mod hidden;
mod ime;
mod inline;
mod node_selection;
mod parts;
#[cfg(feature = "reflow")]
mod reflow;
mod relayout;
mod right_to_left;
mod text_colors;
mod two_views;
mod typing;

pub use autoscroll::*;
pub use change_notification::*;
pub use drawn_edits::*;
pub use drawn_runs::*;
pub use fit_content::*;
pub use hidden::*;
pub use ime::*;
pub use inline::*;
pub use node_selection::*;
pub use parts::*;
#[cfg(feature = "reflow")]
pub use reflow::*;
pub use relayout::*;
pub use right_to_left::*;
pub use text_colors::*;
pub use two_views::*;
pub use typing::*;

use proseframe::adapter::front_end::FrontEnd;
use proseframe::adapter::front_end::binding::SyncHint;
use proseframe::adapter::store::Store;
use proseframe::document::{Backend, Feature, Field, Profile, Session};
use proseframe::engine::drawn::TextEnd;
use proseframe::engine::{Access, Command, Editor, Outcome, Platform, SurfaceConfig};
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::extension::shaper::Shaper;
use proseframe::model::{AttrRef, Document};
use proseframe::store::StoreError;
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::theme::{Color, Theme};

pub const SIZE: (f32, f32) = (600.0, 400.0);

pub enum Second {
    Document(Box<Document>),
    Field(AttrRef),
}

pub trait Driver {
    fn open(&mut self, document: Document, size: (f32, f32));

    fn open_second(&mut self, second: Second);

    fn turn_to(&mut self, view: usize);

    fn resize(&mut self, size: (f32, f32));

    fn measure(&mut self, width: f32) -> f32;

    fn height_changes(&mut self) -> Vec<f32>;

    fn add_feature(&mut self, feature: Feature);

    fn frame(&mut self);

    fn key(&mut self, keystroke: &str);

    fn type_text(&mut self, text: &str);

    fn click(&mut self, at: (f32, f32), count: usize, shift: bool);

    fn hover(&mut self, at: (f32, f32));

    fn wheel(&mut self, at: (f32, f32), dy: f32);

    fn press(&mut self, at: (f32, f32));

    fn move_held(&mut self, at: (f32, f32));

    fn release(&mut self, at: (f32, f32));

    fn preedit(&mut self, text: &str);

    fn commit(&mut self, text: &str);

    fn commit_over_selection(&mut self, text: &str);

    fn delete_surrounding(&mut self, before: usize, after: usize);

    fn candidate_rect(&mut self) -> Option<Rect>;

    fn changes(&mut self) -> usize;

    fn failures(&mut self) -> usize;

    fn execute(&mut self, command: Command) -> Outcome;

    fn merge(&mut self, peer: &mut Document);

    fn editor(&mut self, f: &mut dyn FnMut(&mut Editor));

    fn layout(&mut self, f: &mut dyn FnMut(&mut DocumentLayout, &Document, &dyn Shaper));

    fn core(&mut self, f: &mut dyn FnMut(&mut FrontEnd));

    fn advance_clock(&mut self, ms: u64);

    fn set_theme(&mut self, theme: Theme);

    #[cfg(feature = "reflow")]
    fn animate(&mut self, reduced_motion: bool);

    #[cfg(feature = "reflow")]
    fn animate_next_edit(&mut self);

    fn inks(&mut self, block: usize) -> Vec<(String, u32)>;
}

pub trait DriverExt: Driver {
    fn with_editor<R>(&mut self, f: impl FnOnce(&mut Editor) -> R) -> R {
        let mut f = Some(f);
        let mut out = None;
        self.editor(&mut |editor| out = f.take().map(|f| f(editor)));
        out.expect("the driver hands over the engine")
    }

    fn with_layout<R>(
        &mut self,
        f: impl FnOnce(&mut DocumentLayout, &Document, &dyn Shaper) -> R,
    ) -> R {
        let mut f = Some(f);
        let mut out = None;
        self.layout(&mut |layout, doc, shaper| out = f.take().map(|f| f(layout, doc, shaper)));
        out.expect("the driver hands over the layout")
    }

    fn with_core<R>(&mut self, f: impl FnOnce(&mut FrontEnd) -> R) -> R {
        let mut f = Some(f);
        let mut out = None;
        self.core(&mut |core| out = f.take().map(|f| f(core)));
        out.expect("the driver hands over its state")
    }

    fn text(&mut self) -> String {
        self.with_editor(|e| e.document().text())
    }

    fn block_text(&mut self, index: usize) -> String {
        self.with_editor(|e| e.document().block_text(index).unwrap_or_default())
    }

    fn ends(&mut self) -> (TextEnd, TextEnd) {
        self.with_editor(|e| e.selection_ends())
    }

    fn selected(&mut self) -> String {
        self.with_editor(|e| e.document().text_range(e.selection().range()))
    }

    fn set_access(&mut self, access: Access) {
        self.with_editor(|e| e.set_access(access).expect("the engine takes the access"));
    }

    fn caret_at(&mut self, pos: usize) {
        self.with_editor(|e| {
            e.execute(Command::MoveTo { pos, extend: false })
                .expect("a position in the document")
        });
    }

    fn caret_point(&mut self, end: TextEnd) -> (f32, f32) {
        self.with_layout(|layout, doc, shaper| {
            let row = layout.caret_row_at(doc, end, Affinity::Downstream, shaper);
            (row.x, row.y + row.line_height / 2.0)
        })
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.press(from);
        self.move_held(to);
        self.release(to);
    }

    fn walk(&mut self, keystroke: &str) -> Vec<TextEnd> {
        let mut seen = vec![self.ends().1];
        for _ in 0..64 {
            self.key(keystroke);
            let now = self.ends().1;
            if Some(&now) == seen.last() {
                break;
            }
            seen.push(now);
        }
        seen
    }

    fn laid_out(&mut self, index: usize) -> String {
        self.frame();
        self.with_layout(|layout, _, _| {
            layout
                .block_layout(index)
                .map(|b| b.text.clone())
                .unwrap_or_default()
        })
    }
}

impl<D: Driver + ?Sized> DriverExt for D {}

pub(crate) use crate::support::Same;

pub fn handle(document: Document, clock: &ManualClock) -> proseframe::Document<Same> {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(document.schema());
    handle_with(document, config, clock)
}

pub fn second(
    second: Second,
    clock: &ManualClock,
) -> (proseframe::Document<Same>, Option<AttrRef>) {
    match second {
        Second::Document(document) => (handle(*document, clock), None),
        Second::Field(attr) => {
            let config = SurfaceConfig::rich_text_for(Platform::Mac).formatting(false);
            let field = handle_with(Document::in_memory(), config, clock);
            (field, Some(attr))
        }
    }
}

pub struct FieldLink {
    outer: proseframe::Document<Same>,
    field: Field<Same>,
    attr: AttrRef,
}

impl FieldLink {
    pub fn new(
        outer: &proseframe::Document<Same>,
        inner: &proseframe::Document<Same>,
        attr: AttrRef,
    ) -> FieldLink {
        let link = FieldLink {
            outer: outer.clone(),
            field: Field::new(inner).expect("the field is not busy"),
            attr,
        };
        link.sync(&[]);
        link
    }

    pub fn sync(&self, forwarded: &[Command]) {
        let splices: Vec<_> = self
            .field
            .take_edits()
            .expect("the field is not busy")
            .into_iter()
            .map(|edit| edit.splice)
            .collect();
        if !splices.is_empty() {
            let attr = self.attr.clone();
            self.outer
                .execute(Command::EditTextAttr { attr, splices })
                .expect("the outer document takes the field's edits");
        }
        for command in forwarded {
            let before = self.value();
            self.outer
                .execute(command.clone())
                .expect("the outer document runs the field's history");
            let after = self.value();
            let changed = SyncHint::Undo(changed_range(&before, &after));
            self.field.take_in(&after, changed).expect("taken in");
        }
        self.field
            .take_in(&self.value(), SyncHint::Remote)
            .expect("taken in");
    }

    fn value(&self) -> String {
        self.outer
            .read(|read| read.text_attr(&self.attr))
            .expect("the outer document is not busy")
    }
}

fn changed_range(before: &str, after: &str) -> std::ops::Range<usize> {
    let before: Vec<char> = before.chars().collect();
    let after: Vec<char> = after.chars().collect();
    let start = before
        .iter()
        .zip(&after)
        .take_while(|(b, a)| b == a)
        .count();
    let end = before[start..]
        .iter()
        .rev()
        .zip(after[start..].iter().rev())
        .take_while(|(b, a)| b == a)
        .count();
    start..after.len() - end
}

fn handle_with(
    document: Document,
    config: SurfaceConfig,
    clock: &ManualClock,
) -> proseframe::Document<Same> {
    let profile = Profile::new("front-end-kit", document.schema().clone(), config);
    let session = Session::new("front-end-kit").with_clock(clock.clone());
    let like = Same::as_in(&document);
    proseframe::Document::adopt(like, document, profile, session)
        .expect("a document under a handle of its own store and schema")
}

pub fn join_inks(pieces: impl IntoIterator<Item = (String, u32)>) -> Vec<(String, u32)> {
    let mut joined: Vec<(String, u32)> = Vec::new();
    for (text, ink) in pieces {
        let text: String = text.chars().filter(|&c| c != '\u{fffc}').collect();
        match joined.last_mut() {
            _ if text.is_empty() => {}
            Some((last, last_ink)) if *last_ink == ink => last.push_str(&text),
            _ => joined.push((text, ink)),
        }
    }
    joined
}

pub fn ink(color: Color) -> u32 {
    color.to_rgba()
}

pub type Case = fn(&mut dyn Driver);

pub fn all() -> Vec<(&'static str, Case)> {
    let mut cases: Vec<(&'static str, Case)> = Vec::new();
    cases.extend_from_slice(change_notification::CASES);
    cases.extend_from_slice(relayout::CASES);
    cases.extend_from_slice(fit_content::CASES);
    cases.extend_from_slice(right_to_left::CASES);
    cases.extend_from_slice(node_selection::CASES);
    cases.extend_from_slice(inline::CASES);
    cases.extend_from_slice(hidden::CASES);
    cases.extend_from_slice(text_colors::CASES);
    cases.extend_from_slice(ime::CASES);
    cases.extend_from_slice(typing::CASES);
    cases.extend_from_slice(drawn_edits::CASES);
    cases.extend_from_slice(drawn_runs::CASES);
    cases.extend_from_slice(parts::CASES);
    cases.extend_from_slice(two_views::CASES);
    cases.extend_from_slice(autoscroll::CASES);
    #[cfg(feature = "reflow")]
    cases.extend_from_slice(reflow::CASES);
    cases
}

pub fn check_listed(named: &[&str]) {
    let mut here: Vec<&str> = named.to_vec();
    here.sort_unstable();
    let mut listed: Vec<&str> = all().iter().map(|(name, _)| *name).collect();
    listed.sort_unstable();
    assert_eq!(here, listed, "the harness names each case once");
}

macro_rules! cases {
    (
        test: #[$test:meta],
        params: $params:tt,
        run: |$case:ident| $run:expr,
        runs: [$($(#[$when:meta])* $name:ident),* $(,)?],
        cannot: [$($(#[$odd_when:meta])* $odd:ident => $why:literal),* $(,)?] $(,)?
    ) => {
        $(
            $(#[$when])*
            #[$test]
            fn $name $params {
                let $case: crate::front_end_kit::Case = crate::front_end_kit::$name;
                $run;
            }
        )*

        #[test]
        fn every_listed_case_is_named() {
            $(let _: &str = $why;)*
            #[allow(unused_mut)]
            let mut named: Vec<&str> = Vec::new();
            $(
                $(#[$when])*
                named.push(stringify!($name));
            )*
            $(
                $(#[$odd_when])*
                named.push(stringify!($odd));
            )*
            crate::front_end_kit::check_listed(&named);
        }
    };
}
pub(crate) use cases;
