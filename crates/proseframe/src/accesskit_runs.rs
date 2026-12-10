use crate::view::a11y::TextRunNode;

#[allow(
    dead_code,
    reason = "GPUI's accessibility bridge keys its runs with it"
)]
pub(crate) fn run_key(run: &TextRunNode, chunk: usize) -> (u64, usize, usize) {
    (run.block_key, run.row, chunk)
}

macro_rules! set_text_run_properties {
    ($node:expr, $run:expr, $chunk_id:expr, $scale:expr) => {{
        let node: &mut accesskit::Node = $node;
        let run: &$crate::view::a11y::TextRunNode = $run;
        let chunk_id = $chunk_id;
        let scale: f32 = $scale;
        node.set_role(accesskit::Role::TextRun);
        node.set_text_direction(if run.right_to_left {
            accesskit::TextDirection::RightToLeft
        } else {
            accesskit::TextDirection::LeftToRight
        });
        node.set_value(run.value.clone());
        node.set_character_lengths(run.character_lengths.clone());
        node.set_word_starts(run.word_starts.clone());
        match &run.geometry {
            Some(geometry) => {
                node.set_character_positions(
                    geometry
                        .character_positions
                        .iter()
                        .map(|x| x * scale)
                        .collect::<Vec<f32>>(),
                );
                node.set_character_widths(
                    geometry
                        .character_widths
                        .iter()
                        .map(|w| w * scale)
                        .collect::<Vec<f32>>(),
                );
                let (x0, y0, x1, y1) = $crate::accesskit_runs::node_rect(geometry.bounds, scale);
                node.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
            }
            None => {
                node.clear_character_positions();
                node.clear_character_widths();
                node.clear_bounds();
            }
        }
        if let Some(table) = &run.table {
            node.set_row_index(table.row);
            node.set_column_index(table.column);
            node.set_row_span(table.row_span);
            node.set_column_span(table.column_span);
        }
        let described: Vec<&str> = run
            .marker
            .iter()
            .chain(
                run.table
                    .as_ref()
                    .and_then(|table| table.description.as_ref()),
            )
            .map(String::as_str)
            .collect();
        if !described.is_empty() {
            node.set_description(described.join(", "));
        }
        if run.chunk > 0 {
            node.set_previous_on_line(chunk_id(run.chunk - 1));
        }
        if run.chunk + 1 < run.chunks_in_row {
            node.set_next_on_line(chunk_id(run.chunk + 1));
        }
    }};
}
pub(crate) use set_text_run_properties;

pub(crate) fn node_rect(rect: crate::view::layout::Rect, scale: f32) -> (f64, f64, f64, f64) {
    let side = |v: f32| f64::from(v * scale);
    (
        side(rect.x),
        side(rect.y),
        side(rect.right()),
        side(rect.bottom()),
    )
}

#[allow(
    dead_code,
    reason = "GPUI's accessibility bridge keys its inlines with it"
)]
pub(crate) fn inline_key(
    inline: &crate::view::a11y::InlineA11yNode,
) -> (&'static str, &crate::model::InstanceId) {
    ("proseframe-inline", &inline.id)
}

macro_rules! set_inline_properties {
    ($node:expr, $inline:expr, $child_id:expr, $scale:expr) => {{
        use $crate::view::inline::InlineRole;
        let node: &mut accesskit::Node = $node;
        let inline: &$crate::view::a11y::InlineA11yNode = $inline;
        node.set_role(match inline.role {
            InlineRole::Group => accesskit::Role::Group,
            InlineRole::BibliographyReference => accesskit::Role::DocBiblioRef,
            InlineRole::NoteReference => accesskit::Role::DocNoteRef,
        });
        node.set_label(inline.name.clone());
        match inline.bounds {
            Some(bounds) => {
                let (x0, y0, x1, y1) = $crate::accesskit_runs::node_rect(bounds, $scale);
                node.set_bounds(accesskit::Rect { x0, y0, x1, y1 });
            }
            None => node.clear_bounds(),
        }
        node.set_children(
            inline
                .children
                .iter()
                .map($child_id)
                .collect::<Vec<accesskit::NodeId>>(),
        );
    }};
}
pub(crate) use set_inline_properties;
