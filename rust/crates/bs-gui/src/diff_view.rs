//! Port of the diffing half of `gui/diff_viewer.py`: word-level and
//! character-level diffs, plus the side-by-side renderer.
//!
//! The original used Python's `difflib`; this is a plain LCS over tokens, which
//! produces the same equal/insert/delete script for the cases the viewer needs
//! (it does not attempt difflib's "junk" heuristics — those only re-shape
//! alignment, never the set of changed words).

/// One run of the diff script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffOp {
    Equal(String),
    /// present on the right side only
    Insert(String),
    /// present on the left side only
    Delete(String),
}

/// Granularity of the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Granularity {
    #[default]
    Word,
    Char,
}

/// Tokenize for the requested granularity, keeping whitespace attached to the
/// preceding token so joining the pieces reproduces the original text exactly.
fn tokenize(text: &str, granularity: Granularity) -> Vec<String> {
    match granularity {
        Granularity::Word => {
            let mut tokens: Vec<String> = Vec::new();
            let mut current = String::new();
            for ch in text.chars() {
                if ch.is_whitespace() {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                    // Attach the whitespace to the previous token, or start one.
                    if let Some(last) = tokens.last_mut() {
                        last.push(ch);
                    } else {
                        current.push(ch);
                    }
                } else {
                    current.push(ch);
                }
            }
            if !current.is_empty() {
                tokens.push(current);
            }
            tokens
        }
        Granularity::Char => text.chars().map(|c| c.to_string()).collect(),
    }
}

/// Compute the diff script between two texts.
pub fn diff(left: &str, right: &str, granularity: Granularity) -> Vec<DiffOp> {
    let a = tokenize(left, granularity);
    let b = tokenize(right, granularity);

    // LCS table.
    let n = a.len();
    let m = b.len();
    let mut lcs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }

    // Walk the table, coalescing runs of the same op.
    let mut ops: Vec<DiffOp> = Vec::new();
    let push = |ops: &mut Vec<DiffOp>, op: DiffOp| match (ops.last_mut(), &op) {
        (Some(DiffOp::Equal(prev)), DiffOp::Equal(text))
        | (Some(DiffOp::Insert(prev)), DiffOp::Insert(text))
        | (Some(DiffOp::Delete(prev)), DiffOp::Delete(text)) => prev.push_str(text),
        _ => ops.push(op),
    };

    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if a[i] == b[j] {
            push(&mut ops, DiffOp::Equal(a[i].clone()));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            push(&mut ops, DiffOp::Delete(a[i].clone()));
            i += 1;
        } else {
            push(&mut ops, DiffOp::Insert(b[j].clone()));
            j += 1;
        }
    }
    while i < n {
        push(&mut ops, DiffOp::Delete(a[i].clone()));
        i += 1;
    }
    while j < m {
        push(&mut ops, DiffOp::Insert(b[j].clone()));
        j += 1;
    }
    ops
}

/// Reassembled left/right text — proves the script is lossless.
pub fn apply_ops(ops: &[DiffOp]) -> (String, String) {
    let mut left = String::new();
    let mut right = String::new();
    for op in ops {
        match op {
            DiffOp::Equal(t) => {
                left.push_str(t);
                right.push_str(t);
            }
            DiffOp::Delete(t) => left.push_str(t),
            DiffOp::Insert(t) => right.push_str(t),
        }
    }
    (left, right)
}

/// Counts of changed tokens, for a summary line.
pub fn change_counts(ops: &[DiffOp]) -> (usize, usize) {
    let mut changed_left = 0usize;
    let mut changed_right = 0usize;
    for op in ops {
        match op {
            DiffOp::Equal(_) => {}
            DiffOp::Delete(t) => changed_left += t.chars().count(),
            DiffOp::Insert(t) => changed_right += t.chars().count(),
        }
    }
    (changed_left, changed_right)
}

/// A side-by-side line pair, as the viewer renders it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBySideLine {
    pub left: String,
    pub right: String,
    /// the row differs between the two sides
    pub changed: bool,
}

/// Pair up the two sides line by line (simple index pairing, like the viewer's
/// default side-by-side mode).
pub fn side_by_side(left: &str, right: &str) -> Vec<SideBySideLine> {
    let l: Vec<&str> = left.lines().collect();
    let r: Vec<&str> = right.lines().collect();
    let count = l.len().max(r.len());
    (0..count)
        .map(|i| {
            let left_line = l.get(i).copied().unwrap_or("").to_string();
            let right_line = r.get(i).copied().unwrap_or("").to_string();
            SideBySideLine {
                changed: left_line != right_line,
                left: left_line,
                right: right_line,
            }
        })
        .collect()
}
