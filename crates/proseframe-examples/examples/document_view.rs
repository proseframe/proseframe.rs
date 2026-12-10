//! Open a document in the editor view.
//!
//! ```text
//! cargo run -p proseframe-examples --example document_view -- fixtures/documents/article.automerge
//! cargo run -p proseframe-examples --example document_view -- <file> --check        # lays out, measures, exits
//! cargo run -p proseframe-examples --example document_view -- <file> --check --type "hello"
//! cargo run -p proseframe-examples --example document_view -- <file> --dark|--light # force a scheme
//! cargo run -p proseframe-examples --example document_view -- --marks                # every mark, built in
//! cargo run -p proseframe-examples --example document_view -- --marks --custom-blocks # + the block hook
//! cargo run -p proseframe-examples --example document_view -- --tables            # tables, built in
//! cargo run -p proseframe-examples --example document_view -- <file> --store memory # on the in-memory store
//! cargo run -p proseframe-examples --example document_view -- <file> --noto          # in the repository's Noto
//! ```
//!
//! The view takes its fonts from the window, as `EditorView::new` does
//! for any host: the platform's UI font for text and its monospace for
//! code. `--noto` registers the repository's Noto Serif and Noto Sans
//! Mono (`fixtures/fonts`) and names them in the typography instead, which
//! is what the PNG renderer and the tests use, and what this example used
//! before the view inherited its fonts: the one to compare `--check`
//! numbers and captures with.
//!
//! `--store memory|automerge` (default `automerge`, or what
//! `PROSEFRAME_STORE` says when the flag is absent) picks the backend the
//! document runs on. A built document is created on it; a file is opened
//! on Automerge, whose bytes it holds, and when `memory` is asked its
//! content is copied into a new document on the in-memory store, so the
//! same document can be tried on both.
//!
//! `--marks` needs no file: it builds a document carrying every
//! [`Mark`] the engine can apply, a code block, two **inline atoms**
//! (`proseframe::model::atoms`) and the two **block atoms** (a horizontal
//! rule and an image), to look at how each one draws — and, under
//! `--check`, so the glyph round trip runs over a block whose text was
//! shaped with placeholders in it, including one that holds a hard break
//! *beside* an atom, where the paint line's offset and the atom map both
//! apply. `--custom-blocks` registers a [`BlockRenderer`] for
//! the code block's type **name**, which then draws its own bordered
//! panel instead of the view's flat one — the hook an
//! application uses to draw a block kind without forking the view.
//!
//! `--tables` needs no file either: a paragraph, a 3x3 table with a
//! header row, a merged cell and a stored column width, a paragraph, a
//! table with a 100-row body, and a paragraph. Under `--check` it adds
//! the tables report — the whole document laid out from cold with the
//! grids in it, one keystroke in a cell, and the caret round trip over
//! every text position of a sample of cells — and `--type` types into a
//! cell rather than into the middle of the document.
//!
//! `--type` (with `--check`) feeds the text through the editing path one
//! keystroke per frame and reports engine, layout and paint time per
//! keystroke.
//!
//! `--check` opens the window, times the first visible layout, lays out
//! the whole document, scrolls through it a viewport-half at a time
//! recording the layout and paint cost per frame, prints the numbers and
//! the accessibility statistics, and quits.

use std::time::{Duration, Instant};
use std::{env, fs, process};

