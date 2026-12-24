//! Corpus programs for the oracle's tests: the golden programs in `tests/golden` with a verify
//! input built from the setup their corpus part runs (stock, WCS, tools of any cutter kind the
//! oracle judges, dialect; a box stands for the part), and whether the setup burns with a laser
//! (oracle.md §2b), whose program removes no stock the oracle models.
//!
//! A part's `expect.json` names its job (`job`: a file of the part's directory, or
//! `../<part>/job.json`, the job of another part) and, where the job has several setups, the
//! setup it runs (`setup`), as xtask's `corpus_job` reads them (corpus/README.md).
//!
//! Rotary setups (`workholding.rotary`) are not among [`corpus_jobs`]: their verify input needs
//! the machine's chain about the WCS, the rotary unit's body and the clearance cylinder's
//! radius as the engine derives them from the job and the machine (`Machine::chain_with`,
//! `Job::cylinder_radii`), which these tests do not re-derive. [`rotary_corpus_parts`] names
//! them, so a test that leaves them out says which; the rotary tests
//! (`rotary_judging.rs`, `rotary_playback.rs`, `cancel.rs`) judge hand-written rotary setups.
#![allow(dead_code)]

use crate::common::*;
use pathcraft_gcode::Profile;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::profile::ToolModel;
use pathcraft_tool::Cutter;
use std::path::Path;
use std::path::PathBuf;

pub fn lines_of(f: &ProgramFile) -> usize {
    f.text.iter().filter(|&&c| c == b'\n').count()
}

/// A corpus job with golden programs.
pub struct CorpusJob {
    pub name: String,
    pub files: Vec<ProgramFile>,
    pub input: VerifyInput,
    /// Every operation burns with a laser head (`laser_line`, `laser_fill`): the program is a
    /// laser program, judged by `verify_laser`, and removes no stock the oracle models.
    pub laser: bool,
}

/// A corpus part: its name, its job file and the index of the setup it runs.
struct Part {
    name: String,
    job: PathBuf,
    setup: usize,
}

/// Every corpus part with golden programs, in name order. A golden directory without a corpus
/// part, or a part whose job or setup cannot be read, is a panic naming it, never skipped.
fn corpus_parts(root: &Path) -> Vec<(Part, PathBuf)> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("tests/golden"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|g| {
            let name = g.file_name().unwrap().to_string_lossy().into_owned();
            (part(root, &name), g)
        })
        .collect()
}

/// The corpus part `name` under `root`: its job and setup from its `expect.json`.
fn part(root: &Path, name: &str) -> Part {
    let dir = root.join("corpus").join(name);
    let expect: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("expect.json")).unwrap_or_else(|e| {
            panic!("{name}: golden programs without corpus/{name}/expect.json: {e}")
        }),
    )
    .unwrap();
    let job = expect["job"]
        .as_str()
        .unwrap_or_else(|| panic!("{name}: expect.json names no `job`"));
    let job = corpus_job(root, name, job).unwrap_or_else(|e| panic!("{e}"));
    let j = read_job(&job);
    let setups = j["setups"].as_array().unwrap();
    let setup = match expect.get("setup") {
        None => {
            assert_eq!(
                setups.len(),
                1,
                "{name}: a job of {} setups, and expect.json names none",
                setups.len()
            );
            0
        }
        Some(id) => {
            let id = id
                .as_str()
                .unwrap_or_else(|| panic!("{name}: `setup` {id} is no setup's id"));
            setups
                .iter()
                .position(|s| s["id"].as_str() == Some(id))
                .unwrap_or_else(|| panic!("{name}: no setup `{id}` in {}", job.display()))
        }
    };
    Part {
        name: name.to_owned(),
        job,
        setup,
    }
}

/// A part's job from its `expect.json` `job`: a file name in the part's directory, or
/// `../<part>/job.json`, the job of another part; anything else is an error, so the path never
/// leaves `corpus/` (xtask's `corpus_job` reads it alike).
pub fn corpus_job(root: &Path, name: &str, job: &str) -> Result<PathBuf, String> {
    let plain = |s: &str| !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':']);
    let other = job
        .strip_prefix("../")
        .and_then(|rest| rest.strip_suffix("/job.json"));
    let corpus = root.join("corpus");
    match other {
        Some(dir) if plain(dir) => Ok(corpus.join(dir).join("job.json")),
        None if plain(job) => Ok(corpus.join(name).join(job)),
        _ => Err(format!(
            "corpus/{name}/expect.json: `job` {job:?} is neither a file of the part's directory \
             nor `../<part>/job.json`"
        )),
    }
}

fn read_job(job: &Path) -> serde_json::Value {
    serde_json::from_str(
        &std::fs::read_to_string(job).unwrap_or_else(|e| panic!("{}: {e}", job.display())),
    )
    .unwrap_or_else(|e| panic!("{}: {e}", job.display()))
}

