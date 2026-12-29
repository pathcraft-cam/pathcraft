//! What a running command is doing (M2l.3): the stage of the pipeline a `job.run` is in, for a
//! front end that shows it while the command runs on another thread.
//!
//! A front end that shows progress hands the command a fresh [`Progress`] in [`Ctx::progress`]
//! (as it hands a fresh [`Cancel`](crate::Cancel)) and reads [`Progress::get`] from its own
//! thread; the pipeline reports each stage as it enters it ([`Stage`]): planning operation k of
//! n, linking it, posting, verifying. An operation whose plan came from the session's plan
//! cache (`plan_cache`) is named in [`Snapshot::cached`].
//!
//! Reporting never changes a result: the pipeline only writes the snapshot and never reads it
//! (architecture §10). The default handle ([`Progress::none`]) reports nowhere and costs one
//! branch per stage.
//!
//! [`Ctx::progress`]: crate::Ctx::progress

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The stage of the pipeline a command is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Planning the toolpath of the `k`th (from 1) of the setup's `n` enabled operations,
    /// called `name` (its name, or its id when it has none).
    Plan { k: usize, n: usize, name: String },
    /// Linking the toolpath of operation `k` of `n`.
    Link { k: usize, n: usize, name: String },
    /// Writing the G-code (the post).
    Post,
    /// The oracle's verification of the G-code.
    Verify,
}

impl Stage {
    /// The stage in words: "Planning operation 2 of 5: Roughing", "Verifying the G-code".
    pub fn words(&self) -> String {
        match self {
            Stage::Plan { k, n, name } => format!("Planning operation {k} of {n}: {name}"),
            Stage::Link { k, n, name } => format!("Linking operation {k} of {n}: {name}"),
            Stage::Post => "Writing the G-code".to_owned(),
            Stage::Verify => "Verifying the G-code".to_owned(),
        }
    }
}

/// What a command reported last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub stage: Stage,
    /// The stages done of [`Snapshot::steps`]: one per enabled operation, then the post and
    /// the verification.
    pub step: usize,
    pub steps: usize,
    /// The operations whose plans came from the plan cache so far, in order, by name.
    pub cached: Vec<String>,
}

impl Snapshot {
    /// The share done, from 0 to 1.
    pub fn fraction(&self) -> f32 {
        if self.steps == 0 {
            return 0.0;
        }
        (self.step.min(self.steps) as f32) / (self.steps as f32)
    }
}

/// A command's progress report: cheap to clone (clones share it), safe to read from any thread.
#[derive(Clone, Default)]
pub struct Progress(Option<Arc<Mutex<Option<Snapshot>>>>);

impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Progress").field(&self.get()).finish()
    }
}

impl Progress {
    /// A handle that reports nowhere: what a command gets when nothing shows its progress.
    pub fn none() -> Progress {
        Progress(None)
    }

    /// A handle [`Progress::get`] reads; nothing reported yet.
    pub fn new() -> Progress {
        Progress(Some(Arc::new(Mutex::new(None))))
    }

    /// What was reported last; `None` before the first report, or for [`Progress::none`].
    pub fn get(&self) -> Option<Snapshot> {
        let m = self.0.as_ref()?;
        m.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Changes the report under the lock (nothing for [`Progress::none`]).
    fn update(&self, f: impl FnOnce(&mut Option<Snapshot>)) {
        if let Some(m) = &self.0 {
            f(&mut m.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// Enters `stage`, `step` of `steps` done.
    pub(crate) fn stage(&self, stage: Stage, step: usize, steps: usize) {
        self.update(|s| match s {
            Some(s) => {
                s.stage = stage;
                s.step = step;
                s.steps = steps;
            }
            None => {
                *s = Some(Snapshot {
                    stage,
                    step,
                    steps,
                    cached: Vec::new(),
                });
            }
        });
    }

    /// Enters the post or the verification: the last two steps, after every operation's.
    pub(crate) fn after_ops(&self, stage: Stage) {
        self.update(|s| {
            let ops = s.as_ref().map_or(0, |s| s.steps.saturating_sub(2));
            let step = match stage {
                Stage::Verify => ops.saturating_add(1),
                _ => ops,
            };
            let cached = s.take().map(|s| s.cached).unwrap_or_default();
            *s = Some(Snapshot {
                stage,
                step,
                steps: ops.saturating_add(2),
                cached,
            });
        });
    }

    /// Notes that operation `name`'s plan came from the plan cache.
    pub(crate) fn cached(&self, name: &str) {
        self.update(|s| {
            if let Some(s) = s {
                s.cached.push(name.to_owned());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_reports_nowhere() {
        let p = Progress::none();
        p.stage(Stage::Post, 0, 2);
        assert_eq!(p.get(), None);
    }

    #[test]
    fn stages_count_operations_then_post_and_verify() {
        let p = Progress::new();
        assert_eq!(p.get(), None);
        let name = "rough".to_owned();
        p.stage(
            Stage::Plan {
                k: 1,
                n: 2,
                name: name.clone(),
            },
            0,
            4,
        );
        p.cached("rough");
        p.stage(Stage::Link { k: 1, n: 2, name }, 0, 4);
        p.after_ops(Stage::Post);
        let s = p.get().unwrap();
        assert_eq!((s.step, s.steps), (2, 4));
        assert_eq!(s.cached, ["rough"]);
        p.after_ops(Stage::Verify);
        let s = p.get().unwrap();
        assert_eq!((s.step, s.steps), (3, 4));
        assert_eq!(s.fraction(), 0.75);
        assert_eq!(s.stage.words(), "Verifying the G-code");
    }

    #[test]
    fn a_post_without_operations_is_two_steps() {
        let p = Progress::new();
        p.after_ops(Stage::Post);
        let s = p.get().unwrap();
        assert_eq!((s.step, s.steps), (0, 2));
    }
}
