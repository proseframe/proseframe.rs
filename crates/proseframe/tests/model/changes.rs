use crate::model::common;

use common::{doc_with, meta, r};
use proseframe::model::testing;
use proseframe::model::{Block, BlockType, Change, Document, Mark, Touched, builtin};

fn three_paragraphs() -> Document {
    let mut d = doc_with("one");
    d.split_block(4, BlockType::Paragraph).unwrap();
    d.insert(5, "two").unwrap();
    d.split_block(8, BlockType::Paragraph).unwrap();
    d.insert(9, "three").unwrap();
    d.take_changes();
    d.close_history();
    d
}

fn one(d: &mut Document) -> Change {
    let changes = d.take_changes();
    assert_eq!(
        changes.len(),
        1,
        "expected exactly one change, got {changes:?}"
    );
    changes.into_iter().next().unwrap()
}

#[test]
fn insert_touches_only_its_block() {
    let mut d = three_paragraphs();
    assert!(!d.has_changes());
    d.insert(6, "X").unwrap();
    assert_eq!(
        one(&mut d),
        Change {
            blocks: r(1, 2),
            structure_changed: false,
            annotations: Touched::none(),
            objects: Touched::none(),
            block_count: 3,
        }
    );
    d.insert(7, "Y").unwrap();
    d.insert(8, "Z").unwrap();
    let changes = d.take_changes();
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .all(|c| c.blocks == r(1, 2) && !c.structure_changed)
    );
}

#[test]
fn delete_inside_one_block_is_not_structural() {
    let mut d = three_paragraphs();
    d.delete(9..11).unwrap();
    assert_eq!(
        one(&mut d),
        Change {
            blocks: r(2, 3),
            structure_changed: false,
            annotations: Touched::none(),
            objects: Touched::none(),
            block_count: 3,
        }
    );
}

#[test]
fn delete_across_block_boundaries_is_structural_and_covers_the_survivor() {
    let mut d = three_paragraphs();
    d.delete(6..10).unwrap();
    assert_eq!(d.block_count(), 2);
    assert_eq!(
        one(&mut d),
        Change {
            blocks: r(1, 2),
            structure_changed: true,
            annotations: Touched::none(),
            objects: Touched::none(),
            block_count: 2,
        }
    );
}

#[test]
fn split_and_join_report_both_blocks() {
    let mut d = three_paragraphs();
    d.split_block(6, BlockType::Heading { level: 2 }).unwrap();
    let c = one(&mut d);
    assert_eq!(c.blocks, r(1, 3));
    assert!(c.structure_changed);
    assert_eq!(
        d.block(2).unwrap().block,
        Block::from(&BlockType::Heading { level: 2 })
    );

    d.join_block(6).unwrap();
    let c = one(&mut d);
    assert_eq!(c.blocks, r(1, 2));
    assert!(c.structure_changed);

    d.set_block_type(2, BlockType::bullet(1)).unwrap();
    let c = one(&mut d);
    assert_eq!(c.blocks, r(2, 3));
    assert!(!c.structure_changed);
}

#[test]
fn annotations_and_formatting_flag_their_blocks() {
    let mut d = three_paragraphs();
    let id = d.annotate(6..10, &meta("label", "me")).unwrap();
    assert_eq!(
        one(&mut d),
        Change {
            blocks: r(1, 3),
            structure_changed: false,
            annotations: Touched::Named(vec![id.clone()]),
            objects: Touched::Named(vec![id.stored_name()]),
            block_count: 3,
        }
    );
    d.insert(7, "y").unwrap();
    d.delete(8..9).unwrap();
    for typed in d.take_changes() {
        assert_eq!(
            typed,
            Change {
                blocks: r(1, 2),
                structure_changed: false,
                annotations: Touched::Named(vec![id.clone()]),
                objects: Touched::none(),
                block_count: 3,
            }
        );
    }
    d.set_mark(1..3, &Mark::flag(builtin::BOLD), true).unwrap();
    assert_eq!(
        one(&mut d),
        Change {
            blocks: r(0, 1),
            structure_changed: false,
            annotations: Touched::none(),
            objects: Touched::none(),
            block_count: 3,
        }
    );
    d.remove_annotation(&id).unwrap();
    let c = one(&mut d);
    assert_eq!(c.blocks, r(1, 3));
    assert_eq!(c.annotations, Touched::Named(vec![id.clone()]));

    let id = d.annotate(1..2, &meta("label", "me")).unwrap();
    d.take_changes();
    d.set_annotation_payload(&id, "note", "hm").unwrap();
    let c = one(&mut d);
    assert!(c.blocks.is_empty());
    assert_eq!(c.objects, Touched::Named(vec![id.stored_name()]));
    assert!(c.annotations.is_empty());
    assert!(!c.structure_changed);
}

