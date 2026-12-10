use proseframe::Document;
use proseframe::adapter::front_end::paint::Step;
use proseframe::adapter::front_end::{FrontEnd, Mount};
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Feature, Initial, Kit, comments, suggest};
use proseframe::engine::{Boundary, Command, Granularity, NodeRef, Selection};
use proseframe::extension::frame::Prepared;
use proseframe::extension::layout::{BlockLayout, DocumentLayout};
use proseframe::extension::shaper::Shaper;
use proseframe::model::{Annotation, Mark, MarkSpec, Range, builtin};
use proseframe::view::MonoShaper;
use proseframe::view::look::{Ink, Line, Look, Stroke, StrokePart, Wash};
use proseframe::view::typography::{FigureSpacing, FontFeatures, Numerals};
use proseframe::view::{Color, Typography};

use super::{AUTHOR, paragraphs_of, session, type_text};

const AUTHOR_INK: Color = Color::rgb(0x1565c0);
const OTHER_INK: Color = Color::rgb(0x000000);
const TEAL: Color = Color::rgb(0x00796b);

fn by_author(author: &str, _: &proseframe::view::Theme) -> Color {
    if author == AUTHOR {
        AUTHOR_INK
    } else {
        OTHER_INK
    }
}

fn create(kit: &Kit, paragraphs: &[&str]) -> Document<Chosen> {
    let initial = Initial::new().content(paragraphs_of(paragraphs));
    Document::create(Chosen, kit.profile("notes"), session().0, initial).unwrap()
}

fn block_range(doc: &Document<Chosen>, index: usize) -> Range {
    doc.read(|r| {
        let model: &proseframe::model::Document = &r;
        model.block(index).unwrap().range
    })
    .unwrap()
}

fn text_end(doc: &Document<Chosen>, index: usize) -> usize {
    doc.read(|r| {
        let model: &proseframe::model::Document = &r;
        model.block(index).unwrap().text_range().end
    })
    .unwrap()
}

fn suggesting(doc: &Document<Chosen>, on: bool) {
    doc.plugin_mut(&suggest::KEY, |s| s.set_suggesting(on))
        .unwrap()
        .unwrap();
}

fn select(doc: &Document<Chosen>, from: usize, to: usize) {
    doc.edit(EditOptions::maintenance("Select"), |w| {
        w.select(Selection::new(from, to))
    })
    .unwrap();
}

struct View {
    mount: Mount,
    layout: DocumentLayout,
    core: FrontEnd,
}

impl View {
    fn open(doc: &Document<Chosen>) -> View {
        View::open_in(doc, Typography::default())
    }

    fn open_in(doc: &Document<Chosen>, typography: Typography) -> View {
        let mount = Mount::new(doc);
        let (layout, core) = mount.open(typography).unwrap();
        View {
            mount,
            layout,
            core,
        }
    }

    fn frame(&mut self) -> Prepared {
        self.frame_with(&MonoShaper { advance: 10.0 })
    }

    fn frame_with(&mut self, shaper: &dyn Shaper) -> Prepared {
        self.mount
            .bind(&mut self.core, &mut self.layout, |bound| {
                bound.prepare(shaper, (800.0, 4000.0))
            })
            .unwrap()
    }
}

fn block(frame: &Prepared, index: usize) -> &BlockLayout {
    &frame
        .blocks
        .iter()
        .find(|(i, _, _)| *i == index)
        .expect("the block is exposed")
        .2
}

fn strokes_of<'a>(layout: &'a BlockLayout, name: &str) -> Vec<&'a Stroke> {
    layout
        .marked
        .iter()
        .filter(|run| run.mark.name == name)
        .flat_map(|run| &run.strokes)
        .collect()
}

fn painted(frame: &Prepared, color: Color) -> usize {
    fn count(steps: &[Step], color: Color) -> usize {
        steps
            .iter()
            .map(|step| match step {
                Step::Quad(quad) if quad.fill == color => 1,
                Step::Fade { steps, .. } | Step::Clip { steps, .. } => count(steps, color),
                _ => 0,
            })
            .sum()
    }
    count(&frame.steps, color)
}

