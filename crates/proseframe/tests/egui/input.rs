use crate::egui::common;

use common::{Handle, PIXELS_PER_POINT, context, engine, model, table_document};
use proseframe::egui::EditorWidget;
use proseframe::engine::{Access, Command, SurfaceConfig};
use proseframe::model::{Document, Mark, builtin};
use proseframe::view::clock::ManualClock;

const SIZE: [f32; 2] = [900.0, 760.0];

struct Harness {
    clock: ManualClock,
    ctx: egui::Context,
    doc: Handle,
    widget: EditorWidget,
    time: f64,
    modifiers: egui::Modifiers,
    clipboard: Option<String>,
}

impl Harness {
    fn new(document: Document) -> Harness {
        let ctx = context();
        let (doc, mut widget) = common::mounted(document, SurfaceConfig::rich_text(), &ctx);
        let clock = ManualClock::new(0);
        widget.front_end_mut().set_clock(clock.clone());
        let mut harness = Harness {
            clock,
            ctx,
            doc,
            widget,
            time: 1.0,
            modifiers: egui::Modifiers::NONE,
            clipboard: None,
        };
        harness.pass(Vec::new());
        harness.pass(Vec::new());
        harness
    }

    fn empty() -> Harness {
        Harness::new(Document::new())
    }

    fn pass(&mut self, events: Vec<egui::Event>) {
        self.time += 0.05;
        let mut events = events;
        events.insert(0, egui::Event::ModifiersChanged(self.modifiers));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(SIZE[0], SIZE[1]),
            )),
            time: Some(self.time),
            events,
            ..egui::RawInput::default()
        };
        let ctx = self.ctx.clone();
        let widget = &mut self.widget;
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            widget.show_in(ui, rect);
        });
        output.textures_delta.clear();
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.clipboard = Some(text.clone());
            }
        }
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    }

    fn hold(&mut self, modifiers: egui::Modifiers) {
        self.modifiers = modifiers;
    }

    fn key(&mut self, key: egui::Key) {
        let modifiers = self.modifiers;
        self.pass(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    fn type_char(&mut self, key: egui::Key, text: &str) {
        let modifiers = self.modifiers;
        self.pass(vec![
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::Text(text.to_owned()),
        ]);
    }

    fn type_str(&mut self, text: &str) {
        for c in text.chars() {
            let key = key_for(c).unwrap_or_else(|| panic!("no egui key for {c:?}"));
            self.type_char(key, &c.to_string());
        }
    }

    fn point_for(&mut self, pos: usize) -> egui::Pos2 {
        let shaper = self.widget.shaper().expect("a pass has run");
        let origin = self.widget.origin();
        let rect = self
            .widget
            .with_layout(|layout, doc| layout.bounds_for_position(&doc, pos, shaper.as_ref()));
        egui::pos2(
            origin.0 + rect.x + 0.5,
            origin.1 + rect.y + rect.height / 2.0,
        )
    }

    fn click(&mut self, at: egui::Pos2) {
        let modifiers = self.modifiers;
        self.pass(vec![
            egui::Event::PointerMoved(at),
            press(at, modifiers),
            release(at, modifiers),
        ]);
    }

    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        let modifiers = self.modifiers;
        self.pass(vec![
            egui::Event::PointerMoved(from),
            press(from, modifiers),
        ]);
        self.pass(vec![egui::Event::PointerMoved(to)]);
        self.pass(vec![release(to, modifiers)]);
    }

    fn block_text(&self, index: usize) -> String {
        model(&self.doc, |doc| doc.block_text(index).unwrap_or_default())
    }
}

fn press(at: egui::Pos2, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers,
    }
}

fn release(at: egui::Pos2, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers,
    }
}

fn key_for(c: char) -> Option<egui::Key> {
    if c.is_ascii_alphabetic() {
        return egui::Key::from_name(&c.to_ascii_uppercase().to_string());
    }
    Some(match c {
        ' ' => egui::Key::Space,
        '-' => egui::Key::Minus,
        '#' => egui::Key::Num3,
        '.' => egui::Key::Period,
        '0'..='9' => egui::Key::from_name(&c.to_string())?,
        _ => return None,
    })
}