#[test]
fn merge_reports_the_remote_edits() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = three_paragraphs();
    let mut b = a.fork().unwrap();
    b.insert(10, "X").unwrap();
    b.split_block(2, BlockType::Paragraph).unwrap();
    a.merge(&mut b).unwrap();
    let c = one(&mut a);
    assert_eq!(
        c.blocks,
        r(0, 4),
        "from the split at the front to the insert at the back"
    );
    assert!(c.structure_changed);
    assert!(c.objects.is_empty());

    a.merge(&mut b).unwrap();
    assert!(!a.has_changes());
}

#[test]
fn a_merged_record_names_a_block_edited_before_a_block_was_added_above_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    for split_first in [false, true] {
        let mut a = three_paragraphs();
        let mut b = a.fork().unwrap();
        if split_first {
            b.split_block(1, BlockType::Paragraph).unwrap();
            b.delete(r(11, 12)).unwrap();
        } else {
            b.delete(r(10, 11)).unwrap();
            b.split_block(1, BlockType::Paragraph).unwrap();
        }
        a.merge(&mut b).unwrap();
        assert_eq!(a.block_text(3).as_deref(), Some("tree"));
        let c = one(&mut a);
        assert!(c.structure_changed);
        assert!(
            c.blocks.start == 0 && c.blocks.end >= 4,
            "split first {split_first}: {c:?}"
        );
    }
}

#[test]
fn records_stay_readable_from_a_mark_after_they_are_taken() {
    let mut d = three_paragraphs();
    let mark = d.change_mark();
    assert_eq!(d.changes_since(mark), Some(&[][..]));
    d.split_block(6, BlockType::Paragraph).unwrap();
    d.insert(2, "Q").unwrap();
    let taken = d.take_changes();
    assert!(!d.has_changes());
    assert_eq!(d.changes_since(mark), Some(taken.as_slice()));
    assert_eq!(
        taken.iter().map(|c| c.block_count).collect::<Vec<_>>(),
        vec![4, 4]
    );
    assert_eq!(d.changes_since(d.change_mark()), Some(&[][..]));
}

#[test]
fn a_stamp_is_equal_only_for_the_same_document_with_no_change_between() {
    let mut d = three_paragraphs();
    let first = d.stamp();
    let _ = (d.block_text(1), d.blocks().count(), d.marks_at(2));
    d.take_changes();
    assert_eq!(d.stamp(), first);

    d.insert(2, "Q").unwrap();
    let typed = d.stamp();
    assert_ne!(typed, first);
    d.set_meta("title", "Rent").unwrap();
    let beside = d.stamp();
    assert_ne!(beside, typed);
    assert!(d.undo().unwrap());
    assert!(![first, typed, beside].contains(&d.stamp()));

    assert_ne!(d.scratch_copy().stamp(), d.stamp());
    assert_ne!(three_paragraphs().stamp(), three_paragraphs().stamp());
}

#[test]
fn a_mark_reads_nothing_from_another_document() {
    let d = three_paragraphs();
    let other = three_paragraphs();
    assert_eq!(other.changes_since(d.change_mark()), None);
}

#[test]
fn a_mark_further_behind_than_the_kept_records_reads_nothing() {
    let mut d = three_paragraphs();
    let mark = d.change_mark();
    for _ in 0..3000 {
        d.insert(2, "Q").unwrap();
    }
    assert_eq!(
        d.changes_since(mark).map(<[Change]>::len),
        Some(3000),
        "none taken yet"
    );
    d.take_changes();
    for _ in 0..1100 {
        d.insert(2, "Q").unwrap();
        d.take_changes();
    }
    assert_eq!(d.changes_since(mark), None);
    let recent = d.change_mark();
    d.insert(2, "Q").unwrap();
    d.take_changes();
    assert_eq!(d.changes_since(recent).map(<[Change]>::len), Some(1));
}

#[test]
fn undo_and_redo_report_what_they_touch() {
    let mut d = three_paragraphs();
    d.delete(6..10).unwrap();
    d.take_changes();
    assert!(d.undo().unwrap());
    let c = one(&mut d);
    assert_eq!(c.blocks, r(1, 3));
    assert!(c.structure_changed);
    assert!(d.redo().unwrap());
    let c = one(&mut d);
    assert_eq!(c.blocks, r(1, 2));
    assert!(c.structure_changed);

    d.insert(2, "Q").unwrap();
    d.take_changes();
    assert!(d.undo().unwrap());
    assert_eq!(
        one(&mut d),
        Change {
            blocks: r(0, 1),
            structure_changed: false,
            annotations: Touched::none(),
            objects: Touched::none(),
            block_count: 2,
        }
    );
}

#[test]
fn an_undo_restoring_marked_text_reports_one_change() {
    let mut d = three_paragraphs();
    d.set_mark(5..8, &Mark::flag(builtin::BOLD), true).unwrap();
    d.close_history();
    d.delete(4..10).unwrap();
    d.take_changes();
    assert!(d.undo().unwrap());
    let c = one(&mut d);
    assert_eq!(c.blocks, r(0, 3));
    assert!(c.structure_changed);
    assert!(d.marks_at(6).contains(&Mark::flag(builtin::BOLD)));
}
