//! What reading the whole text of a long document costs, while a screen
//! reader is connected (docs/accessibility/whole-text-study.md, "What each
//! costs"): every block's text in the accessibility tree, geometry only
//! where laid out.
//!
//! A synthetic dialogue of invented words, the study's shape: 750 turns,
//! each a speaker paragraph and a turn of 8 to 30 words (a question) or 15
//! to 120 (an answer), so 1,500 blocks and about 31,000 words, through the
//! ten-pixel monospace stand-in shaper in a 640 px column. What is timed:
//!
//! - a frame with no screen reader (the frame pipeline alone), and one
//!   with (the pipeline and the snapshot a front end builds its tree from);
//! - the first snapshot, which makes every block's text that is not laid
//!   out, and the runs the laid-out blocks alone have (what a frame built
//!   before every block was read);
//! - the AccessKit tree built from the snapshot, AccessKit's diff of it
//!   (`accesskit_consumer`, the code the macOS and Windows adapters run),
//!   and the copy GPUI keeps of each update;
//! - a keystroke's frame, and the blocks it makes again;
//! - the questions a screen reader asks: the whole string, a line, a
//!   position.
//!
//! `cargo bench -p proseframe --features egui --bench whole_text` (the
//! bench profile, optimized, as the study's numbers are). Each figure is
//! the median of its rounds, in milliseconds.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use egui::accesskit::{
    Node, NodeId, Rect as AkRect, Role, TextDirection, TextPosition, TextSelection, Tree, TreeId,
    TreeUpdate,
};
use proseframe::adapter::front_end::a11y::text_runs;
use proseframe::extension::a11y::{A11yChild, A11ySnapshot, TextRunNode};
use proseframe::model::{Block, Document, builtin, testing};
use proseframe::view::test_host::TestHost;

const ROUNDS: usize = 40;

const WORDS: &[&str] = &[
    "borrow", "shed", "lantern", "harbor", "quiet", "neighbor", "ladder", "kettle", "orchard",
    "the", "a", "and", "of", "we", "they", "said", "would", "never", "always", "street", "market",
    "winter", "garden", "folded", "stone", "river", "between", "under", "kept", "asked", "maybe",
    "little", "together", "morning", "evening", "rope", "cart", "bread", "window", "corner",
];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % below
    }
}

fn dialogue() -> (Document, usize) {
    let mut rng = Lcg(7);
    let mut doc = testing::fresh();
    let mut words = 0;
    for turn in 0..750 {
        let question = turn % 2 == 0;
        let speaker = if question { "Asker" } else { "Participant" };
        let count = if question {
            8 + rng.next(23)
        } else {
            15 + rng.next(106)
        };
        let mut text: Vec<&str> = (0..count).map(|_| WORDS[rng.next(WORDS.len())]).collect();
        text[0] = if question { "Why" } else { "Well" };
        words += count + 1;
        for (i, paragraph) in [speaker.to_owned(), format!("{}.", text.join(" "))]
            .iter()
            .enumerate()
        {
            if turn > 0 || i > 0 {
                doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                    .unwrap();
            }
            let end = doc.len();
            doc.insert(end, paragraph).unwrap();
        }
    }
    (testing::without_history(&mut doc), words)
}

fn host() -> TestHost {
    let mut host = TestHost::new(dialogue().0);
    host.size = (640.0 + 2.0 * TestHost::typography().padding, 900.0);
    host.prepare();
    host
}

fn median(rounds: usize, mut f: impl FnMut()) -> f64 {
    let mut times: Vec<Duration> = (0..rounds)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times[rounds / 2].as_secs_f64() * 1000.0
}

fn run_id(run: &TextRunNode, chunk: usize) -> NodeId {
    let mut hasher = DefaultHasher::new();
    (run.block_key, run.row, chunk).hash(&mut hasher);
    NodeId(hasher.finish() | 1 << 63)
}

