use proseframe::adapter::front_end::FrontEnd;
use proseframe::document::Feature;
use proseframe::egui::EditorWidget;
use proseframe::egui::shaper::EguiLine;
use proseframe::engine::{Command, Editor, Keystroke, Outcome};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::Shaper;
use proseframe::model::Document;
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::theme::Theme;

use crate::egui::common::{PIXELS_PER_POINT, context};
use crate::front_end_kit::{self, Driver, FieldLink, Same, Second};

struct EguiDriver {
    ctx: egui::Context,
    views: Vec<(proseframe::Document<Same>, EditorWidget)>,
    current: usize,
    link: Option<FieldLink>,
    clock: ManualClock,
    size: (f32, f32),
    time: f64,
    changed: usize,
    ime: Option<egui::output::IMEOutput>,
}

impl EguiDriver {
    fn new() -> EguiDriver {
        EguiDriver {
            ctx: context(),
            views: Vec::new(),
            current: 0,
            link: None,
            clock: ManualClock::new(0),
            size: front_end_kit::SIZE,
            time: 1.0,
            changed: 0,
            ime: None,
        }
    }

    fn doc(&self) -> &proseframe::Document<Same> {
        &self
            .views
            .get(self.current)
            .expect("the case opened a view")
            .0
    }

    fn widget(&mut self) -> &mut EditorWidget {
        &mut self
            .views
            .get_mut(self.current)
            .expect("the case opened a view")
            .1
    }

    fn pass(&mut self, modifiers: egui::Modifiers, events: Vec<egui::Event>) {
        self.time += 0.05;
        let mut events = events;
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.size.0 * self.views.len() as f32, self.size.1),
            )),
            time: Some(self.time),
            events,
            ..egui::RawInput::default()
        };
        let ctx = self.ctx.clone();
        let (size, current) = (egui::vec2(self.size.0, self.size.1), self.current);
        let mut changed = false;
        let mut output = ctx.run_ui(input, |ui| match self.views.as_mut_slice() {
            [(_, widget)] => changed = widget.ui(ui).changed(),
            views => {
                for (i, (_, widget)) in views.iter_mut().enumerate() {
                    let corner = egui::pos2(size.x * i as f32, 0.0);
                    let shown = widget.show_in(ui, egui::Rect::from_min_size(corner, size));
                    changed |= i == current && shown.changed();
                }
            }
        });
        if let (Some(link), [_, (_, field)]) = (&self.link, self.views.as_mut_slice()) {
            link.sync(&field.take_forwarded());
        }
        output.textures_delta.clear();
        self.changed += usize::from(changed);
        self.ime = output.platform_output.ime;
        let _ = ctx.tessellate(output.shapes, PIXELS_PER_POINT);
    }

    fn events(&mut self, events: Vec<egui::Event>) {
        self.pass(egui::Modifiers::NONE, events);
    }

    fn screen(&mut self, at: (f32, f32)) -> egui::Pos2 {
        let origin = self.widget().origin();
        egui::pos2(origin.0 + at.0, origin.1 + at.1)
    }

    fn ime(&mut self, events: Vec<egui::ImeEvent>) {
        self.events(events.into_iter().map(egui::Event::Ime).collect());
    }
}

fn egui_key(name: &str) -> egui::Key {
    use egui::Key as K;
    match name {
        "left" => K::ArrowLeft,
        "right" => K::ArrowRight,
        "up" => K::ArrowUp,
        "down" => K::ArrowDown,
        "escape" => K::Escape,
        "tab" => K::Tab,
        "backspace" => K::Backspace,
        "enter" => K::Enter,
        "space" => K::Space,
        "delete" => K::Delete,
        "home" => K::Home,
        "end" => K::End,
        other => K::from_name(&other.to_ascii_uppercase())
            .or_else(|| K::from_name(other))
            .unwrap_or_else(|| panic!("no egui key for {other:?}")),
    }
}

fn key_for(c: char) -> Option<egui::Key> {
    if c.is_ascii_alphanumeric() {
        return egui::Key::from_name(&c.to_ascii_uppercase().to_string());
    }
    match c {
        ' ' => Some(egui::Key::Space),
        _ => None,
    }
}