/// Whether setup `setup` of `job` holds the work on a rotary unit (`workholding.rotary`).
fn is_rotary(job: &serde_json::Value, setup: usize) -> bool {
    job["setups"][setup]["workholding"].get("rotary").is_some()
}

/// Every corpus part on a table setup with golden programs, in name order: its programs and
/// the verify input of its setup. Rotary setups are not among them ([`rotary_corpus_parts`]).
pub fn corpus_jobs() -> Vec<CorpusJob> {
    corpus_jobs_in(&repo())
}

/// [`corpus_jobs`] of the corpus under `root` (its `corpus/` and `tests/golden/`).
pub fn corpus_jobs_in(root: &Path) -> Vec<CorpusJob> {
    let mut out = Vec::new();
    for (p, g) in corpus_parts(root) {
        if is_rotary(&read_job(&p.job), p.setup) {
            continue;
        }
        let files = corpus_files(&g);
        assert!(!files.is_empty(), "{}: no program", p.name);
        let input = corpus_input(&p.job, p.setup);
        let laser = is_laser_job(&p.job, p.setup);
        out.push(CorpusJob {
            name: p.name,
            files,
            input,
            laser,
        });
    }
    out
}

/// The corpus parts on a rotary setup that the corpus tests leave out, by name: a new rotary
/// part is added here, so each test's exclusion stays explicit. A part listed here that is not
/// in this tree yet (it lands with its own pull request) is skipped by [`check_rotary_parts`].
pub const ROTARY_PARTS: [&str; 2] = ["49-hex-bar", "51-stepped-bar"];

/// The rotary corpus parts are exactly [`ROTARY_PARTS`] that this tree has: every rotary part
/// is listed, and every listed part in the tree is rotary.
pub fn check_rotary_parts() {
    let found = rotary_corpus_parts();
    for f in &found {
        assert!(
            ROTARY_PARTS.contains(&f.as_str()),
            "{f}: a rotary corpus part the corpus tests do not list (corpus::ROTARY_PARTS)"
        );
    }
    for p in ROTARY_PARTS {
        if repo().join("corpus").join(p).exists() {
            assert!(
                found.iter().any(|f| f == p),
                "{p}: listed in corpus::ROTARY_PARTS, but not a rotary setup"
            );
        }
    }
}

/// The corpus parts on a rotary setup, in name order: those [`corpus_jobs`] leaves out.
pub fn rotary_corpus_parts() -> Vec<String> {
    rotary_corpus_parts_in(&repo())
}

/// [`rotary_corpus_parts`] of the corpus under `root`.
pub fn rotary_corpus_parts_in(root: &Path) -> Vec<String> {
    corpus_parts(root)
        .into_iter()
        .filter(|(p, _)| is_rotary(&read_job(&p.job), p.setup))
        .map(|(p, _)| p.name)
        .collect()
}

/// Whether setup `setup` of a corpus job burns with a laser: every operation of it is a laser
/// kind (`laser_*`) and the job lists a laser head. A setup mixing laser and cutter operations,
/// or one whose laser operations name no head, is a corpus these tests do not know how to
/// judge: a panic, never a guess.
pub fn is_laser_job(job: &Path, setup: usize) -> bool {
    let j = read_job(job);
    let kinds: Vec<String> = j["setups"][setup]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            let k = o["kind"].as_object().unwrap();
            assert_eq!(k.len(), 1, "{}: operation kind {k:?}", job.display());
            k.keys().next().unwrap().clone()
        })
        .collect();
    let lasers = kinds.iter().filter(|k| k.starts_with("laser_")).count();
    if lasers == 0 {
        return false;
    }
    assert_eq!(
        lasers,
        kinds.len(),
        "{}: laser and cutter operations in one setup ({kinds:?})",
        job.display()
    );
    assert!(
        j["lasers"].as_array().is_some_and(|l| !l.is_empty()),
        "{}: laser operations without a laser head",
        job.display()
    );
    true
}

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

pub fn num(v: &serde_json::Value) -> f64 {
    v.as_f64().unwrap()
}

pub fn vec3(a: &serde_json::Value) -> pathcraft_geom::Vec3 {
    v(num(&a[0]), num(&a[1]), num(&a[2]))
}

/// The box a job's stock shape spans in the job frame: a box's corners, or a cylinder's
/// (`center` its middle, `axis` its direction, as the job format gives it) bounding box.
pub fn stock_bounds(
    shape: &serde_json::Value,
    job: &Path,
) -> (pathcraft_geom::Vec3, pathcraft_geom::Vec3) {
    if let Some(b) = shape.get("box") {
        return (vec3(&b["min"]), vec3(&b["max"]));
    }
    let Some(c) = shape.get("cylinder") else {
        panic!("{}: stock shape {shape}", job.display());
    };
    let axis = pathcraft_geom::UnitVec3::new(vec3(&c["axis"]))
        .unwrap_or_else(|| panic!("{}: cylinder axis {}", job.display(), c["axis"]))
        .get();
    let (centre, r, half) = (
        vec3(&c["center"]),
        num(&c["radius"]),
        num(&c["length"]) / 2.0,
    );
    // Along each coordinate: the axis's half length projected, and the end discs' reach across.
    let reach = |a: f64| a.abs() * half + r * (1.0 - a * a).max(0.0).sqrt();
    let e = v(reach(axis.x), reach(axis.y), reach(axis.z));
    (centre - e, centre + e)
}

