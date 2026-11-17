//! Independent work of a strategy on several cores, with the same result as on one (M2e.12,
//! architecture §10, §11).
//!
//! Source: fork-join parallelism with work stealing (R. D. Blumofe, C. E. Leiserson,
//! "Scheduling multithreaded computations by work stealing", JACM 46(5), 1999), through the
//! `rayon` crate, used only as an order-preserving map: every item is a pure function of its
//! input, the results come back in the items' order, and whatever accumulates across items (a
//! budget, a count, the order of diagnostics, a float sum) is evaluated afterwards by the caller,
//! sequentially over the ordered results. So the output is the same function of the input on any
//! number of threads.
//!
//! With the `parallel` feature (on by default) on a native target the items run on rayon's
//! global pool (`RAYON_NUM_THREADS` threads, default one per core) or the pool of an enclosing
//! [`with_threads`]; without it, and on wasm32, where rayon is not a dependency, the same items
//! run in order on the calling thread.
//!
//! **Errors and cancellation.** A caller's sequential loop stops at its first error. In
//! [`map_until`] an item whose result stops that loop lets the items after it be left out, so a
//! failing or cancelled operation does not finish work nobody uses; every item before the first
//! stopping one still runs, so the caller finds the same first error as the sequential loop. On
//! one thread (`with_threads(1, …)`, or without the feature) the items run strictly in order and
//! none after a stopping one starts, so the checkpoints a cancelled run passes are exactly those
//! of the sequential loop (the tests that cancel at a counted checkpoint rely on it).

/// `f` of every item, in the items' order.
pub fn map<I, T, F>(items: &[I], f: F) -> Vec<T>
where
    I: Sync,
    T: Send,
    F: Fn(&I) -> T + Sync + Send,
{
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        use rayon::prelude::*;
        items.par_iter().map(f).collect()
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        items.iter().map(f).collect()
    }
}

/// `f` of every item in the items' order, except that once a result `stops` (it ends the
/// caller's sequential loop), the items after it may be left out (`None`). Every item before the
/// first stopping one is `Some`, and so is that one.
pub fn map_until<I, T, F, S>(items: &[I], f: F, stops: S) -> Vec<Option<T>>
where
    I: Sync,
    T: Send,
    F: Fn(&I) -> T + Sync + Send,
    S: Fn(&T) -> bool + Sync + Send,
{
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        use rayon::prelude::*;
        use std::sync::atomic::AtomicUsize;
        use std::sync::atomic::Ordering;
        // The first stopping item found so far. Only stopping items lower it, so no item before
        // the first stopping one in order is ever left out.
        let first = AtomicUsize::new(usize::MAX);
        items
            .par_iter()
            .enumerate()
            .map(|(i, item)| {
                if i > first.load(Ordering::Relaxed) {
                    return None;
                }
                let t = f(item);
                if stops(&t) {
                    first.fetch_min(i, Ordering::Relaxed);
                }
                Some(t)
            })
            .collect()
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        let mut stopped = false;
        items
            .iter()
            .map(|item| {
                if stopped {
                    return None;
                }
                let t = f(item);
                stopped = stops(&t);
                Some(t)
            })
            .collect()
    }
}

/// Runs `f` with the maps of this module on a pool of `threads` threads (at least 1) instead of
/// the global one: 1 runs every item strictly in order. For tests and measurements; without the
/// `parallel` feature (or on wasm32) it just runs `f`. An error when the pool cannot be built.
pub fn with_threads<R, F>(threads: usize, f: F) -> Result<R, String>
where
    R: Send,
    F: FnOnce() -> R + Send,
{
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(pool.install(f))
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        let _ = threads;
        Ok(f())
    }
}

/// Whether the maps of this module can run on several threads in this build (the `parallel`
/// feature on a native target).
pub const PARALLEL: bool = cfg!(all(feature = "parallel", not(target_arch = "wasm32")));

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn map_keeps_the_order_on_any_number_of_threads() {
        let items: Vec<u64> = (0..1000).collect();
        let want: Vec<u64> = items.iter().map(|x| x * x + 1).collect();
        for n in [1, 2, 8] {
            let got = with_threads(n, || map(&items, |x| x * x + 1)).unwrap();
            assert_eq!(got, want, "{n} threads");
        }
        assert!(map(&[] as &[u8], |x| *x).is_empty());
    }

    #[test]
    fn map_until_keeps_every_item_up_to_the_first_stop() {
        let items: Vec<u32> = (0..500).collect();
        for n in [1, 2, 8] {
            let got = with_threads(n, || {
                map_until(
                    &items,
                    |&x| if x % 97 == 96 { Err(x) } else { Ok(x) },
                    Result::is_err,
                )
            })
            .unwrap();
            assert_eq!(got.len(), items.len());
            // Every item before the first stop, and the stop itself, ran.
            for (i, r) in got.iter().enumerate().take(97) {
                let want = if i == 96 { Err(96) } else { Ok(i as u32) };
                assert_eq!(r.as_ref(), Some(&want), "{n} threads, item {i}");
            }
            // The items after it ran or were left out; those that ran are right.
            for (i, r) in got.iter().enumerate().skip(97) {
                if let Some(Ok(v) | Err(v)) = r {
                    assert_eq!(*v, i as u32, "{n} threads");
                }
            }
        }
    }

    /// On one thread the items run in order and none after a stopping one starts: what the
    /// counted cancellation tests need.
    #[test]
    fn one_thread_runs_in_order_and_stops_at_the_first_stop() {
        let items: Vec<u32> = (0..300).collect();
        let seen = Mutex::new(Vec::new());
        let got = with_threads(1, || {
            map_until(
                &items,
                |&x| {
                    seen.lock().unwrap().push(x);
                    x == 150
                },
                |&stop| stop,
            )
        })
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), (0..=150).collect::<Vec<_>>());
        assert!(got.iter().take(151).all(Option::is_some));
        assert!(got.iter().skip(151).all(Option::is_none));
    }

    #[test]
    fn several_threads_are_used_when_the_feature_is_on() {
        if !PARALLEL {
            return;
        }
        let threads = Mutex::new(std::collections::BTreeSet::new());
        let items: Vec<u32> = (0..64).collect();
        with_threads(4, || {
            map(&items, |_| {
                // Long enough that the other workers steal some items.
                std::thread::sleep(std::time::Duration::from_millis(5));
                threads
                    .lock()
                    .unwrap()
                    .insert(format!("{:?}", std::thread::current().id()));
            })
        })
        .unwrap();
        assert!(threads.lock().unwrap().len() > 1);
    }
}