#[test]
fn a_shortcut_does_not_type_its_letter() {
    let mut h = Harness::empty();
    h.type_str("word");
    h.hold(common::primary());
    h.type_char(egui::Key::B, "b");
    h.hold(egui::Modifiers::NONE);
    assert_eq!(h.block_text(0), "word", "cmd-b did not type a `b`");
}

#[test]
fn alt_graph_types_its_character_and_a_command_shortcut_still_does_not() {
    let mut h = Harness::empty();
    h.hold(egui::Modifiers {
        ctrl: true,
        alt: true,
        command: true,
        ..egui::Modifiers::NONE
    });
    h.type_char(egui::Key::Num2, "@");
    h.hold(egui::Modifiers::NONE);
    assert_eq!(h.block_text(0), "@");

    h.hold(egui::Modifiers {
        alt: true,
        ..egui::Modifiers::NONE
    });
    h.type_char(egui::Key::E, "\u{b4}");
    h.hold(egui::Modifiers::NONE);
    assert_eq!(h.block_text(0), "@\u{b4}");

    h.hold(egui::Modifiers {
        mac_cmd: true,
        command: true,
        alt: true,
        ..egui::Modifiers::NONE
    });
    h.type_char(egui::Key::B, "b");
    h.hold(egui::Modifiers::NONE);
    assert_eq!(h.block_text(0), "@\u{b4}");
}

#[test]
fn a_drag_below_the_viewport_autoscrolls() {
    let mut h = Harness::new(common::article());
    let start = model(&h.doc, |doc| doc.block(0).unwrap().range.start) + 1;
    let from = h.point_for(start);
    let modifiers = egui::Modifiers::NONE;
    h.pass(vec![
        egui::Event::PointerMoved(from),
        press(from, modifiers),
    ]);
    let below = egui::pos2(from.x + 200.0, SIZE[1] + 80.0);
    h.pass(vec![egui::Event::PointerMoved(below)]);
    let first = h.widget.front_end().frame_state().scroll_y();
    h.clock.advance(8);
    h.pass(Vec::new());
    let later = h.widget.front_end().frame_state().scroll_y();
    assert!(
        later > first,
        "the drag outside the viewport scrolled ({first} then {later})"
    );
    h.pass(vec![release(below, modifiers)]);
    let settled = h.widget.front_end().frame_state().scroll_y();
    h.clock.advance(8);
    h.pass(Vec::new());
    assert_eq!(
        h.widget.front_end().frame_state().scroll_y(),
        settled,
        "and stopped when the button came up"
    );
}

#[test]
fn a_drag_between_cells_selects_cells_and_escape_drops_it() {
    let mut h = Harness::new(table_document());
    let from = h.point_for(cell_start(&h, 1, 0));
    let to = h.point_for(cell_start(&h, 2, 1));
    h.drag(from, to);
    assert!(
        matches!(
            engine(&h.doc, |editor| editor.selection()),
            proseframe::engine::Selection::Cells(_)
        ),
        "the drag left the cell it started in, so it is a cell selection"
    );

    h.key(egui::Key::Escape);
    assert!(
        matches!(
            engine(&h.doc, |editor| editor.selection()),
            proseframe::engine::Selection::Text { .. }
        ),
        "escape dropped the rectangle"
    );
}

