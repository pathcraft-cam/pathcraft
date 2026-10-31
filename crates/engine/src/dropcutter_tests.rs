//! Drop-cutter raster finishing (M3.7) end to end, before its operation kind exists (M3.10):
//! the strategy planned on a job's context, linked, posted and judged by the oracle like
//! `job.run` does, on a hemisphere R25 on a block generated here (the M3 exit criterion's
//! geometry: ball R3, stepover 1.0 mm).

use crate::commands;
use crate::load::JobSource;
use crate::load::PartGeom;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use crate::tests::ctx_with;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::Item;
use pathcraft_ir::OpRef;
use pathcraft_ir::SpindleDir;
use pathcraft_job::FacingPattern;
use pathcraft_linking::LinkParams;
use pathcraft_mesh::Mesh;
use pathcraft_strategy::dropcutter;
use serde_json::json;

/// A hemisphere of radius `r` on the top (z = `zb`) of the block `[-half, half]² × [0, zb]`,
/// faces outwards. Its rings lie at the polar angles `phis` above the equator (the first 0,
/// increasing, below π/2), each with as many points as keep its edges about `edge` long; rings
/// of different counts are joined by a zipper of triangles.
fn dome(r: f64, zb: f64, half: f64, phis: &[f64], edge: f64) -> Mesh {
    let mut vs: Vec<Vec3> = Vec::new();
    let mut ts: Vec<[u32; 3]> = Vec::new();
    let v = |p: Vec3, vs: &mut Vec<Vec3>| {
        vs.push(p);
        (vs.len() - 1) as u32
    };
    let ang = |i: usize, n: usize| 2.0 * m::PI * (i % n) as f64 / n as f64;
    let ring: Vec<Vec<u32>> = phis
        .iter()
        .map(|&phi| {
            let (rr, z) = (r * m::cos(phi), zb + r * m::sin(phi));
            let n = ((2.0 * m::PI * rr / edge).ceil() as usize)
                .div_ceil(8)
                .max(1)
                * 8;
            (0..n)
                .map(|i| {
                    let a = ang(i, n);
                    v(Vec3::new(rr * m::cos(a), rr * m::sin(a), z), &mut vs)
                })
                .collect()
        })
        .collect();
    let apex = v(Vec3::new(0.0, 0.0, zb + r), &mut vs);
    let ns = 64;
    let square = |i: usize, z: f64| {
        let (c, s) = (m::cos(ang(i, ns)), m::sin(ang(i, ns)));
        let k = half / c.abs().max(s.abs());
        let snap = |x: f64| {
            if (x.abs() - half).abs() < 1e-9 {
                half * x.signum()
            } else {
                x
            }
        };
        Vec3::new(snap(c * k), snap(s * k), z)
    };
    let top: Vec<u32> = (0..ns).map(|i| v(square(i, zb), &mut vs)).collect();
    let low: Vec<u32> = (0..ns).map(|i| v(square(i, 0.0), &mut vs)).collect();
    let centre = v(Vec3::new(0.0, 0.0, 0.0), &mut vs);
    // Joins loop `a` to loop `b` (both by increasing angle from 0), `b` on the left of `a`'s
    // direction of travel seen from outside.
    let zip = |a: &[u32], b: &[u32], ts: &mut Vec<[u32; 3]>| {
        let (na, nb) = (a.len(), b.len());
        let (mut i, mut j) = (0, 0);
        while i < na || j < nb {
            let next_a = if i < na {
                (i + 1) as f64 / na as f64
            } else {
                f64::INFINITY
            };
            let next_b = if j < nb {
                (j + 1) as f64 / nb as f64
            } else {
                f64::INFINITY
            };
            if next_a <= next_b {
                ts.push([a[i % na], a[(i + 1) % na], b[j % nb]]);
                i += 1;
            } else {
                ts.push([a[i % na], b[(j + 1) % nb], b[j % nb]]);
                j += 1;
            }
        }
    };
    for k in 0..ring.len() - 1 {
        zip(&ring[k], &ring[k + 1], &mut ts);
    }
    zip(&top, &ring[0], &mut ts);
    let last = &ring[ring.len() - 1];
    for i in 0..last.len() {
        ts.push([last[i], last[(i + 1) % last.len()], apex]);
    }
    for i in 0..ns {
        let j = (i + 1) % ns;
        ts.push([low[i], low[j], top[j]]);
        ts.push([low[i], top[j], top[i]]);
        ts.push([centre, low[j], low[i]]);
    }
    Mesh::new(vs, ts).unwrap()
}

