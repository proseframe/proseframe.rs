//! Smooth reflow when hiding and showing, to judge by eye and tune: a
//! conversation as speech recognition might have written it down, with
//! three layers of words that can be left out one at a time, a section
//! that folds away, and a note box fitted to its content, all animating
//! when what is hidden changes (`EditorView::set_reflow`, the `reflow`
//! feature).
//!
//! ```text
//! cargo run -p proseframe-examples --example reflow_motion
//! cargo run -p proseframe-examples --example reflow_motion -- --dark
//! cargo run -p proseframe-examples --example reflow_motion -- --long
//! cargo run --release -p proseframe-examples --example reflow_motion -- --long
//! ```
//!
//! `--long` repeats the conversation until it is about 2,000 paragraphs,
//! so the frame times in the panel are a long document's (run it with
//! `--release` for numbers worth keeping).
//!
//! The panel on the right holds every number of the motion: drag a
//! slider (or click − and +), click ‹ › to change a curve or an order.
//! A curve can be a spring, whose stiffness, damping and mass have
//! sliders of their own (a spring's length is its physics: the duration
//! is not used). Changes reach the motion while it runs; switching again
//! while it runs takes it over from where it is drawn. The keys work
//! while the text is not focused (click the panel):
//!
//! | key | does |
//! |-----|------|
//! | 1 2 3 | fillers, repeats, false starts |
//! | F | fold the notes |
//! | R | replay the last motion |
//! | S | slow motion |
//! | M | motion on or off (off snaps, as by default) |
//! | T | the tuned values (a product's choice, kept here under a plain name) |
//! | P | print the values to stdout, as Rust, with the last motion's frame times |
//! | 0 | back to the defaults |
//!
//! The text is invented for this example. Its filler words, repeated
//! words and false starts are annotations of three kinds; each switch
//! puts on or takes off a feature that hides one kind
//! (`HideAnnotations`), in both the document and the note, so the
//! documents never change.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Render, SharedString, TitlebarOptions, Window,
    WindowBounds, WindowOptions, canvas, div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proseframe::document::{EditOptions, Error, Feature, Initial, Kit, Session};
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::{HiddenKind, HiddenRange, HiddenText, HideAnnotations};
use proseframe::gpui::EditorView;
use proseframe::model::{
    Annotation, BlockType, Contents, Fragment, FragmentBuilder, MarkSpec, Range, Schema, builtin,
};
use proseframe::view::Theme;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::reflow::{Curve, Order, Phasing, ReflowTuning, Spring};
use proseframe::{Automerge, Document};

/// The three layers: the annotation kind and the switch's label.
const LAYERS: [(&str, &str); 3] = [
    ("filler", "Fillers"),
    ("repeat", "Repeats"),
    ("false-start", "False starts"),
];

/// The heading whose section folds.
const FOLDING: &str = "Notes";

/// How many times `--long` repeats the conversation (about 2,000
/// paragraphs).
const LONG_REPEATS: usize = 150;

