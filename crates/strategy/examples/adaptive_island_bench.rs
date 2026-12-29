//! Benchmark of adaptive planning around a round island: how long `adaptive::plan_with_report`
//! takes on one level of a pocket with a round island.
//!
//! ```sh
//! cargo run --release -p pathcraft-strategy --example adaptive_island_bench -- [first..last]
//! ```
//!
//! Without an argument it plans a 60 × 50 mm pocket around an island of 16 mm with tools of 4,
//! 6 and 8 mm at the defaults. With a range of seeds it plans a random pocket per seed (tool 4
//! to 8 mm, target 40° to 90°, stepover 0.05 to 0.25, pocket 20–50 × 15–40 mm, island from 3 mm
//! across) on four threads and prints the slowest last. Each line ends with a hash of every bit
//! of the plan's chains, so two builds can be compared for the same output.
// Timing a benchmark is what wall-clock time is for here; nothing it measures reaches output.
// The random parameters need no determinism across platforms either.
#![allow(clippy::disallowed_methods)]

use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_strategy::Context;
use pathcraft_strategy::Plan;
use pathcraft_strategy::adaptive::Adaptive;
use pathcraft_strategy::adaptive::plan_with_report;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Instant;

type Failure = Box<dyn std::error::Error>;

/// A pocket of `w` × `h` mm around a round island of radius `r` at (`cx`, `cy`), 1.5 mm deep,
/// for a flat tool of diameter `d`.
fn pocket(d: f64, w: f64, h: f64, r: f64, cx: f64, cy: f64) -> Result<Context, Failure> {
    let v = Vec2::new;
    let outer = Polyline::new(
        [v(0.0, 0.0), v(w, 0.0), v(w, h), v(0.0, h)]
            .map(Vertex::line)
            .to_vec(),
        true,
    )?;
    let island = Polyline::new(
        vec![
            Vertex::arc(v(cx + r, cy), 1.0),
            Vertex::arc(v(cx - r, cy), 1.0),
        ],
        true,
    )?;
    Ok(Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: Tool {
            number: 1,
            name: "flat".into(),
            cutter: Cutter::Flat { d },
            measured_d: None,
            flute_length: 20.0,
            shank_d: d,
            stickout: 30.0,
            gauge_length: 70.0,
            flutes: 2,
            center_cutting: true,
            max_ramp_angle: None,
            holder: vec![],
        },
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-10.0, -10.0, -21.0),
            max: Vec3::new(w + 10.0, h + 10.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights {
            bottom: Some(-1.5),
            ..Heights::default()
        },
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: 5.0,
        planar: Some(vec![outer, island]),
        solid: None,
        select: Selection::All,
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
        part_edges: None,
    })
}

/// The parameters, the pocket and their description for `seed` (xorshift64).
fn random(seed: u64) -> Result<(Adaptive, Context, String), Failure> {
    let mut state = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(0xD1B5_4A32_D192_ED03);
    let mut next = move |lo: f64, hi: f64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        lo + (hi - lo) * ((state >> 11) as f64 / (1u64 << 53) as f64)
    };
    let d = next(4.0, 8.0).round();
    let stepover = next(0.05, 0.25);
    let straight = (1.0 - 2.0 * stepover).acos().to_degrees();
    let target = next((straight + 3.0).max(40.0), 90.0);
    let (w, h) = (next(20.0, 50.0).round(), next(15.0, 40.0).round());
    let r = next(1.5, 0.3 * w.min(h));
    let (cx, cy) = (next(r + 1.0, w - r - 1.0), next(r + 1.0, h - r - 1.0));
    let a = Adaptive {
        target_engagement_deg: target,
        stepover,
        ..Adaptive::for_tool(d)
    };
    let what = format!(
        "seed {seed}: tool {d}, target {target:.1}, stepover {stepover:.3}, {w} x {h}, \
         island r {r:.2} at {cx:.2} {cy:.2}"
    );
    Ok((a, pocket(d, w, h, r, cx, cy)?, what))
}

/// A hash (FNV-1a) of every bit of a plan's chains.
fn hash(plan: &Plan) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for chain in &plan.toolpath.chains {
        eat(chain.points.len() as u64);
        for p in &chain.points {
            eat(p.x.to_bits());
            eat(p.y.to_bits());
            eat(p.z.to_bits());
        }
        // The shortest text that reads back as the same numbers.
        for b in format!("{:?}{:?}", chain.bends, chain.feed_scale).bytes() {
            eat(u64::from(b));
        }
    }
    h
}

/// Plans `c` with `a`: the seconds it took and what came of it.
fn timed(a: &Adaptive, c: &Context) -> (f64, String) {
    let start = Instant::now();
    let out = plan_with_report(a, c);
    let seconds = start.elapsed().as_secs_f64();
    let outcome = match out {
        Ok((plan, report)) => format!(
            "{} chains, {} loops, max {:.2}°, {:016x}",
            plan.toolpath.chains.len(),
            report.loops,
            report.max_engagement_deg,
            hash(&plan)
        ),
        Err(e) => format!("error {}", e.code),
    };
    (seconds, outcome)
}

fn main() -> Result<(), Failure> {
    let Some(range) = std::env::args().nth(1) else {
        for d in [4.0, 6.0, 8.0] {
            let c = pocket(d, 60.0, 50.0, 8.0, 30.0, 25.0)?;
            let (seconds, outcome) = timed(&Adaptive::for_tool(d), &c);
            println!("{seconds:7.2} s; tool {d}: {outcome}");
        }
        return Ok(());
    };
    let (first, last) = range
        .split_once("..")
        .ok_or("the seeds are a range, first..last")?;
    let seeds: Vec<u64> = (first.parse()?..last.parse()?).collect();
    let next = AtomicUsize::new(0);
    let lines = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(&seed) = seeds.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let line = match random(seed) {
                        Ok((a, c, what)) => {
                            let (seconds, outcome) = timed(&a, &c);
                            (seconds, format!("{seconds:7.2} s; {what}: {outcome}"))
                        }
                        Err(e) => (0.0, format!("   0.00 s; seed {seed}: {e}")),
                    };
                    if let Ok(mut lines) = lines.lock() {
                        lines.push(line);
                    }
                }
            });
        }
    });
    let mut lines = lines
        .into_inner()
        .map_err(|_| "a planning thread panicked")?;
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = lines.iter().map(|l| l.0).sum();
    for (_, line) in &lines {
        println!("{line}");
    }
    println!("{total:7.2} s for {} plans", lines.len());
    Ok(())
}