/// Rings every `coarse` radians from the equator up to `fine_from` below the apex, then every
/// `fine` radians: a mesh close to the sphere where the ball touches it near the top.
fn phis(coarse: f64, fine_from: f64, fine: f64) -> Vec<f64> {
    let top = m::PI / 2.0;
    let mut out = Vec::new();
    let split = top - fine_from;
    let n = (split / coarse).ceil() as usize;
    for k in 0..n {
        out.push(split * k as f64 / n as f64);
    }
    let n = (fine_from / fine).round() as usize;
    for k in 0..n {
        out.push(split + fine_from * k as f64 / n as f64);
    }
    out
}

#[test]
fn ball_raster_on_the_top_of_a_hemisphere_passes_the_oracle_with_its_scallop_in_the_band() {
    // The stock over the top of the dome only, 9 x 11 mm: the band's region and the passes
    // beside it, in about a minute.
    let r = hemisphere_raster([4.5, 5.5]);
    assert!(r.coverage >= 99.0, "{}", r.coverage);
}

#[test]
#[ignore = "about 25 minutes: the oracle sweeps the whole hemisphere (M3.11's corpus part takes it over)"]
fn ball_raster_on_the_whole_hemisphere_passes_the_oracle_with_its_scallop_in_the_band() {
    // The M3 exit criterion's setup: the stock over the whole block. The coverage within the
    // flat floor's scallop is reported, not asserted: the scallop grows on the flanks that
    // slope across the passes (effective stepover s / cos θ).
    hemisphere_raster([30.0, 30.0]);
}

/// What the end-to-end run measured.
struct Measured {
    coverage: f64,
}