fn main() {
    let dark = std::env::args().any(|a| a == "--dark");
    let long = std::env::args().any(|a| a == "--long");
    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds {
            origin: point(px(80.0), px(60.0)),
            size: size(px(1280.0), px(920.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("reflow motion".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let folded: Folded = Rc::new(RefCell::new(BTreeSet::new()));
                let tuning = ReflowTuning::default();
                let sections = Feature::new("sections").hide(Sections {
                    folded: folded.clone(),
                });
                let docs = [
                    document(conversation(long), kit().with(sections).unwrap()),
                    document(note(), kit()),
                ];
                let main = {
                    let doc = docs[0].clone();
                    cx.new(|cx| {
                        let mut view = EditorView::new(doc, cx);
                        view.style_mut().set_theme_override(dark.then(Theme::dark));
                        view.set_a11y_label("Conversation".to_owned());
                        view.style_mut().set_reflow(true);
                        view.style_mut().reflow_mut().set_tuning(tuning.clone());
                        view
                    })
                };
                let note = cx.new(|cx| {
                    let mut view = EditorView::new(docs[1].clone(), cx);
                    view.style_mut()
                        .set_sizing(Sizing::FitContent(FitContent::new()));
                    view.style_mut().set_theme_override(dark.then(Theme::dark));
                    view.set_a11y_label("Note".to_owned());
                    view.style_mut().set_reflow(true);
                    view.style_mut().reflow_mut().set_tuning(tuning.clone());
                    view
                });
                let demo = cx.new(|cx| Demo::new(docs, main, note, folded, dark, tuning, cx));
                let focus = demo.read(cx).focus.clone();
                window.focus(&focus, cx);
                demo
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// What both documents are opened under: the schema, every annotation
/// kind allowed.
fn kit() -> Kit {
    let mut config = SurfaceConfig::rich_text();
    config.annotations = SurfaceConfig::every_annotation_of(&schema());
    Kit::new(schema(), config)
}

/// A document under `kit` that starts with `content`.
fn document(content: Fragment, kit: Kit) -> Document<Automerge> {
    Document::create(
        Automerge,
        kit.profile("reflow-motion"),
        Session::new("reader"),
        Initial::new().content(content),
    )
    .unwrap()
}

/// The headings folded, shared by the switch and the provider.
type Folded = Rc<RefCell<BTreeSet<String>>>;

/// The schema: the built-in one and the three layers' annotation kinds.
fn schema() -> Schema {
    let mut schema = Schema::builtin();
    for (kind, _) in LAYERS {
        schema.add_mark(MarkSpec::flag(kind).annotated()).unwrap();
    }
    schema
}

/// The conversation, once or (`long`) about 2,000 paragraphs of it. In
/// each line `{f:..}` is a filler, `{r:..}` a repeated word and `{s:..}`
/// a false start: the text between the braces goes in, annotated with
/// the layer's kind.
fn conversation(long: bool) -> Fragment {
    let blocks: [(BlockType, &str); 14] = [
        (BlockType::heading(1).unwrap(), "The boat in the garden"),
        (
            BlockType::Paragraph,
            "A: So {f:um, }the boat has been sitting in {r:the }the garden since {f:uh, }March, and every weekend I tell myself {s:I'll get — }I'll get the hull sanded before the weather turns, and every weekend it rains.",
        ),
        (
            BlockType::Paragraph,
            "B: {s:Did you ever — }Have you actually measured it? Because {f:like, }the trailer you showed me looked {r:a bit, a bit, }a bit short for something that long.",
        ),
        (
            BlockType::Paragraph,
            "A: {f:Well, }{s:it's — }It's fourteen feet, {f:you know, }give or take, and the trailer is twelve, so {r:the the }the back end sort of hangs over the fence, which the people next door have {f:um }opinions about.",
        ),
        (BlockType::Paragraph, "{f:Uh.}"),
        (
            BlockType::Paragraph,
            "B: {f:Right. }And the paint? {s:You said you were going to — }You said the old paint was coming off in sheets.",
        ),
        (
            BlockType::Paragraph,
            "A: {f:Yeah, }{s:so I — }so I scraped one side with {r:a, a }a putty knife and it took {f:like }four hours, and then I found out {s:there's a — }there's a tool for exactly that, which {f:uh, }would have taken twenty minutes.",
        ),
        (BlockType::heading(1).unwrap(), FOLDING),
        (
            BlockType::Paragraph,
            "Recorded at a kitchen table; a kettle boils partway through and covers about a minute of it.",
        ),
        (
            BlockType::Paragraph,
            "Names are left out, and so is the street.",
        ),
        (
            BlockType::Paragraph,
            "Lengths are as the speaker gave them, not measured.",
        ),
        (BlockType::heading(1).unwrap(), "Afterwards"),
        (
            BlockType::Paragraph,
            "B: {r:So, so, }So when are you putting it in the water? A: {f:Um, }{s:not — }not this year, {f:honestly, }but the oars are {r:in the, in the }in the shed already, {f:so.}",
        ),
        (
            BlockType::Paragraph,
            "B: {f:Uh huh. }{s:And the — }And the trailer? A: {f:Oh, }the trailer is {r:fine, fine, }fine.",
        ),
    ];
    let repeats = if long { LONG_REPEATS } else { 1 };
    Fragment::build(|f| {
        for _ in 0..repeats {
            for (kind, line) in &blocks {
                write_line(f, kind.clone(), line);
            }
        }
    })
}

/// The note in the box: one paragraph that wraps over a few rows.
fn note() -> Fragment {
    Fragment::build(|f| {
        write_line(
            f,
            BlockType::Paragraph,
            "Follow-up: {f:um, }ask about {r:the }the trailer's length, {s:and the — }and whether the {f:uh }people next door {r:ever, ever }ever got an answer about the fence. {f:Also, }{s:the pai— }the paint scraper.",
        );
    })
}

/// Add a block of `kind` holding `line`, its marked words annotated.
fn write_line(f: &mut FragmentBuilder, kind: BlockType, line: &str) {
    let mut runs = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let Some(open) = rest.find('{') else {
            runs.push((None, rest));
            break;
        };
        runs.push((None, &rest[..open]));
        let close = open + rest[open..].find('}').expect("a closing brace");
        let (tag, words) = rest[open + 1..close].split_once(':').expect("a tag");
        let kind = match tag {
            "f" => "filler",
            "r" => "repeat",
            "s" => "false-start",
            other => panic!("unknown layer {other}"),
        };
        runs.push((Some(f.annotation(Annotation::of_kind(kind))), words));
        rest = &rest[close + 1..];
    }
    let block = f.block(kind);
    for (annotation, text) in runs {
        match annotation {
            Some(key) => block.annotated(&key, text),
            None => block.text(text),
        };
    }
}

/// Folds the blocks under each folded heading, up to the next heading,
/// derived from the document every time it is asked.
struct Sections {
    folded: Folded,
}

impl HiddenText for Sections {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let folded = self.folded.borrow();
        let blocks: Vec<_> = doc.blocks().collect();
        let mut out = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            if block.block.type_name != builtin::HEADING {
                continue;
            }
            let title = doc.block_text(block.index).unwrap_or_default();
            if !folded.contains(&title) {
                continue;
            }
            let under: Vec<_> = blocks[i + 1..]
                .iter()
                .take_while(|b| b.block.type_name != builtin::HEADING)
                .collect();
            if let Some(last) = under.last() {
                out.push(HiddenRange::folded(Range::new(
                    block.range.end,
                    last.range.end,
                )));
            }
        }
        out
    }
}

// ----- the knobs -----

/// The values a product tuned the motion to by eye with this window:
/// 300 ms, emphasized movement, quintic fades, a long line travel with a
/// large overlap, words fading during the slide and blocks before it.
fn tuned() -> ReflowTuning {
    ReflowTuning {
        duration_ms: 300.0,
        movement: Curve::Emphasized,
        fade: Curve::OutQuint,
        line_travel: 64.0,
        line_overlap: 0.75,
        words: Phasing {
            order: Order::During,
            fade_share: 0.65,
            overlap: 0.80,
        },
        blocks: Phasing {
            order: Order::Before,
            fade_share: 1.00,
            overlap: 0.90,
        },
        slow_motion: 1.0,
    }
}

/// What the panel tunes: the motion's numbers, the spring a curve set to
/// a spring uses, and the window's own slow motion.
#[derive(Clone, Debug)]
struct Tuning {
    motion: ReflowTuning,
    spring: Spring,
    slow: bool,
    slow_factor: f32,
}

impl Tuning {
    /// The numbers the views run on: the spring wherever a curve is one,
    /// and slow motion when it is on.
    fn applied(&self) -> ReflowTuning {
        let spring = |curve: &Curve| match curve {
            Curve::Spring(_) => Curve::Spring(self.spring),
            other => other.clone(),
        };
        ReflowTuning {
            movement: spring(&self.motion.movement),
            fade: spring(&self.motion.fade),
            slow_motion: if self.slow { self.slow_factor } else { 1.0 },
            ..self.motion.clone()
        }
    }
}

/// A number of the motion with a slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Knob {
    Duration,
    Stiffness,
    Damping,
    Mass,
    LineTravel,
    LineOverlap,
    WordShare,
    WordOverlap,
    BlockShare,
    BlockOverlap,
    SlowMotion,
}

impl Knob {
    const ALL: [Knob; 11] = [
        Knob::Duration,
        Knob::Stiffness,
        Knob::Damping,
        Knob::Mass,
        Knob::LineTravel,
        Knob::LineOverlap,
        Knob::WordShare,
        Knob::WordOverlap,
        Knob::BlockShare,
        Knob::BlockOverlap,
        Knob::SlowMotion,
    ];

    fn label(self) -> &'static str {
        match self {
            Knob::Duration => "duration",
            Knob::Stiffness => "stiffness",
            Knob::Damping => "damping",
            Knob::Mass => "mass",
            Knob::LineTravel => "line travel",
            Knob::LineOverlap => "line overlap",
            Knob::WordShare => "fade share",
            Knob::WordOverlap => "overlap",
            Knob::BlockShare => "fade share",
            Knob::BlockOverlap => "overlap",
            Knob::SlowMotion => "slow motion",
        }
    }

    /// The range and the step a click on − or + moves by.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Knob::Duration => (80.0, 1500.0, 10.0),
            Knob::Stiffness => (20.0, 1200.0, 10.0),
            Knob::Damping => (0.0, 100.0, 1.0),
            Knob::Mass => (0.1, 5.0, 0.1),
            Knob::LineTravel => (0.0, 80.0, 1.0),
            Knob::SlowMotion => (1.0, 20.0, 0.5),
            Knob::LineOverlap
            | Knob::WordShare
            | Knob::WordOverlap
            | Knob::BlockShare
            | Knob::BlockOverlap => (0.0, 1.0, 0.05),
        }
    }

    fn get(self, t: &Tuning) -> f32 {
        let m = &t.motion;
        match self {
            Knob::Duration => m.duration_ms,
            Knob::Stiffness => t.spring.stiffness,
            Knob::Damping => t.spring.damping,
            Knob::Mass => t.spring.mass,
            Knob::LineTravel => m.line_travel,
            Knob::LineOverlap => m.line_overlap,
            Knob::WordShare => m.words.fade_share,
            Knob::WordOverlap => m.words.overlap,
            Knob::BlockShare => m.blocks.fade_share,
            Knob::BlockOverlap => m.blocks.overlap,
            Knob::SlowMotion => t.slow_factor,
        }
    }

    fn set(self, t: &mut Tuning, value: f32) {
        let (lo, hi, step) = self.range();
        let value = ((value.clamp(lo, hi) / step).round() * step).clamp(lo, hi);
        let m = &mut t.motion;
        match self {
            Knob::Duration => m.duration_ms = value,
            Knob::Stiffness => t.spring.stiffness = value,
            Knob::Damping => t.spring.damping = value,
            Knob::Mass => t.spring.mass = value.max(0.1),
            Knob::LineTravel => m.line_travel = value,
            Knob::LineOverlap => m.line_overlap = value,
            Knob::WordShare => m.words.fade_share = value.max(0.05),
            Knob::WordOverlap => m.words.overlap = value,
            Knob::BlockShare => m.blocks.fade_share = value.max(0.05),
            Knob::BlockOverlap => m.blocks.overlap = value,
            Knob::SlowMotion => t.slow_factor = value,
        }
    }

    fn readout(self, value: f32) -> String {
        match self {
            Knob::Duration => format!("{value:.0} ms"),
            Knob::Stiffness | Knob::Damping => format!("{value:.0}"),
            Knob::Mass => format!("{value:.1}"),
            Knob::LineTravel => format!("{value:.0} px"),
            Knob::SlowMotion => format!("× {value:.1}"),
            _ => format!("{value:.2}"),
        }
    }
}