/// Checks for the strategies' tests: the same plan on any number of threads, and a cancel at a
/// counted checkpoint that stops exactly there on one thread.
#[cfg(test)]
pub(crate) mod testing {
    use crate::Context;
    use crate::Plan;
    use crate::StrategyError;
    use crate::code;
    use pathcraft_geom::Cancel;
    use std::sync::Arc;
    use std::sync::Mutex;

    /// `plan` on pools of 1, 2 and 8 threads: the three results are equal, and returned.
    pub fn same_on_any_threads(
        plan: impl Fn() -> Result<Plan, StrategyError> + Send + Sync,
    ) -> Result<Plan, StrategyError> {
        let runs: Vec<Result<Plan, StrategyError>> = [1, 2, 8]
            .into_iter()
            .map(|n| super::with_threads(n, &plan).unwrap())
            .collect();
        for (n, r) in [2, 8].into_iter().zip(&runs[1..]) {
            assert!(*r == runs[0], "{n} threads differ from one");
        }
        runs.into_iter().next().unwrap()
    }

    /// On one thread: counts the checkpoints of `plan` with `ctx`, then cancels at a spread of
    /// them (every one of the first few), each run stopping with `cancelled` having passed exactly that many plus the one
    /// that stopped it; one past the last, the plan is whole. Returns the count.
    pub fn cancels_where_counted(
        ctx: &Context,
        plan: impl Fn(&Context) -> Result<Plan, StrategyError> + Send + Sync,
    ) -> u64 {
        super::with_threads(1, || {
            let mut c = ctx.clone();
            c.cancel = Cancel::new();
            let whole = plan(&c).unwrap();
            let n = c.cancel.checks();
            assert!(n > 4, "{n} checkpoints");
            // The first few, about a dozen spread over the rest, and the last.
            let step = usize::try_from(n / 12).unwrap().max(1);
            let picks: Vec<u64> = (0..4).chain((4..n).step_by(step)).chain([n - 1]).collect();
            for k in picks {
                c.cancel = Cancel::after(k);
                let e = plan(&c).unwrap_err();
                assert_eq!(e.code, code::CANCELLED, "at checkpoint {k}");
                assert_eq!(c.cancel.checks(), k + 1, "at checkpoint {k}");
            }
            c.cancel = Cancel::after(n);
            assert_eq!(plan(&c).unwrap(), whole);
            n
        })
        .unwrap()
    }

    /// On one thread: the checkpoints of `plan` with `ctx` whose place in the source is a file
    /// ending in one of `files` (`/` separated), which must be reached. A cancel at a spread of
    /// them (the first, the last and about a dozen between) stops the plan with `cancelled`
    /// having passed exactly that many checkpoints plus the one that stopped it, and the retry
    /// after them with a token that is never set equals the plan without a token. Returns the places of
    /// those checkpoints (`file:line`), in order.
    pub fn cancels_inside(
        ctx: &Context,
        files: &[&str],
        plan: impl Fn(&Context) -> Result<Plan, StrategyError> + Send + Sync,
    ) -> Vec<String> {
        super::with_threads(1, || {
            let mut c = ctx.clone();
            c.cancel = Cancel::never();
            let plain = plan(&c).unwrap();
            let seen: Arc<Mutex<Vec<String>>> = Arc::default();
            let s = Arc::clone(&seen);
            c.cancel = Cancel::with_probe(Arc::new(move |at| {
                let file = at.file().replace('\\', "/");
                s.lock().unwrap().push(format!("{file}:{}", at.line()));
            }));
            assert!(plan(&c).unwrap() == plain, "a token changed the plan");
            let seen = seen.lock().unwrap().clone();
            let in_files = |place: &str| {
                let file = place.rsplit_once(':').map_or(place, |(f, _)| f);
                files.iter().any(|w| file.ends_with(w))
            };
            let inside: Vec<u64> = (0..seen.len())
                .filter(|&k| in_files(&seen[k]))
                .map(|k| k as u64)
                .collect();
            assert!(!inside.is_empty(), "no checkpoint in {files:?}");
            let step = (inside.len() / 12).max(1);
            let mut picks: Vec<u64> = inside.iter().step_by(step).copied().collect();
            picks.extend(inside.last());
            picks.dedup();
            for k in picks {
                c.cancel = Cancel::after(k);
                let e = plan(&c).unwrap_err();
                assert_eq!(e.code, code::CANCELLED, "at checkpoint {k}");
                assert_eq!(c.cancel.checks(), k + 1, "at checkpoint {k}");
            }
            c.cancel = Cancel::never();
            assert!(plan(&c).unwrap() == plain, "the retry");
            seen.into_iter().filter(|p| in_files(p)).collect()
        })
        .unwrap()
    }
}
