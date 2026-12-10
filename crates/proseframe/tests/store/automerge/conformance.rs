use proseframe::adapter::store::Store;
use proseframe::store::automerge::AutomergeStore;

fn run(case: proseframe::store::testing::ConformanceCase) {
    let mut store = AutomergeStore::new();
    let store: &mut dyn Store = &mut store;
    case(store);
}

macro_rules! cases {
    (
        passing: [$($name:ident),* $(,)?]
        diverging: [$($odd:ident => $why:literal),* $(,)?]
    ) => {
        $(
            #[test]
            fn $name() {
                run(proseframe::store::testing::$name);
            }
        )*

        $(
            #[test]
            #[ignore = $why]
            fn $odd() {
                run(proseframe::store::testing::$odd);
            }
        )*

        #[test]
        fn every_listed_case_has_a_test() {
            let mut here: Vec<&str> =
                vec![$(stringify!($name),)* $(stringify!($odd),)*];
            here.sort_unstable();
            let mut listed: Vec<&str> =
                proseframe::store::testing::all().iter().map(|(n, _)| *n).collect();
            listed.sort_unstable();
            assert_eq!(here, listed);
        }
    };
}

fn sweep_seeds() -> std::ops::Range<u64> {
    let var = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(default)
    };
    let from = var("PROSEFRAME_SWEEP_FROM", 1000);
    from..from.saturating_add(var("PROSEFRAME_SWEEP", 200))
}

#[test]
#[ignore = "a long sweep; the shared case runs a short one"]
fn random_scripts_sweep() {
    let mut store = AutomergeStore::new();
    proseframe::store::testing::random_scripts(&mut store, sweep_seeds(), 400);
}

cases! {
    passing: [
        an_empty_store_has_a_root_and_nothing_else,
        the_layout_is_built_through_the_trait,
        the_root_marker_is_position_zero,
        text_is_one_element_per_code_point,
        ids_are_stable_across_edits,
        delete_takes_markers_with_it,
        spans_group_by_marks_and_break_at_markers,
        insert_block_creates_objects_by_key,
        a_mark_covers_its_range,
        a_mark_over_a_marker_alone_is_on_that_marker,
        a_mark_across_a_marker_is_on_the_text_and_the_marker,
        a_cleared_sub_range_across_a_marker_is_absent_from_it,
        deleting_text_beside_a_marker_keeps_the_markers_marks,
        a_peers_mark_on_a_marker_survives_a_delete_beside_it,
        expand_none_keeps_boundary_inserts_outside,
        expand_before_joins_inserts_at_the_start,
        expand_after_joins_inserts_at_the_end,
        expand_both_joins_inserts_at_either_end,
        clearing_is_a_none_mark_in_patches_and_absent_in_reads,
        text_at_a_cleared_edge_joins_the_clearing,
        typing_at_a_seam_between_two_calls_with_the_same_value,
        typing_where_a_later_value_or_clearing_meets_an_earlier_run,
        typing_where_a_name_changed_expansion_between_calls,
        typing_where_deleted_elements_lie_between_the_neighbors,
        a_splice_patch_carries_the_marks_the_text_got,
        maps_hold_scalars_and_objects,
        a_replaced_object_has_no_path,
        a_deleted_marker_and_what_hangs_from_it_have_no_path,
        put_tree_creates_the_whole_tree,
        lists_keep_identity_across_neighbor_edits,
        every_scalar_round_trips,
        a_new_marker_takes_marks_as_inserted_text_does,
        a_text_sequence_goes_only_at_a_key_of_the_root,
        objects_nest_no_deeper_than_a_document_may,
        extreme_positions_and_lengths_are_refused,
        wrong_objects_are_refused,
        a_field_text_is_read_and_spliced_by_identity,
        a_field_text_leaves_the_sequence_alone,
        a_field_text_refuses_what_is_not_its_own,
        a_tree_carries_its_field_texts,
        a_field_texts_patches_land_on_the_field,
        abandon_takes_field_texts_back,
        concurrent_field_splices_both_survive_a_merge,
        a_deleted_elements_cursor_keeps_its_place_among_a_peers_insertions,
        a_merged_field_edit_is_patched_on_the_field,
        cursors_name_elements_and_survive_edits,
        text_typed_at_a_deleted_place_sits_on_one_side_of_it,
        cursors_that_name_no_element_are_refused,
        a_deleted_tail_reads_as_the_length_at_a_version,
        reads_at_the_current_version_match_the_present,
        reads_at_an_earlier_version_see_the_sequence_as_it_was,
        version_reads_answer_only_with_the_history_capability,
        the_version_moves_only_with_a_commit_that_did_something,
        a_put_of_the_value_already_there_is_no_change,
        abandon_rolls_back_everything_since_the_last_commit,
        abandon_reports_what_it_put_back_under_new_ids,
        patches_are_collected_only_between_begin_log_and_take,
        abandon_drops_the_log_and_stops_logging,
        capabilities_tell_the_truth,
        a_fork_has_the_same_content_and_its_own_actor,
        a_cursor_on_a_deleted_element_resolves_to_its_neighbor,
        a_merge_commits_the_open_transaction_first,
        a_copy_and_its_original_part_versions_once_both_commit,
        a_merge_of_another_document_is_refused,
        a_packet_is_taken_whole_or_not_at_all,
        writes_into_a_marker_a_merge_deleted_go_through,
        a_clone_is_an_independent_copy_between_transactions,
        patches_arrive_in_running_coordinates,
        patches_route_by_object_and_path,
        random_merges_patch_and_read_as_a_fresh_copy,
        random_scripts_read_as_on_the_memory_store,
    ]
    diverging: []
}

#[test]
fn automerge_gives_the_pinned_answers() {
    let failed = crate::pinned::failures(crate::pinned::CASES, &|| Box::new(AutomergeStore::new()));
    assert!(failed.is_empty(), "{failed:?}");
}

mod pinned {
    use proseframe::adapter::store::{Side, Store};
    use proseframe::store::automerge::AutomergeStore;
    use proseframe::store::testing::{layout, text};

    #[test]
    fn a_before_cursor_on_the_deleted_tail_walks_back_to_a_survivor() {
        let mut store = AutomergeStore::new();
        let store: &mut dyn Store = &mut store;
        layout(store);
        store.insert_text(1, "abcd").unwrap();
        store.commit();
        let d = store.cursor_at(4, Side::Before).unwrap();
        store.delete(2, 3).unwrap();
        assert_eq!(text(store), "\u{fffc}a");
        assert_eq!(store.position(&d), Ok(1), "back through c and b to a");
        store.insert_text(2, "XY").unwrap();
        assert_eq!(
            store.position(&d),
            Ok(1),
            "text typed later in between does not count"
        );
    }
}
