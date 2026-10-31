//! The import's work budget: a count of the steps PathCraft's tessellation takes (curve and
//! surface evaluations, Newton iterations, triangulation and refinement steps). Architecture
//! §11 forbids wall-clock time below L6, so the limit is a step count, which also makes it
//! deterministic: the same file stops at the same step on every machine.

use super::StepError;

pub(super) struct Work {
    used: u64,
    limit: u64,
}

impl Work {
    pub(super) fn new(limit: u64) -> Self {
        Work { used: 0, limit }
    }

    pub(super) fn used(&self) -> u64 {
        self.used
    }

    /// Counts `n` steps; an error once the budget is spent.
    pub(super) fn charge(&mut self, n: u64) -> Result<(), StepError> {
        self.used = self.used.saturating_add(n);
        if self.used > self.limit {
            return Err(StepError::TooLarge {
                what: "steps of tessellation work",
                limit: usize::try_from(self.limit).unwrap_or(usize::MAX),
            });
        }
        Ok(())
    }
}
