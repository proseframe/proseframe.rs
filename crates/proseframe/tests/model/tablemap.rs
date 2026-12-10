//! The table map, ported from prosemirror-tables' `test/tablemap.test.ts`
//! and `test/fixtable.test.ts` (MIT, Copyright (C) 2015-2016 by Marijn
//! Haverbeke and others).
use crate::model::cpu_time::cpu_timed;
use crate::model::isolated;

use proseframe::model::tablemap::{
    Axis, CellRect, CellRef, Problem, StoredCell, TableInput, TableMap,
};

fn c(colspan: usize, rowspan: usize) -> (usize, usize) {
    (colspan, rowspan)
}

fn c11() -> (usize, usize) {
    c(1, 1)
}

fn table(rows: &[&[(usize, usize)]]) -> TableInput {
    table_with(rows, &[])
}

fn table_with(rows: &[&[(usize, usize)]], headers: &[usize]) -> TableInput {
    let height = rows.len();
    let width = find_width(rows);
    let row_ids: Vec<String> = (0..height).map(|i| format!("r{i}")).collect();
    let col_ids: Vec<String> = (0..width).map(|i| format!("c{i}")).collect();
    let mut taken = vec![false; width * height];
    let mut cells: Vec<StoredCell> = Vec::new();
    let mut pos = 0usize;
    for (row, spec) in rows.iter().enumerate() {
        for &(colspan, rowspan) in spec.iter() {
            while pos < taken.len() && taken[pos] {
                pos += 1;
            }
            if pos >= taken.len() {
                break;
            }
            let (r, cc) = (pos / width, pos % width);
            for h in 0..rowspan {
                if r + h >= height {
                    break;
                }
                for w in 0..colspan {
                    if cc + w >= width {
                        break;
                    }
                    taken[(r + h) * width + cc + w] = true;
                }
            }
            let mut cell =
                StoredCell::new(row_ids[r].clone(), col_ids[cc].clone()).spanning(rowspan, colspan);
            if headers.contains(&cells.len()) {
                cell = cell.header();
            }
            cells.push(cell);
            pos += colspan;
        }
        pos = pos.max((row + 1) * width);
    }
    TableInput {
        rows: row_ids,
        cols: col_ids,
        cells,
        ..TableInput::default()
    }
}

fn find_width(rows: &[&[(usize, usize)]]) -> usize {
    let mut width = 0;
    let mut has_rowspan = false;
    for (row, spec) in rows.iter().enumerate() {
        let mut row_width = 0;
        if has_rowspan {
            for (prev, above) in rows.iter().enumerate().take(row) {
                for &(colspan, rowspan) in above.iter() {
                    if prev + rowspan > row {
                        row_width += colspan;
                    }
                }
            }
        }
        for &(colspan, rowspan) in spec.iter() {
            row_width += colspan;
            if rowspan > 1 {
                has_rowspan = true;
            }
        }
        width = width.max(row_width);
    }
    width
}

fn grid(map: &TableMap) -> String {
    let mut out = Vec::new();
    for row in 0..map.height() {
        for col in 0..map.width() {
            out.push(map.slot(row, col).expect("in the grid").to_string());
        }
    }
    out.join(", ")
}

fn cell(name: &str) -> CellRef {
    let (row, col) = name.split_once('/').expect("row/col");
    CellRef::new(row, col)
}

