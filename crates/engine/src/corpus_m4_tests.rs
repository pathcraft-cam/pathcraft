//! M4's exit criteria on the M4 corpus (M4.12, `corpus/23-*` to `corpus/27-*`), and the faults
//! that belong to them: each corpus job (or a job made from it) run as `job.run` runs it, and
//! the oracle's measurements held to the criteria.
//!
//! - Engagement: on the four pockets cleared by `adaptive` the oracle's largest radial
//!   engagement of a level move is within the operation's target + 5° (D71). Faults: the same
//!   program judged with a target below what it cuts, and offset pocketing of the same pocket
//!   judged with adaptive's target, each warned at the oracle's maximum.
//! - Rest machining: after the 6 mm rough the 2 mm rest pass of `27-rest-notch` takes the
//!   coverage to at least 99.5 % and removes the remaining volume, worked out here in closed
//!   form from the drawing and the two tool radii, within 2 %. Faults: a rest pass that skips
//!   one of its cuts (leftover found where the cut was) and one that cuts nothing.
//! - Cycle time, adaptive against offset pocketing: measured and printed only. At which
//!   step-down the criterion compares the two is owner question D74 (issue #291), so no ratio
//!   is asserted here; see [`adaptive_against_offset_cycle_time_is_measured`].

use crate::Registry;
use crate::corpus_3d_tests::job_value;
use crate::corpus_tests::ctx;
use crate::load;
use crate::pipeline;
use pathcraft_geom::m;
use pathcraft_oracle::OpSpan;
use pathcraft_oracle::Report;
use pathcraft_oracle::Severity;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code as oc;
use serde_json::Value;
use serde_json::json;
use std::sync::OnceLock;

/// The corpus pockets cleared by `adaptive`.
const POCKETS: [&str; 4] = [
    "23-adaptive-open",
    "24-adaptive-slot",
    "25-adaptive-sharp",
    "26-adaptive-island",
];
const REST: &str = "27-rest-notch";

/// What the oracle allows above an operation's target (oracle.md §3, D71).
const OVER_TARGET_DEG: f64 = 5.0;

