use crate::view::common::pattern_colors;

use std::ops::Range;

use pattern_colors::{MATCH, PatternColors};
use proseframe::document::Feature;
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::StyledRun;
use proseframe::extension::{ColoredRange, TextBlock, TextColors};
use proseframe::model::{Document, Mark, builtin, testing};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::Color;
use proseframe::view::typography::Typography;

fn document() -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "one two, one link, one code, two").unwrap();
    let link = Mark::with_attr(builtin::LINK, "href", "https://example.com");
    doc.set_mark(10..18, &link, true).unwrap();
    doc.set_mark(20..28, &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.take_changes();
    doc
}

const CODE: Color = Color::rgb(0x00_80_00);

fn host_with(pattern: &PatternColors) -> TestHost {
    let mut host = TestHost::new(document());
    let mut theme = host.theme();
    theme.code = CODE;
    host.set_theme(theme);
    host.add_feature(Feature::new("probe").text_colors("search", pattern.clone()))
        .unwrap();
    host.draw();
    host
}

#[test]
fn without_a_match_the_inks_are_the_marks_and_the_theme_s() {
    let mut plain = TestHost::new(document());
    let mut theme = plain.theme();
    theme.code = CODE;
    plain.set_theme(theme);
    plain.draw();
    let mut host = host_with(&PatternColors::new("absent"));
    assert_eq!(host.text_inks(0), plain.text_inks(0));
    assert_eq!(
        host.layout.block_layout(0).unwrap().runs,
        plain.layout.block_layout(0).unwrap().runs
    );
    host.draw();
}

#[test]
fn the_color_is_not_stored_in_the_document() {
    let mut doc = document();
    let before = doc.version();
    let runs_before = doc.block_runs(0).unwrap().into_owned();
    let mut host = TestHost::new(doc);
    host.add_feature(Feature::new("probe").text_colors("search", PatternColors::new("one")))
        .unwrap();
    host.draw();
    assert!(
        host.text_inks(0)
            .unwrap()
            .iter()
            .any(|(_, ink)| *ink == MATCH)
    );
    let doc = host.editor.document_mut();
    assert_eq!(doc.version(), before, "nothing was committed");
    assert_eq!(doc.block_runs(0).unwrap().into_owned(), runs_before);
}

#[test]
fn a_changed_pattern_shows_after_recolor() {
    let pattern = PatternColors::new("one");
    let mut host = host_with(&pattern);
    *pattern.pattern.borrow_mut() = "two".to_owned();
    host.draw();
    assert_eq!(host.text_inks(0).unwrap()[0], (0..3, MATCH));
    host.layout.recolor();
    host.draw();
    let inks = host.text_inks(0).unwrap();
    assert!(inks.contains(&(4..7, MATCH)), "{inks:?}");
    assert!(inks.contains(&(29..32, MATCH)), "{inks:?}");
    assert!(!inks.contains(&(0..3, MATCH)), "{inks:?}");
}

#[test]
fn an_edit_is_colored_when_its_block_is_laid_out_again() {
    let mut host = host_with(&PatternColors::new("one"));
    let end = host.block_start(0).unwrap() + "one two, one link, one code, two".len();
    host.select(end, end);
    host.editor
        .execute(Command::InsertText(" one".to_owned()))
        .unwrap();
    host.layout.sync(host.editor.document());
    host.draw();
    let inks = host.text_inks(0).unwrap();
    assert_eq!(inks.last(), Some(&(33..36, MATCH)), "{inks:?}");
}

#[test]
fn removing_the_colors_restores_the_inks() {
    let mut plain = TestHost::new(document());
    let mut theme = plain.theme();
    theme.code = CODE;
    plain.set_theme(theme);
    plain.draw();
    let mut host = host_with(&PatternColors::new("one"));
    assert!(host.layout.remove_text_colors("search").is_some());
    host.draw();
    assert_eq!(host.text_inks(0), plain.text_inks(0));
}

struct Fixed(Range<usize>, Color);

impl TextColors for Fixed {
    fn colors(&self, _block: &TextBlock<'_>) -> Vec<ColoredRange> {
        vec![ColoredRange::new(self.0.clone(), self.1)]
    }
}

#[test]
fn a_later_registration_wins_where_they_overlap_and_a_name_is_replaced_in_place() {
    let red = Color::rgb(0xff0000);
    let blue = Color::rgb(0x0000ff);
    let green = Color::rgb(0x00ff00);
    let mut host = TestHost::new(document());
    host.add_feature(
        Feature::new("probe")
            .text_colors("first", Fixed(0..7, red))
            .text_colors("second", Fixed(4..9, blue)),
    )
    .unwrap();
    host.draw();
    let inks = host.text_inks(0).unwrap();
    assert_eq!(&inks[..2], &[(0..4, red), (4..9, blue)]);
    host.layout
        .set_text_colors("first", std::rc::Rc::new(Fixed(0..7, green)));
    host.draw();
    let inks = host.text_inks(0).unwrap();
    assert_eq!(&inks[..2], &[(0..4, green), (4..9, blue)]);
}