/// The verify input of a table setup of a corpus job, enough for its stock: its stock in its
/// WCS (a box; cylinder stock as the box it spans, as the engine gives the oracle a table
/// setup's stock), its tools, its controller's dialect. The part only bounds the triangle
/// count, so a box stands for it.
pub fn corpus_input(job: &Path, setup: usize) -> VerifyInput {
    let j = read_job(job);
    assert!(
        !is_rotary(&j, setup),
        "{}: setup {setup} is a rotary setup, which these tests do not build an input for",
        job.display()
    );
    let s = &j["setups"][setup];
    let (min, max) = stock_bounds(&s["stock"]["shape"], job);
    let o = &s["wcs"]["origin"];
    let pick = |w: &serde_json::Value, lo: f64, hi: f64| match w.as_str().unwrap() {
        "min" | "bottom" => lo,
        "max" | "top" => hi,
        "center" => (lo + hi) / 2.0,
        other => panic!("{}: stock corner {other}", job.display()),
    };
    let origin = if o.as_str() == Some("stock_top_center") {
        v((min.x + max.x) / 2.0, (min.y + max.y) / 2.0, max.z)
    } else if let Some(c) = o.get("stock_corner") {
        v(
            pick(&c["x"], min.x, max.x),
            pick(&c["y"], min.y, max.y),
            pick(&c["z"], min.z, max.z),
        )
    } else if let Some(e) = o.get("explicit") {
        vec3(e)
    } else {
        panic!("{}: WCS origin {o}", job.display())
    };
    let (smin, smax) = (min - origin, max - origin);
    let mut inp = input(box_mesh(smin, smax), smin, smax);
    inp.start = v(smin.x, smin.y, smax.z + 50.0);
    inp.tools.clear();
    for t in j["tools"].as_array().unwrap() {
        let t = &t["tool"];
        let n = t["number"].as_u64().unwrap() as u32;
        // The job's cutter as written, of any kind the tool format has; the oracle's own
        // reading of it must accept it, or the corpus job cannot be judged here.
        let cutter: Cutter = serde_json::from_value(t["cutter"].clone())
            .unwrap_or_else(|e| panic!("{}: T{n}: cutter {}: {e}", job.display(), t["cutter"]));
        let mut tool = flat_tool(n, cutter.diameter());
        tool.name = format!("T{n} {}", cutter.kind_name());
        tool.cutter = cutter;
        tool.flute_length = num(&t["flute_length"]);
        tool.shank_d = num(&t["shank_d"]);
        if let Err(e) = ToolModel::from_tool(&tool) {
            panic!(
                "{}: T{n} ({}): the oracle cannot judge this cutter: {e}",
                job.display(),
                cutter.kind()
            );
        }
        inp.tools.insert(n, tool);
    }
    let machine = j["machine"]["ref"]["id"].as_str().unwrap();
    let m: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo().join("machines").join(format!("{machine}.json"))).unwrap(),
    )
    .unwrap();
    inp.dialect = match m["controller"]["dialect"].as_str().unwrap() {
        "grbl" => Profile::grbl_1_1(),
        d => Profile::for_dialect(d)
            .unwrap_or_else(|| panic!("{}: no reader profile for dialect {d}", job.display())),
    }
    // The machine's stated arc tolerance, as the engine sets it (D94, D112).
    .with_arc_tolerance(m["controller"]["arc_tolerance_mm"].as_f64());
    inp
}

/// The program files of a corpus job: `expected.nc`, or `expected.T<n>.nc` for each tool.
pub fn corpus_files(golden: &Path) -> Vec<ProgramFile> {
    let mut names: Vec<String> = std::fs::read_dir(golden)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("expected") && n.ends_with(".nc"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let tool = n
                .strip_prefix("expected.T")
                .and_then(|t| t.strip_suffix(".nc"))
                .map(|t| t.parse().unwrap());
            ProgramFile {
                text: std::fs::read(golden.join(&n)).unwrap(),
                name: n,
                tool,
            }
        })
        .collect()
}

/// About `n` points spread over each file, its first and last lines, and past its end.
pub fn spread(files: &[ProgramFile], n: usize) -> Vec<SnapshotAt> {
    let mut at = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        let lines = lines_of(f);
        let mut ls: Vec<usize> = (0..=n).map(|k| k * lines / n).collect();
        ls.extend([1, 2, lines.saturating_sub(1), lines + 1]);
        ls.sort();
        ls.dedup();
        at.extend(ls.into_iter().map(|line| SnapshotAt { file: fi, line }));
    }
    at
}