fn press(at: egui::Pos2, modifiers: egui::Modifiers, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

impl Driver for EguiDriver {
    fn open(&mut self, document: Document, size: (f32, f32)) {
        self.clock = ManualClock::new(0);
        let doc = front_end_kit::handle(document, &self.clock);
        self.ctx = context();
        let mut widget = EditorWidget::new(doc.clone(), &self.ctx);
        widget.front_end_mut().set_clock(self.clock.clone());
        self.views = vec![(doc, widget)];
        self.current = 0;
        self.link = None;
        self.size = size;
        self.frame();
        self.frame();
    }

    fn open_second(&mut self, second: Second) {
        let (doc, attr) = front_end_kit::second(second, &self.clock);
        let mut widget = EditorWidget::new(doc.clone(), &self.ctx).id_salt("second");
        widget.front_end_mut().set_clock(self.clock.clone());
        widget.autofocus = false;
        self.link = attr.map(|attr| FieldLink::new(&self.views[0].0, &doc, attr));
        self.views.push((doc, widget));
        self.frame();
        self.frame();
    }

    fn turn_to(&mut self, view: usize) {
        self.current = view;
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
    }

    fn measure(&mut self, width: f32) -> f32 {
        let ctx = self.ctx.clone();
        self.widget()
            .measure(&ctx, width)
            .expect("a pass has run")
            .height
    }

    fn height_changes(&mut self) -> Vec<f32> {
        self.widget().take_height_change().into_iter().collect()
    }

    fn add_feature(&mut self, feature: Feature) {
        self.doc().add_feature(feature).unwrap();
    }

    fn frame(&mut self) {
        self.events(Vec::new());
    }

    fn key(&mut self, keystroke: &str) {
        let k = Keystroke::parse(keystroke).unwrap();
        let modifiers = egui::Modifiers {
            alt: k.alt,
            ctrl: k.ctrl,
            shift: k.shift,
            mac_cmd: k.cmd,
            command: k.cmd,
        };
        self.pass(
            modifiers,
            vec![egui::Event::Key {
                key: egui_key(&k.key),
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
        );
    }

    fn type_text(&mut self, text: &str) {
        let mut events = Vec::new();
        for c in text.chars() {
            if let Some(key) = key_for(c) {
                events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            events.push(egui::Event::Text(c.to_string()));
        }
        self.events(events);
    }

    fn click(&mut self, at: (f32, f32), count: usize, shift: bool) {
        self.time += 1.0;
        let at = self.screen(at);
        let modifiers = if shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        };
        let mut events = vec![egui::Event::PointerMoved(at)];
        for _ in 0..count {
            events.push(press(at, modifiers, true));
            events.push(press(at, modifiers, false));
        }
        self.pass(modifiers, events);
    }

    fn hover(&mut self, at: (f32, f32)) {
        let at = self.screen(at);
        self.events(vec![egui::Event::PointerMoved(at)]);
        self.frame();
    }

    fn wheel(&mut self, at: (f32, f32), dy: f32) {
        let at = self.screen(at);
        self.events(vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -dy),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ]);
        self.frame();
    }

    fn press(&mut self, at: (f32, f32)) {
        self.time += 1.0;
        let at = self.screen(at);
        let none = egui::Modifiers::NONE;
        self.events(vec![egui::Event::PointerMoved(at), press(at, none, true)]);
    }

    fn move_held(&mut self, at: (f32, f32)) {
        let at = self.screen(at);
        self.events(vec![egui::Event::PointerMoved(at)]);
    }

    fn release(&mut self, at: (f32, f32)) {
        let at = self.screen(at);
        self.events(vec![press(at, egui::Modifiers::NONE, false)]);
    }

    fn preedit(&mut self, text: &str) {
        self.ime(vec![egui::ImeEvent::Preedit {
            text: text.to_owned(),
            active_range_chars: None,
        }]);
    }

    fn commit(&mut self, text: &str) {
        self.ime(vec![
            egui::ImeEvent::Preedit {
                text: String::new(),
                active_range_chars: None,
            },
            egui::ImeEvent::Commit(text.to_owned()),
        ]);
    }

    fn commit_over_selection(&mut self, _text: &str) {
        unreachable!("egui's input method events name no range")
    }

    fn delete_surrounding(&mut self, before: usize, after: usize) {
        self.ime(vec![egui::ImeEvent::DeleteSurrounding {
            before_chars: before,
            after_chars: after,
        }]);
    }

    fn candidate_rect(&mut self) -> Option<Rect> {
        self.frame();
        let rect = self.ime?.cursor_rect;
        let origin = self.widget().origin();
        Some(Rect::new(
            rect.min.x - origin.0,
            rect.min.y - origin.1,
            rect.width(),
            rect.height(),
        ))
    }

    fn changes(&mut self) -> usize {
        self.frame();
        std::mem::take(&mut self.changed)
    }

    fn failures(&mut self) -> usize {
        self.widget().take_failures().len()
    }

    fn execute(&mut self, command: Command) -> Outcome {
        self.widget().execute(command).unwrap()
    }

    fn merge(&mut self, peer: &mut Document) {
        self.editor(&mut |editor| {
            editor.merge(peer).unwrap();
        });
    }

    fn editor(&mut self, f: &mut dyn FnMut(&mut Editor)) {
        self.doc().with_editor(f).unwrap();
    }

    fn layout(&mut self, f: &mut dyn FnMut(&mut DocumentLayout, &Document, &dyn Shaper)) {
        let widget = self.widget();
        let shaper = widget.shaper().expect("a pass has run");
        widget.with_layout(|layout, doc| f(layout, &doc, shaper.as_ref()));
    }

    fn core(&mut self, f: &mut dyn FnMut(&mut FrontEnd)) {
        f(self.widget().front_end_mut());
    }

    fn advance_clock(&mut self, ms: u64) {
        self.clock.advance(ms);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.widget().front_end_mut().set_theme(theme);
    }

    #[cfg(feature = "reflow")]
    fn animate(&mut self, reduced_motion: bool) {
        let widget = self.widget();
        widget.front_end_mut().set_reduced_motion(reduced_motion);
        widget.style_mut().set_reflow(true);
    }

    #[cfg(feature = "reflow")]
    fn animate_next_edit(&mut self) {
        self.widget().animate_next_edit();
    }

    fn inks(&mut self, block: usize) -> Vec<(String, u32)> {
        self.frame();
        let layout = self
            .widget()
            .layout()
            .block_layout(block)
            .expect("laid out");
        let mut pieces = Vec::new();
        for paint in &layout.paint {
            let line = paint.line.downcast::<EguiLine>().expect("egui's own line");
            let job = &line.galley.job;
            for section in &job.sections {
                let text = &job.text[section.byte_range.start.0..section.byte_range.end.0];
                let [r, g, b, a] = section.format.color.to_srgba_unmultiplied();
                let ink = u32::from_be_bytes([r, g, b, a]);
                pieces.push((text.to_owned(), ink));
            }
        }
        front_end_kit::join_inks(pieces)
    }
}

fn run(case: front_end_kit::Case) {
    case(&mut EguiDriver::new());
}

front_end_kit::cases! {
    test: #[test],
    params: (),
    run: |case| run(case),
    runs: [
        a_held_drag_scrolls_as_far_in_the_same_time_at_any_frame_rate,
        a_hosts_easing_moves_the_page_and_the_release_stops_it,
        every_edit_is_one_change,
        a_selection_that_moves_and_what_is_not_the_document_are_no_change,
        a_change_an_extension_or_the_host_makes_is_one_change,
        an_edit_through_the_engine_handle_is_laid_out_and_is_one_change,
        a_merge_through_the_front_end_is_laid_out_and_is_one_change,
        a_merge_through_the_engine_handle_is_laid_out_by_the_next_frame,
        a_click_right_after_a_merge_through_the_engine_handle_lands_in_the_new_text,
        an_edit_the_store_fails_is_no_change_and_is_reported,
        the_caret_crosses_a_drawn_run_in_one_press,
        a_click_in_a_drawn_run_lands_at_its_nearer_edge,
        a_drawn_run_wraps_at_its_own_spaces_like_stored_text,
        a_drawn_run_is_drawn_in_its_marks_and_color,
        the_caret_walks_a_text_run_a_character_at_a_time,
        a_click_lands_at_the_character_and_a_drag_selects_through_a_run,
        the_candidate_window_is_where_the_caret_is_drawn_beside_or_among_drawn_text,
        a_preview_is_laid_out_at_its_place_in_its_color_and_replaced,
        typing_at_the_end_stop_stores_the_run_and_is_one_undo_step_with_it,
        typing_at_the_start_stop_lands_before_the_stored_run,
        a_composition_at_the_end_stop_starts_by_storing_the_run,
        a_deletion_around_the_caret_counts_the_stored_run,
        typed_text_goes_in_once_and_the_keys_edit,
        undo_and_redo_are_the_keymap_s,
        undo_groups_typing_by_the_view_s_clock,
        bold_and_italic_shortcuts_mark_the_selection,
        input_rules_fire_as_they_are_typed,
        a_click_puts_the_caret_under_the_pointer_and_more_clicks_take_a_word_and_the_block,
        a_drag_and_a_shift_click_both_extend_from_the_anchor,
        tab_moves_between_table_cells,
        a_read_only_view_takes_no_typing_keys_or_input_method,
        a_preedit_grows_shrinks_and_commits_as_one_undo_step,
        a_candidate_replaced_by_another_leaves_only_the_second,
        an_empty_preedit_gives_the_composition_up,
        a_selection_is_replaced_by_a_composition,
        a_composition_inside_a_table_cell_composes_in_the_cell,
        the_candidate_window_is_at_the_caret_and_stays_at_the_start_of_the_marked_text,
        a_correction_around_the_caret_is_one_undo_step,
        a_click_ends_a_composition_and_keeps_what_was_composed,
        matches_take_the_extension_s_color_over_every_other_ink,
        hidden_text_takes_no_room_and_a_placeholder_holds_its_own,
        a_line_breaks_before_a_placeholders_room_that_says_so,
        tokens_stay_on_their_contents_rows_at_every_width,
        a_room_that_breaks_after_ends_a_row_as_a_space_does_and_never_starts_one,
        an_inline_atom_is_whole_on_one_row_at_every_width,
        an_inline_view_is_painted_under_and_over_the_text_and_hears_the_hover,
        arrowing_onto_an_image_block_after_a_rule_and_typing_replaces_it,
        right_to_left_paragraphs_keep_carets_hit_tests_and_selections_consistent,
        a_fitted_view_takes_its_content_s_height_and_tells_each_change_once,
        a_narrower_fitted_view_wraps_again_and_grows_in_the_same_frame,
        a_typed_character_lays_out_only_its_block_again,
        a_split_and_a_join_lay_out_only_their_halves,
        a_paragraph_drawn_as_parts_is_walked_and_hit_as_one,
        two_views_side_by_side_type_into_the_one_clicked,
        a_field_shows_its_attribute_and_typing_in_it_lands_in_the_outer_document,
        undo_and_redo_in_a_field_run_on_the_outer_document,
        an_undo_in_the_outer_view_takes_the_text_out_of_the_field,
        #[cfg(feature = "reflow")]
        a_change_of_what_is_hidden_moves_the_text_until_the_clock_ends_the_motion,
        #[cfg(feature = "reflow")]
        a_key_or_the_wheel_finishes_the_motion_and_a_pointer_move_does_not,
        #[cfg(feature = "reflow")]
        reduced_motion_snaps_to_the_new_page,
        #[cfg(feature = "reflow")]
        a_host_s_edit_moves_the_text_when_asked_and_snaps_when_not,
        #[cfg(feature = "reflow")]
        an_extension_painting_over_the_text_reads_the_moment_while_it_moves,
    ],
    cannot: [
        an_input_method_s_text_for_the_selection_it_was_told_lands_after_the_run => "egui's input method events name no range: a commit replaces the marked text or the selection",
    ],
}
