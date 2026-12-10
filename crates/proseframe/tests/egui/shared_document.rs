use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::egui::EditorWidget;
use proseframe::engine::Command;

use super::common;
use crate::document::{handle, texts};

fn document(lines: &[&str]) -> Document<Chosen> {
    let (doc, _) = handle(lines);
    doc.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    doc
}

fn repaints(ctx: &egui::Context) -> Arc<AtomicUsize> {
    let requests = Arc::new(AtomicUsize::new(0));
    ctx.set_request_repaint_callback({
        let requests = requests.clone();
        move |info| {
            if info.delay.is_zero() {
                requests.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    requests
}

fn pass(ctx: &egui::Context, widget: &mut EditorWidget, events: Vec<egui::Event>) -> bool {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(600.0, 400.0),
        )),
        events,
        ..egui::RawInput::default()
    };
    let mut changed = false;
    let mut output = ctx.run_ui(input, |ui| {
        let rect = ui.max_rect();
        changed = widget.show_in(ui, rect).changed();
    });
    output.textures_delta.clear();
    changed
}

fn shaped(widget: &EditorWidget) -> usize {
    widget.front_end().frame_state().stats().blocks_laid_out
}

#[test]
fn a_write_outside_the_pass_asks_for_a_repaint_even_before_the_first_pass() {
    let doc = document(&["one"]);
    let ctx = egui::Context::default();
    let _widget = EditorWidget::new(doc.clone(), &ctx);
    let requests = repaints(&ctx);

    doc.execute(Command::InsertText("x".into())).unwrap();

    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

#[test]
fn each_window_repaints_a_write_made_in_another_and_shapes_only_the_edited_block() {
    let lines: Vec<String> = (0..40).map(|i| format!("paragraph {i}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let doc = document(&lines);
    let (left, right) = (common::context(), common::context());
    let mut typing = EditorWidget::new(doc.clone(), &left);
    let mut watching = EditorWidget::new(doc.clone(), &right);
    for _ in 0..2 {
        pass(&left, &mut typing, Vec::new());
        pass(&right, &mut watching, Vec::new());
    }
    let before = (typing.document_wakes(), watching.document_wakes());

    let typed = pass(&left, &mut typing, vec![egui::Event::Text("q".into())]);

    assert_eq!(texts(&doc)[0], "qparagraph 0");
    assert!(typed);
    assert_eq!(shaped(&typing), 1);
    assert_eq!(typing.document_wakes() - before.0, 0);
    assert_eq!(watching.document_wakes() - before.1, 1);
    assert!(pass(&right, &mut watching, Vec::new()));
    assert_eq!(shaped(&watching), 1);
}

#[test]
fn a_selection_move_repaints_the_other_window_but_is_no_change() {
    let doc = document(&["one"]);
    let ctx = common::context();
    let mut watching = EditorWidget::new(doc.clone(), &ctx);
    pass(&ctx, &mut watching, Vec::new());
    let before = watching.document_wakes();

    doc.execute(Command::MoveTo {
        pos: 2,
        extend: false,
    })
    .unwrap();

    assert_eq!(watching.document_wakes() - before, 1);
    assert!(!pass(&ctx, &mut watching, Vec::new()));
}

#[test]
fn dropping_a_widget_releases_its_subscription() {
    let doc = document(&["one"]);
    let observers = doc.observer_count();
    let widget = EditorWidget::new(doc.clone(), &egui::Context::default());
    assert_eq!(doc.observer_count(), observers + 1);

    drop(widget);

    assert_eq!(doc.observer_count(), observers);
}

#[test]
fn the_widgets_geometry_calls_take_and_answer_places_and_refuse_a_stale_one() {
    let doc = document(&["frost line", "late planting"]);
    let ctx = common::context();
    let mut widget = EditorWidget::new(doc.clone(), &ctx);
    pass(&ctx, &mut widget, Vec::new());
    let shaper = widget.shaper_for(&ctx);
    let late = doc.read(|r| r.find("late").unwrap()).unwrap();
    let caret = widget.bounds_for_place(late.end(), &shaper).unwrap();
    assert_eq!(&widget.place_for_point(caret.center(), &shaper), late.end());
    assert_eq!(widget.rects_for(&late, &shaper).len(), 1);
    assert_eq!(widget.reveal(&late), Ok(()));

    doc.edit(proseframe::document::EditOptions::undoable("Stress"), |w| {
        w.insert(late.start(), "very ")
    })
    .unwrap();
    assert_eq!(widget.bounds_for_place(late.end(), &shaper), None);
    assert!(widget.rects_for(&late, &shaper).is_empty());
    assert!(widget.reveal(&late).is_err());
}
