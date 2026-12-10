use crate::egui::common;

use common::{Driver, SIZE};
use proseframe::adapter::front_end::paint::Step;
use proseframe::model::Document;
use proseframe::view::theme::Theme;

fn preedit(text: &str) -> egui::ImeEvent {
    egui::ImeEvent::Preedit {
        text: text.to_owned(),
        active_range_chars: None,
    }
}

fn commit(text: &str) -> Vec<egui::ImeEvent> {
    vec![preedit(""), egui::ImeEvent::Commit(text.to_owned())]
}

fn underlines(driver: &mut Driver) -> usize {
    let shaper = driver.widget.shaper().expect("a pass has run");
    let theme = driver.widget.front_end().theme();
    let prepared = driver.widget.prepare(shaper.as_ref(), (SIZE[0], SIZE[1]));
    let counted = prepared
        .steps
        .iter()
        .filter(|step| matches!(step, Step::Quad(q) if q.fill == theme.composition_underline))
        .count();
    assert_eq!(
        counted,
        prepared.decorations.composition.len(),
        "every composition rectangle reaches the step list"
    );
    counted
}

#[test]
fn marked_text_is_underlined_and_committed_text_is_not() {
    let mut driver = Driver::new(Document::new());
    assert_eq!(underlines(&mut driver), 0, "nothing is composing yet");
    driver.ime(vec![preedit("にほん")]);
    assert!(underlines(&mut driver) > 0, "the marked text is underlined");
    driver.ime(commit("日本"));
    assert_eq!(underlines(&mut driver), 0, "and the commit is not");
}

#[test]
fn the_deprecated_enable_and_disable_events_change_nothing() {
    let mut driver = Driver::new(Document::new());
    driver.ime(vec![preedit("にほん")]);
    #[expect(deprecated)]
    driver.ime(vec![egui::ImeEvent::Enabled, egui::ImeEvent::Disabled]);
    assert_eq!(driver.marked().as_deref(), Some("にほん"));
}

#[test]
fn a_commit_and_a_text_event_in_one_pass_type_once() {
    let mut driver = Driver::new(Document::new());
    driver.ime(vec![preedit("にほん")]);
    driver.pass(vec![
        egui::Event::Ime(preedit("")),
        egui::Event::Ime(egui::ImeEvent::Commit("日本".to_owned())),
        egui::Event::Text("日本".to_owned()),
    ]);
    assert_eq!(driver.block_text(0), "日本");
}

#[test]
fn a_focused_pass_reports_a_rectangle_for_a_text_field() {
    let mut driver = Driver::new(Document::new());
    driver.pass(vec![egui::Event::Text("hello".to_owned())]);
    let reported = driver.ime.expect("a focused pass reports a rectangle");
    assert_eq!(
        reported.purpose,
        egui::IMEPurpose::Normal,
        "an ordinary text field"
    );
}

#[test]
fn a_composition_is_underlined_in_either_scheme() {
    for theme in [Theme::light(), Theme::dark()] {
        let mut driver = Driver::new(Document::new());
        driver.widget.front_end_mut().set_theme(theme);
        driver.pass(Vec::new());
        driver.ime(vec![preedit("にほん")]);
        assert!(underlines(&mut driver) > 0);
    }
}
