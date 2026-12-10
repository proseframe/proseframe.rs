#[derive(Debug, Default)]
pub(super) struct Starts {
    tree: Vec<usize>,
}

impl Starts {
    pub(super) fn rebuild(&mut self, sizes: impl ExactSizeIterator<Item = usize>) {
        let n = sizes.len();
        self.tree.clear();
        self.tree.reserve(n + 1);
        self.tree.push(0);
        self.tree.extend(sizes);
        for i in 1..=n {
            let parent = i + lowest_bit(i);
            if parent <= n {
                self.tree[parent] += self.tree[i];
            }
        }
    }

    pub(super) fn resize(&mut self, index: usize, from: usize, to: usize) {
        let mut i = index + 1;
        while i < self.tree.len() {
            self.tree[i] = self.tree[i] + to - from;
            i += lowest_bit(i);
        }
    }

    pub(super) fn start(&self, index: usize) -> usize {
        let mut sum = 0;
        let mut i = index.min(self.len());
        while i > 0 {
            sum += self.tree[i];
            i -= lowest_bit(i);
        }
        sum
    }

    pub(super) fn block_at(&self, pos: usize) -> usize {
        let n = self.len();
        let mut k = 0;
        let mut left = pos;
        let mut step = if n == 0 { 0 } else { 1 << n.ilog2() };
        while step > 0 {
            if k + step <= n && self.tree[k + step] <= left {
                k += step;
                left -= self.tree[k];
            }
            step >>= 1;
        }
        k.min(n.saturating_sub(1))
    }

    fn len(&self) -> usize {
        self.tree.len().saturating_sub(1)
    }
}

fn lowest_bit(i: usize) -> usize {
    i & i.wrapping_neg()
}

#[cfg(test)]
mod tests {
    use super::Starts;

    fn naive_start(sizes: &[usize], index: usize) -> usize {
        sizes[..index].iter().sum()
    }

    fn naive_block_at(sizes: &[usize], pos: usize) -> usize {
        (0..sizes.len())
            .filter(|&i| naive_start(sizes, i) <= pos)
            .count()
            .saturating_sub(1)
    }

    #[test]
    fn starts_and_lookups_agree_with_a_running_sum_through_resizes() {
        let mut sizes: Vec<usize> = (0..37).map(|i| 1 + (i * 7) % 5).collect();
        let mut starts = Starts::default();
        starts.rebuild(sizes.iter().copied());
        for step in 0..60 {
            let index = (step * 11) % sizes.len();
            let to = 1 + (step * 3) % 9;
            starts.resize(index, sizes[index], to);
            sizes[index] = to;
            let total: usize = sizes.iter().sum();
            for i in 0..=sizes.len() {
                assert_eq!(starts.start(i), naive_start(&sizes, i.min(sizes.len())));
            }
            for pos in 0..total + 3 {
                assert_eq!(starts.block_at(pos), naive_block_at(&sizes, pos), "{pos}");
            }
        }
        starts.rebuild(std::iter::empty());
        assert_eq!((starts.start(0), starts.block_at(5)), (0, 0));
    }
}