#[test]
fn pending_suggestions_are_underlined_struck_and_dotted_in_their_authors_ink_with_suggesting_off() {
    let kit = Kit::rich_text()
        .with(suggest::feature().author_ink(by_author))
        .unwrap();
    let doc = create(&kit, &["ferry pier", "harbor"]);
    suggesting(&doc, true);
    select(&doc, 11, 11);
    type_text(&doc, "s");
    select(&doc, 1, 6);
    assert!(
        doc.execute(Command::DeleteBackward(Granularity::Grapheme))
            .unwrap()
            .is_applied()
    );
    select(&doc, 7, 11);
    assert!(
        doc.execute(Command::ToggleFormat(Mark::flag("bold")))
            .unwrap()
            .is_applied()
    );
    suggesting(&doc, false);

    let mut view = View::open(&doc);
    let frame = view.frame();
    let layout = block(&frame, 0);
    let underline = strokes_of(layout, suggest::INSERTION);
    let strike = strokes_of(layout, suggest::DELETION);
    let dotted = strokes_of(layout, suggest::FORMAT_CHANGE);
    assert_eq!(underline.len(), 1);
    assert_eq!(strike.len(), 1);
    assert!(dotted.len() > 1);
    assert!(underline.iter().all(|s| s.part == StrokePart::Underline));
    assert!(strike.iter().all(|s| s.part == StrokePart::Strike));
    assert!(dotted.iter().all(|s| s.part == StrokePart::Underline));
    for stroke in underline.iter().chain(&strike).chain(&dotted) {
        assert_eq!(stroke.color, AUTHOR_INK);
    }
    assert!(strike[0].rect.y < underline[0].rect.y);
    assert_eq!(painted(&frame, AUTHOR_INK), 2 + dotted.len());
}

#[test]
fn an_app_restyles_a_suggestion_kind_and_a_comment_kind_and_adds_a_kind_without_a_painter() {
    let suggestions = suggest::feature()
        .author_ink(by_author)
        .look(suggest::INSERTION, |author| {
            Look::drawn()
                .ink(author.clone())
                .with_wash(Wash::new(author.opacity(0.25)).radius(2.0))
        })
        .look("moved", Look::underline);
    let comments = comments::feature("comment").look(
        "comment",
        Look::drawn().with_underline(Line::dotted(Ink::color(TEAL)).thickness(1.5)),
    );
    let kit = Kit::rich_text()
        .with(suggestions)
        .unwrap()
        .with(comments)
        .unwrap();
    let doc = create(&kit, &["ferry pier", "harbor walk"]);
    suggesting(&doc, true);
    select(&doc, 11, 11);
    type_text(&doc, "s");
    suggesting(&doc, false);
    select(&doc, 13, 19);
    let comment = Command::Annotate {
        range: None,
        annotation: Annotation::of_kind("comment"),
    };
    assert!(doc.execute(comment).unwrap().is_applied());
    let recorded = doc
        .read(|r| suggest::suggestions(&r)[0].id.clone())
        .unwrap();
    doc.edit(EditOptions::maintenance("Mark the moves"), |w| {
        let moved = |id: &str| Mark::with_attr("moved", suggest::ID_ATTR, id);
        let walk = w.read().find("walk").unwrap();
        let ferry = w.read().find("ferry").unwrap();
        w.format(&walk, &moved(&recorded), true)?;
        w.format(&ferry, &moved("unrecorded"), true)
    })
    .unwrap();

    let mut view = View::open(&doc);
    let frame = view.frame();
    let first = block(&frame, 0);
    let washed = strokes_of(first, suggest::INSERTION);
    assert_eq!(washed.len(), 1);
    assert_eq!(washed[0].part, StrokePart::Wash);
    assert_eq!(washed[0].color.a, 0.25);
    let inserted = first.runs.last().unwrap();
    assert_eq!(inserted.color, Some(AUTHOR_INK));
    assert!(
        first.runs[..first.runs.len() - 1]
            .iter()
            .all(|r| r.color.is_none())
    );
    assert!(strokes_of(first, "moved").is_empty());

    let moved = strokes_of(block(&frame, 1), "moved");
    assert_eq!(moved.len(), 1);
    assert_eq!(
        (moved[0].part, moved[0].color),
        (StrokePart::Underline, AUTHOR_INK)
    );

    let comment: Vec<&Stroke> = frame.decorations.strokes.iter().map(|(_, s)| s).collect();
    assert!(comment.len() > 1);
    assert!(
        comment
            .iter()
            .all(|s| s.part == StrokePart::Underline && s.color == TEAL)
    );
    assert_eq!(painted(&frame, TEAL), comment.len());
}

