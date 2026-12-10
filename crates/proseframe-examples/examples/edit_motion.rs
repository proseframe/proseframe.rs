//! Smooth reflow after an edit, to judge by eye: a conversation of turns,
//! each a paragraph under a header naming its speaker, whose words are
//! moved from one turn to another the way a transcript is corrected
//! (`EditorView::animate_next_edit`, the `reflow` feature). The host keeps
//! its own model of the turns and its own undo, and shows the model by
//! editing in place only the paragraphs that differ, in maintenance edits
//! that leave the document's Undo alone, as an application that owns its
//! data would. Each edit asks for the motion first, and the headers' gaps
//! change in the same frame, so text, headers and the page move as one.
//!
//! ```text
//! cargo run -p proseframe-examples --example edit_motion
//! cargo run -p proseframe-examples --example edit_motion -- --dark
//! ```
//!
//! The headers are drawn by an extension in the presentation's gaps: at
//! rest where the layout places them, while text moves where the motion
//! has them (`Moment::gaps`), fading in as a turn begins and out as one
//! ends.
//!
//! Click the panel on the right (or anywhere outside the text), then:
//!
//! | key | does |
//! |-----|------|
//! | ↑ ↓ | choose a turn |
//! | . | its last word to the next turn |
//! | , | the next turn's first word to it |
//! | N | its last three words become a turn of the third speaker |
//! | J | the turn joins the one before (same speaker) |
//! | Z, shift-Z | undo, redo (the host's own history) |
//! | R | replay the last motion |
//! | S | slow motion |
//! | M | motion on or off (off snaps, as by default) |
//!
//! The conversation is invented for this example.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Render,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{Edit, EditOptions, Error, Feature, Initial, Kit, Session};
use proseframe::engine::Boundary;
use proseframe::extension::{Canvas, Extension, Frame, Host, Layer, Painter, Slot};
use proseframe::gpui::EditorView;
use proseframe::model::{BlockType, Fragment};
use proseframe::view::presentation::{Gap, GapHeight, Presentation};
use proseframe::view::theme::Color;
use proseframe::view::{Rect, Theme};
use proseframe::{Document, Memory};

/// The speakers, and each one's ink.
const SPEAKERS: [(&str, u32); 3] = [("Ada", 0x2f6fea), ("Ben", 0xc0582a), ("Cleo", 0x2a9a5a)];

/// How tall a header's room is.
const HEADER: f32 = 26.0;

/// One turn: who speaks, and the words.
#[derive(Clone, Debug, PartialEq)]
struct Turn {
    speaker: usize,
    words: Vec<String>,
}

impl Turn {
    fn new(speaker: usize, text: &str) -> Turn {
        Turn {
            speaker,
            words: text.split(' ').map(str::to_owned).collect(),
        }
    }

    fn text(&self) -> String {
        self.words.join(" ")
    }
}

fn conversation() -> Vec<Turn> {
    vec![
        Turn::new(
            0,
            "So we set off before dawn and the road was still wet from the night so we",
        ),
        Turn::new(
            1,
            "took it slowly and stopped at the bridge to look at the river which was high",
        ),
        Turn::new(
            0,
            "Higher than I had ever seen it and the fields on the far side were under water",
        ),
        Turn::new(
            1,
            "We waited there a while and then turned back because the ford was closed",
        ),
        Turn::new(
            0,
            "and that was the morning really nothing else happened until we got home",
        ),
    ]
}

/// The headers' gaps: one above every turn.
fn presentation(turns: &[Turn]) -> Presentation {
    (0..turns.len()).fold(Presentation::new(), |p, i| {
        p.with_gap(Gap::new(Boundary::new(i, 0), GapHeight::Px(HEADER)))
    })
}

