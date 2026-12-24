use proseframe::adapter::front_end::{Bound, FrontEnd, ImeAnswer, ImeEvent, ImeQuery};
use proseframe::document::Feature;
use proseframe::engine::{Command, Editor, Outcome, SurfaceConfig};
use proseframe::extension::PointerInput;
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::Shaper;
use proseframe::model::Document;
use proseframe::view::clock::ManualClock;
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::Theme;
use proseframe::view::{MonoShaper, Rect};

use crate::front_end_kit::{self, Driver, Second};

const MONO: MonoShaper = MonoShaper { advance: 10.0 };

#[derive(Default)]
struct HostDriver {
    host: Option<TestHost>,
    clock: ManualClock,
}

impl HostDriver {
    fn host(&mut self) -> &mut TestHost {
        self.host.as_mut().expect("the case opened a view")
    }

    fn bound<R>(&mut self, f: impl FnOnce(&mut Bound<'_>) -> R) -> R {
        let host = self.host();
        let mut editor = std::mem::replace(
            &mut host.editor,
            Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text()),
        );
        let mut layout = std::mem::replace(
            &mut host.layout,
            DocumentLayout::new(TestHost::typography()),
        );
        let out = f(&mut host.bind(&mut editor, &mut layout));
        host.editor = editor;
        host.layout = layout;
        host.draw();
        out
    }

    fn ime(&mut self, event: ImeEvent) {
        let host = self.host();
        host.ime(event);
        host.draw();
    }
}

impl Driver for HostDriver {
    fn open(&mut self, document: Document, size: (f32, f32)) {
        let mut host = TestHost::new(document);
        host.size = size;
        self.clock = ManualClock::new(0);
        host.set_clock(self.clock.clone());
        host.draw();
        self.host = Some(host);
    }

    fn open_second(&mut self, _second: Second) {
        unreachable!("the test host is one view")
    }

    fn turn_to(&mut self, _view: usize) {
        unreachable!("the test host is one view")
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.host().size = size;
    }

    fn measure(&mut self, width: f32) -> f32 {
        self.host().measure(width).height
    }

    fn height_changes(&mut self) -> Vec<f32> {
        self.host().take_height_change().into_iter().collect()
    }

    fn add_feature(&mut self, feature: Feature) {
        self.host().add_feature(feature).unwrap();
    }

    fn frame(&mut self) {
        self.host().draw();
    }

    fn key(&mut self, keystroke: &str) {
        self.host().key(keystroke);
    }

    fn type_text(&mut self, text: &str) {
        self.host().type_text(text);
    }

    fn click(&mut self, at: (f32, f32), count: usize, shift: bool) {
        let host = self.host();
        let mut down = PointerInput::down(at);
        down.click_count = count;
        down.modifiers.shift = shift;
        let mut up = PointerInput::up(at);
        up.modifiers = down.modifiers;
        host.pointer(down);
        host.pointer(up);
    }

    fn hover(&mut self, at: (f32, f32)) {
        let host = self.host();
        host.hover(at);
        host.draw();
    }

    fn wheel(&mut self, _at: (f32, f32), dy: f32) {
        let host = self.host();
        host.wheel(dy);
        host.draw();
    }

    fn press(&mut self, at: (f32, f32)) {
        self.host().pointer(PointerInput::down(at));
    }

    fn move_held(&mut self, at: (f32, f32)) {
        self.host().pointer(PointerInput::moved(at, true));
    }

    fn release(&mut self, at: (f32, f32)) {
        self.host().pointer(PointerInput::up(at));
    }

    fn preedit(&mut self, text: &str) {
        self.ime(ImeEvent::Mark {
            replacing: None,
            text: text.to_owned(),
            caret: None,
        });
    }

    fn commit(&mut self, text: &str) {
        self.ime(ImeEvent::Commit {
            replacing: None,
            text: text.to_owned(),
        });
    }

    fn commit_over_selection(&mut self, text: &str) {
        let ImeAnswer::Selected { range, .. } = self.host().ime_query(ImeQuery::Selected) else {
            panic!("the selection's answer");
        };
        self.ime(ImeEvent::Commit {
            replacing: Some(range),
            text: text.to_owned(),
        });
    }

    fn delete_surrounding(&mut self, before: usize, after: usize) {
        self.ime(ImeEvent::DeleteSurrounding { before, after });
    }

    fn candidate_rect(&mut self) -> Option<Rect> {
        match self.host().ime_query(ImeQuery::CandidateRect) {
            ImeAnswer::Rect(rect) => Some(rect),
            _ => None,
        }
    }

    fn changes(&mut self) -> usize {
        let host = self.host();
        host.draw();
        usize::try_from(host.take_document_changes()).unwrap()
    }

    fn failures(&mut self) -> usize {
        self.host().take_failures().len()
    }

    fn execute(&mut self, command: Command) -> Outcome {
        self.bound(|bound| bound.parts().execute(command).unwrap())
    }

    fn merge(&mut self, peer: &mut Document) {
        self.host().merge(peer).unwrap();
    }

    fn editor(&mut self, f: &mut dyn FnMut(&mut Editor)) {
        f(&mut self.host().editor);
    }

    fn layout(&mut self, f: &mut dyn FnMut(&mut DocumentLayout, &Document, &dyn Shaper)) {
        let host = self.host();
        f(&mut host.layout, host.editor.document(), &MONO);
    }

    fn core(&mut self, f: &mut dyn FnMut(&mut FrontEnd)) {
        f(self.host());
    }

    fn advance_clock(&mut self, ms: u64) {
        self.clock.advance(ms);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.host().set_theme(theme);
    }

    #[cfg(feature = "reflow")]
    fn animate(&mut self, reduced_motion: bool) {
        let host = self.host();
        host.set_reduced_motion(reduced_motion);
        host.set_reflow(true);
    }

    #[cfg(feature = "reflow")]
    fn animate_next_edit(&mut self) {
        self.host().animate_next_edit();
    }

    fn inks(&mut self, block: usize) -> Vec<(String, u32)> {
        let host = self.host();
        host.draw();
        let text: Vec<char> = host
            .layout
            .block_layout(block)
            .expect("laid out")
            .text
            .chars()
            .collect();
        front_end_kit::join_inks(
            host.text_inks(block)
                .expect("laid out")
                .into_iter()
                .map(|(range, ink)| (text[range].iter().collect(), ink.to_rgba())),
        )
    }
}

fn run(case: front_end_kit::Case) {
    case(&mut HostDriver::default());
}

front_end_kit::cases! {
    test: #[test],
    params: (),
    run: |case| run(case),
    runs: [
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
        an_input_method_s_text_for_the_selection_it_was_told_lands_after_the_run,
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
        a_held_drag_scrolls_as_far_in_the_same_time_at_any_frame_rate => "the test host draws stills, which scroll by no drag: tests/view/autoscroll.rs steps it",
        a_hosts_easing_moves_the_page_and_the_release_stops_it => "the test host draws stills, which scroll by no drag: tests/view/autoscroll.rs steps it",
        two_views_side_by_side_type_into_the_one_clicked => "the test host is one view over an editor of its own: mounting two and binding a field are each front end's own glue",
        a_field_shows_its_attribute_and_typing_in_it_lands_in_the_outer_document => "the test host is one view over an editor of its own: mounting two and binding a field are each front end's own glue",
        undo_and_redo_in_a_field_run_on_the_outer_document => "the test host is one view over an editor of its own: mounting two and binding a field are each front end's own glue",
        an_undo_in_the_outer_view_takes_the_text_out_of_the_field => "the test host is one view over an editor of its own: mounting two and binding a field are each front end's own glue",
    ],
}
