use crate::egui::common;

use common::Driver;
use proseframe::engine::Command;
use proseframe::model::{Mark, builtin, testing};

#[test]
fn a_command_the_host_runs_wakes_egui_for_the_pass_that_reports_it() {
    let mut doc = testing::fresh();
    doc.insert(1, "one two").unwrap();
    doc.take_changes();
    let mut driver = Driver::new(doc);
    driver
        .widget
        .execute(Command::MoveTo {
            pos: 5,
            extend: true,
        })
        .unwrap();
    driver.pass(Vec::new());

    let id = driver.widget.node_id().expect("drawn");
    driver.ctx.memory_mut(|m| m.surrender_focus(id));
    for _ in 0..8 {
        if !driver.ctx.has_requested_repaint() {
            break;
        }
        driver.pass(Vec::new());
    }
    assert!(!driver.ctx.has_requested_repaint(), "the window is idle");

    let bold = Mark::flag(builtin::BOLD);
    let outcome = driver
        .widget
        .execute(Command::ToggleFormat(bold.clone()))
        .unwrap();
    assert!(outcome.document_changed());
    assert!(
        driver.ctx.has_requested_repaint(),
        "egui is asked for the pass that reports it"
    );
    driver.pass(Vec::new());
    assert!(driver.changed);
    driver.pass(Vec::new());
    assert!(!driver.changed, "and only that pass");
}
