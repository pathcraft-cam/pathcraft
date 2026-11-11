//! Cooperative cancellation of a long command (M2e.9, architecture §9).
//!
//! A front end hands a command a [`Cancel`] token and may set it from another thread while the
//! command runs; the command's code checks it at checkpoints ([`Cancel::check`]) and, once it
//! is set, returns [`Cancelled`] (the error code [`CANCELLED`]) instead of going on. The token
//! lives here, in the lowest layer, so that every crate on a command's path (import, strategy,
//! linking, post, engine) can take it; it uses only an atomic flag and builds for
//! `wasm32-unknown-unknown` like the rest of the crate.
//!
//! Checking a token never changes a result: a check only reads the flag and either goes on or
//! stops, so an uncancelled run computes exactly what it computes without checks (architecture
//! §10). The default token ([`Cancel::never`]) is never set and costs one branch per check.
//!
//! A stretch of work that cannot check the token (the oracle, which shares no code with the
//! generators, D33) is marked with [`Cancel::unchecked`], so a front end can say truthfully that a
//! cancel takes effect only after it ([`Cancel::unchecked_now`]).
//!
//! Two constructors serve tests and measurements and never a front end's user: [`Cancel::after`]
//! sets itself at a given checkpoint, deterministically, and [`Cancel::with_probe`] calls a
//! function at every checkpoint with the checkpoint's place in the source, so a measurement can
//! time the gaps between checkpoints (the latency of a cancel).

use std::fmt;
use std::panic::Location;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

/// The error code of a command stopped by its cancellation token.
pub const CANCELLED: &str = "cancelled";

/// A function called at every checkpoint with its place in the source ([`Cancel::with_probe`]).
pub type Probe = Arc<dyn Fn(&'static Location<'static>) + Send + Sync>;

/// A command's cancellation token: cheap to clone (clones share the flag), safe to set from any
/// thread.
#[derive(Clone, Default)]
pub struct Cancel(Option<Arc<Inner>>);

struct Inner {
    set: AtomicBool,
    /// Checkpoints passed so far.
    checks: AtomicU64,
    /// The checkpoint at which the token sets itself ([`Cancel::after`]); `u64::MAX`: none.
    at: u64,
    probe: Option<Probe>,
    /// The stretch without checkpoints under way ([`Cancel::unchecked`]).
    unchecked: Mutex<Option<&'static str>>,
}

/// While it lives, the token's command runs a stretch that checks no token
/// ([`Cancel::unchecked`]).
pub struct Unchecked<'a>(&'a Cancel);

impl Drop for Unchecked<'_> {
    fn drop(&mut self) {
        self.0.mark(None);
    }
}

/// What a checkpoint returns once its token is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cancelled")
    }
}

impl std::error::Error for Cancelled {}

impl Cancel {
    /// A token that is never set: what a command gets when nothing can cancel it.
    pub fn never() -> Cancel {
        Cancel(None)
    }

    /// A token [`Cancel::set`] can set.
    pub fn new() -> Cancel {
        Cancel::with(u64::MAX, None)
    }

    /// A token that sets itself at its checkpoint number `n` (0 is the first), as if it had been
    /// set just before: deterministic, for tests.
    pub fn after(n: u64) -> Cancel {
        Cancel::with(n, None)
    }

    /// A token that calls `probe` at every checkpoint with the checkpoint's place in the
    /// source, before it reads the flag: for measuring how far apart checkpoints are.
    pub fn with_probe(probe: Probe) -> Cancel {
        Cancel::with(u64::MAX, Some(probe))
    }

    fn with(at: u64, probe: Option<Probe>) -> Cancel {
        Cancel(Some(Arc::new(Inner {
            set: AtomicBool::new(false),
            checks: AtomicU64::new(0),
            at,
            probe,
            unchecked: Mutex::new(None),
        })))
    }

    fn mark(&self, what: Option<&'static str>) {
        if let Some(i) = &self.0 {
            // A poisoned lock still holds a valid marker.
            *i.unchecked.lock().unwrap_or_else(|e| e.into_inner()) = what;
        }
    }