#[test]
fn a_column_resize_writes_once_on_release() {
    let mut h = Harness::new(table_document());
    let (grab, table) = column_edge(&mut h);
    let width_before = column_width(&h, &table, 0);
    let entries_before = model(&h.doc, |doc| doc.undo_depth());

    let modifiers = egui::Modifiers::NONE;
    h.pass(vec![
        egui::Event::PointerMoved(grab),
        press(grab, modifiers),
    ]);
    let moved = egui::pos2(grab.x + 60.0, grab.y);
    h.pass(vec![egui::Event::PointerMoved(moved)]);
    assert_eq!(
        column_width(&h, &table, 0),
        width_before,
        "nothing is written while the button is down"
    );
    assert!(
        h.widget.front_end().edit_state().is_resizing(),
        "and the gesture is a resize, not a selection"
    );
    assert!(
        engine(&h.doc, |editor| editor.selection().range().is_empty()),
        "a press on a column edge never starts a selection"
    );

    h.pass(vec![release(moved, modifiers)]);
    let after = column_width(&h, &table, 0);
    assert!(
        (after - width_before).abs() > 10,
        "the release wrote the new width ({width_before} then {after})"
    );
    assert_eq!(
        model(&h.doc, |doc| doc.undo_depth()),
        entries_before + 1,
        "as exactly one undo entry"
    );
}

#[test]
fn copy_then_paste_within_the_window_is_plain_text() {
    let mut h = Harness::empty();
    h.type_str("bold text");
    let start = model(&h.doc, |doc| doc.block(0).unwrap().range.start) + 1;
    select(&mut h, start, start + 4);
    h.hold(common::primary());
    h.key(egui::Key::B);
    h.hold(egui::Modifiers::NONE);

    select(&mut h, start, start + 4);
    h.pass(vec![egui::Event::Copy]);
    let copied = h.clipboard.clone().expect("a copy reached the clipboard");
    assert_eq!(copied, "bold");
    assert!(
        h.widget.dropped_html() > 0,
        "and its HTML flavor was offered and dropped: egui carries one flavor"
    );

    let end = start + "bold text".len();
    select(&mut h, end, end);
    h.pass(vec![egui::Event::Paste(copied)]);
    assert_eq!(h.block_text(0), "bold textbold");
    let marks = model(&h.doc, |doc| doc.marks_at(end));
    assert!(
        !marks.contains(&Mark::flag(builtin::BOLD)),
        "the pasted text is plain: {marks:?}"
    );
}

#[test]
fn a_cut_removes_the_text_and_a_foreign_paste_is_plain() {
    let mut h = Harness::empty();
    h.type_str("abcdef");
    let start = model(&h.doc, |doc| doc.block(0).unwrap().range.start) + 1;
    select(&mut h, start, start + 3);
    h.pass(vec![egui::Event::Cut]);
    assert_eq!(h.block_text(0), "def", "the cut took the text out");
    assert_eq!(h.clipboard.as_deref(), Some("abc"));

    h.pass(vec![egui::Event::Paste("xyz".into())]);
    assert_eq!(h.block_text(0), "xyzdef");
    let marks = model(&h.doc, |doc| doc.marks_at(start));
    assert!(
        marks.is_empty(),
        "a paste of text this window did not copy carries nothing: {marks:?}"
    );
}

struct WritesOnPress(&'static str);

impl proseframe::extension::Extension for WritesOnPress {
    fn mouse_down(
        &mut self,
        _event: &proseframe::extension::PointerEvent,
        host: &mut proseframe::extension::Host<'_>,
    ) -> proseframe::extension::Handled {
        host.write_clipboard(self.0.to_owned());
        proseframe::extension::Handled::Pass
    }
}

#[test]
fn an_extension_that_writes_the_clipboard_on_a_press_reaches_the_platform() {
    let mut h = Harness::new(sentence_document());
    h.widget
        .front_end_mut()
        .extensions_mut()
        .push(Box::new(WritesOnPress("from the extension")));
    h.clipboard = None;

    let start = model(&h.doc, |doc| doc.block(0).unwrap().range.start) + 1;
    let at = h.point_for(start + 2);
    h.click(at);

    assert_eq!(
        h.clipboard.as_deref(),
        Some("from the extension"),
        "the write went out as an egui output command"
    );
}

fn side_by_side_pass(
    ctx: &egui::Context,
    first: &mut EditorWidget,
    second: &mut EditorWidget,
    events: Vec<egui::Event>,
    time: f64,
) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE[0], SIZE[1]),
        )),
        time: Some(time),
        events,
        ..egui::RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let (left, right) = ui.max_rect().split_left_right_at_fraction(0.5);
        first.show_in(ui, left);
        second.show_in(ui, right);
    });
    output.textures_delta.clear();
    let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
}

