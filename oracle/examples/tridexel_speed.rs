//! The tri-dexel sweep's run time against the heightmap's on the M0–M3 corpus (M6.20, D93; not a
//! test, not a default): every corpus job 01–20 runs once with the tri-dexel stock beside the
//! heightmap at the owner's cell ([`sweep_log`]), and its feed moves and rapids are then
//! replayed on each model alone, so the times are the sweeps' and nothing else's. The tri-dexel
//! replays on one thread and on the default pool; both end in the same stock, which it checks.
//! Each replay runs `REPEAT` times (default 3) and the shortest counts, against the noise of a
//! shared machine.
//!
//! Run: `cargo run -p pathcraft-oracle --release --example tridexel_speed [jobs...]`, with
//! `RAYON_NUM_THREADS` for the pool. It writes nothing.

#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/corpus/mod.rs"]
mod corpus;

use corpus::*;
use pathcraft_geom::Cancel;
use pathcraft_oracle::SweepLog;
use pathcraft_oracle::SweepMove;
use pathcraft_oracle::par;
use pathcraft_oracle::sweep_log;
use pathcraft_oracle::tridexel::TriDexel;
use std::hint::black_box;
use std::time::Duration;
use std::time::Instant;

fn m0_to_m3(name: &str) -> bool {
    name.get(..2)
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=20).contains(&n))
}

// A measurement printed for people, never an output path (architecture §10).
#[allow(clippy::disallowed_methods)]
fn heightmap(log: &SweepLog) -> Duration {
    let mut hm = log.heightmap.clone();
    let t = Instant::now();
    for m in &log.moves {
        match *m {
            SweepMove::Feed { cutter, seg, grow } => {
                let _ = black_box(hm.cut(&cutter, &seg, 0, grow));
            }
            SweepMove::Rapid {
                cutter,
                seg,
                sweep,
                noise,
            } => {
                let _ = black_box(hm.rapid_contact(&cutter, &seg, sweep, noise));
            }
        }
    }
    t.elapsed()
}

#[allow(clippy::disallowed_methods)]
fn tri_dexel(log: &SweepLog) -> (Duration, TriDexel) {
    let mut td = log.tri_dexel.clone();
    let t = Instant::now();
    for m in &log.moves {
        match *m {
            SweepMove::Feed { cutter, seg, grow } => {
                let _ = black_box(td.cut(&cutter, &seg, grow));
            }
            SweepMove::Rapid {
                cutter,
                seg,
                sweep,
                noise,
            } => {
                let _ = black_box(td.rapid_contact(&cutter, &seg, sweep, noise));
            }
        }
    }
    (t.elapsed(), td)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

// A measurement printed for people, never an output path (architecture §10).
#[allow(clippy::disallowed_methods)]
fn main() {
    let only: Vec<String> = std::env::args().skip(1).collect();
    let (mut sh, mut s1, mut sn) = (0.0, 0.0, 0.0);
    println!(
        "{:<28} {:>7} {:>9} {:>11} {:>11} {:>11} {:>6} {:>6}",
        "job", "moves", "rays", "heightmap", "tri 1 thr", "tri pool", "1/hm", "pool/hm"
    );
    for job in corpus_jobs() {
        if job.laser || !m0_to_m3(&job.name) {
            continue;
        }
        if !only.is_empty() && !only.iter().any(|o| job.name.starts_with(o.as_str())) {
            continue;
        }
        let Some(log) = sweep_log(&job.files, &job.input, &Cancel::never()).unwrap() else {
            println!("{}: no tri-dexel stock", job.name);
            continue;
        };
        let repeat: usize = std::env::var("REPEAT")
            .ok()
            .and_then(|r| r.parse().ok())
            .unwrap_or(3)
            .max(1);
        let best = |f: &dyn Fn() -> (Duration, Option<TriDexel>)| {
            let mut out = f();
            for _ in 1..repeat {
                let next = f();
                if next.0 < out.0 {
                    out = next;
                }
            }
            out
        };
        let (h, _) = best(&|| (heightmap(&log), None));
        let (one, a) = best(&|| {
            let (t, m) = par::with_threads(1, || tri_dexel(&log)).unwrap();
            (t, Some(m))
        });
        let (pool, b) = best(&|| {
            let (t, m) = tri_dexel(&log);
            (t, Some(m))
        });
        assert!(
            a == b,
            "{}: the pool's stock differs from one thread's",
            job.name
        );
        let (h, one, pool) = (ms(h), ms(one), ms(pool));
        println!(
            "{:<28} {:>7} {:>9} {:>9.1}ms {:>9.1}ms {:>9.1}ms {:>6.2} {:>6.2}",
            job.name,
            log.moves.len(),
            log.tri_dexel.rays(),
            h,
            one,
            pool,
            one / h,
            pool / h
        );
        sh += h;
        s1 += one;
        sn += pool;
    }
    println!(
        "{:<28} {:>7} {:>9} {:>9.1}ms {:>9.1}ms {:>9.1}ms {:>6.2} {:>6.2}  ({} threads in the pool)",
        "total",
        "",
        "",
        sh,
        s1,
        sn,
        s1 / sh,
        sn / sh,
        par::threads()
    );
}
