//! Conversion between code point offsets (the model) and UTF-8 byte offsets
//! (text layout). Conversions are per block because layout is per block.

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};

pub_for_internals_item! {
    /// The UTF-8 byte offset of code point `cp` in `text` (`cp` may equal the
    /// code point count, giving `text.len()`). `None` when out of range.
    pub fn byte_offset(text: &str, cp: usize) -> Option<usize> {
        if cp == 0 {
            return Some(0);
        }
        text.char_indices()
            .nth(cp)
            .map(|(b, _)| b)
            .or_else(|| (text.chars().count() == cp).then_some(text.len()))
    }
}

pub_for_internals_item! {
    /// The code point offset of byte `byte` in `text`. `None` when `byte` is
    /// out of range or not on a code point boundary.
    pub fn code_point_offset(text: &str, byte: usize) -> Option<usize> {
        if byte > text.len() || !text.is_char_boundary(byte) {
            return None;
        }
        Some(text[..byte].chars().count())
    }
}

pub(crate) fn utf16_offset(text: &str, cp: usize) -> Option<usize> {
    let mut units = 0;
    let mut chars = text.chars();
    for _ in 0..cp {
        units += chars.next()?.len_utf16();
    }
    Some(units)
}

pub(crate) fn code_point_offset_of_utf16(text: &str, units: usize) -> Option<usize> {
    let mut at = 0;
    for (cp, ch) in text.chars().enumerate() {
        if at == units {
            return Some(cp);
        }
        at += ch.len_utf16();
        if at > units {
            return None;
        }
    }
    (at == units).then(|| text.chars().count())
}

/// A position expressed for layout: a block and a byte offset into its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockOffset {
    /// Block index.
    pub block: usize,
    /// UTF-8 byte offset into the block's text (marker excluded).
    pub byte: usize,
}

impl Document {
    /// The block and byte offset of a document position. The block marker
    /// position maps to byte 0 of its block; `len()` maps to the end of the
    /// last block.
    ///
    /// # Errors
    ///
    /// [`ModelError::InvalidPosition`] for a position past the end.
    pub fn byte_offset(&self, pos: usize) -> Result<BlockOffset> {
        if pos > self.len() {
            return Err(ModelError::InvalidPosition(pos));
        }
        let info = self.block_at(pos);
        let cp = pos.saturating_sub(info.range.start + 1);
        let runs = self
            .block_runs(info.index)
            .ok_or(ModelError::UnknownBlock(info.index))?;
        let mut acc_cp = 0;
        let mut acc_b = 0;
        for run in runs.iter() {
            let n = run.len();
            if cp <= acc_cp + n {
                let within =
                    byte_offset(&run.text, cp - acc_cp).ok_or(ModelError::InvalidPosition(pos))?;
                let byte = acc_b + within;
                return Ok(BlockOffset {
                    block: info.index,
                    byte,
                });
            }
            acc_cp += n;
            acc_b += run.text.len();
        }
        Ok(BlockOffset {
            block: info.index,
            byte: acc_b,
        })
    }

    /// The document position of a byte offset in a block's text.
    ///
    /// # Errors
    ///
    /// [`ModelError::UnknownBlock`] for an index past the last block, and
    /// [`ModelError::InvalidByteOffset`] for an offset that is not on a code point boundary or is
    /// past the block's text.
    pub fn position_from_byte(&self, block: usize, byte: usize) -> Result<usize> {
        let info = self.block(block).ok_or(ModelError::UnknownBlock(block))?;
        let runs = self
            .block_runs(block)
            .ok_or(ModelError::UnknownBlock(block))?;
        let mut acc_cp = 0;
        let mut acc_b = 0;
        for run in runs.iter() {
            let bytes = run.text.len();
            if byte <= acc_b + bytes {
                let cp = code_point_offset(&run.text, byte - acc_b)
                    .ok_or(ModelError::InvalidByteOffset { block, byte })?;
                return Ok(info.range.start + 1 + acc_cp + cp);
            }
            acc_cp += run.len();
            acc_b += bytes;
        }
        if byte == acc_b {
            Ok(info.range.start + 1 + acc_cp)
        } else {
            Err(ModelError::InvalidByteOffset { block, byte })
        }
    }
}