fn tree(snapshot: &A11ySnapshot) -> TreeUpdate {
    const ROOT: NodeId = NodeId(1);
    const EDITOR: NodeId = NodeId(2);
    let mut nodes = Vec::with_capacity(snapshot.runs.len() + 2);
    let mut root = Node::new(Role::Window);
    root.set_children(vec![EDITOR]);
    nodes.push((ROOT, root));
    let mut editor = Node::new(Role::MultilineTextInput);
    editor.set_value(snapshot.text());
    editor.set_children(
        snapshot
            .children
            .iter()
            .filter_map(|child| match *child {
                A11yChild::Run(i) => Some(run_id(&snapshot.runs[i], snapshot.runs[i].chunk)),
                A11yChild::Inline(_) => None,
            })
            .collect::<Vec<_>>(),
    );
    if let Some((anchor, focus)) = snapshot.selection {
        let at = |p: proseframe::adapter::front_end::a11y::RunPosition| TextPosition {
            node: run_id(&snapshot.runs[p.run], snapshot.runs[p.run].chunk),
            character_index: p.character_index,
        };
        editor.set_text_selection(TextSelection {
            anchor: at(anchor),
            focus: at(focus),
        });
    }
    nodes.push((EDITOR, editor));
    for run in &snapshot.runs {
        let mut node = Node::new(Role::TextRun);
        node.set_text_direction(TextDirection::LeftToRight);
        node.set_value(run.value.clone());
        node.set_character_lengths(run.character_lengths.clone());
        node.set_word_starts(run.word_starts.clone());
        if let Some(geometry) = &run.geometry {
            node.set_character_positions(geometry.character_positions.clone());
            node.set_character_widths(geometry.character_widths.clone());
            let b = geometry.bounds;
            node.set_bounds(AkRect {
                x0: f64::from(b.x),
                y0: f64::from(b.y),
                x1: f64::from(b.right()),
                y1: f64::from(b.bottom()),
            });
        }
        if run.chunk > 0 {
            node.set_previous_on_line(run_id(run, run.chunk - 1));
        }
        if run.chunk + 1 < run.chunks_in_row {
            node.set_next_on_line(run_id(run, run.chunk + 1));
        }
        nodes.push((run_id(run, run.chunk), node));
    }
    TreeUpdate {
        nodes,
        tree: Some(Tree::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus: EDITOR,
    }
}

fn array_bytes(snapshot: &A11ySnapshot) -> usize {
    snapshot
        .runs
        .iter()
        .map(|run| {
            run.value.len()
                + run.character_lengths.len()
                + run.word_starts.len()
                + run.geometry.as_ref().map_or(0, |g| {
                    4 * (g.character_positions.len() + g.character_widths.len())
                })
        })
        .sum()
}

struct Noop;

impl accesskit_consumer::TreeChangeHandler for Noop {
    fn node_added(&mut self, _: &accesskit_consumer::Node<'_>) {}
    fn node_updated(&mut self, _: &accesskit_consumer::Node<'_>, _: &accesskit_consumer::Node<'_>) {
    }
    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::Node<'_>>,
        _: Option<&accesskit_consumer::Node<'_>>,
    ) {
    }
    fn node_removed(&mut self, _: &accesskit_consumer::Node<'_>) {}
}

fn main() {
    let (_, words) = dialogue();
    let mut host = host();
    println!("whole_text: 1,500 blocks, {words} words, a 640 px column");

    let cold = Instant::now();
    let first = host.a11y_snapshot();
    let cold = cold.elapsed().as_secs_f64() * 1000.0;
    let laid = first
        .runs
        .iter()
        .filter(|run| run.geometry.is_some())
        .count();
    println!(
        "runs: {} ({laid} laid out); text and position arrays: {:.2} MB; blocks made from \
         their text: {}",
        first.runs.len(),
        array_bytes(&first) as f64 / 1.0e6,
        host.layout.spoken_blocks_built()
    );
    println!("first snapshot (makes every block's text): {cold:.2} ms");

    let no_reader = median(ROUNDS, || {
        host.prepare();
    });
    let reader = median(ROUNDS, || {
        host.a11y_snapshot();
    });
    println!(
        "frame, no screen reader: {no_reader:.3} ms; with one: {reader:.3} ms (snapshot \
         {:.3} ms)",
        reader - no_reader
    );
    let blocks = host.prepare().blocks;
    let window = median(ROUNDS, || {
        text_runs(&blocks);
    });
    println!(
        "the laid-out blocks' runs alone (a frame's before): {window:.3} ms, {} runs",
        text_runs(&blocks).len()
    );

    let snapshot = host.a11y_snapshot();
    let build = median(ROUNDS, || {
        tree(&snapshot);
    });
    let update = tree(&snapshot);
    let copy = median(ROUNDS, || {
        let _ = update.clone();
    });
    let mut consumer = accesskit_consumer::Tree::new(update.clone(), true);
    let connect = median(ROUNDS, || {
        accesskit_consumer::Tree::new(update.clone(), true);
    }) - copy;
    let diff = median(ROUNDS, || {
        consumer.update_and_process_changes(update.clone(), &mut Noop);
    }) - copy;
    println!(
        "tree: build {build:.3} ms, AccessKit's diff {diff:.3} ms, GPUI's copy {copy:.3} ms; \
         first update when a reader connects {connect:.3} ms"
    );

    let before = host.layout.spoken_blocks_built();
    let caret = host.block_start(1).unwrap() + 3;
    host.select(caret, caret);
    let keystroke = median(ROUNDS, || {
        host.type_text("x");
        host.a11y_snapshot();
    });
    println!(
        "keystroke and its frame: {keystroke:.3} ms; blocks made again over {ROUNDS} \
         keystrokes: {}",
        host.layout.spoken_blocks_built() - before
    );

    let editor = consumer
        .state()
        .node_by_tree_local_id(NodeId(2), TreeId::ROOT)
        .expect("the editor");
    let chars = editor.document_range().text().chars().count();
    let whole = median(ROUNDS, || {
        editor.document_range().text();
    });
    let line = median(ROUNDS, || {
        editor
            .text_position_from_global_usv_index(chars / 2)
            .map(|p| p.to_line_index());
    });
    let position = median(ROUNDS, || {
        editor.text_position_from_global_usv_index(chars - 10);
    });
    println!(
        "questions ({chars} characters): the whole string {whole:.3} ms, the line of an index \
         {line:.3} ms, a position near the end {position:.3} ms"
    );
}
