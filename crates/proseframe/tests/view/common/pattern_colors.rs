#![allow(unreachable_pub)]
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use proseframe::extension::{ColoredRange, TextBlock, TextColors};
use proseframe::view::theme::Color;

pub const MATCH: Color = Color::rgb(0xd0_20_40);

#[derive(Clone)]
pub struct PatternColors {
    pub pattern: Rc<RefCell<String>>,
    pub color: Color,
}

impl PatternColors {
    pub fn new(pattern: &str) -> PatternColors {
        PatternColors {
            pattern: Rc::new(RefCell::new(pattern.to_owned())),
            color: MATCH,
        }
    }
}

impl TextColors for PatternColors {
    fn colors(&self, block: &TextBlock<'_>) -> Vec<ColoredRange> {
        let pattern: Vec<char> = self.pattern.borrow().chars().collect();
        if pattern.is_empty() {
            return Vec::new();
        }
        let text: Vec<char> = block.text.chars().collect();
        let mut out = Vec::new();
        let mut at = 0;
        while at + pattern.len() <= text.len() {
            if text[at..].starts_with(&pattern) {
                out.push(ColoredRange::new(at..at + pattern.len(), self.color));
                at += pattern.len();
            } else {
                at += 1;
            }
        }
        out
    }
}