fn names(cells: Vec<CellRef>) -> String {
    cells
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
fn finds_the_right_shape_for_a_simple_table() {
    let map = TableMap::build(&table(&[
        &[c11(), c11(), c11()],
        &[c11(), c11(), c11()],
        &[c11(), c11(), c11()],
        &[c11(), c11(), c11()],
    ]));
    assert_eq!(map.width(), 3);
    assert_eq!(map.height(), 4);
    assert_eq!(
        grid(&map),
        "r0/c0, r0/c1, r0/c2, r1/c0, r1/c1, r1/c2, \
         r2/c0, r2/c1, r2/c2, r3/c0, r3/c1, r3/c2"
    );
    assert!(map.problems().is_empty());
}

#[test]
fn finds_the_right_shape_for_colspans() {
    let map = TableMap::build(&table(&[
        &[c11(), c(2, 1)],
        &[c(2, 1), c11()],
        &[c11(), c11(), c11()],
    ]));
    assert_eq!(
        grid(&map),
        "r0/c0, r0/c1, r0/c1, r1/c0, r1/c0, r1/c2, r2/c0, r2/c1, r2/c2"
    );
    assert!(map.problems().is_empty());
}

#[test]
fn finds_the_right_shape_for_rowspans() {
    let map = TableMap::build(&table(&[&[c(1, 2), c11(), c(1, 2)], &[c11()]]));
    assert_eq!(grid(&map), "r0/c0, r0/c1, r0/c2, r0/c0, r1/c1, r0/c2");
    assert!(map.problems().is_empty());
}

#[test]
fn finds_the_right_shape_for_deep_rowspans() {
    let map = TableMap::build(&table(&[&[c(1, 4), c(2, 1)], &[c(1, 2), c(1, 2)], &[]]));
    assert_eq!(
        grid(&map),
        "r0/c0, r0/c1, r0/c1, r0/c0, r1/c1, r1/c2, r0/c0, r1/c1, r1/c2"
    );
    assert_eq!(
        map.problems(),
        [Problem::SpanClamped {
            cell: cell("r0/c0"),
            stored: (4, 1),
            effective: (3, 1),
        }]
    );
}

#[test]
fn finds_the_right_shape_for_larger_rectangles() {
    let map = TableMap::build(&table(&[&[c11(), c(4, 4)], &[c11()], &[c11()], &[c11()]]));
    assert_eq!(map.width(), 5);
    assert_eq!(map.height(), 4);
    assert_eq!(
        grid(&map),
        "r0/c0, r0/c1, r0/c1, r0/c1, r0/c1, \
         r1/c0, r0/c1, r0/c1, r0/c1, r0/c1, \
         r2/c0, r0/c1, r0/c1, r0/c1, r0/c1, \
         r3/c0, r0/c1, r0/c1, r0/c1, r0/c1"
    );
}

fn shared() -> TableMap {
    TableMap::build(&table(&[&[c(2, 3), c11(), c(1, 2)], &[c11()], &[c(2, 1)]]))
}

#[test]
fn can_accurately_find_cell_sizes() {
    let map = shared();
    assert_eq!(map.width(), 4);
    assert_eq!(map.height(), 3);
    assert_eq!(
        map.find_cell(&cell("r0/c0")),
        Some(CellRect::new(0, 0, 2, 3))
    );
    assert_eq!(
        map.find_cell(&cell("r0/c2")),
        Some(CellRect::new(2, 0, 3, 1))
    );
    assert_eq!(
        map.find_cell(&cell("r0/c3")),
        Some(CellRect::new(3, 0, 4, 2))
    );
    assert_eq!(
        map.find_cell(&cell("r1/c2")),
        Some(CellRect::new(2, 1, 3, 2))
    );
    assert_eq!(
        map.find_cell(&cell("r2/c2")),
        Some(CellRect::new(2, 2, 4, 3))
    );
}

#[test]
fn can_find_the_rectangle_between_two_cells() {
    let map = shared();
    let between = |a: &str, b: &str| {
        names(
            map.cells_in_rect(
                map.rect_between(&cell(a), &cell(b))
                    .expect("both in the grid"),
            ),
        )
    };
    assert_eq!(between("r0/c0", "r0/c2"), "r0/c0, r0/c2, r1/c2, r2/c2");
    assert_eq!(
        between("r0/c0", "r2/c2"),
        "r0/c0, r0/c2, r0/c3, r1/c2, r2/c2"
    );
    assert_eq!(between("r0/c0", "r0/c0"), "r0/c0");
    assert_eq!(between("r0/c2", "r2/c2"), "r0/c2, r0/c3, r1/c2, r2/c2");
    assert_eq!(between("r0/c2", "r0/c3"), "r0/c2, r0/c3, r1/c2");
    assert_eq!(between("r0/c3", "r0/c2"), "r0/c2, r0/c3, r1/c2");
    assert_eq!(between("r1/c2", "r2/c2"), "r1/c2, r2/c2");
    assert_eq!(between("r0/c2", "r1/c2"), "r0/c2, r1/c2");
}

#[test]
fn can_find_adjacent_cells() {
    let map = shared();
    let next = |name: &str, axis: Axis, forward: bool| {
        map.next_cell(&cell(name), axis, forward)
            .map(|c| c.to_string())
    };
    use Axis::{Horizontal as H, Vertical as V};
    assert_eq!(next("r0/c0", H, true).as_deref(), Some("r0/c2"));
    assert_eq!(next("r0/c0", H, false), None);
    assert_eq!(next("r0/c0", V, true), None);
    assert_eq!(next("r0/c0", V, false), None);
    assert_eq!(next("r1/c2", H, true).as_deref(), Some("r0/c3"));
    assert_eq!(next("r1/c2", H, false).as_deref(), Some("r0/c0"));
    assert_eq!(next("r1/c2", V, true).as_deref(), Some("r2/c2"));
    assert_eq!(next("r1/c2", V, false).as_deref(), Some("r0/c2"));
    assert_eq!(next("r2/c2", V, true), None);
    assert_eq!(next("r2/c2", V, false).as_deref(), Some("r1/c2"));
    assert_eq!(next("r2/c2", H, true), None);
    assert_eq!(next("r2/c2", H, false).as_deref(), Some("r0/c0"));
}

#[test]
fn does_not_touch_correct_tables() {
    let map = TableMap::build(&table(&[&[c11(), c11(), c(1, 2)], &[c11(), c11()]]));
    assert!(map.problems().is_empty(), "{:?}", map.problems());
}

#[test]
fn adds_trivially_missing_cells() {
    let map = TableMap::build(&table(&[&[c11(), c11(), c(1, 2)], &[c11()]]));
    assert_eq!(
        map.problems(),
        [Problem::Phantom {
            cell: cell("r1/c1")
        }]
    );
    assert!(map.cell_at(1, 1).expect("in the grid").phantom);
    assert_eq!(grid(&map), "r0/c0, r0/c1, r0/c2, r1/c0, r1/c1, r0/c2");
}

#[test]
fn can_add_to_multiple_rows() {
    let map = TableMap::build(&table(&[&[c11()], &[c11(), c11()], &[c(3, 1)]]));
    assert_eq!(map.width(), 3);
    assert_eq!(
        map.problems(),
        [
            Problem::Phantom {
                cell: cell("r0/c1")
            },
            Problem::Phantom {
                cell: cell("r0/c2")
            },
            Problem::Phantom {
                cell: cell("r1/c2")
            },
        ]
    );
}

#[test]
fn will_fix_overlapping_cells() {
    let map = TableMap::build(&table(&[&[c11(), c(1, 2), c11()], &[c(2, 1)]]));
    assert_eq!(grid(&map), "r0/c0, r0/c1, r0/c2, r1/c0, r0/c1, r1/c2");
    assert_eq!(
        map.problems(),
        [
            Problem::SpanClamped {
                cell: cell("r1/c0"),
                stored: (1, 2),
                effective: (1, 1),
            },
            Problem::Phantom {
                cell: cell("r1/c2")
            },
        ]
    );
}

#[test]
fn will_fix_a_rowspan_that_sticks_out_of_the_table() {
    let map = TableMap::build(&table(&[&[c11(), c11()], &[c(1, 2), c11()]]));
    assert_eq!(grid(&map), "r0/c0, r0/c1, r1/c0, r1/c1");
    assert_eq!(
        map.problems(),
        [Problem::SpanClamped {
            cell: cell("r1/c0"),
            stored: (2, 1),
            effective: (1, 1),
        }]
    );
}

#[test]
fn respects_table_role_when_inserting_a_cell() {
    let map = TableMap::build(&table_with(&[&[c11()], &[c11(), c11()], &[c(3, 1)]], &[0]));
    assert!(map.cell_at(0, 0).expect("in the grid").header);
    assert!(map.cell_at(0, 1).expect("in the grid").header);
    assert!(map.cell_at(0, 2).expect("in the grid").header);
    assert!(map.row_is_header(0));
    assert!(!map.cell_at(1, 2).expect("in the grid").header);
    assert!(!map.row_is_header(1));
}

#[test]
fn a_zero_sized_table_is_reported_not_removed() {
    let map = TableMap::build(&TableInput {
        rows: vec!["r0".into()],
        cols: Vec::new(),
        ..TableInput::default()
    });
    assert_eq!(map.width(), 0);
    assert_eq!(map.problems(), [Problem::ZeroSized]);
}

#[test]
fn order_lists_too_long_to_lay_out_leave_every_cell_an_orphan() {
    isolated::run_ignored_test(module_path!(), "oversized_order_lists_body").unwrap();
}

#[test]
#[ignore = "run by order_lists_too_long_to_lay_out_leave_every_cell_an_orphan, in a child process"]
fn oversized_order_lists_body() {
    use proseframe::model::MAX_GRID_SLOTS;
    let side = 20_000;
    assert!(side * side > MAX_GRID_SLOTS);
    let mut cell = StoredCell::new("r1", "c1");
    cell.blocks = vec![3, 4];
    let map = TableMap::build(&TableInput {
        rows: (0..side).map(|i| format!("r{i}")).collect(),
        cols: (0..side).map(|i| format!("c{i}")).collect(),
        cells: vec![cell],
        ..TableInput::default()
    });
    assert_eq!((map.width(), map.height()), (0, 0));
    assert_eq!(
        map.problems()[0],
        Problem::Oversized {
            rows: side,
            cols: side
        }
    );
    assert!(!map.problems().contains(&Problem::ZeroSized));
    assert_eq!(map.orphans().len(), 1);
    assert_eq!(map.orphans()[0].blocks, [3, 4]);
    assert_eq!(map.cell_at(0, 0), None);

    let cols = 1_000;
    let map = TableMap::build(&TableInput {
        rows: (0..MAX_GRID_SLOTS / cols + 1)
            .map(|i| format!("r{i}"))
            .collect(),
        cols: (0..cols).map(|i| format!("c{i}")).collect(),
        ..TableInput::default()
    });
    assert!(matches!(map.problems(), [Problem::Oversized { .. }]));
}

#[test]
fn a_cell_whose_row_is_gone_is_orphaned_not_lost() {
    let mut input = table(&[&[c11(), c11()], &[c11(), c11()]]);
    input.rows.retain(|r| r != "r1");
    let mut orphan = StoredCell::new("r1", "c0");
    orphan.blocks = vec![7];
    input.cells.push(orphan);
    let map = TableMap::build(&input);
    assert_eq!(map.height(), 1);
    assert_eq!(map.orphans().len(), 2);
    assert!(map.orphans().iter().any(|c| c.blocks == [7]));
    assert!(map.find_cell(&cell("r1/c0")).is_none());
}

#[test]
fn a_duplicate_id_in_an_order_list_counts_once() {
    let mut input = table(&[&[c11(), c11()]]);
    input.cols.push("c0".into());
    let map = TableMap::build(&input);
    assert_eq!(map.width(), 2);
    assert_eq!(
        map.problems(),
        [Problem::DuplicateId {
            row: false,
            id: "c0".into(),
            index: 2,
        }]
    );
}

#[test]
fn the_derivation_is_a_function_of_the_input() {
    let input = table(&[&[c(2, 3), c11(), c(1, 2)], &[c11()], &[c(2, 1)]]);
    assert_eq!(TableMap::build(&input), TableMap::build(&input));
    let mut shuffled = input.clone();
    shuffled.cells.reverse();
    assert_eq!(
        grid(&TableMap::build(&shuffled)),
        grid(&TableMap::build(&input))
    );
}

#[test]
fn a_rectangle_cut_across_a_span_is_not_clean() {
    let map = shared();
    assert!(map.rect_is_clean(CellRect::new(2, 0, 3, 1)));
    assert!(!map.rect_is_clean(CellRect::new(0, 0, 1, 1)));
    assert!(map.rect_is_clean(CellRect::new(0, 0, 4, 3)));
}

#[test]
fn cell_after_walks_reading_order_and_stops_at_the_ends() {
    let map = TableMap::build(&table(&[&[c11(), c11()], &[c11(), c11()]]));
    let after =
        |name: &str, forward: bool| map.cell_after(&cell(name), forward).map(|c| c.to_string());
    assert_eq!(after("r0/c0", true).as_deref(), Some("r0/c1"));
    assert_eq!(after("r0/c1", true).as_deref(), Some("r1/c0"));
    assert_eq!(after("r1/c1", true), None);
    assert_eq!(after("r1/c0", false).as_deref(), Some("r0/c1"));
    assert_eq!(after("r0/c0", false), None);
}

fn stored_table(rows: usize, cols: usize) -> TableInput {
    let row_ids: Vec<String> = (0..rows).map(|r| format!("row{r:06}")).collect();
    let col_ids: Vec<String> = (0..cols).map(|c| format!("col{c:06}")).collect();
    let mut cells = Vec::new();
    for (r, row) in row_ids.iter().enumerate() {
        for (c, col) in col_ids.iter().enumerate() {
            cells.push(StoredCell::new(row.clone(), col.clone()).at(r * cols + c));
        }
    }
    TableInput {
        rows: row_ids,
        cols: col_ids,
        widths: Default::default(),
        cells,
    }
}

fn build_time(input: &TableInput) -> std::time::Duration {
    let (map, elapsed) = cpu_timed(|| TableMap::build(input));
    assert_eq!(
        (map.height(), map.width()),
        (input.rows.len(), input.cols.len())
    );
    elapsed
}

#[test]
fn building_a_map_is_linear_in_its_rows() {
    let (small_input, large_input) = (stored_table(300, 4), stored_table(3000, 4));
    let (mut small, mut large) = (std::time::Duration::MAX, std::time::Duration::MAX);
    for _ in 0..5 {
        small = small.min(build_time(&small_input));
        large = large.min(build_time(&large_input));
    }
    let ratio = large.as_secs_f64() / small.as_secs_f64();
    assert!(
        ratio < 40.0,
        "300 rows took {small:?}, 3000 rows {large:?}: {ratio:.1}x"
    );
}