#[test]
fn while_suggesting_moving_a_block_and_cutting_are_disabled_and_typing_is_not() {
    let kit = Kit::rich_text().with(suggest::feature()).unwrap();
    let doc = create(&kit, &["ferry pier", "harbor"]);
    let second = block_range(&doc, 1).start;
    let move_up = Command::MoveNode {
        node: NodeRef::block(second),
        to: Boundary::new(0, 0),
    };
    select(&doc, 1, 6);
    assert!(doc.can(&move_up).unwrap());
    assert!(doc.can(&Command::Cut).unwrap());

    suggesting(&doc, true);
    assert!(!doc.can(&move_up).unwrap());
    assert!(!doc.can(&Command::Cut).unwrap());
    assert!(doc.can(&Command::InsertText("x".into())).unwrap());
    assert!(!doc.execute(move_up).unwrap().is_applied());
}

fn tinted_letters(first_rank: i32) -> Vec<Option<Color>> {
    let tints = Feature::new("tints")
        .mark(
            MarkSpec::flag("first"),
            Look::drawn().ink(Ink::color(TEAL)).rank(first_rank),
        )
        .mark(
            MarkSpec::flag("second"),
            Look::drawn().ink(Ink::color(AUTHOR_INK)),
        );
    let kit = Kit::rich_text().with(tints).unwrap();
    let doc = create(&kit, &["ferry pier"]);
    doc.edit(EditOptions::maintenance("Tint"), |w| {
        let all = w.read().find("ferry pier").unwrap();
        let middle = w.read().find("ry p").unwrap();
        w.format(&all, &Mark::flag("first"), true)?;
        w.format(&middle, &Mark::flag("second"), true)
    })
    .unwrap();
    let mut view = View::open(&doc);
    let frame = view.frame();
    block(&frame, 0).runs.iter().map(|r| r.color).collect()
}

#[test]
fn where_marks_overlap_the_letters_take_the_ink_of_the_look_of_higher_rank() {
    assert_eq!(
        tinted_letters(1),
        [Some(TEAL), Some(TEAL), Some(TEAL)],
        "the first mark's look ranks higher"
    );
    assert_eq!(
        tinted_letters(0),
        [Some(TEAL), Some(AUTHOR_INK), Some(TEAL)],
        "equal ranks: in the order of the marks' names"
    );
}

#[test]
fn a_marks_look_spaces_its_letters_and_leaves_the_rest_of_the_block_as_the_typography_spaces_it() {
    let caps =
        Feature::new("caps").mark(MarkSpec::flag("caps"), Look::drawn().letter_spacing(0.25));
    let kit = Kit::rich_text().with(caps).unwrap();
    let doc = create(&kit, &["ferry NHS pier"]);
    doc.edit(EditOptions::maintenance("Caps"), |w| {
        let nhs = w.read().find("NHS").unwrap();
        w.format(&nhs, &Mark::flag("caps"), true)
    })
    .unwrap();
    let mut view = View::open(&doc);
    let frame = view.frame();
    let layout = block(&frame, 0);
    let row = &layout.fragments[0];
    let advances: Vec<f32> = row.xs.windows(2).map(|w| w[1] - w[0]).collect();
    let size = Typography::default().body_size;
    for (i, advance) in advances.iter().enumerate() {
        let want = if (6..9).contains(&i) {
            10.0 + 0.25 * size
        } else {
            10.0
        };
        assert!(
            (advance - want).abs() < 0.01,
            "character {i} advances {advance}, not {want}"
        );
    }
}

