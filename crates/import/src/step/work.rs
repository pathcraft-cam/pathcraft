//! The import's work budget: a count of the steps PathCraft's tessellation takes (curve and
//! surface evaluations, Newton iterations, triangulation and refinement steps). Architecture
//! §11 forbids wall-clock time below L6, so the limit is a step count, which also makes it
//! deterministic: the same file stops at the same step on every machine.

//!
//! The count also paces the checks of the import's cancellation token (M2e.9): one every
//! [`CHECK_EVERY`] steps, a few milliseconds of work apart.

use super::StepError;
use pathcraft_geom::Cancel;

/// Steps of work between two checks of the cancellation token.
const CHECK_EVERY: u64 = 1 << 16;

pub(super) struct Work {
    used: u64,
    limit: u64,
    cancel: Cancel,
}

impl Work {
    #[cfg(test)]
    pub(super) fn new(limit: u64) -> Self {
        Work::cancellable(limit, Cancel::never())
    }

    /// A budget whose charges check `cancel` now and then; a set token stops the import with
    /// [`StepError::Cancelled`].
    pub(super) fn cancellable(limit: u64, cancel: Cancel) -> Self {
        Work {
            used: 0,
            limit,
            cancel,
        }
    }

    pub(super) fn used(&self) -> u64 {
        self.used
    }

    /// Counts `n` steps; an error once the budget is spent, or once the token is set.
    #[track_caller]
    pub(super) fn charge(&mut self, n: u64) -> Result<(), StepError> {
        let before = self.used;
        self.used = self.used.saturating_add(n);
        if before / CHECK_EVERY != self.used / CHECK_EVERY {
            self.cancel.check().map_err(|_| StepError::Cancelled)?;
        }
        if self.used > self.limit {
            return Err(StepError::TooLarge {
                what: "steps of tessellation work",
                limit: usize::try_from(self.limit).unwrap_or(usize::MAX),
            });
        }
        Ok(())
    }
}
