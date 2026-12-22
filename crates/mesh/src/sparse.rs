// SPDX-License-Identifier: MIT OR Apache-2.0
//! Solving the sparse symmetric systems of a surface, by Cholesky factors.
//!
//! Points are eliminated in nested halves: a line of points that parts the surface in two goes
//! last, and each half the same way. That keeps the factor of a surface small.

use std::collections::VecDeque;

/// A symmetric matrix: every entry of every row, sorted, the diagonal included.
pub(crate) struct Symmetric {
    starts: Vec<usize>,
    entries: Vec<(u32, f64)>,
}

impl Symmetric {
    /// Adds up entries given one by one. Both (i, j) and (j, i) must be there.
    pub(crate) fn new(n: usize, mut all: Vec<(u32, u32, f64)>) -> Symmetric {
        all.extend((0..n as u32).map(|i| (i, i, 0.0)));
        all.sort_unstable_by_key(|e| (e.0, e.1));
        let mut starts = vec![0; n + 1];
        let mut entries: Vec<(u32, f64)> = Vec::with_capacity(all.len() / 2);
        let mut last = None;
        for (i, j, w) in all {
            match entries.last_mut() {
                Some(e) if last == Some((i, j)) => e.1 += w,
                _ => {
                    entries.push((j, w));
                    starts[i as usize + 1] += 1;
                    last = Some((i, j));
                }
            }
        }
        for i in 0..n {
            starts[i + 1] += starts[i];
        }
        Symmetric { starts, entries }
    }

    pub(crate) fn len(&self) -> usize {
        self.starts.len() - 1
    }

    fn row(&self, i: usize) -> &[(u32, f64)] {
        &self.entries[self.starts[i]..self.starts[i + 1]]
    }
}

/// An order to eliminate points in that keeps the factor small.
pub(crate) fn order(m: &Symmetric) -> Vec<u32> {
    let n = m.len();
    // Points tied to a great many others would make everything touch everything: they go last.
    let hub = |i: usize| m.row(i).len() > 60;
    let mut out = Vec::with_capacity(n);
    // The part each point is in now; a part is parted again until it is small.
    let mut part: Vec<u32> = (0..n).map(|i| if hub(i) { u32::MAX } else { 0 }).collect();
    let mut level = vec![u32::MAX; n];
    let mut next = 1;
    let walk = |from: u32, own: u32, part: &[u32], level: &mut [u32]| -> Vec<u32> {
        let mut seen = vec![from];
        let mut queue = VecDeque::from([from]);
        level[from as usize] = 0;
        while let Some(i) = queue.pop_front() {
            for (j, _) in m.row(i as usize) {
                let j = *j as usize;
                if part[j] == own && level[j] == u32::MAX {
                    level[j] = level[i as usize] + 1;
                    seen.push(j as u32);
                    queue.push_back(j as u32);
                }
            }
        }
        seen
    };
    // What is still to do, last first: a part to divide, or points that are ready.
    enum Job {
        Divide(u32, Vec<u32>),
        Ready(Vec<u32>),
    }
    let mut jobs = vec![
        Job::Ready((0..n as u32).filter(|i| hub(*i as usize)).collect()),
        Job::Divide(0, (0..n as u32).filter(|i| !hub(*i as usize)).collect()),
    ];
    while let Some(job) = jobs.pop() {
        let (own, points) = match job {
            Job::Ready(p) => {
                out.extend(p);
                continue;
            }
            Job::Divide(own, points) => (own, points),
        };
        let Some(first) = points.first().copied() else {
            continue;
        };
        if points.len() <= 24 {
            out.extend(points);
            continue;
        }
        let mut seen = walk(first, own, &part, &mut level);
        if seen.len() < points.len() {
            // Not in one piece: this one, and the rest.
            let rest: Vec<u32> = points
                .into_iter()
                .filter(|i| level[*i as usize] == u32::MAX)
                .collect();
            for i in &seen {
                level[*i as usize] = u32::MAX;
                part[*i as usize] = next;
            }
            jobs.push(Job::Divide(own, rest));
            jobs.push(Job::Divide(next, seen));
            next += 1;
            continue;
        }
        // Again from the far end, which makes the levels short.
        for i in &seen {
            level[*i as usize] = u32::MAX;
        }
        let end = seen.last().copied().unwrap_or(first);
        seen = walk(end, own, &part, &mut level);
        let deep = seen.last().map_or(0, |i| level[*i as usize]) as usize;
        let mut size = vec![0usize; deep + 1];
        for i in &seen {
            size[level[*i as usize] as usize] += 1;
        }
        // The smallest level with at least a third on both sides, or the one in the middle.
        let total = seen.len();
        let (mut before, mut best) = (0, None);
        for (l, s) in size.iter().enumerate() {
            let after = total - before - s;
            let mid = before * 2 <= total && after * 2 <= total;
            let fair = before * 3 >= total && after * 3 >= total;
            if (fair || mid) && best.is_none_or(|(b, _)| *s < b) {
                best = Some((*s, l as u32));
            }
            before += s;
        }
        let cut = best.map_or(0, |b| b.1);
        let (mut low, mut high, mut line) = (Vec::new(), Vec::new(), Vec::new());
        for i in seen {
            let l = std::mem::replace(&mut level[i as usize], u32::MAX);
            let (to, list) = match l.cmp(&cut) {
                std::cmp::Ordering::Less => (own, &mut low),
                std::cmp::Ordering::Greater => (next, &mut high),
                std::cmp::Ordering::Equal => (u32::MAX, &mut line),
            };
            part[i as usize] = to;
            list.push(i);
        }
        jobs.push(Job::Ready(line));
        jobs.push(Job::Divide(own, low));
        jobs.push(Job::Divide(next, high));
        next += 1;
    }
    out
}

