use crate::view::view_rig;

use proseframe::extension::PointerInput;
use proseframe::model::testing;
use proseframe::model::{BlockType, Document, Expansion, Mark, builtin};
use proseframe::view::test_host::TestHost;
use view_rig::host_over;

fn bold_at_a_paragraph_start(expansion: Expansion) -> Document {
    let mut doc = testing::fresh();
    for name in [
        builtin::BOLD,
        builtin::ITALIC,
        builtin::UNDERLINE,
        builtin::STRIKETHROUGH,
        builtin::CODE,
        builtin::LINK,
    ] {
        doc.configure_expansion(name, expansion);
    }
    doc.insert(1, "A plain lead.").unwrap();
    doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
    let base = doc.len();
    doc.insert(base, "Bold then plain.").unwrap();
    doc.set_mark(base..base + 4, &Mark::flag(builtin::BOLD), true)
        .unwrap();
    doc.take_changes();
    doc
}

fn bold_runs(host: &TestHost, index: usize) -> Vec<(usize, bool)> {
    host.layout
        .block_layout(index)
        .expect("the block is laid out")
        .runs
        .iter()
        .map(|run| (run.len, run.bold))
        .collect()
}

#[test]
fn clicking_into_a_bold_paragraph_and_typing_twice_gives_two_bold_characters() {
    for expansion in [Expansion::None, Expansion::After] {
        let mut host = host_over(bold_at_a_paragraph_start(expansion));
        let _ = host.prepare();

        let rect = host.layout.block_bounds(1);
        let at = (rect.x + 0.5, rect.y + 5.0);
        host.pointer(PointerInput::down(at));
        host.pointer(PointerInput::up(at));
        let start = host
            .editor
            .document()
            .block(1)
            .expect("the paragraph")
            .range
            .start
            + 1;
        assert_eq!(
            host.editor.selection(),
            proseframe::engine::Selection::caret(start)
        );

        assert!(host.type_text("x"));
        assert!(host.type_text("y"));
        let _ = host.prepare();

        let bold = Mark::flag(builtin::BOLD);
        assert!(
            host.editor.document().marks_at(start).contains(&bold),
            "{expansion:?}: the first character is bold"
        );
        assert!(
            host.editor.document().marks_at(start + 1).contains(&bold),
            "{expansion:?}: the second character is bold too"
        );
        assert_eq!(
            bold_runs(&host, 1),
            vec![(6, true), (12, false)],
            "{expansion:?}: the window paints one bold run of `xyBold`"
        );
    }
}