#[test]
fn a_marks_look_lays_its_features_over_the_blocks_through_edits_that_split_and_join_its_runs() {
    let mut tabular = FontFeatures::default();
    tabular.figure_spacing = Some(FigureSpacing::Tabular);
    let time = Feature::new("time").mark(MarkSpec::flag("time"), Look::drawn().features(tabular));
    let kit = Kit::rich_text().with(time).unwrap();
    let doc = create(&kit, &["at 10:42 we left"]);
    doc.edit(EditOptions::maintenance("Time"), |w| {
        let time = w.read().find("10:42").unwrap();
        w.format(&time, &Mark::flag("time"), true)
    })
    .unwrap();
    let mut body = Typography::default();
    body.body_features.numerals = Some(Numerals::Oldstyle);
    let mut timed = body.body_features;
    timed.figure_spacing = Some(FigureSpacing::Tabular);
    let mut view = View::open_in(&doc, body.clone());
    let check = |view: &mut View, edit: &str| {
        let frame = view.frame();
        let layout = block(&frame, 0);
        let mut at = 0;
        for run in &layout.runs {
            let text = &layout.text[at..at + run.len];
            at += run.len;
            let marked = text.chars().all(|c| c.is_ascii_digit() || c == ':');
            let want = if marked { timed } else { body.body_features };
            assert_eq!(run.features, want, "{text:?} after {edit}");
        }
    };
    check(&mut view, "marking");
    doc.edit(EditOptions::maintenance("Bold"), |w| {
        let middle = w.read().find("0:4").unwrap();
        w.format(&middle, &Mark::flag(builtin::BOLD), true)
    })
    .unwrap();
    check(&mut view, "bolding its middle");
    let four = doc
        .read(|r| r.position_of(r.find("4").unwrap().end()).unwrap())
        .unwrap();
    select(&doc, four, four);
    type_text(&doc, "5");
    check(&mut view, "typing inside it");
    doc.edit(EditOptions::maintenance("Plain"), |w| {
        let all = w.read().find("10:452").unwrap();
        w.format(&all, &Mark::flag(builtin::BOLD), false)
    })
    .unwrap();
    check(&mut view, "joining its runs again");
}

#[test]
fn an_annotation_kinds_ink_colors_its_letters_from_its_payload() {
    let by_payload = Ink::of(|inked| {
        let author = inked
            .payload()
            .and_then(|p| p.str("author"))
            .unwrap_or_default();
        by_author(author, inked.theme())
    });
    let comments = comments::feature("comment").look("comment", Look::drawn().ink(by_payload));
    let kit = Kit::rich_text().with(comments).unwrap();
    let doc = create(&kit, &["ferry pier"]);
    select(&doc, 4, 8);
    let comment = Command::Annotate {
        range: None,
        annotation: Annotation::of_kind("comment").with("author", AUTHOR),
    };
    assert!(doc.execute(comment).unwrap().is_applied());
    let mut view = View::open(&doc);
    let frame = view.frame();
    let letters: Vec<Option<Color>> = block(&frame, 0).runs.iter().map(|r| r.color).collect();
    assert_eq!(letters, [None, Some(AUTHOR_INK), None]);
}

fn washed_on_the_first_line(wash: Wash) -> Vec<Stroke> {
    let comments = comments::feature("comment").look("comment", Look::drawn().with_wash(wash));
    let kit = Kit::rich_text().with(comments).unwrap();
    let doc = create(&kit, &["ferry pier", "harbor walk"]);
    for (from, to) in [(1, 8), (5, 20)] {
        select(&doc, from, to);
        let comment = Command::Annotate {
            range: None,
            annotation: Annotation::of_kind("comment"),
        };
        assert!(doc.execute(comment).unwrap().is_applied());
    }
    let mut view = View::open(&doc);
    let frame = view.frame();
    let washes: Vec<Stroke> = frame
        .decorations
        .strokes
        .iter()
        .map(|(_, s)| *s)
        .filter(|s| s.part == StrokePart::Wash)
        .collect();
    let top = washes.iter().map(|s| s.rect.y).fold(f32::MAX, f32::min);
    washes
        .into_iter()
        .filter(|s| (s.rect.y - top).abs() < 0.5)
        .collect()
}

