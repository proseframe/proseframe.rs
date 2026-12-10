#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Unsettled(u64);

impl Unsettled {
    pub(super) const EVERY: Unsettled = Unsettled(u64::MAX);

    fn bit(depth: usize) -> u64 {
        1 << depth.min(63)
    }

    pub(super) fn add(&mut self, depth: usize) {
        self.0 |= Unsettled::bit(depth);
    }

    pub(super) fn settle(&mut self, depth: usize) {
        if depth < 63 {
            self.0 &= !Unsettled::bit(depth);
        }
    }

    pub(super) fn is_settled(self) -> bool {
        self.0 == 0
    }
}
