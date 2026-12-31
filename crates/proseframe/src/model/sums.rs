use std::ops::{Add, AddAssign, Sub, SubAssign};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sums<T> {
    tree: Vec<T>,
}

impl<T> Default for Sums<T> {
    fn default() -> Self {
        Sums { tree: Vec::new() }
    }
}

impl<T> Sums<T>
where
    T: Copy + Default + Add<Output = T> + Sub<Output = T> + AddAssign + SubAssign,
{
    pub(crate) fn replace_from(&mut self, from: usize, sizes: impl Iterator<Item = T>) {
        self.tree.truncate(from);
        for mut sum in sizes {
            let i = self.tree.len() + 1;
            let mut child = i - 1;
            while child > i - lowest_bit(i) {
                sum += self.tree[child - 1];
                child -= lowest_bit(child);
            }
            self.tree.push(sum);
        }
    }

    pub(crate) fn resize(&mut self, index: usize, from: T, to: T) {
        let mut i = index + 1;
        while i <= self.tree.len() {
            self.tree[i - 1] = self.tree[i - 1] + to - from;
            i += lowest_bit(i);
        }
    }

    pub(crate) fn before(&self, index: usize) -> T {
        let mut sum = T::default();
        let mut i = index.min(self.tree.len());
        while i > 0 {
            sum += self.tree[i - 1];
            i -= lowest_bit(i);
        }
        sum
    }

    pub(crate) fn last_starting(&self, within: impl Fn(T) -> bool) -> usize {
        let n = self.tree.len();
        let mut k = 0;
        let mut sum = T::default();
        let mut step = if n == 0 { 0 } else { 1 << n.ilog2() };
        while step > 0 {
            if k + step <= n && within(sum + self.tree[k + step - 1]) {
                k += step;
                sum += self.tree[k - 1];
            }
            step >>= 1;
        }
        k.min(n.saturating_sub(1))
    }
}

fn lowest_bit(i: usize) -> usize {
    i.isolate_lowest_one()
}

#[cfg(test)]
mod tests {
    use super::Sums;

    fn assert_agrees(sums: &Sums<usize>, sizes: &[usize]) {
        let naive = |index: usize| sizes[..index].iter().sum::<usize>();
        for i in 0..=sizes.len() {
            assert_eq!(sums.before(i), naive(i));
        }
        for pos in 0..naive(sizes.len()) + 3 {
            let at = (0..sizes.len()).filter(|&i| naive(i) <= pos).count();
            assert_eq!(
                sums.last_starting(|start| start <= pos),
                at.saturating_sub(1),
                "{pos}"
            );
        }
    }

    #[test]
    fn sums_and_lookups_agree_with_a_running_sum_through_every_change() {
        let mut sizes: Vec<usize> = (0..37).map(|i| (i * 7) % 5).collect();
        let mut sums = Sums::default();
        sums.replace_from(0, sizes.iter().copied());
        for step in 0..60 {
            let index = (step * 11) % sizes.len();
            let to = (step * 3) % 9;
            sums.resize(index, sizes[index], to);
            sizes[index] = to;
            assert_agrees(&sums, &sizes);
            let at = (step * 17) % (sizes.len() + 1);
            if step % 3 == 0 && at < sizes.len() {
                sizes.remove(at);
            } else {
                sizes.insert(at, 1 + step % 4);
            }
            sums.replace_from(at, sizes[at..].iter().copied());
            assert_agrees(&sums, &sizes);
        }
        sums.replace_from(0, std::iter::empty());
        assert_agrees(&sums, &[]);
    }
}
