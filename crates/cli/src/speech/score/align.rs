//! Word alignment by edit distance, with one optional two-into-one move.

/// One step of an alignment. Indices are into the reference and the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Equal(usize, usize),
    Sub(usize, usize),
    Del(usize),
    Ins(usize),
    /// Reference words `r` and `r + 1` were written as one output word `h` (టూల్స్‌తో).
    Join(usize, usize),
}

/// Cost, compared in this order: errors, then fewer identical pairs is worse.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Cost(u32, i32);

impl Cost {
    fn add(self, errors: u32, identical: i32) -> Cost {
        Cost(self.0 + errors, self.1 - identical)
    }
}

/// `equal` says whether two words count as the same, `identical` whether they are spelled the
/// same (used to break ties), and `joined(r, h)` whether output word `h` is reference words
/// `r` and `r + 1` together.
pub fn align(
    n: usize,
    m: usize,
    equal: impl Fn(usize, usize) -> bool,
    identical: impl Fn(usize, usize) -> bool,
    joined: impl Fn(usize, usize) -> bool,
) -> Vec<Op> {
    let w = m + 1;
    let mut cost = vec![Cost(0, 0); (n + 1) * w];
    let mut back = vec![Op::Ins(0); (n + 1) * w];
    for j in 1..=m {
        cost[j] = Cost(j as u32, 0);
        back[j] = Op::Ins(j - 1);
    }
    for i in 1..=n {
        cost[i * w] = Cost(i as u32, 0);
        back[i * w] = Op::Del(i - 1);
        for j in 1..=m {
            let (r, h) = (i - 1, j - 1);
            let diag = cost[(i - 1) * w + j - 1];
            let (mut best, mut op) = if equal(r, h) {
                (diag.add(0, i32::from(identical(r, h))), Op::Equal(r, h))
            } else {
                (diag.add(1, 0), Op::Sub(r, h))
            };
            let del = cost[(i - 1) * w + j].add(1, 0);
            if del < best {
                (best, op) = (del, Op::Del(r));
            }
            let ins = cost[i * w + j - 1].add(1, 0);
            if ins < best {
                (best, op) = (ins, Op::Ins(h));
            }
            if i >= 2 && joined(i - 2, h) {
                let two = cost[(i - 2) * w + j - 1];
                if two < best {
                    (best, op) = (two, Op::Join(i - 2, h));
                }
            }
            cost[i * w + j] = best;
            back[i * w + j] = op;
        }
    }
    let (mut i, mut j) = (n, m);
    let mut ops = Vec::with_capacity(n.max(m));
    while i > 0 || j > 0 {
        let op = back[i * w + j];
        match op {
            Op::Equal(..) | Op::Sub(..) => (i, j) = (i - 1, j - 1),
            Op::Del(_) => i -= 1,
            Op::Ins(_) => j -= 1,
            Op::Join(..) => (i, j) = (i - 2, j - 1),
        }
        ops.push(op);
    }
    ops.reverse();
    ops
}

/// Plain edit distance, for characters.
pub fn distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (diag + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}