#[test]
fn ranges_are_characters_and_are_cut_at_the_end_of_the_text() {
    let mut doc = testing::fresh();
    doc.insert(1, "café crème").unwrap();
    doc.take_changes();
    let editor = Editor::with_document(doc, SurfaceConfig::rich_text());
    let mut layout = DocumentLayout::new(Typography::default());
    layout.sync(editor.document());
    let color = Color::rgb(0x123456);
    layout.set_text_colors("a", std::rc::Rc::new(Fixed(3..6, color)));
    layout.set_text_colors("b", std::rc::Rc::new(Fixed(8..99, color)));
    layout.layout_all(editor.document(), &MonoShaper { advance: 10.0 });
    let block = layout.block_layout(0).unwrap();
    let runs: Vec<(usize, Option<Color>)> = block.runs.iter().map(|r| (r.len, r.color)).collect();
    assert_eq!(
        runs,
        vec![(3, None), (4, Some(color)), (3, None), (2, Some(color))]
    );
    assert_eq!(
        block.runs.iter().map(|r| r.len).sum::<usize>(),
        block.text.len()
    );
    assert!(block.runs.iter().all(|r| StyledRun {
        len: r.len,
        color: r.color,
        ..StyledRun::default()
    } == *r));
}

struct RecolorsInPrepaint {
    pattern: PatternColors,
    next: std::rc::Rc<std::cell::RefCell<Option<String>>>,
}

impl proseframe::extension::Extension for RecolorsInPrepaint {
    fn prepaint(
        &mut self,
        _frame: &proseframe::extension::Frame,
        host: &mut proseframe::extension::Host<'_>,
    ) {
        if let Some(next) = self.next.borrow_mut().take() {
            *self.pattern.pattern.borrow_mut() = next;
            host.layout_mut().recolor();
        }
    }
}

#[test]
fn a_recolor_in_prepaint_still_draws_every_block_that_frame() {
    let mut doc = testing::fresh();
    for i in 0..6 {
        if i > 0 {
            doc.split_block(doc.len(), proseframe::model::BlockType::Paragraph)
                .unwrap();
        }
        doc.insert(doc.len(), &format!("one two {i}")).unwrap();
    }
    doc.take_changes();
    let pattern = PatternColors::new("one");
    let next = std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut host = TestHost::new(doc);
    let (watched, queued) = (pattern.clone(), next.clone());
    host.add_feature(
        Feature::new("probe")
            .text_colors("search", pattern.clone())
            .extension(move || RecolorsInPrepaint {
                pattern: watched.clone(),
                next: queued.clone(),
            }),
    )
    .unwrap();
    host.draw();
    let at_rest = host.prepare().blocks.len();
    assert_eq!(at_rest, 6, "every block fits the viewport");

    *next.borrow_mut() = Some("two".to_owned());
    let recolored = host.prepare();
    let exposed: Vec<usize> = recolored.blocks.iter().map(|(i, _, _)| *i).collect();
    assert_eq!(exposed, (0..6).collect::<Vec<_>>(), "the recoloring frame");
    for block in 0..6 {
        let inks = host.text_inks(block).unwrap();
        assert!(inks.contains(&(4..7, MATCH)), "block {block}: {inks:?}");
        assert!(!inks.contains(&(0..3, MATCH)), "block {block}: {inks:?}");
    }
}

fn six_words() -> Document {
    let mut doc = testing::fresh();
    for (i, word) in ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"]
        .iter()
        .enumerate()
    {
        if i > 0 {
            doc.split_block(doc.len(), proseframe::model::BlockType::Paragraph)
                .unwrap();
        }
        doc.insert(doc.len(), &format!("{word} {i}")).unwrap();
    }
    doc.take_changes();
    doc
}

fn layouts(host: &TestHost) -> Vec<std::rc::Rc<proseframe::extension::layout::BlockLayout>> {
    (0..host.layout.block_count())
        .map(|i| host.layout.block_layout(i).expect("laid out").clone())
        .collect()
}