/// A ball R3 raster at stepover 1.0 over a hemisphere R25 on a block 60 x 60 mm, the stock the
/// box `[-w, w] x [-h, h] x [0, 36]` about its axis (`extent` = `[w, h]`), judged by the
/// oracle: no gouge, and the measured scallop near the top in the band of oracle.md §3.
fn hemisphere_raster(extent: [f64; 2]) -> Measured {
    let (rho, ball_r, s) = (25.0f64, 3.0f64, 1.0f64);
    let half = 30.0;
    let [ew, eh] = extent;
    let stl = pathcraft_mesh::stl::write_binary(&dome(
        rho,
        10.0,
        half,
        &phis(m::PI / 64.0, 0.3, 0.02),
        0.5,
    ));
    let hash = sha256::hex(&stl);
    let job = commands::job::example_job_with(|v| {
        v["meta"]["name"] = json!("dome");
        v["parts"][0]["source"] = json!({ "path": "dome.stl", "sha256": hash, "format": "stl" });
        v["tools"][0]["tool"]["flute_length"] = json!(30);
        v["tools"][0]["tool"]["stickout"] = json!(45);
        // The finishing tool: a 6 mm ball long enough to reach the block top from the stock
        // top (the strategy runs on fresh stock here, without roughing first).
        v["tools"].as_array_mut().unwrap().push(json!({
            "id": "ball6",
            "tool": {
                "number": 2, "name": "6 mm ball", "cutter": { "kind": "ball", "d": 6 },
                "flute_length": 30, "shank_d": 6, "stickout": 45, "gauge_length": 80,
                "flutes": 2, "center_cutting": true
            }
        }));
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [-ew, -eh, 0], "max": [ew, eh, 36] } });
        // A cut feed no faster than the Z axis and the machine's plunge limit allow: a 3D
        // pass moves steeply, and vertically where it lifts over a wall (roadmap, "Open").
        v["setups"][0]["operations"][0]["feeds"] =
            json!({ "rpm": 18000, "cut": 800, "plunge": 300 });
    });
    let ctx = ctx_with(&[("dome.stl", stl)]);
    let loaded = load_job(
        &ctx,
        &JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    let mut g = pipeline::generate(&ctx, &loaded, None).unwrap();
    // The facing operation stands in for the dropcutter kind of M3.10: its feeds and pointer,
    // the ball as its tool.
    let mut c = g.context.clone();
    c.tool = loaded.job.tool("ball6").unwrap().tool.clone();
    let Some(PartGeom::Solid(part)) = g.parts.get("block") else {
        panic!("no mesh part");
    };
    let wp = Mesh::new(
        part.vertices().iter().map(|&p| p - c.wcs_origin).collect(),
        part.triangles().to_vec(),
    )
    .unwrap();
    let raster = dropcutter::Raster {
        stepover: s,
        angle: 0.0,
        pattern: FacingPattern::Zigzag,
        boundary: dropcutter::Boundary::Stock,
    };
    let plan = dropcutter::plan(&raster, &c, &wp).unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    // The sphere's centre in the workpiece frame.
    let centre = Vec3::new(0.0, 0.0, 10.0) - c.wcs_origin;
    let op = &loaded.job.setups[0].operations[0];
    let params = LinkParams {
        op_pointer: c.op_pointer.clone(),
        setup_pointer: c.setup_pointer.clone(),
        safe_z: c.safe_z,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: c.tool.ramp_limit(),
        tool_radius: c.tool.effective_diameter() / 2.0,
    };
    let linked = pathcraft_linking::link(&plan.toolpath, &params, g.start).unwrap();
    let mut items = vec![
        Item::ToolChange {
            tool: "ball6".into(),
            number: c.tool.number,
        },
        Item::Spindle {
            rpm: op.feeds.rpm,
            dir: SpindleDir::Cw,
        },
        Item::Dwell { seconds: 3.0 },
    ];
    items.extend(linked.items);
    items.push(Item::Spindle {
        rpm: 0.0,
        dir: SpindleDir::Off,
    });
    g.program.blocks = vec![Block {
        source: OpRef {
            op_id: op.id.clone(),
            region: None,
        },
        axis_mode: AxisMode::Fixed,
        items,
    }];
    pathcraft_ir::validate(&g.program, g.start).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (posted, _) = pipeline::post(&loaded, machine, &g).unwrap();
    let (mut input, _) =
        pipeline::verify_input(&loaded, machine, 0, &g.context, &g.parts, g.start).unwrap();
    // The scallop the operation declares (M3.10 decides how): a ball's on a flat floor at this
    // stepover, R − √(R² − (s/2)²) = 0.042 mm.
    let declared = ball_r - (ball_r * ball_r - (s / 2.0) * (s / 2.0)).sqrt();
    input.expect.scallop_max = declared;
    let judged = crate::verified::judge(
        posted.into_iter().map(|f| (f.tool, f.text)).collect(),
        &input,
    );
    let report = judged.report();
    let blocking: Vec<_> = report.blocking().collect();
    assert!(report.pass, "{blocking:#?}");
    assert_eq!(report.count("gouge"), 0);
    assert_eq!(report.metrics.max_gouge_mm, 0.0);
    let coverage = report.metrics.coverage_pct;
    let leftover = report.metrics.max_leftover_mm;
    let scallop = report.metrics.scallop_mm;

    // The measured scallop near the top against the closed form (oracle.md §3, §4): the ball's
    // centre runs on circles of the sphere of radius 28 in the planes of the passes, and its
    // lower envelope over a column is the inner surface of a torus.
    let (_, stock) = judged.into_report_and_stock();
    let stock = stock.unwrap();
    let p = rho + ball_r;
    let mut ys: Vec<f64> = plan
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| &ch.points)
        .filter(|q| (q.x - centre.x).abs() < 5.0)
        .map(|q| q.y - centre.y)
        .filter(|y| y.abs() <= 6.0)
        .collect();
    ys.sort_by(f64::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    assert!(ys.len() >= 9, "{ys:?}");
    let envelope = |x: f64, y: f64| -> f64 {
        let mut z = f64::INFINITY;
        for &yk in &ys {
            let dy = y - yk;
            if dy.abs() > ball_r {
                continue;
            }
            let (q, w) = ((p * p - yk * yk).sqrt(), (ball_r * ball_r - dy * dy).sqrt());
            let r_in = q - w;
            if r_in > x.abs() {
                z = z.min((r_in * r_in - x * x).sqrt());
            }
        }
        z
    };
    let sphere = |x: f64, y: f64| (rho * rho - x * x - y * y).sqrt();
    let (bx, by) = (1.5, 2.0);
    let (mut h_true, mut at) = (f64::NEG_INFINITY, (0.0, 0.0));
    let k = 400;
    for a in 0..=k {
        for b in 0..=k {
            let (x, y) = (
                -bx + 2.0 * bx * a as f64 / k as f64,
                -by + 2.0 * by * b as f64 / k as f64,
            );
            let d = envelope(x, y) - sphere(x, y);
            if d > h_true {
                h_true = d;
                at = (x, y);
            }
        }
    }
    let dd = 1e-4;
    let f = |x: f64, y: f64| envelope(x, y) - sphere(x, y);
    let slope = ((f(at.0, at.1 + dd) - f(at.0, at.1)) / dd)
        .abs()
        .max(((f(at.0, at.1) - f(at.0, at.1 - dd)) / dd).abs())
        .max(((f(at.0 + dd, at.1) - f(at.0, at.1)) / dd).abs());
    // How far the program's moves lie below the ball's ideal circles near the top: the chords'
    // sag and the facets' (the mesh's edges are about 0.5 mm long, sag up to 1.3e-3 mm); the
    // band's `e`.
    let mut sag = 0.0f64;
    for ch in &plan.toolpath.chains {
        for w in ch.points.windows(2) {
            let mid = (w[0] + w[1]) * 0.5 - centre;
            if mid.x.abs() > bx + 3.0 || mid.y.abs() > by + 3.0 {
                continue;
            }
            let exact = (p * p - mid.x * mid.x - mid.y * mid.y).sqrt() - ball_r;
            sag = sag.max(exact - mid.z);
        }
    }
    let grid = stock.grid;
    let mut h_meas = f64::NEG_INFINITY;
    for j in 0..grid.ny {
        for i in 0..grid.nx {
            let (x, y) = (grid.cx(i) - centre.x, grid.cy(j) - centre.y);
            if x.abs() > bx || y.abs() > by {
                continue;
            }
            let h = f64::from(stock.cell(i, j).unwrap().0) - centre.z;
            h_meas = h_meas.max(h - sphere(x, y));
        }
    }
    let cell = stock.grid.cell;
    let lo = h_true - slope * cell / 2.0 - sag - 1e-4;
    let hi = h_true + 1e-4;
    println!(
        "hemisphere R25, ball R3, stepover 1.0: measured scallop {h_meas:.6} mm near the top, \
         true {h_true:.6} mm, band [{lo:.6}, {hi:.6}] (slope {slope:.4}, moves below the \
         ideal passes by {sag:.2e}); oracle: coverage {coverage:.3} % within scallop_max \
         {declared:.4} + tol, scallop_mm {scallop:?}, max leftover {leftover:.4} mm, {} chains",
        plan.toolpath.chains.len()
    );
    assert!((lo..=hi).contains(&h_meas), "{h_meas} outside [{lo}, {hi}]");
    Measured { coverage }
}