fn unfocused_widget(ctx: &egui::Context) -> (Handle, EditorWidget) {
    let (doc, mut widget) = common::mounted(Document::new(), SurfaceConfig::rich_text(), ctx);
    widget.autofocus = false;
    (doc, widget)
}

fn click_and_type(
    ctx: &egui::Context,
    pair: (&mut EditorWidget, &mut EditorWidget),
    at: egui::Pos2,
    text: &str,
    time: f64,
) {
    let (first, second) = pair;
    let none = egui::Modifiers::NONE;
    side_by_side_pass(
        ctx,
        first,
        second,
        vec![
            egui::Event::PointerMoved(at),
            press(at, none),
            release(at, none),
        ],
        time,
    );
    side_by_side_pass(
        ctx,
        first,
        second,
        vec![egui::Event::Text(text.to_owned())],
        time + 0.05,
    );
}

#[test]
fn an_id_salt_keeps_focus_with_the_document_when_the_order_changes() {
    let ctx = context();
    let (a_doc, a) = unfocused_widget(&ctx);
    let (b_doc, b) = unfocused_widget(&ctx);
    let (mut a, mut b) = (a.id_salt("a"), b.id_salt("b"));
    side_by_side_pass(&ctx, &mut a, &mut b, Vec::new(), 1.0);
    side_by_side_pass(&ctx, &mut a, &mut b, Vec::new(), 1.05);
    click_and_type(&ctx, (&mut a, &mut b), egui::pos2(200.0, 60.0), "x", 1.1);
    assert_eq!(model(&a_doc, |doc| doc.block_text(0).unwrap()), "x");

    side_by_side_pass(
        &ctx,
        &mut b,
        &mut a,
        vec![egui::Event::Text("y".to_owned())],
        1.2,
    );
    assert!(a.front_end().is_focused() && !b.front_end().is_focused());
    assert_eq!(model(&a_doc, |doc| doc.block_text(0).unwrap()), "xy");
    assert_eq!(model(&b_doc, |doc| doc.block_text(0).unwrap()), "");
}

struct Pass {
    changed: bool,
    copied: Option<String>,
}

fn app_pass(
    ctx: &egui::Context,
    time: f64,
    events: Vec<egui::Event>,
    mut draw: impl FnMut(&mut egui::Ui) -> bool,
) -> Pass {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE[0], SIZE[1]),
        )),
        time: Some(time),
        events,
        ..egui::RawInput::default()
    };
    let mut changed = false;
    let mut output = ctx.run_ui(input, |ui| changed = draw(ui));
    output.textures_delta.clear();
    let copied = output
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
    let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    Pass { changed, copied }
}

fn select_all() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: common::primary(),
    }
}

#[test]
fn the_guide_s_widget_types_selects_and_uses_the_clipboard() {
    let ctx = context();
    let (doc, mut widget) = common::mounted(Document::new(), SurfaceConfig::rich_text(), &ctx);
    let mut time = 1.0;
    let mut pass = |widget: &mut EditorWidget, events| {
        time += 0.05;
        app_pass(&ctx, time, events, |ui| widget.ui(ui).changed())
    };
    pass(&mut widget, Vec::new());
    pass(&mut widget, Vec::new());

    let typed = pass(
        &mut widget,
        vec![egui::Event::Text("hello world".to_owned())],
    );
    assert!(typed.changed, "typing is a change");
    assert!(
        !pass(&mut widget, Vec::new()).changed,
        "an idle pass is not"
    );
    assert_eq!(model(&doc, |doc| doc.block_text(0).unwrap()), "hello world");

    let copied = pass(&mut widget, vec![select_all(), egui::Event::Copy]);
    assert!(!copied.changed, "selecting and copying change nothing");
    assert_eq!(copied.copied.as_deref(), Some("hello world"));

    let cut = pass(&mut widget, vec![egui::Event::Cut]);
    assert!(cut.changed);
    assert_eq!(cut.copied.as_deref(), Some("hello world"));
    assert_eq!(model(&doc, |doc| doc.block_text(0).unwrap()), "");

    let pasted = pass(&mut widget, vec![egui::Event::Paste("hello world".into())]);
    assert!(pasted.changed);
    assert_eq!(model(&doc, |doc| doc.block_text(0).unwrap()), "hello world");
}