/// A document of one paragraph per turn, with `headers` on. The view
/// takes no typing (`set_text_input(false)`), so the reader only reads. What it starts with is no edit, so it has no Undo
/// history.
fn document(turns: &[Turn], headers: Feature) -> Document<Memory> {
    let content = Fragment::build(|f| {
        for turn in turns {
            f.paragraph().text(&turn.text());
        }
    });
    Document::create(
        Memory,
        Kit::rich_text()
            .with(headers)
            .unwrap()
            .profile("edit-motion"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}

/// The paragraph at `index`: its id, and where its text starts and ends.
fn paragraph(
    edit: &Edit<'_>,
    index: usize,
) -> (proseframe::BlockId, proseframe::Place, proseframe::Place) {
    let read = edit.read();
    let block = read.blocks().nth(index).expect("a paragraph per turn");
    (block.id().clone(), block.start(), block.end())
}

/// Make the paragraphs, which read `old`, read `new`, changing only the
/// paragraphs between their common start and end: delete those and type
/// them again. The motion finds the words that moved by their text, so a
/// host need not make the smallest edit.
fn replace_paragraphs(edit: &mut Edit<'_>, old: &[String], new: &[String]) -> Result<(), Error> {
    let p = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let most = old.len().min(new.len()) - p;
    let s = (0..most)
        .take_while(|k| old[old.len() - 1 - k] == new[new.len() - 1 - k])
        .count();
    let (om, nm) = (old.len() - p - s, new.len() - p - s);
    if om == 0 && nm == 0 {
        return Ok(());
    }
    // Leave paragraph `p` empty, where the new paragraphs go.
    if om == 0 {
        let at = if p < old.len() {
            paragraph(edit, p).1
        } else {
            edit.read().end()
        };
        edit.split(&at, BlockType::Paragraph)?;
    } else {
        let range = edit
            .read()
            .range(&paragraph(edit, p).1, &paragraph(edit, p + om - 1).2)?;
        if !range.is_empty() {
            edit.delete(&range)?;
        }
    }
    if nm == 0 {
        let joined = if p > 0 { p } else { p + 1 };
        edit.join(&paragraph(edit, joined).0)?;
        return Ok(());
    }
    let mut at = paragraph(edit, p).1;
    for (k, text) in new[p..p + nm].iter().enumerate() {
        if k > 0 {
            let next = edit.split(&at, BlockType::Paragraph)?;
            at = edit.read().block(&next).expect("the split's block").start();
        }
        at = edit.insert(&at, text)?.end().clone();
    }
    Ok(())
}

/// The headers' names, by gap: as the page is now, and as it was before
/// the last edit (a header that closes is drawn with its old name).
#[derive(Default)]
struct Names {
    now: Vec<usize>,
    before: Vec<usize>,
}

/// Draws each turn's speaker in the gap above it.
struct Headers {
    names: Rc<RefCell<Names>>,
    /// The gaps as the last frame placed them, for a frame at rest.
    frames: Vec<(usize, Rect)>,
}

impl Extension for Headers {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowText.into()]
    }

    fn prepaint(&mut self, _frame: &Frame, host: &mut Host<'_>) {
        self.frames = host.gap_frames();
    }

    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        let names = self.names.borrow();
        let family = canvas.typography().family.clone();
        // While text moves, where the motion has each gap and how opaque.
        let gaps: Vec<(usize, Rect, f32)> = match canvas.reflow() {
            Some(moment) => moment
                .gaps()
                .into_iter()
                .filter_map(|gap| {
                    let speaker = match (gap.after, gap.before) {
                        (Some(i), _) => *names.now.get(i)?,
                        (None, Some(i)) => *names.before.get(i)?,
                        (None, None) => return None,
                    };
                    Some((speaker, gap.rect, gap.opacity))
                })
                .collect(),
            None => self
                .frames
                .iter()
                .filter_map(|&(i, rect)| Some((*names.now.get(i)?, rect, 1.0)))
                .collect(),
        };
        for (speaker, rect, opacity) in gaps {
            if rect.height < 1.0 || opacity <= 0.0 {
                continue;
            }
            let (name, ink) = SPEAKERS[speaker % SPEAKERS.len()];
            let ink = Color::rgb(ink);
            let label = Rect::new(rect.x, rect.bottom() - 18.0, rect.width, 16.0);
            canvas.draw_label(
                label,
                name,
                &family,
                12.0,
                Color {
                    a: ink.a * opacity,
                    ..ink
                },
            );
        }
    }
}