/// `job.run` of `job` (part paths from the repository root): its value.
fn run(job: &Value) -> Value {
    let v = Registry::new()
        .invoke(&mut ctx(), "job.run", json!({ "job": job }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    v["value"].clone()
}

/// `job.run` of each corpus pocket as committed, in the order of [`POCKETS`], run once.
fn pocket_runs() -> &'static [Value] {
    static RUNS: OnceLock<Vec<Value>> = OnceLock::new();
    RUNS.get_or_init(|| in_parallel(&POCKETS, |name| run(&job_value(name))))
}

/// `f` of every item on a thread of its own, in the items' order.
fn in_parallel<I: Sync, T: Send>(items: &[I], f: impl Fn(&I) -> T + Sync) -> Vec<T> {
    std::thread::scope(|s| {
        let handles: Vec<_> = items.iter().map(|i| s.spawn(|| f(i))).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

fn metric(v: &Value, name: &str) -> f64 {
    v["report"]["metrics"][name].as_f64().unwrap()
}

/// The engagement entry of the operation `name` in a run's report.
fn engagement<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["report"]["engagement"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == json!(name))
        .unwrap_or_else(|| panic!("no engagement entry for {name}"))
}

/// The declared target of the job's one adaptive operation.
fn target_of(job: &Value) -> f64 {
    let ops = job["setups"][0]["operations"].as_array().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0]["id"], json!("clear"));
    let adaptive = pathcraft_job::Adaptive::default();
    ops[0]["kind"]["adaptive"]
        .get("target_engagement_deg")
        .map_or(adaptive.target_engagement_deg, |t| t.as_f64().unwrap())
}

/// M4 exit criterion 1: on every corpus pocket the oracle's largest radial engagement over the
/// level and rising moves of the adaptive operation is at most its target + 5°, no move is
/// over the limit and the program carries no `engagement_over_target`; no gouge.
#[test]
fn the_engagement_stays_within_target_plus_five_degrees_on_the_corpus_pockets() {
    for (name, v) in POCKETS.iter().zip(pocket_runs()) {
        let target = target_of(&job_value(name));
        let r = &v["report"];
        assert_eq!(r["pass"], json!(true), "{name}: {r:#}");
        assert_eq!(metric(v, "max_gouge_mm"), 0.0, "{name}");
        let names: Vec<&Value> = r["engagement"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| &o["name"])
            .collect();
        assert_eq!(names, [&json!("clear")], "{name}");
        assert!(r["engagement"].get("outside_operations").is_none());
        let o = engagement(v, "clear");
        assert_eq!(o["target_deg"].as_f64(), Some(target), "{name}");
        assert_eq!(
            o["limit_deg"].as_f64(),
            Some(target + OVER_TARGET_DEG),
            "{name}"
        );
        let max = o["max"]["deg"].as_f64().unwrap();
        println!(
            "{name}: engagement {max:.2}° of {} cutting moves, target {target}°, limit {}°",
            o["cutting_moves"],
            target + OVER_TARGET_DEG
        );
        assert!(max <= target + OVER_TARGET_DEG, "{name}: {max}°");
        // The pocket is cut, not avoided: the maximum is a real cut near the target.
        assert!(max > 0.5 * target, "{name}: {max}°");
        assert!(o["cutting_moves"].as_u64().unwrap() > 100, "{name}");
        assert!(
            o.get("moves_over_limit")
                .is_none_or(|n| n.as_u64() == Some(0)),
            "{name}: {o:#}"
        );
        assert_eq!(
            r["counts"].get(oc::ENGAGEMENT_OVER_TARGET),
            None,
            "{name}: {:#}",
            r["counts"]
        );
    }
}

/// A job's setup as `job.run` hands it to the oracle: the posted files, the oracle's input and
/// each operation's lines with its declared target.
struct Posted {
    files: Vec<(u32, String)>,
    input: VerifyInput,
    spans: Vec<OpSpan>,
}

fn posted(job: Value) -> Posted {
    let ctx = ctx();
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap();
    let (posted, _) = pipeline::post_mapped(&loaded, machine, &g).unwrap();
    let (input, _) = pipeline::verify_input(
        &loaded,
        machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap();
    let ops = pipeline::op_lines(&g.program, &posted.lines);
    let spans = pipeline::op_spans(&ops, &loaded.job.setups[g.setup_index].operations);
    Posted {
        files: posted.files.into_iter().map(|f| (f.tool, f.text)).collect(),
        input,
        spans,
    }
}

impl Posted {
    /// The oracle's report on the files, with `spans`.
    fn judge_with(&self, spans: &[OpSpan]) -> Report {
        crate::verified::judge(
            self.files.clone(),
            &self.input,
            spans,
            &crate::Cancel::never(),
        )
        .unwrap()
        .into_report_and_stock()
        .0
    }

    /// The report with the first operation's target set to `target`.
    fn judge_at(&self, target: f64) -> Report {
        let mut spans = self.spans.clone();
        spans[0].target_deg = Some(target);
        self.judge_with(&spans)
    }
}

/// Injected fault: an operation whose target is below what its passes cut. Every corpus
/// pocket's own program, judged with the target just under its measured maximum less 5°, gets
/// the one warning `engagement_over_target` at the maximum's line, with the moves over the
/// limit counted; with the target a little higher (the maximum within target + 5°) it gets
/// none. The warning does not block (D71).
#[test]
fn a_target_below_what_the_passes_cut_is_warned_at_the_maximum() {
    let checked = in_parallel(&POCKETS, |name| {
        let p = posted(job_value(name));
        assert_eq!(p.spans.len(), 1, "{name}");
        let declared = p.spans[0].target_deg.unwrap();
        let own = p.judge_with(&p.spans);
        let max = own.engagement.as_ref().unwrap().operations[0].max.unwrap();
        assert!(max.deg <= declared + OVER_TARGET_DEG, "{name}: {max:?}");
        // Just past the limit, and just within it.
        let low = max.deg - OVER_TARGET_DEG - 0.1;
        let over = p.judge_at(low);
        let within = p.judge_at(max.deg - OVER_TARGET_DEG + 0.1);
        (*name, max, low, over, within)
    });
    for (name, max, low, over, within) in checked {
        assert!(over.pass, "{name}: a warning, not a block");
        assert_eq!(over.count(oc::ENGAGEMENT_OVER_TARGET), 1, "{name}");
        let o = &over.engagement.as_ref().unwrap().operations[0];
        assert_eq!(o.limit_deg, Some(low + OVER_TARGET_DEG), "{name}");
        assert!(o.moves_over_limit > 0, "{name}: {o:?}");
        let f = over.with_code(oc::ENGAGEMENT_OVER_TARGET).next().unwrap();
        assert_eq!(f.severity, Severity::Warn, "{name}");
        assert_eq!((f.file, f.line), (max.file, max.line), "{name}");
        assert_eq!(within.count(oc::ENGAGEMENT_OVER_TARGET), 0, "{name}");
        assert_eq!(
            within.engagement.as_ref().unwrap().operations[0].moves_over_limit,
            0,
            "{name}"
        );
    }
}

/// The corpus pocket `name` cut by offset pocketing instead: the same tool, feeds and heights,
/// at adaptive's stepover with feed modulation, so that both cut the same largest chip (each
/// modulates to the chip of a straight pass at that stepover at `feeds.cut`).
fn offset_job(name: &str) -> Value {
    let mut job = job_value(name);
    let op = &mut job["setups"][0]["operations"][0];
    let adaptive: pathcraft_job::Adaptive =
        serde_json::from_value(op["kind"]["adaptive"].clone()).unwrap();
    assert!(adaptive.feed_modulation);
    op["kind"] = json!({ "pocket": { "stepover": adaptive.stepover, "feed_modulation": true } });
    job
}

/// Injected fault: passes that slot under a target they do not keep. Offset pocketing of each
/// corpus pocket (its first ring and its entries cut at full width) judged with adaptive's
/// target on its lines: the oracle reads 180° and warns at that move. As the pocket kind
/// declares no target, the same program judged as itself is not compared.
#[test]
fn offset_passes_judged_with_adaptives_target_are_warned() {
    let checked = in_parallel(&POCKETS, |name| {
        let target = target_of(&job_value(name));
        let p = posted(offset_job(name));
        assert_eq!(p.spans.len(), 1, "{name}");
        assert_eq!(p.spans[0].target_deg, None, "{name}");
        (*name, target, p.judge_with(&p.spans), p.judge_at(target))
    });
    for (name, target, own, judged) in checked {
        assert!(own.pass && judged.pass, "{name}");
        assert_eq!(own.count(oc::ENGAGEMENT_OVER_TARGET), 0, "{name}");
        assert_eq!(judged.count(oc::ENGAGEMENT_OVER_TARGET), 1, "{name}");
        let o = &judged.engagement.as_ref().unwrap().operations[0];
        let max = o.max.unwrap();
        assert_eq!(max.deg, 180.0, "{name}");
        assert_eq!(o.limit_deg, Some(target + OVER_TARGET_DEG), "{name}");
        assert!(o.moves_over_limit > 0, "{name}");
        let f = judged.with_code(oc::ENGAGEMENT_OVER_TARGET).next().unwrap();
        assert_eq!((f.file, f.line), (max.file, max.line), "{name}");
    }
}

/// M4 exit criterion 2, as far as it is decided: adaptive clearing against offset pocketing of
/// every corpus pocket at equal maximum chip load ([`offset_job`]), both without a gouge; the
/// estimated cycle times are measured and printed (`--nocapture`), not compared.
///
/// D74 (issue #291, open): the criterion's "≤ 0.9×" does not say at which step-down the two
/// are compared. Here both run at the corpus job's own step-down (the same for both), where
/// adaptive's loops and trochoids make it the slower one; the 0.9 is asserted once D74 says
/// what to compare.
#[test]
fn adaptive_against_offset_cycle_time_is_measured() {
    let offsets = in_parallel(&POCKETS, |name| run(&offset_job(name)));
    let time = |v: &Value| v["cycle_time"]["total_s"].as_f64().unwrap();
    for ((name, adaptive), offset) in POCKETS.iter().zip(pocket_runs()).zip(&offsets) {
        for v in [adaptive, offset] {
            assert_eq!(v["report"]["pass"], json!(true), "{name}");
            assert_eq!(metric(v, "max_gouge_mm"), 0.0, "{name}");
        }
        let (a, o) = (time(adaptive), time(offset));
        assert!(a > 0.0 && o > 0.0, "{name}: {a} s, {o} s");
        // The same pocket: both remove the same volume, but for what adaptive leaves in the
        // corners (`engagement_limited`).
        let (va, vo) = (
            metric(adaptive, "removed_volume_mm3"),
            metric(offset, "removed_volume_mm3"),
        );
        assert!((va - vo).abs() <= 0.01 * vo, "{name}: {va} vs {vo} mm³");
        println!(
            "{name}: adaptive {a:.1} s, offset {o:.1} s, ratio {:.3} (engagement {:.1}° \
             against {:.1}°)",
            a / o,
            engagement(adaptive, "clear")["max"]["deg"]
                .as_f64()
                .unwrap(),
            engagement(offset, "clear")["max"]["deg"].as_f64().unwrap(),
        );
    }
}

/// The rest part's drawing (`ENTRIES_M4` in `corpus_tests`): a `W` × `H` pocket with sharp
/// corners and, in the middle of one long side, a notch `NOTCH_W` wide and `NOTCH_L` long.
const W: f64 = 36.0;
const H: f64 = 24.0;
const NOTCH_W: f64 = 4.0;
const NOTCH_L: f64 = 8.0;

/// What a round tool of radius `r` leaves in a sharp inside corner of 90°: the square of side
/// `r` less a quarter of its disc.
fn corner_fillet(r: f64) -> f64 {
    r * r * (1.0 - m::PI / 4.0)
}

/// The circular segment a disc of radius `r` cuts off beyond a chord of length `c`: how far
/// a tool too wide for a notch `c` wide reaches into its mouth (its centre comes within `r` of
/// both corners of the mouth at once, and no nearer).
fn segment(r: f64, c: f64) -> f64 {
    let d = (r * r - c * c / 4.0).sqrt();
    r * r * m::acos(d / r) - d * c / 2.0
}

/// The areas (mm²) of the rest part in closed form, from the drawing and the two tool radii
/// alone: what the rough tool (radius `rough`) leaves of the pocket, and what the rest tool
/// (radius `rest`) cannot reach either.
///
/// * The rough tool fits the pocket but not the notch (`2·rough > NOTCH_W`): it leaves the
///   four corners' fillets and the notch, less the segment it reaches into the notch's mouth.
/// * The rest tool fits both: it leaves its own fillets in the pocket's four corners and the
///   two at the notch's end. The two corners at the notch's mouth point into the pocket; a
///   round tool passes them.
fn rest_areas(rough: f64, rest: f64) -> (f64, f64) {
    assert!(2.0 * rough > NOTCH_W && 2.0 * rest < NOTCH_W);
    assert!(2.0 * rough < H && rough > rest);
    let left_by_rough = 4.0 * corner_fillet(rough) + NOTCH_W * NOTCH_L - segment(rough, NOTCH_W);
    (left_by_rough, 6.0 * corner_fillet(rest))
}

/// The rest job's tool radii (rough, rest) and its depth, checked against the job as committed.
fn rest_setup(job: &Value) -> (f64, f64, f64) {
    let ops = job["setups"][0]["operations"].as_array().unwrap();
    let ids: Vec<&Value> = ops.iter().map(|o| &o["id"]).collect();
    assert_eq!(ids, [&json!("rough"), &json!("rest")]);
    assert_eq!(ops[1]["kind"]["pocket"]["rest"], json!(true));
    assert!(ops[0]["kind"]["pocket"].get("rest").is_none());
    let radius = |op: &Value| {
        let tool = job["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == op["tool"])
            .unwrap();
        assert_eq!(tool["tool"]["cutter"]["kind"], json!("flat"));
        tool["tool"]["cutter"]["d"].as_f64().unwrap() / 2.0
    };
    let depth = -ops[0]["heights"]["bottom"].as_f64().unwrap();
    assert_eq!(ops[1]["heights"]["bottom"].as_f64(), Some(-depth));
    let (rough, rest) = (radius(&ops[0]), radius(&ops[1]));
    assert_eq!((rough, rest), (3.0, 1.0), "a 6 mm rough and a 2 mm rest");
    (rough, rest, depth)
}

/// The removed volume of the run's file `i` (one file per tool).
fn file_volume(v: &Value, i: usize) -> f64 {
    v["report"]["files"][i]["removed_volume_mm3"]
        .as_f64()
        .unwrap()
}

/// M4 exit criterion 3 on `27-rest-notch`: after the 6 mm rough the 2 mm rest pass takes the
/// coverage to at least 99.5 % (against what the 2 mm tool can reach), and the volume its file
/// removes is the analytic remaining volume within 2 %; so is the rough's and the whole
/// job's. No gouge, no leftover.
#[test]
fn the_rest_pass_reaches_the_coverage_and_removes_the_analytic_remaining_volume() {
    let job = job_value(REST);
    let (rough, rest, depth) = rest_setup(&job);
    let (left, unreachable) = rest_areas(rough, rest);
    let pocket = W * H + NOTCH_W * NOTCH_L;
    let want_rough = (pocket - left) * depth;
    let want_rest = (left - unreachable) * depth;
    let v = run(&job);
    let r = &v["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["counts"], json!({}), "{r:#}");
    assert_eq!(metric(&v, "max_gouge_mm"), 0.0);
    assert_eq!(metric(&v, "max_leftover_mm"), 0.0);
    assert_eq!(v["files"].as_array().map(Vec::len), Some(2));
    let coverage = metric(&v, "coverage_pct");
    let (got_rough, got_rest) = (file_volume(&v, 0), file_volume(&v, 1));
    let total = metric(&v, "removed_volume_mm3");
    println!(
        "{REST}: coverage {coverage} %; rest pass removed {got_rest:.2} mm³, analytic \
         {want_rest:.2} mm³ ({:+.2} %); rough {got_rough:.2} mm³, analytic {want_rough:.2} mm³ \
         ({:+.2} %); total {total:.2} mm³",
        100.0 * (got_rest / want_rest - 1.0),
        100.0 * (got_rough / want_rough - 1.0),
    );
    assert!(coverage >= 99.5, "{coverage}");
    assert!(
        (got_rest - want_rest).abs() <= 0.02 * want_rest,
        "the rest pass removed {got_rest} mm³, the analytic remaining volume is {want_rest} mm³"
    );
    assert!(
        (got_rough - want_rough).abs() <= 0.02 * want_rough,
        "{got_rough} vs {want_rough}"
    );
    let want_total = want_rough + want_rest;
    assert!(
        (total - want_total).abs() <= 0.02 * want_total,
        "{total} vs {want_total}"
    );
    // The closed form is not vacuous: without the segment in the notch's mouth the rest volume
    // would be outside the band.
    let without_segment = want_rest + segment(rough, NOTCH_W) * depth;
    assert!((got_rest - without_segment).abs() > 0.02 * without_segment);
}

/// The X and Y a line's words set, if any.
fn xy_words(line: &str) -> (Option<f64>, Option<f64>) {
    let word = |letter: char| {
        line.split(' ')
            .find_map(|w| w.strip_prefix(letter))
            .and_then(|n| n.parse::<f64>().ok())
    };
    (word('X'), word('Y'))
}

/// The retracts of a program to its safe height while the spindle runs: the (0-based) index
/// of every line equal to its first `G0 Z…`, up to the spindle stop.
fn retracts(lines: &[&str]) -> Vec<usize> {
    let first = lines.iter().find(|l| l.starts_with("G0 Z")).unwrap();
    let stop = lines.iter().position(|l| *l == "M5").unwrap();
    (0..stop).filter(|&i| lines[i] == *first).collect()
}

fn joined(lines: &[&str]) -> String {
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Injected faults: a rest pass that misses material is caught where it misses it.
///
/// * (a) One cut of the rest program left out (the lines from one retract to the next, the
///   last such run: a positioning move, a plunge, the cut): the oracle finds
///   `unexpected_leftover` inside the box of the moves left out, grown by the tool radius, and
///   the rest file removes less.
/// * (b) The rest file cutting nothing (its lines between the first positioning move and the
///   last retract left out, as when the operator skips the tool): against the 2 mm tool's reach
///   the rough alone covers less than the criterion's 99.5 %, the corners and the notch stand
///   to the full depth, and the removed volume is short by the analytic remaining volume.
#[test]
fn a_rest_pass_that_misses_material_is_caught() {
    let mut job = job_value(REST);
    // The cuts are told apart by the retracts between them: full retracts, not the corpus job's
    // keep-down links.
    for op in job["setups"][0]["operations"].as_array_mut().unwrap() {
        op["linking"]["retract"] = json!("full");
    }
    let (rough, rest, depth) = rest_setup(&job);
    let (left, unreachable) = rest_areas(rough, rest);
    let p = posted(job);
    assert_eq!(p.files.len(), 2);
    let good = p.judge_with(&p.spans);
    assert!(good.pass && good.count(oc::UNEXPECTED_LEFTOVER) == 0);
    let text = p.files[1].1.clone();
    let lines: Vec<&str> = text.lines().collect();
    let up = retracts(&lines);
    assert!(up.len() > 8, "{} retracts", up.len());
    let judge = |rest_text: String| {
        let mut files = p.files.clone();
        files[1].1 = rest_text;
        crate::verified::judge(files, &p.input, &p.spans, &crate::Cancel::never())
            .unwrap()
            .into_report_and_stock()
            .0
    };

    // (a) The last cut left out.
    let (from, to) = (up[up.len() - 2] + 1, up[up.len() - 1]);
    let cut = &lines[from..=to];
    assert!(cut.iter().any(|l| l.starts_with("G1 ")), "{cut:?}");
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut at = [f64::NAN; 2];
    for l in cut {
        let (x, y) = xy_words(l);
        at = [x.unwrap_or(at[0]), y.unwrap_or(at[1])];
        for k in 0..2 {
            lo[k] = lo[k].min(at[k]);
            hi[k] = hi[k].max(at[k]);
        }
    }
    assert!(lo.iter().chain(&hi).all(|v| v.is_finite()), "{cut:?}");
    let mut skipped = lines.clone();
    skipped.drain(from..=to);
    let report = judge(joined(&skipped));
    assert!(report.pass, "leftover is a warning");
    let found: Vec<[f64; 3]> = report
        .with_code(oc::UNEXPECTED_LEFTOVER)
        .map(|f| {
            assert_eq!(f.severity, Severity::Warn);
            f.at.unwrap()
        })
        .collect();
    assert!(!found.is_empty(), "{}", report.to_json());
    for f in &found {
        assert!(
            (0..2).all(|k| lo[k] - rest <= f[k] && f[k] <= hi[k] + rest),
            "leftover at {f:?}, the cut left out ran from {lo:?} to {hi:?}"
        );
    }
    assert!(report.metrics.max_leftover_mm > 0.1);
    let volume = |r: &Report| r.files[1].removed_volume_mm3;
    assert!(volume(&report) < volume(&good) - 0.1);
    println!(
        "{REST}: one cut left out: {} leftover findings up to {} mm, rest volume {:.2} of {:.2} mm³",
        found.len(),
        report.metrics.max_leftover_mm,
        volume(&report),
        volume(&good)
    );

    // (b) The rest file cuts nothing.
    let first_move = lines.iter().position(|l| l.starts_with("G0 X")).unwrap();
    let mut idle = lines.clone();
    idle.drain(first_move..up[up.len() - 1]);
    let report = judge(joined(&idle));
    assert!(report.pass);
    assert_eq!(report.count(oc::UNKNOWN_TOOL), 0);
    assert_eq!(volume(&report), 0.0);
    assert!(report.count(oc::UNEXPECTED_LEFTOVER) >= 5, "corners, notch");
    assert!(
        report.metrics.coverage_pct < 99.5,
        "{}",
        report.metrics.coverage_pct
    );
    assert!((report.metrics.max_leftover_mm - depth).abs() < 1e-6);
    let short = good.metrics.removed_volume_mm3 - report.metrics.removed_volume_mm3;
    let want = (left - unreachable) * depth;
    assert!((short - want).abs() <= 0.02 * want, "{short} vs {want}");
    println!(
        "{REST}: without the rest pass: coverage {} % against the 2 mm tool's reach, {} \
         leftover findings",
        report.metrics.coverage_pct,
        report.count(oc::UNEXPECTED_LEFTOVER)
    );
}