use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Entity, Render, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, point, prelude::*, px, size,
};
use gpui_platform::application;
use proseframe::adapter::front_end::{FrameStats, a11y};
use proseframe::document::{Error, Initial, Profile, Read, Session};
use proseframe::engine::{Command, Placed, SurfaceConfig};
use proseframe::extension::{BlockInfo, BlockRenderer, Painter, ViewGeometry};
use proseframe::gpui::EditorView;
use proseframe::model::{
    Block, BlockType, Fragment, FragmentAtom, FragmentBuilder, Mark, MarkSpec, Payload, Place,
    Schema, builtin,
};
use proseframe::view::fonts::typography_for;
use proseframe::view::{Rect, Theme};
use proseframe::{Automerge, Document, Memory};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let noto = args.iter().any(|a| a == "--noto");
    let scheme = if args.iter().any(|a| a == "--dark") {
        Some(Theme::dark())
    } else if args.iter().any(|a| a == "--light") {
        Some(Theme::light())
    } else {
        None
    };
    let mut type_text: Option<String> = None;
    let mut store: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--type" => type_text = it.next().cloned(),
            "--store" => store = it.next().cloned(),
            a if a.starts_with("--") => {}
            a => positional.push(a.to_owned()),
        }
    }
    let marks = args.iter().any(|a| a == "--marks");
    let tables = args.iter().any(|a| a == "--tables");
    let custom_blocks = args.iter().any(|a| a == "--custom-blocks");
    let path = match positional.first().cloned() {
        Some(path) => path,
        None if marks => "marks".to_owned(),
        None if tables => "tables".to_owned(),
        None => {
            eprintln!(
                "usage: document_view <file.automerge> [--check] [--type TEXT] [--dark|--light] [--store memory|automerge]\n       document_view --marks [--custom-blocks] [--dark|--light] [--store memory|automerge]\n       document_view --tables [--check] [--type TEXT] [--dark|--light] [--store memory|automerge]"
            );
            process::exit(2);
        }
    };
    let store = store
        .or_else(|| env::var("PROSEFRAME_STORE").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "automerge".to_owned());
    let memory = match store.as_str() {
        "automerge" => false,
        "memory" => true,
        other => fail(&format!(
            "store {other} (from --store or PROSEFRAME_STORE): expected memory or automerge"
        )),
    };
    let document = if tables {
        Doc::create(memory, Schema::builtin(), tables_document())
    } else if marks {
        Doc::create(memory, marks_schema(), marks_document())
    } else {
        let bytes = fs::read(&path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        let opened = Document::open(
            Automerge,
            profile(Schema::builtin()),
            session(),
            bytes.as_slice(),
        )
        .unwrap_or_else(|e| fail(&format!("{path}: {e}")));
        if memory {
            let content = opened
                .read(|read| read.fragment(&read.everything()).map_err(Error::from))
                .and_then(|content| content)
                .unwrap_or_else(|e| fail(&format!("copying into the in-memory store: {e}")));
            Doc::create(true, Schema::builtin(), content)
        } else {
            Doc::Automerge(opened)
        }
    };
    println!("store: {store}");
    let (blocks, positions) = document.read(|read| (read.block_count(), read.len()));
    println!("document: {blocks} blocks, {positions} positions");

    application().run(move |cx: &mut App| {
        // `None`: the view's own default, the window's fonts.
        let typography = noto.then(|| {
            let status = proseframe_examples::load_noto(cx);
            for err in &status.errors {
                eprintln!("font: {err}");
            }
            println!(
                "fonts: {} files loaded; reading family {}; serif fallback {}; using {:?}",
                status.loaded_files.len(),
                if status.reading_family {
                    "available"
                } else {
                    "MISSING"
                },
                if status.serif_fallback {
                    "available"
                } else {
                    "missing"
                },
                status.family_in_use()
            );
            let typography = typography_for(&status);
            println!("code family: {}", typography.mono_family);
            typography
        });
        if typography.is_none() {
            println!("fonts: the window's (EditorView::new); --noto for the repository's Noto");
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds {
            origin: point(px(120.0), px(80.0)),
            size: size(px(860.0), px(960.0)),
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("document".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                println!("window appearance: {:?}", window.appearance());
                let view = cx.new(|cx| {
                    let mut view = document.view(cx);
                    if let Some(typography) = typography {
                        view.style_mut().set_typography(typography);
                    }
                    if custom_blocks {
                        // Keyed by the block type's *name* — a string, so
                        // the same call claims a type this crate has
                        // never heard of.
                        view.style_mut().set_block_renderer(
                            BlockType::CodeBlock.type_name(),
                            Rc::new(FramedCodeBlock),
                        );
                    }
                    view.style_mut().set_theme_override(scheme);
                    view.set_collect_a11y_stats(check);
                    view.set_a11y_label(
                        std::path::Path::new(&path)
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "Document".to_owned()),
                    );
                    view
                });
                let observed = view.clone();
                window
                    .observe_window_appearance(move |_, cx| {
                        observed.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                cx.new(|_| Demo {
                    document,
                    view,
                    check: check.then(|| Check {
                        type_text: type_text.clone(),
                        ..Check::default()
                    }),
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    process::exit(1)
}

/// The profile the document is created or opened under: `schema`, and
/// everything on.
fn profile(schema: Schema) -> Profile {
    Profile::new("document-view", schema, SurfaceConfig::rich_text())
}

fn session() -> Session {
    Session::new("reader")
}

/// The document, on the backend `--store` asked for.
enum Doc {
    Automerge(Document<Automerge>),
    Memory(Document<Memory>),
}

impl Doc {
    /// A new document under `schema` that starts with `content`, on the
    /// in-memory store or on Automerge.
    fn create(memory: bool, schema: Schema, content: Fragment) -> Doc {
        let initial = Initial::new().content(content);
        let made = if memory {
            Document::create(Memory, profile(schema), session(), initial).map(Doc::Memory)
        } else {
            Document::create(Automerge, profile(schema), session(), initial).map(Doc::Automerge)
        };
        made.unwrap_or_else(|e| fail(&format!("building the document: {e}")))
    }

    /// Read the document as it stands.
    fn read<T>(&self, f: impl FnOnce(Read<'_>) -> T) -> T {
        let read = match self {
            Doc::Automerge(doc) => doc.read(f),
            Doc::Memory(doc) => doc.read(f),
        };
        read.expect("no other call is running")
    }

    /// A view mounted on the document.
    fn view(&self, cx: &mut Context<EditorView>) -> EditorView {
        match self {
            Doc::Automerge(doc) => EditorView::new(doc.clone(), cx),
            Doc::Memory(doc) => EditorView::new(doc.clone(), cx),
        }
    }
}

/// The window's root: the view, plus the `--check` driver.
struct Demo {
    document: Doc,
    view: Entity<EditorView>,
    check: Option<Check>,
}

#[derive(Default)]
struct Check {
    step: usize,
    frames: Vec<FrameStats>,
    a11y_runs: usize,
    a11y_characters: usize,
    a11y_chunked: usize,
    /// `--type`: text fed through the editing path, one key per frame.
    type_text: Option<String>,
    typing: bool,
    typed: usize,
    pending_engine: Option<Duration>,
    /// Per keystroke: engine (command + invalidation), layout, paint.
    samples: Vec<(Duration, Duration, Duration)>,
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.check.is_some() {
            let this = cx.entity();
            window.on_next_frame(move |window, cx| {
                this.update(cx, |demo, cx| demo.step(window, cx));
            });
        }
        div().size_full().child(self.view.clone())
    }
}

impl Demo {
    /// Runs after each frame in check mode.
    fn step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(check) = self.check.as_mut() else {
            return;
        };
        let stats = self.view.read(cx).frame_stats();
        if check.typing {
            if let Some(engine) = check.pending_engine.take() {
                check.samples.push((engine, stats.layout, stats.paint));
            }
            let text: Vec<char> = check
                .type_text
                .as_deref()
                .unwrap_or_default()
                .chars()
                .collect();
            if check.typed < text.len() {
                let c = text[check.typed].to_string();
                check.typed += 1;
                let started = Instant::now();
                self.view.update(cx, |view, cx| {
                    let _ = view.execute(Command::InsertText(c));
                    cx.notify();
                });
                check.pending_engine = Some(started.elapsed());
            } else {
                self.report(window, cx);
                cx.quit();
            }
            return;
        }
        match check.step {
            0 => {
                // The first frame laid out the visible region; now the whole document.
                self.view.update(cx, |view, cx| {
                    view.request_layout_all();
                    cx.notify();
                });
            }
            1 => {
                // Start the scroll sweep from a cold cache, so every frame
                // pays for the blocks scrolling into view.
                self.view.update(cx, |view, cx| {
                    view.layout_mut().invalidate_all();
                    view.set_scroll_y(0.0);
                    cx.notify();
                });
            }
            _ => {
                check.frames.push(stats);
                if let Some(a) = stats.a11y {
                    check.a11y_runs = check.a11y_runs.max(a.runs);
                    check.a11y_characters = check.a11y_characters.max(a.characters);
                    check.a11y_chunked += a.chunked_rows;
                }
                let done = self.view.update(cx, |view, cx| {
                    let step = view.viewport_height().unwrap_or(400.0) * 0.5;
                    let before = view.scroll_y();
                    view.scroll_by(step);
                    cx.notify();
                    view.scroll_y() <= before
                });
                if done {
                    if check.type_text.is_some() && !check.typing {
                        // Put the caret in the middle of the document and
                        // start typing, one keystroke per frame.
                        check.typing = true;
                        // In a document with a table, type in a *cell*:
                        // the costlier case for the view.
                        let place = self.document.read(|read| typing_place(&read));
                        self.view.update(cx, |view, cx| {
                            let _ = view.execute(
                                Placed::MoveTo {
                                    place,
                                    extend: false,
                                }
                                .into(),
                            );
                            cx.notify();
                        });
                        check.step += 1;
                        return;
                    }
                    self.report(window, cx);
                    cx.quit();
                    return;
                }
            }
        }
        check.step += 1;
    }

    fn report(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(check) = self.check.as_ref() else {
            return;
        };
        let round_trip = self.view.update(cx, |view, _| {
            geometry_round_trip(view, &self.document, window)
        });
        let glyphs = self
            .view
            .update(cx, |view, _| glyph_enumeration_probe(view));
        let tables = self
            .view
            .update(cx, |view, _| table_probe(view, &self.document, window));
        let view = self.view.read(cx);
        let layout = view.layout();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!("\n== check ==");
        println!("blocks: {}", layout.block_count());
        println!("wrapped lines (whole document): {}", layout.measured_rows());
        println!("measured blocks: {}", layout.measured_count());
        println!(
            "geometry round trip with real glyphs: {} positions checked, {} mismatches",
            round_trip.0, round_trip.1
        );
        println!(
            "first visible layout: {:.2} ms (budget 16 ms)",
            view.first_layout_time().map(ms).unwrap_or(f64::NAN)
        );
        if let Some((d, n)) = view.layout_all_result() {
            println!(
                "whole document layout: {:.1} ms for {n} blocks (budget 200 ms)",
                ms(d)
            );
        }
        let mut layouts: Vec<f64> = check.frames.iter().map(|f| ms(f.layout)).collect();
        let mut paints: Vec<f64> = check.frames.iter().map(|f| ms(f.paint)).collect();
        layouts.sort_by(f64::total_cmp);
        paints.sort_by(f64::total_cmp);
        let pct = |v: &[f64], p: f64| {
            v.get(((v.len() as f64 - 1.0) * p).round() as usize)
                .copied()
                .unwrap_or(0.0)
        };
        println!(
            "scroll sweep: {} frames; layout per frame median {:.3} ms, p95 {:.3} ms, max {:.3} ms (budget 4 ms release)",
            check.frames.len(),
            pct(&layouts, 0.5),
            pct(&layouts, 0.95),
            pct(&layouts, 1.0)
        );
        println!(
            "paint per frame (scene build, CPU): median {:.3} ms, p95 {:.3} ms, max {:.3} ms",
            pct(&paints, 0.5),
            pct(&paints, 0.95),
            pct(&paints, 1.0)
        );
        let painted: Vec<usize> = check.frames.iter().map(|f| f.blocks_painted).collect();
        let shaped: Vec<usize> = check.frames.iter().map(|f| f.blocks_laid_out).collect();
        println!(
            "blocks exposed per frame: min {}, max {}; blocks shaped per frame: max {}, total {}",
            painted.iter().min().unwrap_or(&0),
            painted.iter().max().unwrap_or(&0),
            shaped.iter().max().unwrap_or(&0),
            shaped.iter().sum::<usize>()
        );
        let runs = view.exposed_text_runs();
        let stats = a11y::stats(&runs);
        println!(
            "accessibility (last frame): {} TextRun nodes, {} characters, {} chunked rows; max per frame during sweep: {} runs, {} characters, {} chunked rows total",
            stats.runs,
            stats.characters,
            stats.chunked_rows,
            check.a11y_runs,
            check.a11y_characters,
            check.a11y_chunked
        );
        if let Some(g) = glyphs {
            println!(
                "glyph enumeration (extension API, `glyphs::row_glyphs`): block {} with {} rows, {} glyphs, {} faces: {:.1} µs per pass over all rows (min of {} passes; median {:.1} µs), {:.0} ns per glyph",
                g.block,
                g.rows,
                g.glyphs,
                g.faces,
                g.min_us,
                g.passes,
                g.median_us,
                g.min_us * 1000.0 / g.glyphs.max(1) as f64
            );
            println!(
                "glyph positions vs fragment xs and baseline: {} checked, {} mismatches",
                g.checked, g.mismatches
            );
        }
        if !check.samples.is_empty() {
            let pick = |f: fn(&(Duration, Duration, Duration)) -> Duration| {
                let mut v: Vec<f64> = check.samples.iter().map(|s| ms(f(s))).collect();
                v.sort_by(f64::total_cmp);
                v
            };
            let engine = pick(|s| s.0);
            let layout_t = pick(|s| s.1);
            let paint_t = pick(|s| s.2);
            let total = {
                let mut v: Vec<f64> = check
                    .samples
                    .iter()
                    .map(|s| ms(s.0) + ms(s.1) + ms(s.2))
                    .collect();
                v.sort_by(f64::total_cmp);
                v
            };
            let row = |name: &str, v: &[f64]| {
                println!(
                    "  {name:<8} median {:.3} ms, p95 {:.3} ms, max {:.3} ms",
                    pct(v, 0.5),
                    pct(v, 0.95),
                    pct(v, 1.0)
                );
            };
            println!(
                "typing: {} keystrokes through the editing path",
                check.samples.len()
            );
            row("engine", &engine);
            row("layout", &layout_t);
            row("paint", &paint_t);
            row("total", &total);
            println!("  budget: engine + layout + paint under 2 ms in release");
        }
        if let Some(t) = tables {
            println!(
                "tables: {} in the document, {} cells, largest {}x{}",
                t.tables, t.cells, t.largest.0, t.largest.1
            );
            println!(
                "  whole document from cold with the tables laid out: {:.1} ms",
                t.cold_ms
            );
            println!(
                "  one keystroke in a cell (engine + sync + visible region): {:.3} ms (budget: under one 120 Hz frame, 8.3 ms)",
                t.keystroke_ms
            );
            println!(
                "  caret geometry inside cells: {} positions checked, {} mismatches",
                t.caret_checked, t.caret_mismatches
            );
        }
        match window.debug_a11y_tree_json() {
            Some(json) => {
                let sample: String = json.chars().take(800).collect();
                println!("platform a11y tree (active): {sample}...");
            }
            None => println!("platform a11y tree: not active (no assistive technology connected)"),
        }
    }
}

/// The cost of enumerating the positioned glyphs of a typical paragraph
/// (the measured block with the median row count) through the extension
/// API, which is what a glyph-aware text effect pays whenever the layout
/// or the affected ranges change.
struct GlyphProbe {
    block: usize,
    rows: usize,
    glyphs: usize,
    faces: usize,
    passes: usize,
    min_us: f64,
    median_us: f64,
    /// Glyphs compared with the fragment's per-character x and the row
    /// baseline, and how many disagreed.
    checked: usize,
    mismatches: usize,
}

fn glyph_enumeration_probe(view: &mut EditorView) -> Option<GlyphProbe> {
    let layout = view.layout_mut();
    let mut candidates: Vec<(usize, usize)> = (0..layout.block_count())
        .filter_map(|i| layout.block_layout(i).map(|l| (l.rows(), i)))
        .filter(|(rows, _)| *rows >= 2)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort();
    let (rows, block) = candidates[candidates.len() / 2];
    let place = layout.block_place(block);
    let top = place.y;
    let block_layout = layout.block_layout(block)?.clone();
    let passes = 200;
    let mut times = Vec::with_capacity(passes);
    let mut glyphs = 0;
    for _ in 0..passes {
        let t = Instant::now();
        let mut n = 0;
        for row in 0..rows {
            for g in proseframe::extension::glyphs::row_glyphs_at(&block_layout, place.x, top, row)
            {
                n += 1;
                std::hint::black_box(g);
            }
        }
        times.push(t.elapsed().as_secs_f64() * 1e6);
        glyphs = n;
    }
    times.sort_by(f64::total_cmp);
    // Round trip: every glyph must sit at its character's x in the row's
    // fragment and on that row's baseline. Over *every* laid-out block,
    // not just the sampled one: a block holding an inline atom is shaped
    // from a substituted string, and the byte indices only come back
    // right if `row_glyphs` maps them (`--marks` has such a block).
    let mut mismatches = 0;
    let mut checked = 0;
    for b in 0..layout.block_count() {
        let Some(block_layout) = layout.block_layout(b).cloned() else {
            continue;
        };
        let place = layout.block_place(b);
        for row in 0..block_layout.rows() {
            round_trip_row(
                &block_layout,
                b,
                place.x,
                place.y,
                row,
                &mut checked,
                &mut mismatches,
            );
        }
    }
    Some(GlyphProbe {
        block,
        rows,
        glyphs,
        faces: block_layout.fonts.len(),
        passes,
        min_us: times[0],
        median_us: times[times.len() / 2],
        checked,
        mismatches,
    })
}

/// One row of the glyph round trip; adds to `checked` and `mismatches`.
fn round_trip_row(
    block_layout: &proseframe::extension::layout::BlockLayout,
    block: usize,
    left: f32,
    top: f32,
    row: usize,
    checked: &mut usize,
    mismatches: &mut usize,
) {
    {
        let Some(frag) = block_layout.fragment_at_row(row) else {
            return;
        };
        let baseline = block_layout.baseline_y(top, row);
        let char_bytes: Vec<usize> = block_layout.text[frag.byte_range.clone()]
            .char_indices()
            .map(|(b, _)| b + frag.byte_range.start)
            .collect();
        for g in proseframe::extension::glyphs::row_glyphs_at(block_layout, left, top, row) {
            *checked += 1;
            // A byte index that starts no character of this row is a
            // mismatch in itself: `byte_index` is documented as an index
            // into the block's text, and a block holding an inline atom
            // is shaped from a substituted string.
            let Ok(i) = char_bytes.binary_search(&g.byte_index) else {
                *mismatches += 1;
                if *mismatches <= 3 {
                    eprintln!(
                        "glyph round trip: block {block} row {row}: byte {} starts no character of the row ({:?})",
                        g.byte_index, frag.byte_range
                    );
                }
                continue;
            };
            let expected_x = left + block_layout.text_x + frag.xs[i];
            if (g.x - expected_x).abs() > 0.05 || (g.y - baseline).abs() > 0.05 {
                *mismatches += 1;
                if *mismatches <= 3 {
                    eprintln!(
                        "glyph round trip: block {block} row {row} byte {}: x {:.2} vs {:.2}, y {:.2} vs {baseline:.2}",
                        g.byte_index, g.x, expected_x, g.y
                    );
                }
            }
        }
    }
}

/// With the window's real shaper: for a sample of places in the text, the
/// caret rectangle must hit-test back to the same place. Returns
/// (checked, mismatches).
fn geometry_round_trip(view: &mut EditorView, doc: &Doc, window: &Window) -> (usize, usize) {
    // Every place before a character, and the end of the last block.
    let places: Vec<(usize, Place)> = doc.read(|read| {
        let last = read.block_count() - 1;
        read.blocks()
            .enumerate()
            .flat_map(|(index, block)| {
                let ends = if index == last { 1 } else { 0 };
                (0..block.len() + ends)
                    .filter_map(move |offset| block.at(offset).ok().map(|place| (index, place)))
            })
            .collect()
    });
    let step = (places.len() / 2000).max(1);
    let mut checked = 0;
    let mut mismatches = 0;
    for (block, place) in places.iter().step_by(step) {
        let Some(rect) = view.bounds_for_place(place, window) else {
            continue;
        };
        let probe = point(
            rect.origin.x + px(0.5),
            rect.origin.y + rect.size.height / 2.0,
        );
        let Some(hit) = view.place_for_point(probe, window) else {
            continue;
        };
        checked += 1;
        if hit != *place {
            mismatches += 1;
            if mismatches <= 5 {
                let (block, offset) = (*block, place.offset());
                let detail = view.layout().block_layout(block).map(|l| {
                    let (row, x) = l.caret(offset);
                    let frag = l.fragment_at_row(row).unwrap();
                    let tail: Vec<f32> = frag.xs.iter().rev().take(4).copied().collect();
                    format!(
                        "block {block} offset {offset} row {row} x {x:.2} rows {} range {:?} hard {} xs tail {tail:?} text {:?}",
                        l.rows(),
                        frag.char_range,
                        frag.hard_break,
                        &l.text[frag.byte_range.clone()]
                    )
                });
                eprintln!(
                    "round trip: block {block} offset {offset} -> {rect:?} -> block {:?} offset {}; {}",
                    hit.block(),
                    hit.offset(),
                    detail.unwrap_or_default()
                );
            }
        }
    }
    (checked, mismatches)
}

// ----- `--custom-blocks`: an application-drawn block kind -----

/// A [`BlockRenderer`] registered for the code block's type **name**: it
/// draws a rounded, bordered frame instead of the view's flat panel, and
/// leaves the text to the view. Registered by name, so the same code
/// claims a block type this crate has never heard of.
struct FramedCodeBlock;

impl BlockRenderer for FramedCodeBlock {
    fn measure(
        &self,
        block: &BlockInfo<'_>,
        _text: &dyn proseframe::extension::MeasureText,
    ) -> f32 {
        // The view's own height for the block; the frame fits inside it.
        block.default_height
    }

    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        let theme = painter.frame().theme;
        // The block's box minus the gap that separates it from the next.
        let panel = Rect::new(
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height - block.typography.block_gap,
        );
        painter.fill_bordered_rect(
            panel,
            8.0,
            theme.code_block_background,
            1.0,
            theme.quote_bar,
        );
    }
}

// ----- `--marks`: a document carrying every mark -----

/// The built-in schema, and the atomic `mention` mark the inline atoms
/// of `--marks` are.
fn marks_schema() -> Schema {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    schema
}

/// A document with one block per mark the engine can apply, plus a code
/// block, two inline atoms and the two block atoms, to look at how each
/// one draws.
fn marks_document() -> Fragment {
    let link = Mark::with_attr(builtin::LINK, "href", "https://example.com");
    let plain: &[Mark] = &[];
    Fragment::build(|f| {
        block(f, BlockType::Heading { level: 1 }, &[("Every mark", plain)]);
        block(
            f,
            BlockType::Paragraph,
            &[
                ("This paragraph is plain, this is ", plain),
                ("bold", &[Mark::flag(builtin::BOLD)]),
                (", this is ", plain),
                ("italic", &[Mark::flag(builtin::ITALIC)]),
                (", this is ", plain),
                (
                    "bold italic",
                    &[Mark::flag(builtin::BOLD), Mark::flag(builtin::ITALIC)],
                ),
                (", this is ", plain),
                ("underlined", &[Mark::flag(builtin::UNDERLINE)]),
                (", this is ", plain),
                ("struck through", &[Mark::flag(builtin::STRIKETHROUGH)]),
                (", this is ", plain),
                ("inline code", &[Mark::flag(builtin::CODE)]),
                (", and this is ", plain),
                ("a link", std::slice::from_ref(&link)),
                (".", plain),
            ],
        );
        block(
            f,
            BlockType::Paragraph,
            &[
                ("Marks combine: ", plain),
                (
                    "bold code",
                    &[Mark::flag(builtin::BOLD), Mark::flag(builtin::CODE)],
                ),
                (", ", plain),
                (
                    "an underlined struck link",
                    &[
                        link.clone(),
                        Mark::flag(builtin::UNDERLINE),
                        Mark::flag(builtin::STRIKETHROUGH),
                    ],
                ),
                (
                    ", and a code run long enough to wrap across the end of a row so the quad behind it is drawn once per row",
                    &[Mark::flag(builtin::CODE)],
                ),
                (".", plain),
            ],
        );
        block(
            f,
            BlockType::bullet(0),
            &[
                ("A bullet with ", plain),
                ("code", &[Mark::flag(builtin::CODE)]),
                (" and ", plain),
                ("a link", std::slice::from_ref(&link)),
                (".", plain),
            ],
        );
        block(
            f,
            BlockType::Blockquote,
            &[
                ("A quotation with ", plain),
                ("emphasis", &[Mark::flag(builtin::ITALIC)]),
                (" and ", plain),
                ("code", &[Mark::flag(builtin::CODE)]),
                (".", plain),
            ],
        );
        block(
            f,
            BlockType::CodeBlock,
            &[(
                "fn main() {\n    println!(\"the whole block is monospace\");\n}",
                plain,
            )],
        );
        block(
            f,
            BlockType::Paragraph,
            &[("A paragraph after the code block, to show the gap.", plain)],
        );
        // Inline atoms: one in the middle of a line, one at the end, and one
        // inside bold text, so the chip can be seen against each. Each `~`
        // is the next atom.
        block_with_atoms(
            f,
            &[
                ("Inline atoms: ", plain),
                ("the survey", &[Mark::flag(builtin::BOLD)]),
                (" ~", plain),
                (
                    " walked this length, which ~ also did. \
              And one at the end: ~",
                    plain,
                ),
            ],
            &[
                ("mention", "the surveyor"),
                ("mention", "@kim"),
                ("mention", "the north ridge"),
            ],
        );
        // A hard break *beside* an atom. Such a block is shaped one
        // paragraph line at a time and from a substituted string at once, so
        // a glyph after the break needs the paint line's offset and the atom
        // map applied in that order rather than added together. The round
        // trip below counts a byte index that starts no character of its row
        // as a mismatch.
        block_with_atoms(
            f,
            &[(
                "A break beside an atom: ~ sits before the break,\nand this line comes after it.",
                plain,
            )],
            &[("mention", "the parish survey")],
        );

        // The two block atoms.
        f.block(Block::new(builtin::HORIZONTAL_RULE));
        f.block(
            Block::new(builtin::IMAGE)
                .with_attr("src", "cat.png")
                .with_attr("alt", "a placeholder image")
                .with_attr("height", 120_i64),
        );
        f.paragraph().text("A paragraph after the block atoms.");
    })
}

/// Add a paragraph of `parts` (text with the marks on it), with each `~`
/// marker in it the inline atom of the same rank in `atoms`.
fn block_with_atoms(f: &mut FragmentBuilder, parts: &[(&str, &[Mark])], atoms: &[(&str, &str)]) {
    let runs = f.paragraph();
    let mut placed = 0;
    for (part, marks) in parts {
        let mut pieces = part.split('~');
        if let Some(first) = pieces.next() {
            runs.marked(first, marks);
        }
        for piece in pieces {
            let (family, label) = atoms[placed.min(atoms.len() - 1)];
            placed += 1;
            runs.atom(FragmentAtom::new(
                family,
                Payload::new().with("text", label),
            ));
            runs.marked(piece, marks);
        }
    }
}

/// Add a block of `kind` holding `parts`, each with its marks.
fn block(f: &mut FragmentBuilder, kind: BlockType, parts: &[(&str, &[Mark])]) {
    let runs = f.block(kind);
    for (part, marks) in parts {
        runs.marked(part, marks);
    }
}

// ----- `--tables`: tables in the view -----

/// The place `--type` starts from: the start of the middle row's first
/// cell in the last table when the document has one, else the middle of
/// the document.
///
/// Typing in a cell costs the view more than typing in a paragraph: it
/// has to relay out that cell and, if it grew, its row and the rows below.
fn typing_place(read: &Read<'_>) -> Place {
    let cell = read.tables().last().and_then(|id| {
        let map = read.table(id)?;
        let row = map.height() / 2;
        map.cell_at(row, 0)?.first_block()
    });
    if let Some(block) = cell.and_then(|index| read.blocks().nth(index)) {
        return block.start();
    }
    let text = read.plain_text();
    let middle = text.as_str().chars().count() / 2;
    text.range_from_chars(middle..middle)
        .map(|range| range.start().clone())
        .unwrap_or_else(|_| read.start())
}

/// A document with a paragraph, a 3x3 table with a header row and a
/// merged cell, a paragraph, a table with a 100-row body, and a
/// paragraph.
fn tables_document() -> Fragment {
    Fragment::build(|f| {
        f.heading(1, "Tables");
        f.paragraph().text(
            "A paragraph before the first table, long enough to wrap in the reading column and show that the table's frame lines up with the text.",
        );

        // A 3x3 table: a header row, a merged cell in the body, and a
        // column with a stored width.
        f.table(|t| {
            t.row(|r| {
                for col in 0..3 {
                    r.header(|c| {
                        if col == 0 {
                            c.width(240);
                        }
                        c.paragraph().text(&format!("Header {}", col + 1));
                    });
                }
            });
            t.row(|r| {
                for col in 0..3 {
                    r.cell(|c| {
                        c.paragraph().text(&format!(
                            "Row 2 column {}{}",
                            col + 1,
                            if col == 0 {
                                ", a cell with enough text in it to wrap onto several lines and make its row taller than the others"
                            } else {
                                ""
                            }
                        ));
                    });
                }
            });
            t.row(|r| {
                r.cell(|c| {
                    c.paragraph().text("Row 3 column 1");
                });
                r.cell(|c| {
                    c.colspan(2);
                    c.paragraph().text("Row 3 column 2");
                    c.paragraph().text("Row 3 column 3");
                });
            });
        });

        f.paragraph().text(
            "Between the two tables. The one below has a hundred rows, so only the rows the viewport exposes are ever shaped.",
        );

        // A long table: the virtualization case.
        f.table(|t| {
            for row in 0..100 {
                t.row(|r| {
                    for col in 0..4 {
                        if row == 0 {
                            r.header(|c| {
                                c.paragraph().text(&format!("Column {}", col + 1));
                            });
                        } else {
                            r.cell(|c| {
                                c.paragraph().text(&format!("r{row}c{col} value"));
                            });
                        }
                    }
                });
            }
        });

        f.paragraph().text("A paragraph after the last table.");
    })
}

/// What `--check` reports about the tables in the document: the cost of
/// laying them out cold and after one keystroke in a cell, and whether
/// the caret geometry inside cells round-trips.
struct TableProbe {
    tables: usize,
    cells: usize,
    /// Rows and columns of the largest table.
    largest: (usize, usize),
    /// Laying out every block of every table from cold.
    cold_ms: f64,
    /// One keystroke in a cell: sync plus the visible region.
    keystroke_ms: f64,
    /// Caret positions checked inside cells, and how many failed to
    /// hit-test back.
    caret_checked: usize,
    caret_mismatches: usize,
}

fn table_probe(view: &mut EditorView, doc: &Doc, window: &Window) -> Option<TableProbe> {
    let ids = doc.read(|read| read.tables());
    if ids.is_empty() {
        return None;
    }
    let mut cells = 0;
    let mut largest = (0, 0);
    let mut cell_blocks: Vec<usize> = Vec::new();
    doc.read(|read| {
        for id in &ids {
            let Some(map) = read.table(id) else {
                continue;
            };
            cells += map.grid_cells().len();
            if map.height() * map.width() > largest.0 * largest.1 {
                largest = (map.height(), map.width());
            }
            for cell in map.grid_cells() {
                cell_blocks.extend(cell.blocks.iter().copied());
            }
        }
    });

    // Cold: drop every layout and shape the whole document again, which
    // is what a width change makes a document with tables pay.
    let shaper = proseframe::gpui::shaper::GpuiShaper {
        window,
        typography: view.layout().typography().clone(),
    };
    view.layout_mut().invalidate_all();
    let t = Instant::now();
    doc.read(|read| view.layout_mut().layout_all(&read, &shaper));
    let cold_ms = t.elapsed().as_secs_f64() * 1000.0;

    // Caret geometry inside cells: every place in a sample of cell blocks
    // must hit-test back to itself.
    let mut caret_checked = 0;
    let mut caret_mismatches = 0;
    let step = (cell_blocks.len() / 200).max(1);
    let sample: Vec<usize> = cell_blocks.iter().copied().step_by(step).collect();
    let places: Vec<Place> = doc.read(|read| {
        sample
            .iter()
            .filter_map(|index| read.blocks().nth(*index))
            .flat_map(|block| (0..=block.len()).filter_map(move |offset| block.at(offset).ok()))
            .collect()
    });
    for place in places {
        let Some(rect) = view.bounds_for_place(&place, window) else {
            continue;
        };
        let probe = point(
            rect.origin.x + px(0.5),
            rect.origin.y + rect.size.height / 2.0,
        );
        let Some(hit) = view.place_for_point(probe, window) else {
            continue;
        };
        caret_checked += 1;
        if hit != place {
            caret_mismatches += 1;
            if caret_mismatches <= 5 {
                eprintln!("cell caret round trip: {place:?} -> {rect:?} -> {hit:?}");
            }
        }
    }

    // One keystroke in a cell, through the editing path.
    let place = doc.read(|read| typing_place(&read));
    let _ = view.execute(
        Placed::MoveTo {
            place,
            extend: false,
        }
        .into(),
    );
    let top = view.scroll_y();
    let t = Instant::now();
    let _ = view.execute(Command::InsertText("x".into()));
    doc.read(|read| {
        view.layout_mut()
            .layout_visible(&read, top..top + 900.0, 400.0, &shaper)
    });
    let keystroke_ms = t.elapsed().as_secs_f64() * 1000.0;

    Some(TableProbe {
        tables: ids.len(),
        cells,
        largest,
        cold_ms,
        keystroke_ms,
        caret_checked,
        caret_mismatches,
    })
}