/// The curves a choice cycles through: the named ones, then a spring.
fn cycled(curve: &Curve, spring: Spring, step: i32) -> Curve {
    let mut all = Curve::NAMED.to_vec();
    all.push(Curve::Spring(spring));
    let at = match curve {
        Curve::Spring(_) => all.len() - 1,
        curve => all.iter().position(|c| c == curve).unwrap_or(0),
    };
    let n = all.len() as i32;
    all.swap_remove((at as i32 + step).rem_euclid(n).unsigned_abs() as usize)
}

/// A curve or an order, cycled with ‹ ›.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Movement,
    Fade,
    WordOrder,
    BlockOrder,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Choice::Movement => "movement",
            Choice::Fade => "fade",
            Choice::WordOrder | Choice::BlockOrder => "order",
        }
    }

    fn readout(self, t: &Tuning) -> String {
        let curve = |curve: &Curve| match curve {
            Curve::Spring(_) => format!(
                "spring (damping ratio {:.2}, settles in {:.0} ms)",
                t.spring.damping_ratio(),
                t.spring.settle_ms()
            ),
            curve => curve.name().to_owned(),
        };
        match self {
            Choice::Movement => curve(&t.motion.movement),
            Choice::Fade => curve(&t.motion.fade),
            Choice::WordOrder => t.motion.words.order.name().to_owned(),
            Choice::BlockOrder => t.motion.blocks.order.name().to_owned(),
        }
    }

    fn cycle(self, t: &mut Tuning, step: i32) {
        let spring = t.spring;
        let m = &mut t.motion;
        match self {
            Choice::Movement => m.movement = cycled(&m.movement, spring, step),
            Choice::Fade => m.fade = cycled(&m.fade, spring, step),
            Choice::WordOrder => m.words.order = m.words.order.cycled(step),
            Choice::BlockOrder => m.blocks.order = m.blocks.order.cycled(step),
        }
    }
}