fn main() {
    let dark = std::env::args().any(|a| a == "--dark");
    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds {
            origin: point(px(120.0), px(80.0)),
            size: size(px(1000.0), px(760.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("edit motion".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let turns = conversation();
                let names = Rc::new(RefCell::new(Names {
                    now: turns.iter().map(|t| t.speaker).collect(),
                    before: Vec::new(),
                }));
                // The host's model is the truth: the text is read, not
                // typed into.
                let doc = {
                    let names = names.clone();
                    let headers = Feature::new("headers").extension(move || Headers {
                        names: names.clone(),
                        frames: Vec::new(),
                    });
                    document(&turns, headers)
                };
                let view = cx.new(|cx| {
                    let mut view = EditorView::new(doc.clone(), cx);
                    view.style_mut().set_theme_override(dark.then(Theme::dark));
                    view.set_a11y_label("Conversation".to_owned());
                    view.style_mut().set_reflow(true);
                    view.style_mut().set_text_input(false);
                    view
                });
                view.update(cx, |view, cx| {
                    view.style_mut().set_presentation(presentation(&turns), cx)
                });
                let demo = cx.new(|cx| Demo {
                    doc,
                    view,
                    turns,
                    names,
                    chosen: 0,
                    undo: Vec::new(),
                    redo: Vec::new(),
                    slow: false,
                    motion: true,
                    dark,
                    focus: cx.focus_handle(),
                });
                window.focus(&demo.read(cx).focus.clone(), cx);
                demo
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

struct Demo {
    doc: Document<Memory>,
    view: Entity<EditorView>,
    turns: Vec<Turn>,
    names: Rc<RefCell<Names>>,
    chosen: usize,
    undo: Vec<Vec<Turn>>,
    redo: Vec<Vec<Turn>>,
    slow: bool,
    motion: bool,
    dark: bool,
    focus: FocusHandle,
}

impl Demo {
    /// Show `turns`: only the paragraphs that differ change, the headers'
    /// gaps change in the same frame, and the whole is one motion.
    fn show(&mut self, turns: Vec<Turn>, cx: &mut Context<Self>) {
        let old: Vec<String> = self.turns.iter().map(Turn::text).collect();
        let new: Vec<String> = turns.iter().map(Turn::text).collect();
        {
            let mut names = self.names.borrow_mut();
            names.before = std::mem::take(&mut names.now);
            names.now = turns.iter().map(|t| t.speaker).collect();
        }
        let doc = self.doc.clone();
        self.view.update(cx, |view, cx| {
            view.animate_next_edit();
            // The reader cannot type in the view, but the document stays
            // writable for the host's own edit. Not the reader's to undo:
            // the host keeps the history.
            doc.edit(EditOptions::maintenance("Show the host's turns"), |edit| {
                replace_paragraphs(edit, &old, &new)
            })
            .unwrap();
            view.style_mut().set_presentation(presentation(&turns), cx);
            cx.notify();
        });
        self.chosen = self.chosen.min(turns.len().saturating_sub(1));
        self.turns = turns;
        cx.notify();
    }

    /// Edit the model: `edit` answers the new turns, or `None` for no
    /// change.
    fn edit(
        &mut self,
        edit: impl FnOnce(&[Turn], usize) -> Option<Vec<Turn>>,
        cx: &mut Context<Self>,
    ) {
        let Some(turns) = edit(&self.turns, self.chosen) else {
            return;
        };
        let turns = merged(turns);
        self.undo.push(self.turns.clone());
        self.redo.clear();
        self.show(turns, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return;
        }
        let shift = event.keystroke.modifiers.shift;
        match event.keystroke.key.as_str() {
            "up" => self.chosen = self.chosen.saturating_sub(1),
            "down" => self.chosen = (self.chosen + 1).min(self.turns.len().saturating_sub(1)),
            "." => self.edit(last_word_to_next, cx),
            "," => self.edit(first_word_from_next, cx),
            "n" => self.edit(new_turn, cx),
            "j" => self.edit(join_previous, cx),
            "z" if shift => {
                if let Some(turns) = self.redo.pop() {
                    self.undo.push(self.turns.clone());
                    self.show(turns, cx);
                }
            }
            "z" => {
                if let Some(turns) = self.undo.pop() {
                    self.redo.push(self.turns.clone());
                    self.show(turns, cx);
                }
            }
            "r" => {
                self.view.update(cx, |view, cx| {
                    view.replay_reflow();
                    cx.notify();
                });
            }
            "s" => {
                self.slow = !self.slow;
                let slow = if self.slow { 6.0 } else { 1.0 };
                self.view.update(cx, |view, _| {
                    view.style_mut().reflow_mut().tuning_mut().slow_motion = slow
                });
            }
            "m" => {
                self.motion = !self.motion;
                let on = self.motion;
                self.view
                    .update(cx, |view, _| view.style_mut().set_reflow(on));
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

/// Neighboring turns of one speaker are one turn; an empty turn is none.
fn merged(turns: Vec<Turn>) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    for turn in turns {
        if turn.words.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.speaker == turn.speaker => last.words.extend(turn.words),
            _ => out.push(turn),
        }
    }
    out
}

fn last_word_to_next(turns: &[Turn], i: usize) -> Option<Vec<Turn>> {
    let mut turns = turns.to_vec();
    if i + 1 >= turns.len() || turns[i].words.len() < 2 {
        return None;
    }
    let word = turns[i].words.pop()?;
    turns[i + 1].words.insert(0, word);
    Some(turns)
}

fn first_word_from_next(turns: &[Turn], i: usize) -> Option<Vec<Turn>> {
    let mut turns = turns.to_vec();
    if i + 1 >= turns.len() || turns[i + 1].words.len() < 2 {
        return None;
    }
    let word = turns[i + 1].words.remove(0);
    turns[i].words.push(word);
    Some(turns)
}

fn new_turn(turns: &[Turn], i: usize) -> Option<Vec<Turn>> {
    let mut turns = turns.to_vec();
    let n = turns[i].words.len();
    if n < 4 {
        return None;
    }
    let words = turns[i].words.split_off(n - 3);
    let speaker = (0..SPEAKERS.len())
        .find(|s| *s != turns[i].speaker && turns.get(i + 1).is_none_or(|t| t.speaker != *s))
        .unwrap_or(2);
    turns.insert(i + 1, Turn { speaker, words });
    Some(turns)
}

fn join_previous(turns: &[Turn], i: usize) -> Option<Vec<Turn>> {
    if i == 0 {
        return None;
    }
    let mut turns = turns.to_vec();
    turns[i].speaker = turns[i - 1].speaker;
    Some(turns)
}

impl Render for Demo {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (bg, panel, ink) = if self.dark {
            (rgb(0x1c1c1f), rgb(0x26262a), rgb(0xd8d8de))
        } else {
            (rgb(0xffffff), rgb(0xf3f3f5), rgb(0x2a2a30))
        };
        let mut list = div().flex().flex_col().gap_1();
        for (i, turn) in self.turns.iter().enumerate() {
            let (name, color) = SPEAKERS[turn.speaker % SPEAKERS.len()];
            let mark = if i == self.chosen { "▸ " } else { "  " };
            list = list.child(
                div()
                    .text_color(rgb(color))
                    .child(format!("{mark}{name}: {} words", turn.words.len())),
            );
        }
        let moving = self.view.read(cx).style().reflow().is_moving();
        div()
            .id("root")
            .size_full()
            .flex()
            .flex_row()
            .bg(bg)
            .text_color(ink)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(div().flex_1().h_full().p_4().child(self.view.clone()))
            .child(
                div()
                    .id("panel")
                    .w(px(320.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .bg(panel)
                    .text_sm()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                        }),
                    )
                    .child("Turns (↑ ↓ to choose)")
                    .child(list)
                    .child(". last word to the next turn")
                    .child(", next turn's first word here")
                    .child("N last three words: a new turn")
                    .child("J join the turn before")
                    .child("Z undo, shift-Z redo")
                    .child("R replay, S slow motion, M motion")
                    .child(format!(
                        "motion {}{}{}",
                        if self.motion { "on" } else { "off" },
                        if self.slow { ", slow" } else { "" },
                        if moving { ", moving" } else { "" },
                    )),
            )
    }
}
