use crate::model::sums::Sums;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StackItem {
    Block(usize),
    Table(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Edge {
    pub(super) item: usize,
    pub(super) below: f64,
}

#[derive(Debug, Default)]
pub(super) struct Stack {
    pub(super) items: Vec<StackItem>,
    lead: f64,
    extents: Sums<f64>,
    insets: Vec<f64>,
    heights: Vec<f32>,
}

impl Stack {
    pub(super) fn place(&mut self, outer: &[f64], tops: &[f64], end: f64, heights: Vec<f32>) {
        self.lead = outer.first().copied().unwrap_or(end);
        let ends = outer.iter().skip(1).copied().chain([end]);
        self.extents
            .replace_from(0, ends.zip(outer).map(|(end, start)| end - start));
        self.insets.clear();
        self.insets
            .extend(tops.iter().zip(outer).map(|(top, outer)| top - outer));
        self.heights = heights;
    }

    pub(super) fn set_height(&mut self, item: usize, height: f32) {
        let was = std::mem::replace(&mut self.heights[item], height);
        if was != height {
            self.extents.resize(item, was.into(), height.into());
        }
    }

    pub(super) fn end(&self) -> f32 {
        (self.lead + self.extents.before(self.items.len())) as f32
    }

    pub(super) fn top(&self, item: usize) -> f32 {
        self.at(Edge { item, below: 0.0 })
    }

    pub(super) fn at(&self, edge: Edge) -> f32 {
        let inset = self.insets.get(edge.item).copied().unwrap_or(0.0);
        (self.lead + self.extents.before(edge.item) + inset + edge.below) as f32
    }

    pub(super) fn item_at(&self, y: f32) -> usize {
        self.extents
            .last_starting(|start| (self.lead + start) as f32 <= y)
    }
}