/// One motion's frames, as the main view timed them.
#[derive(Clone, Debug, Default)]
struct Timing {
    frames: usize,
    /// Layout, motion and paint of each frame, in milliseconds.
    work: Vec<(f32, f32, f32)>,
    /// Between one frame and the next, in milliseconds.
    intervals: Vec<f32>,
    last_at: Option<Instant>,
}

impl Timing {
    fn summary(&self) -> String {
        if self.work.is_empty() {
            return "no motion timed yet".to_owned();
        }
        let n = self.work.len() as f32;
        let total: Vec<f32> = self.work.iter().map(|(l, m, p)| l + m + p).collect();
        let mean = |f: &dyn Fn(&(f32, f32, f32)) -> f32| self.work.iter().map(f).sum::<f32>() / n;
        let max_total = total.iter().copied().fold(0.0, f32::max);
        let interval = if self.intervals.is_empty() {
            "–".to_owned()
        } else {
            let mean = self.intervals.iter().sum::<f32>() / self.intervals.len() as f32;
            let max = self.intervals.iter().copied().fold(0.0, f32::max);
            format!("{mean:.1} ms mean, {max:.1} ms max")
        };
        format!(
            "{} frames · work {:.2} ms mean, {max_total:.2} ms max (layout {:.2}, motion {:.2}, paint {:.2}) · interval {interval}",
            self.frames,
            total.iter().sum::<f32>() / n,
            mean(&|w| w.0),
            mean(&|w| w.1),
            mean(&|w| w.2),
        )
    }
}

