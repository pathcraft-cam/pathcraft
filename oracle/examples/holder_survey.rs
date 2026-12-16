//! A survey of the holder check on the corpus (M6.21; not a test, not a default): every cutter
//! corpus job verified twice, as written and with one **survey holder** added to each of its
//! tools, and each finding the holder adds printed with its file, line, piece and depth.
//!
//! The survey holder is a survey input only, named nowhere else: a generic collet nut 35 mm
//! across and 25 mm high, starting at the tool's stickout from the job. The corpus tools carry
//! no holder data, so this shows what the check would say if they did; whether a hit is the
//! holder really dipping into the work or an artefact of the conservative rapid box is for the
//! reader, one by one (the M6.21 pull request lists them).
//!
//! The corpus loader stands a box for the part (`tests/corpus`), so only the holder against
//! the stock is surveyed: part findings (detail `…, exact`) are left out.
//!
//! Run: `cargo run -p pathcraft-oracle --release --example holder_survey`. It reads the
//! corpus and the goldens and writes nothing.

#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/corpus/mod.rs"]
mod corpus;

use corpus::CorpusJob;
use corpus::corpus_jobs;
use corpus::num;
use corpus::repo;
use pathcraft_oracle::Finding;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_sequence;
use pathcraft_tool::HolderSection;
use std::time::Instant;

/// The survey holder: diameter and height (mm). A survey input only.
const SURVEY_HOLDER_D: f64 = 35.0;
const SURVEY_HOLDER_H: f64 = 25.0;

fn holder_findings(r: &pathcraft_oracle::Report) -> Vec<&Finding> {
    r.findings
        .iter()
        .filter(|f| f.code == code::HOLDER_CONTACT || f.code == code::FIXTURE_CONTACT)
        .filter(|f| !f.detail.as_deref().is_some_and(|d| d.ends_with("exact")))
        // A fixture finding is the holder's only where it names a piece; the cutter column's
        // own name the fixture (review of #608, N6).
        .filter(|f| {
            f.code == code::HOLDER_CONTACT
                || f.detail
                    .as_deref()
                    .is_some_and(|d| d.starts_with("holder[") || d.starts_with("above holder["))
        })
        .collect()
}

#[allow(clippy::disallowed_methods)] // Instant::now: the survey reports its run time
fn main() {
    let (mut jobs, mut hit_jobs) = (0usize, 0usize);
    let (mut t_without, mut t_with) = (0.0f64, 0.0f64);
    for CorpusJob {
        name,
        files,
        input,
        laser,
    } in corpus_jobs()
    {
        if laser {
            continue;
        }
        jobs += 1;
        // The job's stickout per tool.
        let job: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(repo().join("corpus").join(&name).join("job.json"))
                .expect("job.json"),
        )
        .expect("job.json is JSON");
        let mut with = input.clone();
        for t in job["tools"].as_array().into_iter().flatten() {
            let t = &t["tool"];
            let Some(n) = t["number"].as_u64().map(|n| n as u32) else {
                continue;
            };
            if let Some(tool) = with.tools.get_mut(&n) {
                tool.stickout = num(&t["stickout"]);
                tool.gauge_length = tool.stickout + SURVEY_HOLDER_H + 20.0;
                tool.holder = vec![HolderSection {
                    z0: tool.stickout,
                    z1: tool.stickout + SURVEY_HOLDER_H,
                    d0: SURVEY_HOLDER_D,
                    d1: SURVEY_HOLDER_D,
                }];
            }
        }
        let t0 = Instant::now();
        let r0 = verify_sequence(&files, &input);
        let t1 = Instant::now();
        let r1 = verify_sequence(&files, &with);
        let t2 = Instant::now();
        t_without += (t1 - t0).as_secs_f64();
        t_with += (t2 - t1).as_secs_f64();
        let before = holder_findings(&r0).len();
        let added = holder_findings(&r1);
        if added.len() > before {
            hit_jobs += 1;
        }
        for f in &added {
            let file = files.get(f.file).map_or("?", |p| p.name.as_str());
            println!(
                "{name}\t{file}\tline {}\t{}\t{}\t{:.4} mm\t{}",
                f.line,
                f.code,
                f.detail.as_deref().unwrap_or(""),
                f.value.unwrap_or(0.0),
                f.message
            );
        }
    }
    println!(
        "holder survey: {jobs} cutter jobs, {hit_jobs} with holder findings; verify {t_without:.1} s as written, {t_with:.1} s with the survey holder"
    );
}
