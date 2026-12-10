use crate::egui::common;

use common::{Handle, PIXELS_PER_POINT, context};
use proseframe::egui::EditorWidget;
use proseframe::egui::shaper::{EguiLine, color32};
use proseframe::engine::{Command, SurfaceConfig};
use proseframe::model::testing;
use proseframe::view::fit::{FitContent, Sizing};

fn widget(text: &str, fit: FitContent) -> (egui::Context, Handle, EditorWidget) {
    let mut doc = testing::fresh();
    if !text.is_empty() {
        doc.insert(1, text).unwrap();
    }
    doc.take_changes();
    let ctx = context();
    let (handle, mut widget) = common::mounted(doc, SurfaceConfig::rich_text(), &ctx);
    widget.front_end_mut().set_sizing(Sizing::FitContent(fit));
    (ctx, handle, widget)
}

struct Pass {
    rect: egui::Rect,
    changed: bool,
    after: f32,
    spacing: f32,
}

fn pass(
    ctx: &egui::Context,
    widget: &mut EditorWidget,
    width: f32,
    events: Vec<egui::Event>,
) -> Pass {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, 2000.0),
        )),
        events,
        ..egui::RawInput::default()
    };
    let mut seen = None;
    let mut output = ctx.run_ui(input, |ui| {
        let response = widget.ui(ui);
        let after = ui.label("after").rect.top();
        let spacing = ui.spacing().item_spacing.y;
        seen = Some(Pass {
            rect: response.rect,
            changed: response.changed(),
            after,
            spacing,
        });
    });
    output.textures_delta.clear();
    let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    seen.expect("the pass ran")
}

#[test]
fn the_widget_allocates_its_fitted_height_and_what_follows_is_laid_out_below_it() {
    let (ctx, _doc, mut widget) = widget("one line", FitContent::new());
    let seen = pass(&ctx, &mut widget, 600.0, Vec::new());
    assert_eq!(Some(seen.rect.height()), widget.front_end().fitted_height());
    assert_eq!(seen.after, seen.rect.bottom() + seen.spacing);
}

#[test]
fn the_enclosing_scroll_area_follows_the_caret() {
    let (ctx, doc, mut widget) = widget("first", FitContent::new());
    let end = common::model(&doc, |doc| doc.len());
    doc.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    let mut offset = 0.0;
    for _ in 0..12 {
        doc.execute(Command::SplitBlock).unwrap();
        doc.execute(Command::InsertText("line".into())).unwrap();
        widget.front_end_mut().reveal_caret();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 2000.0),
            )),
            ..egui::RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let area = egui::ScrollArea::vertical()
                .max_height(150.0)
                .show(ui, |ui| widget.ui(ui));
            offset = area.state.offset.y;
        });
        output.textures_delta.clear();
    }
    assert!(offset > 300.0, "{offset}");
}

#[test]
fn an_empty_note_shows_its_hint_in_the_empty_hint_ink_and_announces_it() {
    let (ctx, _doc, mut widget) = widget("", FitContent::new());
    ctx.enable_accesskit();
    widget
        .style_mut()
        .set_empty_hint(Some("Add a note".to_owned()));
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(600.0, 400.0),
        )),
        ..egui::RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        widget.ui(ui);
    });
    output.textures_delta.clear();
    let theme = *widget.layout().theme();
    let block = widget.layout().block_layout(0).expect("laid out").clone();
    let mut seen = Vec::new();
    for paint in &block.paint {
        let line = paint.line.downcast::<EguiLine>().expect("egui's own line");
        for section in &line.galley.job.sections {
            seen.push((line.galley.job.text.clone(), section.format.color));
        }
    }
    assert_eq!(
        seen,
        vec![("Add a note".to_owned(), color32(theme.empty_hint))]
    );
    let typography = widget.layout().typography().clone();
    assert_eq!(
        widget.front_end().fitted_height(),
        Some(typography.padding * 2.0 + typography.body_line_height)
    );
    let tree = output.platform_output.accesskit_update.expect("a tree");
    let id = widget.a11y_node().expect("a pass ran");
    let node = tree
        .nodes
        .iter()
        .find(|(node, _)| *node == id)
        .map(|(_, node)| node.clone())
        .expect("the editor's node");
    assert_eq!(node.placeholder(), Some("Add a note"));
    assert_eq!(node.value(), None);
}

#[test]
fn a_fitted_widget_takes_its_new_height_and_reports_the_change_in_the_pass_of_the_edit() {
    let (ctx, _doc, mut widget) = widget("a note", FitContent::new());
    pass(&ctx, &mut widget, 600.0, Vec::new());
    let before = pass(&ctx, &mut widget, 600.0, Vec::new());
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let split = pass(&ctx, &mut widget, 600.0, vec![enter]);
    assert!(
        split.rect.height() > before.rect.height(),
        "taller in the pass that split"
    );
    assert!(split.changed, "changed in the pass that split");
    assert_eq!(
        split.after,
        split.rect.bottom() + split.spacing,
        "what follows moved down with it"
    );
}
