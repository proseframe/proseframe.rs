use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "gpui")]
use gpui::ScrollEvent;
use gpui::{
    AppContext, Context, Entity, EntityInputHandler, Focusable, IntoElement, Modifiers,
    MouseButton, ParentElement, Pixels, Point, Render, ScrollDelta, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
#[cfg(not(feature = "gpui"))]
#[allow(deprecated)]
type ScrollEvent = gpui::ScrollWheelEvent;
use proseframe::adapter::front_end::FrontEnd;
use proseframe::adapter::front_end::ViewFrontEnd;
use proseframe::document::Feature;
use proseframe::engine::{Command, Editor, Outcome};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::Shaper;
use proseframe::gpui::convert::hsla;
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::Document;
use proseframe::view::Rect;
use proseframe::view::clock::ManualClock;
use proseframe::view::theme::Theme;
use proseframe::view::typography::Typography;

use crate::focus::focus;
use crate::front_end_kit::{self, Driver, FieldLink, Same, Second};
use proseframe::extension::ViewGeometry;

struct Root {
    views: Vec<Entity<EditorView>>,
    size: (f32, f32),
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (width, height) = (px(self.size.0), px(self.size.1));
        let views = self.views.iter().cloned();
        div()
            .size_full()
            .flex()
            .flex_row()
            .children(views.map(|view| div().flex_none().w(width).h(height).child(view)))
    }
}

struct Mounted {
    doc: proseframe::Document<Same>,
    view: Entity<EditorView>,
    events: Rc<RefCell<Vec<EditorEvent>>>,
    told: (usize, usize, usize),
}

struct Opened {
    cx: VisualTestContext,
    root: Entity<Root>,
    clock: ManualClock,
    views: Vec<Mounted>,
    current: usize,
}

impl Opened {
    fn mounted(&mut self) -> &mut Mounted {
        &mut self.views[self.current]
    }

    fn view(&self) -> Entity<EditorView> {
        self.views[self.current].view.clone()
    }

    fn doc(&self) -> &proseframe::Document<Same> {
        &self.views[self.current].doc
    }

    fn mount(&mut self, doc: proseframe::Document<Same>) -> Entity<EditorView> {
        let (mounted, clock, root) = (doc.clone(), self.clock.clone(), self.root.clone());
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        let view = self.cx.update(|_, cx| {
            let view = cx.new(|cx| {
                let mut view = EditorView::new(mounted, cx);
                view.style_mut()
                    .set_typography(Typography::with_family("Mono", None));
                view.style_mut().set_clock(clock);
                view
            });
            cx.subscribe(&view, move |_, event: &EditorEvent, _| {
                seen.borrow_mut().push(event.clone());
            })
            .detach();
            root.update(cx, |root, cx| {
                root.views.push(view.clone());
                cx.notify();
            });
            view
        });
        self.views.push(Mounted {
            doc,
            view: view.clone(),
            events,
            told: (0, 0, 0),
        });
        view
    }
}

struct GpuiDriver<'a> {
    app: &'a mut TestAppContext,
    opened: Option<Opened>,
}

impl GpuiDriver<'_> {
    fn opened(&mut self) -> &mut Opened {
        self.opened.as_mut().expect("the case opened a view")
    }

    fn update<R>(
        &mut self,
        f: impl FnOnce(&mut EditorView, &mut Window, &mut Context<EditorView>) -> R,
    ) -> R {
        let opened = self.opened();
        let view = opened.view();
        let out = opened.cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let out = f(view, window, cx);
                cx.notify();
                out
            })
        });
        opened.cx.run_until_parked();
        out
    }

    fn window_point(&mut self, at: (f32, f32)) -> Point<Pixels> {
        let opened = self.opened();
        let view = opened.view();
        let origin = opened
            .cx
            .update(|_, cx| view.read(cx).document_origin())
            .expect("the view has been drawn");
        origin + point(px(at.0), px(at.1))
    }

    fn count(&mut self, failed: bool) -> usize {
        let opened = self.opened().mounted();
        let events = opened.events.borrow();
        let total = events
            .iter()
            .filter(|e| match e {
                EditorEvent::Changed => !failed,
                EditorEvent::Failed(_) => failed,
                _ => false,
            })
            .count();
        let told = if failed {
            &mut opened.told.1
        } else {
            &mut opened.told.0
        };
        total - std::mem::replace(told, total)
    }
}

fn rgba(color: gpui::Hsla) -> u32 {
    let c = gpui::Rgba::from(color);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let byte = |v: f32| u32::from((v.clamp(0.0, 1.0) * 255.0).round() as u8);
    (byte(c.r) << 24) | (byte(c.g) << 16) | (byte(c.b) << 8) | byte(c.a)
}

