//! Independent work of one check on several cores, with the same result as on one (architecture
//! §10, §11).
//!
//! Source: fork-join parallelism with work stealing (R. D. Blumofe, C. E. Leiserson,
//! "Scheduling multithreaded computations by work stealing", JACM 46(5), 1999), through the
//! `rayon` crate, used only as an order-preserving map over an index range: every item is a
//! pure function of its index and of data nobody writes meanwhile, and the results come back in
//! index order. Whatever accumulates across items (a maximum with its tie-break, a float sum, a
//! count, the order of findings, a work budget) is evaluated afterwards by the caller,
//! sequentially over the ordered results. So a report is the same function of its input on any
//! number of threads.
//!
//! With the `parallel` feature (on by default) on a native target the items run on rayon's
//! global pool (`RAYON_NUM_THREADS` threads, default one per core) or the pool of an enclosing
//! [`with_threads`]; without it, and on wasm32, where rayon is not a dependency, the same items
//! run in order on the calling thread.
//!
//! **Cancellation.** No item passes a checkpoint: the caller checks its token between the maps,
//! on its own thread, so a run passes the same checkpoints in the same order on any number of
//! threads (the tests that cancel at a counted checkpoint rely on it). The caller keeps each
//! map short enough for that.

/// `f(i)` for every `i` in `0..n`, in index order. Fewer than `min_len` items never leave the
/// calling thread, and no thread takes fewer than `min_len` (at least 1) of them in one piece.
pub fn map<T, F>(n: usize, min_len: usize, f: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync + Send,
{
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        use rayon::prelude::*;
        if n < min_len.saturating_mul(2) {
            return (0..n).map(f).collect();
        }
        (0..n)
            .into_par_iter()
            .with_min_len(min_len.max(1))
            .map(f)
            .collect()
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        let _ = min_len;
        (0..n).map(f).collect()
    }
}

/// `f(i, &mut items[i])` for every item; each item is touched by one thread only. Fewer than
/// two items never leave the calling thread.
pub fn for_each_mut<B, F>(items: &mut [B], f: F)
where
    B: Send,
    F: Fn(usize, &mut B) + Sync + Send,
{
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        use rayon::prelude::*;
        if items.len() < 2 {
            for (i, b) in items.iter_mut().enumerate() {
                f(i, b);
            }
            return;
        }
        items.par_iter_mut().enumerate().for_each(|(i, b)| f(i, b));
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        for (i, b) in items.iter_mut().enumerate() {
            f(i, b);
        }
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

/// The number of threads the maps of this module run on here: the enclosing pool's, 1 without
/// the `parallel` feature or on wasm32. A caller may shape its hand-over by it (how many pieces,
/// whether to hand over at all) as long as its result does not depend on the shape.
pub fn threads() -> usize {
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        rayon::current_num_threads().max(1)
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        1
    }
}

/// Whether the maps of this module can run on several threads in this build (the `parallel`
/// feature on a native target).
pub const PARALLEL: bool = cfg!(all(feature = "parallel", not(target_arch = "wasm32")));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_keeps_the_order_on_any_number_of_threads() {
        let want: Vec<u64> = (0..1000u64).map(|x| x * x + 1).collect();
        for threads in [1, 2, 8] {
            for min_len in [0, 1, 7, 400, 5000] {
                let got = with_threads(threads, || {
                    map(1000, min_len, |i| (i as u64) * (i as u64) + 1)
                })
                .unwrap();
                assert_eq!(got, want, "{threads} threads, pieces of {min_len}");
            }
        }
        assert!(map(0, 1, |i| i).is_empty());
    }

    #[test]
    fn for_each_mut_reaches_every_item_once() {
        for threads in [1, 2, 8] {
            for n in [0usize, 1, 2, 37] {
                let mut items: Vec<(usize, u32)> = vec![(usize::MAX, 0); n];
                with_threads(threads, || {
                    for_each_mut(&mut items, |i, b| {
                        b.0 = i;
                        b.1 += 1;
                    })
                })
                .unwrap();
                let want: Vec<(usize, u32)> = (0..n).map(|i| (i, 1)).collect();
                assert_eq!(items, want, "{threads} threads");
            }
        }
    }
}
