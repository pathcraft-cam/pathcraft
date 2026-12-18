//! Corpus programs for the oracle's tests: the golden programs in `tests/golden` with a verify
//! input built from their corpus job (stock, WCS, tools of any cutter kind the oracle judges,
//! dialect; a box stands for the part), and whether the job burns with a laser (oracle.md §2b),
//! whose program removes no stock the oracle models.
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

/// Every corpus job with golden programs, in name order.
pub fn corpus_jobs() -> Vec<CorpusJob> {
    let mut jobs: Vec<PathBuf> = std::fs::read_dir(repo().join("tests/golden"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    jobs.sort();
    let mut out = Vec::new();
    for g in jobs {
        let name = g.file_name().unwrap().to_string_lossy().into_owned();
        let job = repo().join("corpus").join(&name);
        if !job.join("job.json").exists() {
            continue;
        }
        let files = corpus_files(&g);
        assert!(!files.is_empty(), "{name}: no program");
        let input = corpus_input(&job);
        let laser = is_laser_job(&job);
        out.push(CorpusJob {
            name,
            files,
            input,
            laser,
        });
    }
    out
}

/// Whether a corpus job is a laser job: every operation of its setups is a laser kind
/// (`laser_*`) and it lists a laser head. A job mixing laser and cutter operations, or one
/// whose laser operations name no head, is a corpus these tests do not know how to judge: a
/// panic, never a guess.
pub fn is_laser_job(job: &Path) -> bool {
    let j: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(job.join("job.json")).unwrap()).unwrap();
    let kinds: Vec<String> = j["setups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["operations"].as_array().unwrap())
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
        "{}: laser and cutter operations in one job ({kinds:?})",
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

/// The verify input of a corpus job, enough for its stock: its stock box in its WCS, its tools,
/// its controller's dialect. The part only bounds the triangle count, so a box stands for it.
pub fn corpus_input(job: &Path) -> VerifyInput {
    let j: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(job.join("job.json")).unwrap()).unwrap();
    let setups = j["setups"].as_array().unwrap();
    assert_eq!(setups.len(), 1, "{}: one setup", job.display());
    let s = &setups[0];
    let shape = &s["stock"]["shape"]["box"];
    let (min, max) = (vec3(&shape["min"]), vec3(&shape["max"]));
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