#[test]
fn a_read_only_widget_takes_no_edit() {
    let ctx = context();
    let (doc, mut widget) = common::mounted(sentence_document(), SurfaceConfig::rich_text(), &ctx);
    doc.set_access(Access::ReadOnly).unwrap();
    let before = model(&doc, |doc| doc.text());
    let mut time = 1.0;
    let mut pass = |widget: &mut EditorWidget, events| {
        time += 0.05;
        app_pass(&ctx, time, events, |ui| widget.ui(ui).changed())
    };
    pass(&mut widget, Vec::new());
    pass(&mut widget, Vec::new());
    for events in [
        vec![egui::Event::Text("x".to_owned())],
        vec![egui::Event::Paste("pasted".into())],
        vec![select_all(), egui::Event::Cut],
        vec![
            egui::Event::Ime(egui::ImeEvent::Preedit {
                text: "か".to_owned(),
                active_range_chars: None,
            }),
            egui::Event::Ime(egui::ImeEvent::Commit("か".to_owned())),
        ],
    ] {
        let result = pass(&mut widget, events);
        assert!(!result.changed);
        assert_eq!(model(&doc, |doc| doc.text()), before);
    }
}

#[test]
fn two_widgets_in_columns_type_into_the_one_clicked() {
    let ctx = context();
    let (left_doc, mut left) = unfocused_widget(&ctx);
    let (right_doc, mut right) = unfocused_widget(&ctx);
    let mut time = 1.0;
    let mut pass = |left: &mut EditorWidget, right: &mut EditorWidget, events| {
        time += 0.05;
        app_pass(&ctx, time, events, |ui| {
            let mut changed = false;
            ui.columns(2, |columns| {
                changed |= left.ui(&mut columns[0]).changed();
                changed |= right.ui(&mut columns[1]).changed();
            });
            changed
        })
    };
    pass(&mut left, &mut right, Vec::new());
    pass(&mut left, &mut right, Vec::new());

    let none = egui::Modifiers::NONE;
    for (at, text) in [
        (egui::pos2(700.0, 60.0), "r"),
        (egui::pos2(200.0, 60.0), "l"),
    ] {
        pass(
            &mut left,
            &mut right,
            vec![
                egui::Event::PointerMoved(at),
                press(at, none),
                release(at, none),
            ],
        );
        pass(
            &mut left,
            &mut right,
            vec![egui::Event::Text(text.to_owned())],
        );
    }
    assert_eq!(model(&left_doc, |doc| doc.block_text(0).unwrap()), "l");
    assert_eq!(model(&right_doc, |doc| doc.block_text(0).unwrap()), "r");
}

#[test]
fn a_key_typed_while_the_fonts_are_added_again_is_typed() {
    let mut h = Harness::new(Document::new());
    h.type_str("a");
    assert_eq!(h.block_text(0), "a");
    h.ctx.set_fonts(egui::FontDefinitions::default());
    h.type_str("b");
    h.pass(Vec::new());
    assert_eq!(h.block_text(0), "ab", "the key on the font pass was lost");
    h.type_str("c");
    assert_eq!(h.block_text(0), "abc", "a key was handled twice");
}

