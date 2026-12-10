use proseframe::document::{Feature, FeatureError, Look};
use proseframe::engine::{CommandSpec, CommandStep, Effect, Keystroke, Writes};
use proseframe::extension::{
    Canvas, CursorIcon, Extension, Handled, Host, InputOwner, Layer, Painter, PointerEvent,
    PointerInput, Slot,
};
use proseframe::model::{Annotation, MarkSpec, Payload, Range, Schema, testing};
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;

const UNDER: Color = Color::rgb(0x00ff00);
const OVER: Color = Color::rgb(0xff0000);

#[derive(Default)]
struct Notes {
    presses: usize,
    told: Vec<InputOwner>,
}

impl Extension for Notes {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowSelection.into(), Layer::AboveText.into()]
    }

    fn paint(&mut self, slot: Slot, canvas: &mut Canvas<'_>) {
        let rows: Vec<_> = canvas
            .annotations_of("note")
            .flat_map(|a| a.rows.clone())
            .collect();
        for row in rows {
            match slot.layer {
                Layer::BelowSelection => canvas.fill_rect(row.line, 0.0, UNDER),
                _ => canvas.stroke_polyline(
                    &[
                        (row.line.x, row.baseline + 2.0),
                        (row.line.right(), row.baseline + 2.0),
                    ],
                    1.0,
                    OVER,
                ),
            }
        }
    }

    fn mouse_down(&mut self, _event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.presses += 1;
        Handled::Pass
    }

    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if key.ctrl && key.key == "n" {
            host.write_clipboard("noted");
            if !key.shift {
                return Handled::Consumed;
            }
        }
        Handled::Pass
    }

    fn input_owner_changed(&mut self, input: InputOwner) {
        self.told.push(input);
    }

    fn cursor(&self, input: InputOwner) -> Option<CursorIcon> {
        (input == InputOwner::Extensions).then_some(CursorIcon::Crosshair)
    }
}

fn host() -> TestHost {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("note").annotated()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "one two three").unwrap();
    doc.annotate(5..8, &Annotation::new("note", Payload::new()))
        .unwrap();
    let mut host = TestHost::new(doc);
    host.add_feature(notes()).unwrap();
    host
}

fn notes() -> Feature {
    Feature::new("notes")
        .annotation("note", Look::painted())
        .extension(Notes::default)
}

#[test]
fn a_feature_on_a_test_host_runs_its_commands_from_its_keys_and_a_second_of_its_name_is_refused() {
    let mut host = host();
    let stamp = Feature::new("stamp")
        .command(
            CommandSpec::new("stamp.end").effect(Effect::Writes(Writes::Text)),
            |edit, _| {
                edit.insert(&edit.read().end(), "!")?;
                Ok(CommandStep::done())
            },
        )
        .key(
            "ctrl-e",
            proseframe::engine::Command::Custom {
                name: "stamp.end".into(),
                args: Default::default(),
            },
        );
    host.add_feature(stamp).unwrap();
    assert!(host.editor.config().annotations.contains("note"));

    assert!(host.key("ctrl-e").response.consumed);
    assert_eq!(
        host.editor.document().block_text(0).as_deref(),
        Some("one two three!")
    );
    assert!(matches!(
        host.add_feature(Feature::new("notes")),
        Err(FeatureError::NameTaken { .. })
    ));
}

#[test]
fn a_wash_is_drawn_before_the_glyphs_and_an_underline_after_them() {
    let mut host = host();
    let drawn = host.draw();
    let text = drawn.iter().position(Drawn::is_text).expect("the glyphs");
    let wash = drawn
        .iter()
        .position(|d| d.fill() == Some(UNDER))
        .expect("the wash");
    let line = drawn
        .iter()
        .position(|d| d.stroke() == Some(OVER))
        .expect("the underline");
    assert!(wash < text && text < line, "{drawn:?}");
    assert_eq!(
        drawn[wash].rect().map(|r| (r.x, r.width)),
        Some((40.0, 30.0))
    );
}

#[test]
fn events_reach_the_extension_first_and_a_consumed_key_goes_no_further() {
    let mut host = host();
    host.draw();
    let pressed = host.pointer(PointerInput::down((15.0, 10.0)));
    assert_eq!(host.extension::<Notes>().map(|n| n.presses), Some(1));
    assert!(pressed.response.consumed, "the view placed the caret");
    assert_eq!(host.selection(), (2, 2));

    let text = host.editor.document().text();
    let key = host.key("ctrl-n");
    assert!(key.response.consumed);
    assert_eq!(key.clipboard.as_deref(), Some("noted"));
    assert_eq!(host.editor.document().text(), text, "the view never saw it");

    let passed = host.key("ctrl-shift-n");
    assert!(!passed.response.consumed);
    assert_eq!(
        passed.clipboard.as_deref(),
        Some("noted"),
        "what a passed key wrote still goes out"
    );
}

