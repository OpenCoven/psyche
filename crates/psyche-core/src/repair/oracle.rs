//! Independent replay of the three closed, source-pinned procedures.
//! Only digests and integers enter the profile. No artifact is executed here.
use super::{Hash, Objective, Refusal, Result};
use crate::digest::digest;

macro_rules! source {
    ($file:literal) => {
        Hash::from_raw_bytes(include_bytes!(concat!(
            "../../../../profiles/repair/",
            $file
        )))
    };
}

impl Objective {
    fn sources(self) -> [Hash; 3] {
        match self {
            Self::Interval => [
                source!("interval/base.py"),
                source!("interval/wrong.py"),
                source!("interval/fixed.py"),
            ],
            Self::Floor => [
                source!("floor/base.py"),
                source!("floor/wrong.py"),
                source!("floor/fixed.py"),
            ],
            Self::Lower => [
                source!("lower/base.py"),
                source!("lower/wrong.py"),
                source!("lower/fixed.py"),
            ],
        }
    }

    pub(super) fn pins(self, base: &Hash, verifier: &Hash) -> Result<()> {
        if base != &self.sources()[0] || verifier != &source!("measure.py") {
            return Err(Refusal::Scope);
        }
        Ok(())
    }

    pub(super) fn candidate(self, artifact: &Hash) -> Result<()> {
        if !self.sources()[1..].contains(artifact) {
            return Err(Refusal::Artifact);
        }
        Ok(())
    }

    pub(super) fn reproduce(self, artifact: &Hash, reservation: &Hash) -> Result<Report> {
        self.candidate(artifact)?;
        let flawed = artifact == &self.sources()[1];
        let mut run = Run::default();
        match self {
            Self::Interval => intervals(&mut run, flawed),
            Self::Lower => lower(&mut run, flawed, &mut Vec::new()),
            Self::Floor => {
                for x in -20_i32..=20 {
                    for width in 1..=7 {
                        let expected = x.div_euclid(width);
                        run.observe(if flawed { x / width } else { expected }, expected);
                    }
                }
            }
        }
        Ok(Report {
            comparisons: run.trace.len(),
            failures: run.failures,
            trace: digest(&(reservation, artifact, &run.trace)).map_err(|_| Refusal::Malformed)?,
        })
    }
}

#[derive(Default)]
struct Run {
    trace: Vec<i32>,
    failures: usize,
}

impl Run {
    fn observe(&mut self, actual: i32, expected: i32) {
        self.trace.push(actual);
        self.failures += usize::from(actual != expected);
    }
}

#[derive(serde::Deserialize, serde::Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    comparisons: usize,
    pub(super) failures: usize,
    trace: Hash,
}

fn intervals(run: &mut Run, flawed: bool) {
    let spans: Vec<_> = (-2..=3)
        .flat_map(|a| (a..=3).map(move |b| (a, b)))
        .collect();
    run.observe(0, 0);
    for &(a, b) in &spans {
        run.observe(b - a, b - a);
    }
    for &x in &spans {
        for &y in &spans {
            for &z in &spans {
                let mut group = [x, y, z];
                group.sort_unstable();
                let mut end = -2;
                let mut total = 0;
                for (a, b) in group {
                    total += (b - a.max(end)).max(0);
                    end = if flawed { b } else { end.max(b) };
                }
                let union = (-2..3)
                    .filter(|&i| group.iter().any(|&(a, b)| a <= i && i < b))
                    .count();
                run.observe(total, union as i32);
            }
        }
    }
}

fn lower(run: &mut Run, flawed: bool, seq: &mut Vec<i32>) {
    // Python's combinations_with_replacement orders by size, then lexically.
    fn visit(run: &mut Run, flawed: bool, seq: &mut Vec<i32>, size: usize) {
        if seq.len() < size {
            for value in seq.last().copied().unwrap_or(0)..4 {
                seq.push(value);
                visit(run, flawed, seq, size);
                seq.pop();
            }
            return;
        }
        for key in -1..=4 {
            let expected = seq.partition_point(|&v| v < key);
            let (mut left, mut right) = (0, seq.len());
            while left < right {
                let mid = (left + right) / 2;
                if flawed && seq[mid] == key {
                    left = mid;
                    break;
                }
                if seq[mid] < key {
                    left = mid + 1;
                } else {
                    right = mid;
                }
            }
            run.observe(left as i32, expected as i32);
        }
    }
    for size in 0..=5 {
        visit(run, flawed, seq, size);
    }
}