/// The window: the document, the switches over it, and the panel.
struct Demo {
    /// The conversation's document and the note's.
    docs: [Document<Automerge>; 2],
    main: Entity<EditorView>,
    note: Entity<EditorView>,
    layers: [bool; 3],
    folded: Folded,
    dark: bool,
    tuning: Tuning,
    motion: bool,
    focus: FocusHandle,
    /// The slider being dragged.
    dragging: Option<Knob>,
    /// Where each slider's track was laid out, for a drag.
    tracks: Vec<Rc<Cell<Option<Bounds<Pixels>>>>>,
    /// The motion being timed and the last one timed.
    timing: Timing,
    last_timing: Timing,
    was_moving: bool,
    status: String,
}

impl Demo {
    fn new(
        docs: [Document<Automerge>; 2],
        main: Entity<EditorView>,
        note: Entity<EditorView>,
        folded: Folded,
        dark: bool,
        tuning: ReflowTuning,
        cx: &mut Context<Self>,
    ) -> Demo {
        // Every frame the main view draws while it moves, timed.
        cx.observe(&main, |this: &mut Demo, view, cx| {
            let moving = view.read(cx).style().reflow().is_moving();
            let stats = view.read(cx).frame_stats();
            if moving {
                let now = Instant::now();
                if let Some(at) = this.timing.last_at {
                    this.timing.intervals.push(ms(now - at));
                }
                this.timing.last_at = Some(now);
                this.timing.frames += 1;
                this.timing
                    .work
                    .push((ms(stats.layout), ms(stats.reflow), ms(stats.paint)));
            } else if this.was_moving {
                this.last_timing = std::mem::take(&mut this.timing);
                cx.notify();
            }
            this.was_moving = moving;
        })
        .detach();
        Demo {
            docs,
            main,
            note,
            layers: [false; 3],
            folded,
            dark,
            tuning: Tuning {
                motion: tuning,
                spring: Spring::default(),
                slow: false,
                slow_factor: 6.0,
            },
            motion: true,
            focus: cx.focus_handle(),
            dragging: None,
            tracks: Knob::ALL.iter().map(|_| Rc::new(Cell::new(None))).collect(),
            timing: Timing::default(),
            last_timing: Timing::default(),
            was_moving: false,
            status: String::new(),
        }
    }

    fn views(&self) -> [Entity<EditorView>; 2] {
        [self.main.clone(), self.note.clone()]
    }