/// The lower factor of a positive matrix, by columns, in elimination order.
pub(crate) struct Factor {
    order: Vec<u32>,
    diagonal: Vec<f64>,
    starts: Vec<usize>,
    rows: Vec<u32>,
    values: Vec<f64>,
}

const NONE: u32 = u32::MAX;

impl Factor {
    /// Factors `m`, eliminating in `order`. None when it is not positive or the factor would
    /// have more than `most` entries.
    pub(crate) fn new(m: &Symmetric, order: Vec<u32>, most: usize) -> Option<Factor> {
        let n = m.len();
        let mut turn = vec![0u32; n];
        for (k, i) in order.iter().enumerate() {
            turn[*i as usize] = k as u32;
        }
        // The column each column first changes; with it, the entries of a row are the paths up
        // from the entries of the matrix.
        let mut parent = vec![NONE; n];
        let mut seen = vec![NONE; n];
        let mut starts = vec![0usize; n + 1];
        for k in 0..n {
            seen[k] = k as u32;
            for (j, _) in m.row(order[k] as usize) {
                let mut j = turn[*j as usize] as usize;
                while j < k && seen[j] != k as u32 {
                    if parent[j] == NONE {
                        parent[j] = k as u32;
                    }
                    seen[j] = k as u32;
                    starts[j + 1] += 1;
                    j = parent[j] as usize;
                }
            }
        }
        for j in 0..n {
            starts[j + 1] += starts[j];
        }
        if starts[n] > most {
            return None;
        }
        let mut end = starts.clone();
        let mut rows = vec![0u32; starts[n]];
        let mut values = vec![0f64; starts[n]];
        let mut diagonal = vec![0f64; n];
        let mut row = vec![0f64; n];
        seen.fill(NONE);
        let mut path = Vec::new();
        let mut hits: Vec<u32> = Vec::new();
        for k in 0..n {
            seen[k] = k as u32;
            hits.clear();
            let mut d = 0.0;
            for (j, w) in m.row(order[k] as usize) {
                let mut j = turn[*j as usize] as usize;
                if j == k {
                    d = *w;
                }
                if j >= k {
                    continue;
                }
                row[j] += w;
                path.clear();
                while j < k && seen[j] != k as u32 {
                    seen[j] = k as u32;
                    path.push(j as u32);
                    j = parent[j] as usize;
                }
                // Read backwards, every column comes before the ones it changes.
                hits.extend(path.iter().rev());
            }
            for j in hits.iter().rev() {
                let j = *j as usize;
                let v = std::mem::take(&mut row[j]) / diagonal[j];
                let own = starts[j]..end[j];
                for (i, w) in rows[own.clone()].iter().zip(&values[own]) {
                    row[*i as usize] -= w * v;
                }
                d -= v * v;
                rows[end[j]] = k as u32;
                values[end[j]] = v;
                end[j] += 1;
            }
            if d <= 0.0 || !d.is_finite() {
                return None;
            }
            diagonal[k] = d.sqrt();
        }
        Some(Factor {
            order,
            diagonal,
            starts,
            rows,
            values,
        })
    }