#[test]
fn the_extensions_own_input_until_the_view_takes_it_back() {
    let mut host = host();
    assert_eq!(host.cursor(), CursorIcon::IBeam);
    host.select(3, 7);
    host.set_input_owner(InputOwner::Extensions);
    assert_eq!(host.cursor(), CursorIcon::Crosshair);
    assert_eq!(
        host.extension::<Notes>().map(|n| n.told.clone()),
        Some(vec![InputOwner::Extensions])
    );
    assert!(!host.accepts_input());
    assert!(!host.type_text("y"), "typing is refused");
    let drawn = host.prepare().decorations;
    assert!(drawn.selection.is_empty() && drawn.caret.is_none());
    assert_eq!(host.selection(), (3, 7), "kept, just not drawn");
    host.pointer(PointerInput::down((75.0, 10.0)));
    assert_eq!(host.selection(), (3, 7));

    host.set_input_owner(InputOwner::View);
    assert_eq!(
        host.extension::<Notes>().map(|n| n.told.clone()),
        Some(vec![InputOwner::Extensions, InputOwner::View])
    );
    assert!(!host.prepare().decorations.selection.is_empty());
    assert!(host.type_text("z"));
}

struct SelectsOnPress(Range);

impl Extension for SelectsOnPress {
    fn mouse_down(&mut self, _event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        host.set_selection(self.0);
        Handled::Consumed
    }
}

#[test]
fn a_selection_an_extension_sets_is_the_engines_and_drawn_once_the_view_has_input() {
    let mut host = host();
    host.add_feature(Feature::new("probe").extension(move || SelectsOnPress(Range::new(5, 8))))
        .unwrap();
    host.set_input_owner(InputOwner::Extensions);
    host.pointer(PointerInput::down((15.0, 10.0)));
    assert_eq!(host.selection(), (5, 8));
    assert!(host.prepare().decorations.selection.is_empty());
    host.set_input_owner(InputOwner::View);
    assert_eq!(host.prepare().decorations.selection.len(), 1);
}

#[test]
fn a_painter_that_the_host_draws_with_measures_labels_with_its_shaper() {
    let mut host = TestHost::new(testing::fresh());
    struct Measure(Option<f32>);
    impl Extension for Measure {
        fn slots(&self) -> Vec<Slot> {
            vec![Layer::AboveCaret.into()]
        }
        fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
            self.0 = Some(canvas.measure_label("four", "Mono", 10.0));
        }
    }
    host.add_feature(Feature::new("probe").extension(move || Measure(None)))
        .unwrap();
    host.draw();
    assert_eq!(host.extension::<Measure>().and_then(|m| m.0), Some(40.0));
}

#[test]
fn a_caret_rect_at_any_position_is_where_the_views_own_caret_stands() {
    use proseframe::engine::drawn::TextEnd;
    use proseframe::extension::Frame;
    use proseframe::extension::layout::Affinity;
    use proseframe::view::Rect;

    struct Other {
        pos: usize,
        seen: Option<Rect>,
    }
    impl Extension for Other {
        fn prepaint(&mut self, _frame: &Frame, host: &mut Host<'_>) {
            self.seen = Some(host.caret_rect(TextEnd::at(self.pos), Affinity::Downstream));
        }
    }

    let mut doc = testing::fresh();
    doc.insert(1, "one two three").unwrap();
    let mut host = TestHost::new(doc);
    host.add_feature(Feature::new("probe").extension(move || Other { pos: 5, seen: None }))
        .unwrap();
    host.editor
        .set_selection(proseframe::engine::Selection::caret(5))
        .unwrap();
    let drawn = host.draw();
    let seen = host
        .extension::<Other>()
        .and_then(|o| o.seen)
        .expect("measured in prepaint");
    assert_eq!((seen.x, seen.width), (40.0, 0.0));
    assert_eq!(seen.height, TestHost::typography().body_line_height);
    let caret = drawn
        .iter()
        .filter_map(Drawn::rect)
        .find(|r| r.height == seen.height && r.width > 0.0 && r.width < 4.0)
        .expect("the view's caret");
    assert_eq!(caret.x + caret.width * 0.5, seen.x);
    assert_eq!(caret.y, seen.y);
}