impl Driver for GpuiDriver<'_> {
    fn open(&mut self, document: Document, size: (f32, f32)) {
        let clock = ManualClock::new(0);
        let doc = front_end_kit::handle(document, &clock);
        let (root, cx) = self.app.add_window_view(move |_, _| Root {
            views: Vec::new(),
            size,
        });
        let mut opened = Opened {
            cx: cx.clone(),
            root,
            clock,
            views: Vec::new(),
            current: 0,
        };
        let view = opened.mount(doc);
        opened.cx.update(|window, cx| {
            window.activate_window();
            focus(&view.focus_handle(cx), window, cx);
        });
        opened.cx.run_until_parked();
        self.opened = Some(opened);
    }

    fn open_second(&mut self, second: Second) {
        let opened = self.opened();
        let (doc, attr) = front_end_kit::second(second, &opened.clock);
        let (outer, outer_doc) = (opened.view(), opened.doc().clone());
        let view = opened.mount(doc.clone());
        if let Some(attr) = attr {
            let link = Rc::new(FieldLink::new(&outer_doc, &doc, attr));
            let inward = link.clone();
            opened.cx.update(|_, cx| {
                cx.subscribe(&view, move |_, event: &EditorEvent, _| match event {
                    EditorEvent::Changed => link.sync(&[]),
                    EditorEvent::ForwardUndo => link.sync(&[Command::Undo]),
                    EditorEvent::ForwardRedo => link.sync(&[Command::Redo]),
                    _ => {}
                })
                .detach();
                cx.subscribe(&outer, move |_, event: &EditorEvent, _| {
                    if matches!(event, EditorEvent::Changed) {
                        inward.sync(&[]);
                    }
                })
                .detach();
            });
        }
        opened.cx.run_until_parked();
    }

    fn turn_to(&mut self, view: usize) {
        self.opened().current = view;
    }

    fn resize(&mut self, size: (f32, f32)) {
        let opened = self.opened();
        let root = opened.root.clone();
        opened.cx.update(|_, cx| {
            root.update(cx, |root, cx| {
                root.size = size;
                cx.notify();
            });
        });
        opened.cx.run_until_parked();
    }

    fn measure(&mut self, width: f32) -> f32 {
        let opened = self.opened();
        let view = opened.view();
        opened
            .cx
            .update(|window, cx| view.update(cx, |view, _| view.measure(width, window).height))
    }

    fn height_changes(&mut self) -> Vec<f32> {
        let opened = self.opened().mounted();
        let heights: Vec<f32> = opened
            .events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                EditorEvent::HeightChanged(h) => Some(f32::from(*h)),
                _ => None,
            })
            .collect();
        let new = heights[opened.told.2..].to_vec();
        opened.told.2 = heights.len();
        new
    }

    fn add_feature(&mut self, feature: Feature) {
        self.opened().doc().add_feature(feature).unwrap();
        self.opened().cx.run_until_parked();
    }

    fn frame(&mut self) {
        let cx = &mut self.opened().cx;
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    fn key(&mut self, keystroke: &str) {
        let cx = &mut self.opened().cx;
        cx.simulate_keystrokes(keystroke);
        cx.run_until_parked();
    }

    fn type_text(&mut self, text: &str) {
        let cx = &mut self.opened().cx;
        cx.simulate_input(text);
        cx.run_until_parked();
    }

    fn click(&mut self, at: (f32, f32), count: usize, shift: bool) {
        let position = self.window_point(at);
        let mut modifiers = Modifiers::none();
        modifiers.shift = shift;
        let cx = &mut self.opened().cx;
        for click_count in 1..=count {
            cx.simulate_event(gpui::MouseDownEvent {
                position,
                modifiers,
                button: MouseButton::Left,
                click_count,
                first_mouse: false,
            });
            cx.simulate_event(gpui::MouseUpEvent {
                position,
                modifiers,
                button: MouseButton::Left,
                click_count,
            });
        }
        cx.run_until_parked();
    }

    fn hover(&mut self, at: (f32, f32)) {
        let at = self.window_point(at);
        let cx = &mut self.opened().cx;
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        self.frame();
    }

    fn wheel(&mut self, at: (f32, f32), dy: f32) {
        let position = self.window_point(at);
        let cx = &mut self.opened().cx;
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-dy))),
            modifiers: Modifiers::none(),
            ..Default::default()
        });
        cx.run_until_parked();
    }

    fn press(&mut self, at: (f32, f32)) {
        let at = self.window_point(at);
        let cx = &mut self.opened().cx;
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }

    fn move_held(&mut self, at: (f32, f32)) {
        let at = self.window_point(at);
        let cx = &mut self.opened().cx;
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }

    fn release(&mut self, at: (f32, f32)) {
        let at = self.window_point(at);
        let cx = &mut self.opened().cx;
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }

    fn preedit(&mut self, text: &str) {
        self.update(|view, window, cx| {
            view.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    fn commit(&mut self, text: &str) {
        self.update(|view, window, cx| view.replace_text_in_range(None, text, window, cx));
    }

    fn commit_over_selection(&mut self, text: &str) {
        self.update(|view, window, cx| {
            let told = view
                .selected_text_range(false, window, cx)
                .map(|told| told.range);
            view.replace_text_in_range(told, text, window, cx);
        });
    }

    fn delete_surrounding(&mut self, _before: usize, _after: usize) {
        unreachable!("GPUI's input handler has no deletion around the caret")
    }

    fn candidate_rect(&mut self) -> Option<Rect> {
        let opened = self.opened();
        let view = opened.view();
        let (rect, origin) = opened.cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let bounds = view.bounds().expect("drawn");
                let told = match view.marked_text_range(window, cx) {
                    Some(marked) => marked,
                    None => view.selected_text_range(false, window, cx)?.range,
                };
                let rect = view.bounds_for_range(told, bounds, window, cx)?;
                Some((rect, view.document_origin().expect("drawn")))
            })
        })?;
        Some(Rect::new(
            f32::from(rect.origin.x - origin.x),
            f32::from(rect.origin.y - origin.y),
            f32::from(rect.size.width),
            f32::from(rect.size.height),
        ))
    }

    fn changes(&mut self) -> usize {
        self.frame();
        self.count(false)
    }

    fn failures(&mut self) -> usize {
        self.count(true)
    }

    fn execute(&mut self, command: Command) -> Outcome {
        self.update(|view, _, _| view.execute(command).unwrap())
    }

    fn merge(&mut self, peer: &mut Document) {
        self.editor(&mut |editor| {
            editor.merge(peer).unwrap();
        });
    }

    fn editor(&mut self, f: &mut dyn FnMut(&mut Editor)) {
        self.opened().doc().with_editor(f).unwrap();
        self.opened().cx.run_until_parked();
    }

    fn layout(&mut self, f: &mut dyn FnMut(&mut DocumentLayout, &Document, &dyn Shaper)) {
        let opened = self.opened();
        let view = opened.view();
        let doc = opened.doc().clone();
        opened.cx.update(|window, cx| {
            view.update(cx, |view, _| {
                let typography = view.layout().typography().clone();
                let shaper = GpuiShaper {
                    window,
                    typography: typography.clone(),
                };
                let mut layout =
                    std::mem::replace(view.layout_mut(), DocumentLayout::new(typography));
                doc.read(|read| f(&mut layout, &read, &shaper)).unwrap();
                *view.layout_mut() = layout;
            });
        });
    }

    fn core(&mut self, f: &mut dyn FnMut(&mut FrontEnd)) {
        self.update(|view, _, _| f(view.front_end_mut()));
    }

    fn advance_clock(&mut self, ms: u64) {
        self.opened().clock.advance(ms);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.update(|view, _, _| view.style_mut().set_theme_override(Some(theme)));
    }

    #[cfg(feature = "reflow")]
    fn animate(&mut self, reduced_motion: bool) {
        self.update(|view, _, _| {
            view.style_mut().set_reduced_motion(Some(reduced_motion));
            view.style_mut().set_reflow(true);
        });
    }

    #[cfg(feature = "reflow")]
    fn animate_next_edit(&mut self) {
        let opened = self.opened();
        let view = opened.view();
        opened
            .cx
            .update(|_, cx| view.update(cx, |view, _| view.animate_next_edit()));
    }

    fn inks(&mut self, block: usize) -> Vec<(String, u32)> {
        self.frame();
        let opened = self.opened();
        let view = opened.view();
        let pieces = opened.cx.update(|window, cx| {
            let view = view.read(cx);
            let theme = view.style().effective_theme(window.appearance());
            let shaper = GpuiShaper {
                window,
                typography: view.layout().typography().clone(),
            };
            let layout = view.layout().block_layout(block).expect("laid out");
            let mut at = 0;
            layout
                .runs
                .iter()
                .map(|run| {
                    let text = layout.text[at..at + run.len].to_owned();
                    at += run.len;
                    let shaped = shaper.styled_text_run(
                        run,
                        layout.style.bold,
                        layout.style.mono,
                        hsla(theme.text),
                        theme.marks(),
                    );
                    (text, rgba(shaped.color))
                })
                .collect::<Vec<_>>()
        });
        front_end_kit::join_inks(pieces)
    }
}

fn run(cx: &mut TestAppContext, case: front_end_kit::Case) {
    case(&mut GpuiDriver {
        app: cx,
        opened: None,
    });
}

front_end_kit::cases! {
    test: #[gpui::test],
    params: (cx: &mut TestAppContext),
    run: |case| run(cx, case),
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
        an_input_method_s_text_for_the_selection_it_was_told_lands_after_the_run,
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
        a_deletion_around_the_caret_counts_the_stored_run => "GPUI's input handler has no deletion around the caret: AppKit replaces a range instead",
        a_correction_around_the_caret_is_one_undo_step => "GPUI's input handler has no deletion around the caret: AppKit replaces a range instead",
    ],
}