#[test]
fn recolor_changed_lays_out_again_only_the_blocks_whose_colors_moved() {
    let pattern = PatternColors::new("alpha");
    let mut host = TestHost::new(six_words());
    host.add_feature(Feature::new("probe").text_colors("search", pattern.clone()))
        .unwrap();
    host.draw();
    let before = layouts(&host);
    let performed = host.layout.layouts_performed();

    *pattern.pattern.borrow_mut() = "beta".to_owned();
    assert_eq!(
        host.layout
            .recolor_changed("search", host.editor.document()),
        2
    );
    for (i, layout) in before.iter().enumerate().take(6).skip(2) {
        let kept = host.layout.block_layout(i).expect("kept");
        assert!(std::rc::Rc::ptr_eq(kept, layout), "block {i}");
    }
    assert!(host.layout.block_layout(0).is_none());
    assert!(host.layout.block_layout(1).is_none());

    host.draw();
    assert_eq!(host.layout.layouts_performed() - performed, 2);
    assert_eq!(host.text_inks(1).unwrap()[0], (0..4, MATCH));
    assert!(
        host.text_inks(0)
            .unwrap()
            .iter()
            .all(|(_, ink)| *ink != MATCH)
    );
    assert_eq!(
        host.layout
            .recolor_changed("search", host.editor.document()),
        0
    );
}

#[test]
fn recolor_changed_keeps_blocks_that_only_moved_in_the_document() {
    let pattern = PatternColors::new("a");
    let mut host = TestHost::new(six_words());
    host.add_feature(Feature::new("probe").text_colors("search", pattern.clone()))
        .unwrap();
    host.draw();
    let before = layouts(&host);
    let start = host.block_start(0).unwrap();
    host.select(start, start);
    host.editor.execute(Command::SplitBlock).unwrap();
    host.layout.sync(host.editor.document());
    let dropped = host
        .layout
        .recolor_changed("search", host.editor.document());
    assert_eq!(dropped, 0, "the moved blocks answer as before");
    for i in 2..7 {
        let kept = host.layout.block_layout(i).expect("kept");
        assert!(std::rc::Rc::ptr_eq(kept, &before[i - 1]), "block {i}");
    }
    host.draw();
    let inks = host.text_inks(6).unwrap();
    assert!(inks.contains(&(3..4, MATCH)), "zeta's a: {inks:?}");
}

struct RecolorsChangedInPrepaint {
    pattern: PatternColors,
    next: std::rc::Rc<std::cell::RefCell<Option<String>>>,
    dropped: std::rc::Rc<std::cell::Cell<usize>>,
}

impl proseframe::extension::Extension for RecolorsChangedInPrepaint {
    fn prepaint(
        &mut self,
        _frame: &proseframe::extension::Frame,
        host: &mut proseframe::extension::Host<'_>,
    ) {
        if let Some(next) = self.next.borrow_mut().take() {
            *self.pattern.pattern.borrow_mut() = next;
            self.dropped.set(host.recolor_changed("search"));
        }
    }
}

#[test]
fn recolor_changed_in_prepaint_draws_every_block_and_shapes_only_the_changed() {
    let pattern = PatternColors::new("gamma");
    let next = std::rc::Rc::new(std::cell::RefCell::new(None));
    let dropped = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut host = TestHost::new(six_words());
    let (watched, queued, counted) = (pattern.clone(), next.clone(), dropped.clone());
    host.add_feature(
        Feature::new("probe")
            .text_colors("search", pattern.clone())
            .extension(move || RecolorsChangedInPrepaint {
                pattern: watched.clone(),
                next: queued.clone(),
                dropped: counted.clone(),
            }),
    )
    .unwrap();
    host.draw();
    let performed = host.layout.layouts_performed();

    *next.borrow_mut() = Some("delta".to_owned());
    let recolored = host.prepare();
    let exposed: Vec<usize> = recolored.blocks.iter().map(|(i, _, _)| *i).collect();
    assert_eq!(exposed, (0..6).collect::<Vec<_>>(), "the recoloring frame");
    assert_eq!(dropped.get(), 2);
    assert_eq!(host.layout.layouts_performed() - performed, 2);
    assert_eq!(host.text_inks(3).unwrap()[0], (0..5, MATCH));
}

#[test]
fn recolor_changed_asks_only_the_colors_it_names() {
    let a = PatternColors::new("alpha");
    let b = PatternColors::new("zeta");
    let mut host = TestHost::new(six_words());
    host.add_feature(
        Feature::new("probe")
            .text_colors("a", a.clone())
            .text_colors("b", b.clone()),
    )
    .unwrap();
    host.draw();
    let before = layouts(&host);
    *b.pattern.borrow_mut() = "delta".to_owned();
    assert_eq!(host.layout.recolor_changed("a", host.editor.document()), 0);
    assert_eq!(
        host.layout
            .recolor_changed("nothing", host.editor.document()),
        0
    );
    for (i, layout) in before.iter().enumerate() {
        assert!(std::rc::Rc::ptr_eq(
            host.layout.block_layout(i).unwrap(),
            layout
        ));
    }
    assert_eq!(host.layout.recolor_changed("b", host.editor.document()), 2);
    host.draw();
    let inks = host.text_inks(3).unwrap();
    assert!(inks.contains(&(0..5, MATCH)), "delta: {inks:?}");
    let inks = host.text_inks(0).unwrap();
    assert!(inks.contains(&(0..5, MATCH)), "alpha kept: {inks:?}");
}