#[test]
fn washes_of_a_merged_kind_draw_their_overlap_once() {
    let width = |strokes: &[Stroke]| strokes.iter().map(|s| s.rect.width).sum::<f32>();
    let merged = washed_on_the_first_line(Wash::new(Ink::color(TEAL)).merged());
    for (i, a) in merged.iter().enumerate() {
        for b in &merged[i + 1..] {
            assert!(
                a.rect.x + a.rect.width <= b.rect.x + 0.01
                    || b.rect.x + b.rect.width <= a.rect.x + 0.01,
                "{a:?} over {b:?}"
            );
        }
    }
    assert_eq!(
        width(&merged),
        100.0,
        "the line covered once, from the first to the last letter"
    );
    assert_eq!(
        merged[0].rect.width, 70.0,
        "the first in document order keeps the overlap"
    );

    let unmerged = washed_on_the_first_line(Wash::new(Ink::color(TEAL)));
    assert_eq!(
        width(&unmerged),
        130.0,
        "without it, the overlap is drawn twice"
    );
}

#[test]
fn a_frame_measures_again_only_the_suggestion_rows_of_the_block_typed_in() {
    let kit = Kit::rich_text().with(suggest::feature()).unwrap();
    let paragraphs = vec!["alpha beta gamma"; 40];
    let doc = create(&kit, &paragraphs);
    suggesting(&doc, true);
    for index in (0..40).rev() {
        let end = text_end(&doc, index);
        select(&doc, end, end);
        type_text(&doc, "x");
    }
    let mut view = View::open(&doc);
    let first = view.frame();
    assert_eq!(first.blocks.len(), 40);
    assert!(first.blocks.iter().all(|(_, _, l)| l.marked.len() == 1));

    let measured = view.layout.marks_measured();
    view.frame();
    assert_eq!(view.layout.marks_measured(), measured);

    let end = text_end(&doc, 20);
    select(&doc, end, end);
    type_text(&doc, "y");
    let after = view.frame();
    assert_eq!(view.layout.marks_measured(), measured + 1);
    assert_eq!(block(&after, 20).marked[0].range, 16..18);
}

#[test]
fn an_apps_field_on_a_suggestion_reads_back_without_its_storage_name() {
    let kit = Kit::rich_text().with(suggest::feature()).unwrap();
    let doc = create(&kit, &["ferry pier"]);
    suggesting(&doc, true);
    select(&doc, 11, 11);
    type_text(&doc, "s");
    let id = doc
        .read(|r| suggest::suggestions(&r)[0].id.clone())
        .unwrap();

    let written = doc
        .edit(EditOptions::undoable("Tag"), |edit| {
            Ok::<_, proseframe::document::Error>((
                suggest::set_field(edit, &id, "subject", "citation")?,
                suggest::set_field(edit, &id, "author", "someone else")?,
                suggest::set_field(edit, "no-such-id", "subject", "citation")?,
            ))
        })
        .unwrap();
    assert_eq!(written, (true, false, false));
    let read = |key: &'static str| {
        let id = id.clone();
        doc.read(move |r| suggest::suggestion(&r, &id).unwrap().field(&r, key))
            .unwrap()
    };
    assert_eq!(
        read("subject")
            .and_then(|v| v.as_str().map(str::to_owned))
            .as_deref(),
        Some("citation")
    );
    assert_eq!(
        doc.read(|r| suggest::suggestion(&r, &id).unwrap().author)
            .unwrap()
            .as_deref(),
        Some(AUTHOR)
    );
    assert!(
        doc.execute(suggest::accept(Some(&id)))
            .unwrap()
            .is_applied()
    );
    assert!(doc.read(|r| suggest::suggestions(&r).is_empty()).unwrap());
}

mod outline_reads {
    use proseframe::adapter::front_end::shaper::{
        LineMetrics, ShapeRequest, ShapedMarker, ShapedText,
    };
    use proseframe::extension::shaper::{GlyphDetail, Shaper, StyledRun};
    use proseframe::view::fonts::{FaceMatch, FontDescriptor};

    use super::*;

    struct CountedFaces {
        inner: proseframe_cosmic::shaper::CosmicShaper,
        reads: std::cell::Cell<usize>,
    }

    impl CountedFaces {
        fn new() -> CountedFaces {
            use proseframe_cosmic::fonts;
            let loaded = fonts::load_fonts(&fonts::reading_family_files(), fonts::READING_FAMILY);
            let typography = fonts::typography_for(&loaded, None);
            CountedFaces {
                inner: proseframe_cosmic::shaper::CosmicShaper::new(loaded, typography),
                reads: std::cell::Cell::new(0),
            }
        }
    }