    /// The `x` that the matrix turns into `b`.
    pub(crate) fn solve(&self, b: &[f64]) -> Vec<f64> {
        let mut y: Vec<f64> = self.order.iter().map(|i| b[*i as usize]).collect();
        let n = y.len();
        let column = |j: usize| self.starts[j]..self.starts[j + 1];
        for j in 0..n {
            y[j] /= self.diagonal[j];
            let v = y[j];
            for (i, w) in self.rows[column(j)].iter().zip(&self.values[column(j)]) {
                y[*i as usize] -= w * v;
            }
        }
        for j in (0..n).rev() {
            let mut v = y[j];
            for (i, w) in self.rows[column(j)].iter().zip(&self.values[column(j)]) {
                v -= w * y[*i as usize];
            }
            y[j] = v / self.diagonal[j];
        }
        let mut x = vec![0.0; n];
        for (i, v) in self.order.iter().zip(y) {
            x[*i as usize] = v;
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_and_a_star_solve_exactly() {
        let n = 40u32;
        let mut all = Vec::new();
        let mut tie = |a: u32, b: u32, w: f64| {
            all.extend([(a, b, -w), (b, a, -w), (a, a, w), (b, b, w)]);
        };
        for i in 0..n * n {
            if i % n + 1 < n {
                tie(i, i + 1, 1.0 + f64::from(i % 7));
            }
            if i + n < n * n {
                tie(i, i + n, 1.0 + f64::from(i % 3));
            }
            tie(i, n * n, 0.01);
        }
        // A point apart from all others.
        all.push((n * n + 1, n * n + 1, 3.0));
        all.push((0, 0, 1.0));
        let m = Symmetric::new(n as usize * n as usize + 2, all);
        let by = order(&m);
        let mut sorted = by.clone();
        sorted.sort_unstable();
        assert!(sorted.iter().enumerate().all(|(i, p)| i as u32 == *p));
        let f = Factor::new(&m, by, usize::MAX).unwrap();
        assert!(f.rows.len() < 40_000, "{}", f.rows.len());
        let want: Vec<f64> = (0..m.len()).map(|i| (i as f64 * 0.7).sin()).collect();
        let b: Vec<f64> = (0..m.len())
            .map(|i| m.row(i).iter().map(|(j, w)| want[*j as usize] * w).sum())
            .collect();
        for (a, b) in f.solve(&b).iter().zip(&want) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn a_matrix_that_is_not_positive_is_refused() {
        let m = Symmetric::new(2, vec![(0, 0, 1.0), (1, 1, 1.0), (0, 1, 2.0), (1, 0, 2.0)]);
        assert!(Factor::new(&m, order(&m), usize::MAX).is_none());
        let m = Symmetric::new(3, vec![(0, 0, 1.0)]);
        assert!(Factor::new(&m, order(&m), usize::MAX).is_none());
    }
}