    /// Give both views the tuning.
    fn apply_tuning(&mut self, cx: &mut Context<Self>) {
        let tuning = self.tuning.applied();
        for view in self.views() {
            view.update(cx, |view, cx| {
                view.style_mut().reflow_mut().set_tuning(tuning.clone());
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Switch layer `i` on or off in both documents: put on or take off
    /// the feature that hides its kind. Each view hears of it and draws
    /// again.
    fn toggle_layer(&mut self, i: usize, cx: &mut Context<Self>) {
        self.layers[i] = !self.layers[i];
        let (kind, _) = LAYERS[i];
        let on = self.layers[i];
        self.timing = Timing::default();
        for doc in &self.docs {
            if on {
                let hide = HideAnnotations::new(HiddenKind::Omitted, [kind]);
                doc.add_feature(Feature::new(kind).hide(hide)).unwrap();
            } else {
                doc.remove_feature(kind).unwrap();
            }
        }
        cx.notify();
    }

    fn toggle_fold(&mut self, cx: &mut Context<Self>) {
        {
            let mut folded = self.folded.borrow_mut();
            if !folded.remove(FOLDING) {
                folded.insert(FOLDING.to_owned());
            }
        }
        self.timing = Timing::default();
        // Nothing in the document changed, so the providers are asked
        // again by hand, and the view drawn again.
        self.docs[0]
            .edit(EditOptions::maintenance("Fold the notes"), |edit| {
                edit.redraw();
                Ok::<_, Error>(())
            })
            .unwrap();
        self.main.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn replay(&mut self, cx: &mut Context<Self>) {
        let mut any = false;
        self.timing = Timing::default();
        for view in self.views() {
            view.update(cx, |view, cx| {
                any |= view.replay_reflow();
                cx.notify();
            });
        }
        self.status = if any {
            String::new()
        } else {
            "nothing to replay: switch something first (a resize or an edit since \
             the last motion makes it stale)"
                .to_owned()
        };
        cx.notify();
    }

    fn toggle_motion(&mut self, cx: &mut Context<Self>) {
        self.motion = !self.motion;
        let on = self.motion;
        for view in self.views() {
            view.update(cx, |view, cx| {
                view.style_mut().set_reflow(on);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn toggle_slow(&mut self, cx: &mut Context<Self>) {
        self.tuning.slow = !self.tuning.slow;
        self.apply_tuning(cx);
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.tuning.motion = ReflowTuning::default();
        self.tuning.spring = Spring::default();
        self.status = "Proseframe's defaults".to_owned();
        self.apply_tuning(cx);
    }

    fn load_tuned(&mut self, cx: &mut Context<Self>) {
        self.tuning.motion = tuned();
        self.status = "the tuned values".to_owned();
        self.apply_tuning(cx);
    }

    /// Print the tuning as Rust, ready to become a look's values.
    fn print(&mut self) {
        let t = self.tuning.applied();
        let curve = |c: &Curve| match c {
            Curve::Spring(s) => format!(
                "Curve::Spring(Spring {{ stiffness: {:.1}, damping: {:.1}, mass: {:.2}, rest: {} }})",
                s.stiffness, s.damping, s.mass, s.rest
            ),
            Curve::Bezier(a, b, c, d) => format!("Curve::Bezier({a}, {b}, {c}, {d})"),
            Curve::Custom(_) => "Curve::custom(..)".to_owned(),
            named => format!("Curve::{named:?}"),
        };
        let order = |o: Order| format!("Order::{o:?}");
        println!(
            "ReflowTuning {{\n    duration_ms: {:.1},\n    movement: {},\n    fade: {},\n    \
             line_travel: {:.1},\n    line_overlap: {:.2},\n    words: Phasing {{\n        \
             order: {},\n        fade_share: {:.2},\n        overlap: {:.2},\n    }},\n    \
             blocks: Phasing {{\n        order: {},\n        fade_share: {:.2},\n        \
             overlap: {:.2},\n    }},\n    slow_motion: 1.0,\n}}\n\
             // last motion: {}",
            t.duration_ms,
            curve(&t.movement),
            curve(&t.fade),
            t.line_travel,
            t.line_overlap,
            order(t.words.order),
            t.words.fade_share,
            t.words.overlap,
            order(t.blocks.order),
            t.blocks.fade_share,
            t.blocks.overlap,
            self.last_timing.summary(),
        );
        self.status = "values printed to stdout".to_owned();
    }

    fn nudge(&mut self, knob: Knob, steps: f32, cx: &mut Context<Self>) {
        let (_, _, step) = knob.range();
        let value = knob.get(&self.tuning) + steps * step;
        knob.set(&mut self.tuning, value);
        self.apply_tuning(cx);
    }

    fn drag_to(&mut self, knob: Knob, x: Pixels, cx: &mut Context<Self>) {
        let at = Knob::ALL.iter().position(|k| *k == knob).unwrap_or(0);
        let Some(track) = self.tracks[at].get() else {
            return;
        };
        let width = f32::from(track.size.width).max(1.0);
        let t = (f32::from(x - track.origin.x) / width).clamp(0.0, 1.0);
        let (lo, hi, _) = knob.range();
        knob.set(&mut self.tuning, lo + t * (hi - lo));
        self.apply_tuning(cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Only while the panel holds the focus: typed into the text, a key
        // is the text's.
        if !self.focus.is_focused(window) {
            return;
        }
        match event.keystroke.key.as_str() {
            "1" => self.toggle_layer(0, cx),
            "2" => self.toggle_layer(1, cx),
            "3" => self.toggle_layer(2, cx),
            "f" => self.toggle_fold(cx),
            "r" => self.replay(cx),
            "s" => self.toggle_slow(cx),
            "m" => self.toggle_motion(cx),
            "t" => self.load_tuned(cx),
            "p" => {
                self.print();
                cx.notify();
            }
            "0" => self.reset(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ----- drawing -----

    fn colors(&self) -> Colors {
        if self.dark {
            Colors {
                page: rgb(0x1c1c1f),
                panel: rgb(0x232327),
                ink: rgb(0xe6e6ea),
                muted: rgb(0x9a9aa6),
                on: rgb(0x3d5a80),
                off: rgb(0x2a2a2e),
                rule: rgb(0x3a3a40),
                knob: rgb(0xc9daf0),
            }
        } else {
            Colors {
                page: rgb(0xffffff),
                panel: rgb(0xf6f6f8),
                ink: rgb(0x22222a),
                muted: rgb(0x6a6a76),
                on: rgb(0xc9daf0),
                off: rgb(0xf0f0f3),
                rule: rgb(0xd6d6de),
                knob: rgb(0x3d5a80),
            }
        }
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: String,
        on: bool,
        cx: &mut Context<Self>,
        click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let c = self.colors();
        div()
            .id(id.into())
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(c.muted)
            .bg(if on { c.on } else { c.off })
            .text_color(c.ink)
            .child(label)
            .on_click(cx.listener(move |this: &mut Self, _, _, cx| click(this, cx)))
    }

    fn slider(&self, knob: Knob, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.colors();
        let at = Knob::ALL.iter().position(|k| *k == knob).unwrap_or(0);
        let value = knob.get(&self.tuning);
        let (lo, hi, _) = knob.range();
        let t = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
        let track = self.tracks[at].clone();
        const TRACK: f32 = 132.0;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().w(px(84.0)).text_color(c.muted).child(knob.label()))
            .child(
                div()
                    .id(SharedString::from(format!("track-{at}")))
                    .relative()
                    .w(px(TRACK))
                    .h(px(18.0))
                    .child(
                        div()
                            .absolute()
                            .top(px(8.0))
                            .left_0()
                            .w_full()
                            .h(px(2.0))
                            .bg(c.rule),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(3.0))
                            .left(px(t * TRACK - 6.0))
                            .size(px(12.0))
                            .rounded_full()
                            .bg(c.knob),
                    )
                    .child(
                        canvas(move |bounds, _, _| track.set(Some(bounds)), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this: &mut Self, e: &MouseDownEvent, _, cx| {
                            this.dragging = Some(knob);
                            this.drag_to(knob, e.position.x, cx);
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(
                div()
                    .w(px(64.0))
                    .text_color(c.ink)
                    .child(knob.readout(value)),
            )
            .child(self.button(
                format!("minus-{at}"),
                "−".to_owned(),
                false,
                cx,
                move |this, cx| this.nudge(knob, -1.0, cx),
            ))
            .child(self.button(
                format!("plus-{at}"),
                "+".to_owned(),
                false,
                cx,
                move |this, cx| this.nudge(knob, 1.0, cx),
            ))
    }

    fn choice(&self, choice: Choice, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.colors();
        let id = format!("{choice:?}");
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().w(px(84.0)).text_color(c.muted).child(choice.label()))
            .child(self.button(
                format!("{id}-back"),
                "‹".to_owned(),
                false,
                cx,
                move |this, cx| {
                    choice.cycle(&mut this.tuning, -1);
                    this.apply_tuning(cx);
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_color(c.ink)
                    .child(choice.readout(&self.tuning)),
            )
            .child(self.button(
                format!("{id}-on"),
                "›".to_owned(),
                false,
                cx,
                move |this, cx| {
                    choice.cycle(&mut this.tuning, 1);
                    this.apply_tuning(cx);
                },
            ))
    }

    fn heading(&self, text: &str) -> impl IntoElement {
        let c = self.colors();
        div()
            .mt_2()
            .pt_2()
            .border_t_1()
            .border_color(c.rule)
            .text_color(c.ink)
            .child(text.to_owned())
    }
}

/// The panel's colors.
#[derive(Clone, Copy)]
struct Colors {
    page: gpui::Rgba,
    panel: gpui::Rgba,
    ink: gpui::Rgba,
    muted: gpui::Rgba,
    on: gpui::Rgba,
    off: gpui::Rgba,
    rule: gpui::Rgba,
    knob: gpui::Rgba,
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.colors();
        let folded = self.folded.borrow().contains(FOLDING);
        let mut bar = div().flex().flex_row().flex_wrap().gap_2().p_2();
        for (i, (_, label)) in LAYERS.iter().enumerate() {
            let on = self.layers[i];
            bar = bar.child(self.button(
                format!("layer-{i}"),
                format!("{} {label} ({})", if on { "●" } else { "○" }, i + 1),
                on,
                cx,
                move |this, cx| this.toggle_layer(i, cx),
            ));
        }
        bar = bar.child(self.button(
            "fold",
            format!("{} Fold notes (F)", if folded { "●" } else { "○" }),
            folded,
            cx,
            |this, cx| this.toggle_fold(cx),
        ));

        let reduced = self.main.read(cx).style().reduced_motion();
        let moving = self.main.read(cx).style().reflow().is_moving()
            || self.note.read(cx).style().reflow().is_moving();
        let mut panel = div()
            .id("panel")
            .w(px(420.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg(c.panel)
            .text_sm()
            .overflow_y_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
                    // A press in the note is the note's: it keeps the focus
                    // it took.
                    if !this.note.focus_handle(cx).is_focused(window) {
                        window.focus(&this.focus, cx);
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(self.button(
                        "motion",
                        format!("{} Motion (M)", if self.motion { "●" } else { "○" }),
                        self.motion,
                        cx,
                        |this, cx| this.toggle_motion(cx),
                    ))
                    .child(
                        self.button("replay", "Replay (R)".to_owned(), false, cx, |this, cx| {
                            this.replay(cx)
                        }),
                    )
                    .child(self.button(
                        "slow",
                        format!(
                            "{} Slow × {:.1} (S)",
                            if self.tuning.slow { "●" } else { "○" },
                            self.tuning.slow_factor
                        ),
                        self.tuning.slow,
                        cx,
                        |this, cx| this.toggle_slow(cx),
                    ))
                    .child(self.button(
                        "print",
                        "Print values (P)".to_owned(),
                        false,
                        cx,
                        |this, cx| {
                            this.print();
                            cx.notify();
                        },
                    ))
                    .child(self.button(
                        "tuned",
                        "Tuned values (T)".to_owned(),
                        false,
                        cx,
                        |this, cx| this.load_tuned(cx),
                    ))
                    .child(self.button(
                        "reset",
                        "Defaults (0)".to_owned(),
                        false,
                        cx,
                        |this, cx| this.reset(cx),
                    )),
            );
        if reduced {
            panel = panel.child(
                div()
                    .text_color(c.ink)
                    .child("Reduced motion is on in the system settings: the motion snaps."),
            );
        }
        panel = panel
            .child(self.heading("Timing"))
            .child(self.slider(Knob::Duration, cx))
            .child(self.choice(Choice::Movement, cx))
            .child(self.choice(Choice::Fade, cx))
            .child(self.slider(Knob::SlowMotion, cx))
            .child(self.heading("The spring, for a curve set to one"))
            .child(self.slider(Knob::Stiffness, cx))
            .child(self.slider(Knob::Damping, cx))
            .child(self.slider(Knob::Mass, cx))
            .child(self.heading("A piece that changes lines"))
            .child(self.slider(Knob::LineTravel, cx))
            .child(self.slider(Knob::LineOverlap, cx))
            .child(self.heading("Words hidden or shown, against the gap"))
            .child(self.choice(Choice::WordOrder, cx))
            .child(self.slider(Knob::WordShare, cx))
            .child(self.slider(Knob::WordOverlap, cx))
            .child(self.heading("Blocks folded, against the slide"))
            .child(self.choice(Choice::BlockOrder, cx))
            .child(self.slider(Knob::BlockShare, cx))
            .child(self.slider(Knob::BlockOverlap, cx))
            .child(self.heading("A note fitted to its content"))
            .child(
                div()
                    .border_1()
                    .border_color(c.rule)
                    .rounded_md()
                    .child(self.note.clone()),
            )
            .child(div().text_color(c.muted).child("below the note"))
            .child(self.heading("Frames of the last motion (main view)"))
            .child(div().text_color(c.muted).child(if moving {
                "moving…".to_owned()
            } else {
                self.last_timing.summary()
            }))
            .child(div().text_color(c.muted).child(self.status.clone()))
            .child(div().text_color(c.muted).child(
                "Keys (1 2 3 F R S M T P 0) work while the text is not focused: click the panel.",
            ));
        let _ = window;
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(c.page)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_move(cx.listener(|this: &mut Self, e: &MouseMoveEvent, _, cx| {
                if let Some(knob) = this.dragging {
                    if e.dragging() {
                        this.drag_to(knob, e.position.x, cx);
                    } else {
                        this.dragging = None;
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this: &mut Self, _, _, _| this.dragging = None),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(div().flex_1().child(self.main.clone())),
            )
            .child(panel)
    }
}