#[test]
fn a_click_on_a_layer_over_the_editor_is_not_the_editor_s() {
    let ctx = context();
    let (doc, mut widget) = common::mounted(sentence_document(), SurfaceConfig::rich_text(), &ctx);
    let mut clicked = 0;
    let mut time = 1.0;
    let mut pass = |widget: &mut EditorWidget, events: Vec<egui::Event>, clicked: &mut usize| {
        time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(SIZE[0], SIZE[1]),
            )),
            time: Some(time),
            events,
            ..egui::RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            widget.show_in(ui, rect);
            egui::Area::new(egui::Id::new("overlay"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    if ui
                        .add_sized([SIZE[0] / 2.0, 300.0], egui::Button::new("overlay"))
                        .clicked()
                    {
                        *clicked += 1;
                    }
                });
        });
        output.textures_delta.clear();
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    };
    for _ in 0..3 {
        pass(&mut widget, Vec::new(), &mut clicked);
    }
    widget
        .execute(Command::MoveTo {
            pos: 1,
            extend: false,
        })
        .unwrap();
    let before = engine(&doc, |editor| editor.selection());
    let origin = widget.origin();
    let none = egui::Modifiers::NONE;

    let over = egui::pos2(origin.0 + 30.0, origin.1 + 8.0);
    assert!(
        over.x < SIZE[0] / 2.0 && over.y < 300.0,
        "{over:?} is over the area"
    );
    let click = |at| {
        vec![
            egui::Event::PointerMoved(at),
            press(at, none),
            release(at, none),
        ]
    };
    pass(&mut widget, click(over), &mut clicked);
    pass(&mut widget, Vec::new(), &mut clicked);
    assert_eq!(clicked, 1, "the area's button got the click");
    assert_eq!(
        engine(&doc, |editor| editor.selection()),
        before,
        "the caret moved"
    );

    let beside = egui::pos2(SIZE[0] / 2.0 + 30.0, origin.1 + 8.0);
    pass(&mut widget, click(beside), &mut clicked);
    assert_eq!(clicked, 1);
    assert_ne!(
        engine(&doc, |editor| editor.selection()),
        before,
        "a click on the editor places the caret"
    );
}

fn select(h: &mut Harness, from: usize, to: usize) {
    h.doc
        .execute(Command::MoveTo {
            pos: from,
            extend: false,
        })
        .expect("a position in the document");
    if to != from {
        h.doc
            .execute(Command::MoveTo {
                pos: to,
                extend: true,
            })
            .expect("a position in the document");
    }
    h.pass(Vec::new());
}

fn sentence_document() -> Document {
    let mut document = Document::new();
    let block = document.block(0).expect("a first block");
    document
        .insert(block.range.start + 1, "alpha beta gamma delta epsilon")
        .expect("an empty paragraph takes text");
    document.take_changes();
    document
}

fn cell_start(h: &Harness, row: usize, col: usize) -> usize {
    model(&h.doc, |doc| {
        let id = doc.tables().first().expect("a table").clone();
        let index = doc
            .table(&id)
            .and_then(|map| map.cell_at(row, col)?.first_block())
            .expect("a stored cell");
        doc.block(index).expect("a block").range.start + 1
    })
}

fn column_edge(h: &mut Harness) -> (egui::Pos2, proseframe::model::TableId) {
    let table = model(&h.doc, |doc| doc.tables().first().expect("a table").clone());
    let origin = h.widget.origin();
    let bounds = h
        .widget
        .layout_mut()
        .table_box(&table)
        .and_then(|t| t.column_edge_bounds(0))
        .expect("a laid-out table with a first column");
    (
        egui::pos2(
            origin.0 + bounds.x + bounds.width / 2.0,
            origin.1 + bounds.y + bounds.height / 2.0,
        ),
        table,
    )
}

fn column_width(h: &Harness, table: &proseframe::model::TableId, column: usize) -> i64 {
    model(&h.doc, |doc| {
        doc.table(table)
            .and_then(|map| {
                let id = map.cols().get(column)?;
                map.column_width(id)
            })
            .unwrap_or(0)
    })
}
