use crate::model::common;

use common::doc_with;
use proseframe::model::encoding::{byte_offset, code_point_offset};
use proseframe::model::{BlockOffset, BlockType, Mark, ModelError, builtin};

#[test]
fn plain_conversions() {
    let s = "héllo 🌍!";
    assert_eq!(byte_offset(s, 0), Some(0));
    assert_eq!(byte_offset(s, 1), Some(1));
    assert_eq!(byte_offset(s, 2), Some(3));
    assert_eq!(byte_offset(s, 7), Some(11));
    assert_eq!(byte_offset(s, 8), Some(s.len()));
    assert_eq!(byte_offset(s, 9), None);
    assert_eq!(code_point_offset(s, 3), Some(2));
    assert_eq!(code_point_offset(s, 2), None, "inside é");
    assert_eq!(code_point_offset(s, s.len()), Some(8));
    assert_eq!(code_point_offset(s, s.len() + 1), None);
}

#[test]
fn positions_map_through_multibyte_text_and_block_boundaries() {
    let mut d = doc_with("aé");
    d.split_block(3, BlockType::Paragraph).unwrap();
    d.insert(4, "🌍x").unwrap();
    assert_eq!(d.len(), 6);

    let bo = |block, byte| BlockOffset { block, byte };
    assert_eq!(d.byte_offset(0).unwrap(), bo(0, 0), "root marker");
    assert_eq!(d.byte_offset(1).unwrap(), bo(0, 0));
    assert_eq!(d.byte_offset(2).unwrap(), bo(0, 1));
    assert_eq!(d.byte_offset(3).unwrap(), bo(1, 0), "second marker");
    assert_eq!(d.byte_offset(4).unwrap(), bo(1, 0));
    assert_eq!(d.byte_offset(5).unwrap(), bo(1, 4));
    assert_eq!(d.byte_offset(6).unwrap(), bo(1, 5), "end of document");
    assert!(matches!(
        d.byte_offset(7),
        Err(ModelError::InvalidPosition(7))
    ));

    assert_eq!(d.position_from_byte(0, 0).unwrap(), 1);
    assert_eq!(d.position_from_byte(0, 1).unwrap(), 2);
    assert_eq!(
        d.position_from_byte(0, 3).unwrap(),
        3,
        "end of block 0 is the next marker"
    );
    assert!(matches!(
        d.position_from_byte(0, 2),
        Err(ModelError::InvalidByteOffset { block: 0, byte: 2 })
    ));
    assert_eq!(d.position_from_byte(1, 0).unwrap(), 4);
    assert_eq!(d.position_from_byte(1, 4).unwrap(), 5);
    assert_eq!(d.position_from_byte(1, 5).unwrap(), 6);
    assert!(matches!(
        d.position_from_byte(1, 6),
        Err(ModelError::InvalidByteOffset { block: 1, byte: 6 })
    ));
    assert!(matches!(
        d.position_from_byte(2, 0),
        Err(ModelError::UnknownBlock(2))
    ));

    d.split_block(6, BlockType::Paragraph).unwrap();
    assert_eq!(d.byte_offset(7).unwrap(), bo(2, 0));
    assert_eq!(d.position_from_byte(2, 0).unwrap(), 7);
}

#[test]
fn variation_selectors_and_combining_characters_are_separate_positions() {
    let text = "e\u{301}\u{2764}\u{fe0f}";
    let mut d = doc_with(text);
    assert_eq!(d.len(), 5, "four code points plus the marker");
    assert_eq!(d.byte_offset(2).unwrap().byte, 1);
    assert_eq!(d.byte_offset(3).unwrap().byte, 3);
    assert_eq!(d.byte_offset(4).unwrap().byte, 6);
    assert_eq!(d.byte_offset(5).unwrap().byte, 9);
    assert_eq!(d.position_from_byte(0, 6).unwrap(), 4);
    assert!(
        d.position_from_byte(0, 7).is_err(),
        "inside the variation selector"
    );

    d.set_mark(3..4, &Mark::flag(builtin::BOLD), true).unwrap();
    let runs = d.block_runs(0).unwrap();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[1].text, "\u{2764}");
}