    impl Shaper for CountedFaces {
        fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
            self.inner.shape(request)
        }

        fn shape_label(
            &self,
            text: &str,
            family: Option<&str>,
            size: f32,
            color: Color,
        ) -> ShapedMarker {
            self.inner.shape_label(text, family, size, color)
        }

        fn draws_decorations(&self) -> bool {
            self.inner.draws_decorations()
        }

        fn glyph_detail(&self) -> GlyphDetail {
            self.inner.glyph_detail()
        }

        fn face(&self, font: &FontDescriptor) -> Option<FaceMatch> {
            self.reads.set(self.reads.get() + 1);
            Shaper::face(&self.inner, font)
        }

        fn line_metrics(&self, font_size: f32, bold: bool, mono: bool) -> LineMetrics {
            self.inner.line_metrics(font_size, bold, mono)
        }

        fn measure_run_text(
            &self,
            text: &str,
            size: f32,
            run: &StyledRun,
            bold: bool,
            mono: bool,
        ) -> f32 {
            self.inner.measure_run_text(text, size, run, bold, mono)
        }
    }

    fn underlines_asking_to_skip_ink() -> Document<Chosen> {
        let skipping = Look::drawn().with_underline(Line::solid(Ink::color(TEAL)).skip_ink());
        let comments = comments::feature("comment").look("comment", skipping.clone());
        let styled = Feature::new("styled").mark(MarkSpec::flag("styled"), skipping);
        let kit = Kit::rich_text()
            .with(comments)
            .unwrap()
            .with(styled)
            .unwrap();
        let doc = create(&kit, &["jumpy jumpy jumpy", "gypsy gypsy"]);
        doc.edit(EditOptions::maintenance("Style"), |w| {
            let jumpy = w.read().find("jumpy jumpy jumpy").unwrap();
            w.format(&jumpy, &Mark::flag("styled"), true)
        })
        .unwrap();
        select(&doc, 20, 31);
        let comment = Command::Annotate {
            range: None,
            annotation: Annotation::of_kind("comment"),
        };
        assert!(doc.execute(comment).unwrap().is_applied());
        doc
    }

    fn gaps(frame: &Prepared) -> (usize, usize) {
        let marked = strokes_of(block(frame, 0), "styled").len();
        let annotated = frame.decorations.strokes.len();
        (marked, annotated)
    }

    #[cfg(not(feature = "skip-ink"))]
    #[test]
    fn without_the_skip_ink_feature_an_underline_asking_to_skip_ink_is_drawn_whole_and_reads_no_outline()
     {
        let doc = underlines_asking_to_skip_ink();
        let shaper = CountedFaces::new();
        let mut view = View::open_in(&doc, shaper.inner.typography.clone());
        let frame = view.frame_with(&shaper);
        assert_eq!(gaps(&frame), (1, 1), "each underline is one piece");
        assert_eq!(shaper.reads.get(), 0);
    }

    #[cfg(feature = "skip-ink")]
    #[test]
    fn an_underline_that_skips_ink_reads_each_glyphs_outline_once_and_not_again_each_frame() {
        let doc = underlines_asking_to_skip_ink();
        let shaper = CountedFaces::new();
        let mut view = View::open_in(&doc, shaper.inner.typography.clone());
        let frame = view.frame_with(&shaper);
        let first = shaper.reads.get();
        let distinct = "jumpy jumpy jumpy gypsy gypsy"
            .chars()
            .collect::<std::collections::BTreeSet<char>>()
            .len();
        assert!(
            first > 0 && first <= distinct,
            "{first} outline reads for {distinct} glyphs"
        );
        let (marked, annotated) = gaps(&frame);
        assert!(
            marked > 1 && annotated > 1,
            "both underlines break: {marked}, {annotated}"
        );
        for _ in 0..3 {
            let again = view.frame_with(&shaper);
            assert_eq!(gaps(&again), (marked, annotated));
            assert_eq!(shaper.reads.get(), first);
        }
        view.layout.invalidate_all();
        view.frame_with(&shaper);
        assert_eq!(shaper.reads.get(), first);
    }
}