    /// Marks the stretch of work until the guard drops as one that checks no token: `what` says
    /// what it is ("verification"). A cancel set meanwhile takes effect at the first checkpoint
    /// after it.
    pub fn unchecked(&self, what: &'static str) -> Unchecked<'_> {
        self.mark(Some(what));
        Unchecked(self)
    }

    /// The stretch without checkpoints under way, if any ([`Cancel::unchecked`]).
    pub fn unchecked_now(&self) -> Option<&'static str> {
        let i = self.0.as_ref()?;
        *i.unchecked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asks the command that holds this token (or a clone of it) to stop at its next
    /// checkpoint. Setting it again, or after the command ended, does nothing.
    pub fn set(&self) {
        if let Some(i) = &self.0 {
            i.set.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the token has been set; reading it is no checkpoint.
    pub fn is_set(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|i| i.set.load(Ordering::Relaxed))
    }

    /// How many checkpoints the token has passed (0 for [`Cancel::never`]).
    pub fn checks(&self) -> u64 {
        self.0
            .as_ref()
            .map_or(0, |i| i.checks.load(Ordering::Relaxed))
    }

    /// A checkpoint: `Err(Cancelled)` once the token is set, else `Ok` and the command goes on.
    #[track_caller]
    pub fn check(&self) -> Result<(), Cancelled> {
        let Some(i) = &self.0 else {
            return Ok(());
        };
        if let Some(p) = &i.probe {
            p(Location::caller());
        }
        let n = i.checks.fetch_add(1, Ordering::Relaxed);
        if n >= i.at {
            i.set.store(true, Ordering::Relaxed);
        }
        if i.set.load(Ordering::Relaxed) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

impl fmt::Debug for Cancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            None => write!(f, "Cancel::never"),
            Some(i) => f
                .debug_struct("Cancel")
                .field("set", &i.set.load(Ordering::Relaxed))
                .field("checks", &i.checks.load(Ordering::Relaxed))
                .finish(),
        }
    }
}

/// Tokens are not part of what a value means: any two compare equal, so a value holding one
/// (a strategy's `Context`) compares by its data.
impl PartialEq for Cancel {
    fn eq(&self, _: &Cancel) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn never_is_never_set() {
        let c = Cancel::never();
        c.set();
        assert!(!c.is_set());
        assert_eq!(c.check(), Ok(()));
        assert_eq!(c.checks(), 0);
        assert_eq!(Cancel::default().check(), Ok(()));
    }

    #[test]
    fn a_set_token_stops_every_clone() {
        let c = Cancel::new();
        let d = c.clone();
        assert_eq!(d.check(), Ok(()));
        c.set();
        assert!(d.is_set());
        assert_eq!(d.check(), Err(Cancelled));
        assert_eq!(d.check(), Err(Cancelled));
        assert_eq!(c.checks(), 3);
    }

    #[test]
    fn after_sets_itself_at_its_checkpoint() {
        let c = Cancel::after(2);
        assert_eq!(c.check(), Ok(()));
        assert_eq!(c.check(), Ok(()));
        assert!(!c.is_set());
        assert_eq!(c.check(), Err(Cancelled));
        assert!(c.is_set());
        assert_eq!(Cancel::after(0).check(), Err(Cancelled));
    }

    #[test]
    fn the_probe_sees_each_checkpoint_where_it_is() {
        let seen: Arc<Mutex<Vec<u32>>> = Arc::default();
        let s = Arc::clone(&seen);
        let c = Cancel::with_probe(Arc::new(move |at| {
            assert!(at.file().ends_with("cancel.rs"));
            s.lock().unwrap().push(at.line());
        }));
        c.check().unwrap();
        c.check().unwrap();
        let lines = seen.lock().unwrap().clone();
        assert_eq!(lines.len(), 2);
        assert!(lines[0] < lines[1]);
    }

    #[test]
    fn an_unchecked_stretch_is_marked_while_it_runs() {
        let c = Cancel::new();
        let d = c.clone();
        assert_eq!(d.unchecked_now(), None);
        {
            let _g = c.unchecked("verification");
            assert_eq!(d.unchecked_now(), Some("verification"));
        }
        assert_eq!(d.unchecked_now(), None);
        let n = Cancel::never();
        let _g = n.unchecked("verification");
        assert_eq!(n.unchecked_now(), None);
    }

    #[test]
    fn set_from_another_thread() {
        let c = Cancel::new();
        let d = c.clone();
        std::thread::spawn(move || d.set()).join().unwrap();
        assert_eq!(c.check(), Err(Cancelled));
    }
}
