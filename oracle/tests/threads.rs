//! The oracle on several cores (architecture §10, §11; `pathcraft_oracle::par`): a report, the
//! final stock and the number of checkpoints a run passes are the same on 1, 2 and 8 threads,
//! byte for byte.

mod common;
use common::*;
use pathcraft_geom::Cancel;
use pathcraft_oracle::OpSpan;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::par;
use pathcraft_oracle::verify_operations;
use pathcraft_tool::Cutter;

/// Every cell's height bits and blame tag.
fn bytes(h: Option<&Heightmap>) -> Vec<(u32, u32)> {
    let Some(h) = h else {
        return Vec::new();
    };
    let g = h.grid;
    let mut out = Vec::with_capacity(g.cells());
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (z, tag) = h.cell(i, j).unwrap();
            out.push((z.to_bits(), tag));
        }
    }
    out
}

struct Job {
    what: &'static str,
    files: Vec<ProgramFile>,
    input: VerifyInput,
    spans: Vec<OpSpan>,
}

fn job(what: &'static str, body: &[String], input: VerifyInput, target: Option<f64>) -> Job {
    let lines = program(body);
    let spans = vec![OpSpan {
        name: "op".to_owned(),
        file: 0,
        first_line: 1,
        last_line: lines.len(),
        target_deg: target,
    }];
    Job {
        what,
        files: vec![ProgramFile {
            name: "program".to_owned(),
            text: text(&lines),
            tool: None,
        }],
        input,
        spans,
    }
}

/// A floor at z = −1 under a 60 × 40 stock: wide enough for several column bands of the
/// achievable surface's filter.
fn floor_input() -> VerifyInput {
    input(
        box_mesh(v(0.0, 0.0, -10.0), v(60.0, 40.0, -1.0)),
        v(0.0, 0.0, -10.0),
        v(60.0, 40.0, 0.0),
    )
}

fn jobs() -> Vec<Job> {
    let mut out = Vec::new();
    // Flat cutter, the whole floor: long passes for the engagement, full coverage.
    out.push(job(
        "facing",
        &facing(-4.0, 64.0, 0.0, 40.0, -1.0, 4.0),
        floor_input(),
        Some(90.0),
    ));
    // Half the floor: the rest is leftover judged against the achievable surface, and the
    // engagement is over its target.
    out.push(job(
        "half facing",
        &facing(-4.0, 30.0, 0.0, 20.0, -1.0, 5.0),
        floor_input(),
        Some(30.0),
    ));
    // The same with allowances: the target is the part's envelope dilated per cell.
    let mut inp = floor_input();
    inp.part = box_mesh(v(10.0, 10.0, -10.0), v(50.0, 30.0, -1.0));
    inp.expect.allowance_xy = 0.4;
    inp.expect.allowance_z = 0.2;
    out.push(job(
        "allowances",
        &facing(-4.0, 30.0, 0.0, 20.0, -0.8, 5.0),
        inp,
        None,
    ));
    // A gouge: the heightmap finder and the exact check both report it.
    out.push(job(
        "gouge",
        &facing(-4.0, 64.0, 0.0, 40.0, -1.3, 4.0),
        floor_input(),
        None,
    ));
    // A ball raster: the profile closing and the measured scallop.
    let mut inp = floor_input();
    let mut t = flat_tool(1, 6.0);
    t.cutter = Cutter::Ball { d: 6.0 };
    inp.tools.insert(1, t);
    out.push(job(
        "ball raster",
        &facing(-4.0, 64.0, 0.025, 30.025, -1.0, 1.0),
        inp,
        None,
    ));
    out
}

#[test]
fn a_report_is_the_same_on_1_2_and_8_threads() {
    for j in jobs() {
        let run = |threads: usize| {
            par::with_threads(threads, || {
                let token = Cancel::new();
                let (report, stock) =
                    verify_operations(&j.files, &j.input, &j.spans, &token).unwrap();
                (report.to_json(), bytes(stock.as_ref()), token.checks())
            })
            .unwrap()
        };
        let one = run(1);
        assert!(one.2 > 0, "{}: no checkpoint", j.what);
        for threads in [2, 8] {
            let got = run(threads);
            assert_eq!(got.0, one.0, "{}: the report on {threads} threads", j.what);
            assert!(got.1 == one.1, "{}: the stock on {threads} threads", j.what);
            assert_eq!(got.2, one.2, "{}: checkpoints on {threads} threads", j.what);
        }
    }
}

/// The jobs exercise what runs on several cores: findings, leftover, engagement, a scallop.
#[test]
fn the_jobs_of_this_file_reach_the_parallel_parts() {
    let reports: Vec<(&str, pathcraft_oracle::Report)> = jobs()
        .into_iter()
        .map(|j| {
            let r = verify_operations(&j.files, &j.input, &j.spans, &Cancel::never())
                .unwrap()
                .0;
            (j.what, r)
        })
        .collect();
    let by = |what: &str| &reports.iter().find(|r| r.0 == what).unwrap().1;
    assert!(by("facing").pass, "{:?}", blocks(by("facing")));
    assert!(by("facing").engagement.is_some());
    assert!(by("half facing").count(pathcraft_oracle::code::UNEXPECTED_LEFTOVER) > 0);
    assert!(by("half facing").count(pathcraft_oracle::code::ENGAGEMENT_OVER_TARGET) > 0);
    assert!(by("half facing").metrics.achievable_surface);
    assert!(by("allowances").metrics.coverage_pct < 100.0);
    assert!(by("gouge").count(pathcraft_oracle::code::GOUGE) > 0);
    assert!(by("ball raster").metrics.scallop_mm.is_some());
}

/// Cancelled at any checkpoint, a run on several threads returns no report, as on one.
#[test]
fn a_run_on_several_threads_cancels_at_every_checkpoint() {
    let j = jobs().remove(1);
    let total = {
        let token = Cancel::new();
        verify_operations(&j.files, &j.input, &j.spans, &token).unwrap();
        token.checks()
    };
    // A sample of checkpoints over the whole run, the first and the last among them.
    let step = (total / 12).max(1);
    let mut ks: Vec<u64> = (0..total).step_by(step as usize).collect();
    ks.push(total - 1);
    for threads in [1, 4] {
        par::with_threads(threads, || {
            for &k in &ks {
                assert!(
                    verify_operations(&j.files, &j.input, &j.spans, &Cancel::after(k)).is_err(),
                    "checkpoint {k} of {total} on {threads} threads"
                );
            }
            assert!(verify_operations(&j.files, &j.input, &j.spans, &Cancel::after(total)).is_ok());
        })
        .unwrap();
    }
}
