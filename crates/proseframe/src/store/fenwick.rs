#[derive(Clone, Debug, Default)]
pub(crate) struct Fenwick {
    tree: Vec<u64>,
}

impl Fenwick {
    pub(crate) fn build(values: impl Iterator<Item = u64>) -> Fenwick {
        let mut tree = vec![0];
        tree.extend(values);
        let n = tree.len() - 1;
        for i in 1..=n {
            let j = i + i.isolate_lowest_one();
            if j <= n {
                tree[j] += tree[i];
            }
        }
        Fenwick { tree }
    }

    fn n(&self) -> usize {
        self.tree.len().saturating_sub(1)
    }

    pub(crate) fn add(&mut self, i: usize, delta: i64) {
        let n = self.n();
        let mut k = i + 1;
        while k <= n {
            self.tree[k] = self.tree[k].wrapping_add_signed(delta);
            k += k.isolate_lowest_one();
        }
    }

    pub(crate) fn prefix(&self, i: usize) -> u64 {
        let mut k = i;
        let mut sum = 0;
        while k > 0 {
            sum += self.tree[k];
            k -= k.isolate_lowest_one();
        }
        sum
    }

    pub(crate) fn seek(&self, p: u64) -> (usize, u64) {
        let n = self.n();
        let mut pos = 0;
        let mut rem = p;
        let mut step = if n == 0 {
            0
        } else {
            1 << (usize::BITS - 1 - n.leading_zeros())
        };
        while step > 0 {
            let next = pos + step;
            if next <= n && self.tree[next] <= rem {
                pos = next;
                rem -= self.tree[next];
            }
            step >>= 1;
        }
        (pos, rem)
    }
}
