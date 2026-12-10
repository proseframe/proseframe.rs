use crate::support::paragraphs;
use crate::view::view_rig::rects_in;
use std::time::{Duration, Instant};

use proseframe::document::Feature;
use proseframe::engine::search::{SearchQuery, find_all};
use proseframe::model::{Contents, Range};
use proseframe::view::search::{Highlight, HighlightStyle, MatchLook, SearchHighlights};
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::{Color, Theme};

fn style() -> HighlightStyle {
    HighlightStyle {
        match_fill: Color::rgb(0x00ff00),
        current_fill: Color::rgb(0xff0000),
        current_border: Color::TRANSPARENT,
        muted_fill: Color::rgb(0x0000ff),
        radius: 0.0,
        pad: (0.0, 0.0),
    }
}

#[test]
fn every_match_under_the_selection_and_the_current_one_over_it() {
    let mut host = TestHost::new(paragraphs(&["one two one", "two one"]));
    let (ext, handle) = SearchHighlights::new();
    let once = std::cell::Cell::new(Some(ext));
    host.add_feature(Feature::new("search").extension(move || once.take().expect("one view")))
        .unwrap();
    handle.set_style(Some(style()));
    let matches = find_all(host.editor.document(), &SearchQuery::new("one"), None);
    assert_eq!(matches.len(), 3);
    handle.set(
        matches
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let look = match i {
                    1 => MatchLook::Current,
                    2 => MatchLook::Muted,
                    _ => MatchLook::Match,
                };
                Highlight::new(m.range, look)
            })
            .collect(),
    );
    host.select(matches[1].range.start, matches[1].range.end);
    let drawn = host.draw();
    let green = rects_in(&drawn, Color::rgb(0x00ff00));
    let red = rects_in(&drawn, Color::rgb(0xff0000));
    let blue = rects_in(&drawn, Color::rgb(0x0000ff));
    assert_eq!((green.len(), red.len(), blue.len()), (1, 1, 1));
    assert_eq!(green[0].x, 0.0);
    assert_eq!(green[0].width, 30.0);
    assert_eq!(red[0].x, 80.0);
    assert_eq!(red[0].width, 30.0);
    let selection = Theme::light().selection;
    let at = |c: Color| drawn.iter().position(|d| d.fill() == Some(c)).unwrap();
    let sel = drawn
        .iter()
        .position(|d| d.fill().is_some_and(|f| f == selection))
        .expect("the selection is drawn");
    assert!(at(Color::rgb(0x00ff00)) < sel);
    assert!(at(Color::rgb(0xff0000)) > sel);
}

#[test]
fn nothing_is_painted_without_matches_and_clearing_removes_them() {
    let mut host = TestHost::new(paragraphs(&["one"]));
    let (ext, handle) = SearchHighlights::new();
    let once = std::cell::Cell::new(Some(ext));
    host.add_feature(Feature::new("search").extension(move || once.take().expect("one view")))
        .unwrap();
    handle.set_style(Some(style()));
    handle.set(vec![Highlight::new(Range::new(1, 4), MatchLook::Current)]);
    assert_eq!(rects_in(&host.draw(), Color::rgb(0xff0000)).len(), 1);
    handle.clear();
    assert!(rects_in(&host.draw(), Color::rgb(0xff0000)).is_empty());
}

#[test]
fn a_match_across_a_soft_wrap_is_one_rectangle_per_row() {
    let long = "word ".repeat(30) + "end";
    let mut host = TestHost::new(paragraphs(&[&long]));
    let (ext, handle) = SearchHighlights::new();
    let once = std::cell::Cell::new(Some(ext));
    host.add_feature(Feature::new("search").extension(move || once.take().expect("one view")))
        .unwrap();
    handle.set_style(Some(style()));
    let m = find_all(
        host.editor.document(),
        &SearchQuery::new("word word word word word word word word word word word word"),
        None,
    );
    handle.set(vec![Highlight::new(m[0].range, MatchLook::Match)]);
    let drawn = host.draw();
    let rows = rects_in(&drawn, Color::rgb(0x00ff00));
    assert!(rows.len() >= 2, "{rows:?}");
    assert!(rows[1].y > rows[0].y);
}

#[test]
fn a_thousand_matches_measure_only_the_visible_ones() {
    let texts: Vec<String> = (0..1200)
        .map(|i| format!("Turn {i}: the rent was late again."))
        .collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let mut host = TestHost::new(paragraphs(&refs));
    let (ext, handle) = SearchHighlights::new();
    let once = std::cell::Cell::new(Some(ext));
    host.add_feature(Feature::new("search").extension(move || once.take().expect("one view")))
        .unwrap();
    let started = Instant::now();
    let matches = find_all(host.editor.document(), &SearchQuery::new("the"), None);
    let found = started.elapsed();
    assert_eq!(matches.len(), 1200);
    handle.set(
        matches
            .iter()
            .map(|m| Highlight::new(m.range, MatchLook::Match))
            .collect(),
    );
    host.draw();
    let started = Instant::now();
    handle.set(
        matches
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let look = if i == 3 {
                    MatchLook::Current
                } else {
                    MatchLook::Match
                };
                Highlight::new(m.range, look)
            })
            .collect(),
    );
    host.draw();
    let frame = started.elapsed();
    let measured = host.extension::<SearchHighlights>().unwrap().measured();
    eprintln!(
        "find_all {found:?} for 1200 matches; a frame with them highlighted {frame:?}; {measured} measured"
    );
    assert!(measured > 0 && measured < 100, "{measured}");
    assert!(frame < Duration::from_millis(250), "{frame:?}");
}

struct Dash(usize);

impl proseframe::engine::drawn::DrawnText for Dash {
    fn runs(&self, _: &Contents) -> Vec<proseframe::engine::drawn::DrawnRun> {
        vec![proseframe::engine::drawn::DrawnRun::new(
            self.0,
            " \u{2014}",
        )]
    }
}

#[test]
fn a_highlight_on_an_empty_range_at_a_drawn_run_paints_the_runs_box() {
    let mut host = TestHost::new(paragraphs(&["one two", "three"]));
    let end = host.editor.document().block(0).unwrap().text_range().end;
    host.editor
        .set_drawn_text("dash", std::rc::Rc::new(Dash(end)));
    let (ext, handle) = SearchHighlights::new();
    let once = std::cell::Cell::new(Some(ext));
    host.add_feature(Feature::new("search").extension(move || once.take().expect("one view")))
        .unwrap();
    handle.set_style(Some(style()));
    handle.set(vec![Highlight::new(Range::new(end, end), MatchLook::Match)]);
    let rects = rects_in(&host.draw(), Color::rgb(0x00ff00));
    assert_eq!(rects.len(), 1);
    assert_eq!((rects[0].x, rects[0].width), (70.0, 20.0));
}
