//! `cargo xtask fuzz`: the `cargo fuzz` targets of `fuzz/` on untrusted bytes (golden rule 3;
//! docs/workflow.md, "Fuzzing").
//!
//! Each target runs libFuzzer in fork mode for the given time on its checked-in seeds
//! (`fuzz/seeds/<target>`) and its working corpus (`fuzz/corpus/<target>`, not tracked), with
//! caps on input length, memory and the time of one input. A crash, an input over the memory cap
//! and one over the time cap are findings: the run goes on past them, lists them at its end and
//! fails. The fuzz crate is not a workspace member and needs a nightly toolchain with
//! `cargo-fuzz`, so no other gate builds it and `cargo xtask ci` does not run this one.

use std::path::Path;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;

/// The targets (`fuzz/fuzz_targets/<name>.rs`) and what each reads.
pub const TARGETS: &[(&str, &str)] = &[
    ("gcode", "the G-code reader (crates/gcode)"),
    ("stl", "STL import, binary and ASCII (crates/mesh)"),
    ("dxf", "DXF import (crates/import)"),
    ("svg", "SVG import (crates/import)"),
    (
        "font",
        "the SVG font and Hershey font readers and text layout (crates/import)",
    ),
    ("threemf", "3MF import (crates/import)"),
    ("step", "STEP import (crates/import)"),
    ("job", "the job file loader (crates/job)"),
    ("machine", "the machine file loader (crates/job)"),
    ("tools", "the tool library loader (crates/job)"),
];

/// The toolchain `cargo fuzz` builds with (it needs `-Z` flags).
const TOOLCHAIN: &str = "nightly";

/// Longest generated input, in bytes. The front ends read files up to 1 GiB; the fuzzer finds
/// more in the same time on short inputs, and every seed fits.
const MAX_LEN: u32 = 65_536;

/// Memory of one fuzzing process (MiB), allocations included; an input that needs more is a
/// finding (`oom-…`): an input-sized allocation without a cap (golden rule 3).
const RSS_LIMIT_MB: u32 = 2048;

/// Seconds one input may take; a slower one is a finding (`timeout-…`).
const TIMEOUT_S: u32 = 20;

/// The default time per target, in minutes.
const DEFAULT_MINUTES: u64 = 15;

/// What `cargo xtask fuzz` was asked to do.
#[derive(Debug, PartialEq)]
pub struct Options {
    /// Seconds each target runs.
    pub seconds: u64,
    /// Targets that run at the same time.
    pub jobs: usize,
    pub targets: Vec<&'static str>,
}

/// Reads the arguments after `fuzz`: `[--minutes <m> | --hours <h>] [--jobs <n>] [target…]`.
pub fn parse(args: &[String], cores: usize) -> Result<Options, String> {
    let mut seconds = None;
    let mut jobs = None;
    let mut targets = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--minutes" | "--hours" => {
                let unit = if a == "--hours" { 3600 } else { 60 };
                if seconds.is_some() {
                    return Err("fuzz: give --minutes or --hours once".to_owned());
                }
                seconds = Some(
                    number(it.next(), a)?
                        .checked_mul(unit)
                        .ok_or_else(|| format!("fuzz: {a} is too long"))?,
                );
            }
            "--jobs" => {
                jobs = Some(
                    usize::try_from(number(it.next(), a)?)
                        .map_err(|_| "fuzz: --jobs is too large".to_owned())?,
                );
            }
            name => match TARGETS.iter().find(|(t, _)| *t == name) {
                Some((t, _)) if !targets.contains(t) => targets.push(*t),
                Some(_) => {}
                None => {
                    let known: Vec<&str> = TARGETS.iter().map(|(t, _)| *t).collect();
                    return Err(format!(
                        "fuzz: unknown target or option `{name}`; the targets are {}",
                        known.join(", ")
                    ));
                }
            },
        }
    }
    if targets.is_empty() {
        targets = TARGETS.iter().map(|(t, _)| *t).collect();
    }
    Ok(Options {
        seconds: seconds.unwrap_or(DEFAULT_MINUTES * 60),
        jobs: jobs.unwrap_or(cores).min(targets.len()),
        targets,
    })
}

/// A whole number above 0 after `flag`.
fn number(value: Option<&String>, flag: &str) -> Result<u64, String> {
    match value.map(|v| v.parse::<u64>()) {
        Some(Ok(n)) if n > 0 => Ok(n),
        _ => Err(format!("fuzz: {flag} takes a whole number above 0")),
    }
}

/// `cargo fuzz` on the fuzz toolchain. The variables with which the pinned cargo started xtask
/// are removed: `cargo-fuzz` would otherwise build with that cargo and compiler.
fn cargo_fuzz(root: &Path) -> Command {
    let mut cmd = Command::new("rustup");
    cmd.args(["run", TOOLCHAIN, "cargo", "fuzz"]);
    for var in ["CARGO", "RUSTC", "RUSTDOC", "RUSTUP_TOOLCHAIN"] {
        cmd.env_remove(var);
    }
    cmd.current_dir(root);
    cmd
}

/// The statistics of a target's run, from libFuzzer's fork-mode status lines
/// (`#<runs>: cov: … exec/s: <n> oom/timeout/crash: <o>/<t>/<c> time: <s>s …`).
#[derive(Debug, Default, PartialEq)]
pub struct Stats {
    pub runs: u64,
    pub seconds: u64,
    pub cov: u64,
    pub ooms: u64,
    pub timeouts: u64,
    pub crashes: u64,
}

/// The last status line of a log; `None` when the log has none (the target did not start).
pub fn stats(log: &str) -> Option<Stats> {
    log.lines().rev().find_map(status_line)
}

fn status_line(line: &str) -> Option<Stats> {
    let (runs, rest) = line.strip_prefix('#')?.split_once(':')?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let after = |key: &str| {
        let at = words.iter().position(|w| *w == key)?;
        words.get(at.checked_add(1)?).copied()
    };
    let mut found = after("oom/timeout/crash:")?
        .split('/')
        .map(str::parse::<u64>);
    Some(Stats {
        runs: runs.parse().ok()?,
        seconds: after("time:")?.strip_suffix('s')?.parse().ok()?,
        cov: after("cov:")?.parse().ok()?,
        ooms: found.next()?.ok()?,
        timeouts: found.next()?.ok()?,
        crashes: found.next()?.ok()?,
    })
}

/// The findings libFuzzer wrote for a target (`fuzz/artifacts/<target>/`), sorted.
fn findings(root: &Path, target: &str) -> Vec<String> {
    let dir = root.join("fuzz").join("artifacts").join(target);
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .map(|n| format!("fuzz/artifacts/{target}/{n}"))
        .collect();
    names.sort();
    names
}

fn start(root: &Path, target: &str, seconds: u64) -> Result<Child, String> {
    let corpus = root.join("fuzz").join("corpus").join(target);
    let logs = root.join("fuzz").join("logs");
    for dir in [&corpus, &logs] {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let log = logs.join(format!("{target}.log"));
    let file = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let mut cmd = cargo_fuzz(root);
    cmd.args(["run", target]);
    // New inputs go to the first directory; the seeds are only read.
    cmd.arg(format!("fuzz/corpus/{target}"));
    cmd.arg(format!("fuzz/seeds/{target}"));
    cmd.arg("--");
    cmd.arg(format!("-max_total_time={seconds}"));
    cmd.arg(format!("-max_len={MAX_LEN}"));
    cmd.arg(format!("-rss_limit_mb={RSS_LIMIT_MB}"));
    cmd.arg(format!("-timeout={TIMEOUT_S}"));
    // Fork mode: the run goes on past a finding and counts it.
    cmd.args([
        "-fork=1",
        "-ignore_crashes=1",
        "-ignore_ooms=1",
        "-ignore_timeouts=1",
    ]);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(file);
    cmd.spawn()
        .map_err(|e| format!("fuzz: cannot start {target}: {e}"))
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let opts = parse(args, cores)?;

    let mut probe = cargo_fuzz(root);
    probe.arg("--version");
    probe.stdout(Stdio::null()).stderr(Stdio::null());
    if !probe.status().is_ok_and(|s| s.success()) {
        return Err(format!(
            "fuzz: `cargo fuzz` does not run on the {TOOLCHAIN} toolchain; install both with\n  \
             rustup toolchain install {TOOLCHAIN} --profile minimal\n  \
             cargo +{TOOLCHAIN} install cargo-fuzz --locked"
        ));
    }
    let mut build = cargo_fuzz(root);
    build.arg("build");
    if !build.status().is_ok_and(|s| s.success()) {
        return Err("fuzz: the targets do not build".to_owned());
    }

    println!(
        "fuzz: {} target(s), {} s each, {} at a time; logs in fuzz/logs/",
        opts.targets.len(),
        opts.seconds,
        opts.jobs
    );
    let mut problems = Vec::new();
    for round in opts.targets.chunks(opts.jobs.max(1)) {
        let mut running = Vec::new();
        for target in round {
            running.push((*target, start(root, target, opts.seconds)?));
        }
        for (target, mut child) in running {
            let status = child
                .wait()
                .map_err(|e| format!("fuzz: cannot wait for {target}: {e}"))?;
            let log = std::fs::read_to_string(root.join(format!("fuzz/logs/{target}.log")))
                .unwrap_or_default();
            let found = findings(root, target);
            match stats(&log) {
                Some(s) => println!(
                    "fuzz: {target}: {} runs in {} s ({}/s), coverage {}, \
                     {} crash(es), {} out of memory, {} timeout(s)",
                    s.runs,
                    s.seconds,
                    s.runs.checked_div(s.seconds).unwrap_or(0),
                    s.cov,
                    s.crashes,
                    s.ooms,
                    s.timeouts
                ),
                None => problems.push(format!(
                    "{target}: no status line in fuzz/logs/{target}.log ({status})"
                )),
            }
            // libFuzzer ends with a failure status after a finding it ignored; the files say more.
            if !status.success() && found.is_empty() {
                problems.push(format!("{target}: {status}; see fuzz/logs/{target}.log"));
            }
            problems.extend(found);
        }
    }
    if problems.is_empty() {
        println!("fuzz: no findings");
        Ok(())
    } else {
        Err(format!(
            "fuzz: {} finding(s); reproduce one with `cargo +{TOOLCHAIN} fuzz run <target> \
             <file>` and shrink it with `cargo +{TOOLCHAIN} fuzz tmin <target> <file>` \
             (docs/workflow.md, \"Fuzzing\")\n  {}",
            problems.len(),
            problems.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_defaults_run_every_target() {
        let o = parse(&[], 4).unwrap();
        assert_eq!(o.seconds, 900);
        assert_eq!(o.jobs, 4);
        assert_eq!(o.targets.len(), TARGETS.len());
        // More cores than targets start no more than the targets.
        assert_eq!(parse(&[], 64).unwrap().jobs, TARGETS.len());
    }

    #[test]
    fn time_jobs_and_targets_are_read() {
        let o = parse(
            &args(&["--hours", "24", "--jobs", "2", "step", "gcode", "step"]),
            8,
        );
        assert_eq!(
            o,
            Ok(Options {
                seconds: 86_400,
                jobs: 2,
                targets: vec!["step", "gcode"],
            })
        );
        assert_eq!(parse(&args(&["--minutes", "5", "dxf"]), 8).unwrap().jobs, 1);
    }

    #[test]
    fn bad_arguments_are_errors() {
        for bad in [
            &["--minutes"][..],
            &["--minutes", "0"],
            &["--minutes", "x"],
            &["--hours", "1", "--minutes", "1"],
            &["--hours", "99999999999999999"],
            &["--jobs", "0"],
            &["--jobs", "-1"],
            &["png"],
        ] {
            assert!(parse(&args(bad), 4).is_err(), "{bad:?}");
        }
    }

    /// Every target has its source file, its `[[bin]]` and at least one seed; every source file
    /// and seed directory is a target.
    #[test]
    fn the_targets_match_the_fuzz_crate() {
        let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fuzz");
        let manifest = std::fs::read_to_string(fuzz.join("Cargo.toml")).unwrap();
        let listed = |dir: &str| {
            let mut names: Vec<String> = std::fs::read_dir(fuzz.join(dir))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .map(|n| n.trim_end_matches(".rs").to_owned())
                .collect();
            names.sort();
            names
        };
        let mut targets: Vec<&str> = TARGETS.iter().map(|(t, _)| *t).collect();
        targets.sort_unstable();
        assert_eq!(listed("fuzz_targets"), targets);
        assert_eq!(listed("seeds"), targets);
        for t in targets {
            assert!(manifest.contains(&format!("name = \"{t}\"\n")), "{t}");
            let seeds = std::fs::read_dir(fuzz.join("seeds").join(t)).unwrap();
            assert!(seeds.count() > 0, "{t} has no seed");
        }
    }

    #[test]
    fn the_last_status_line_gives_the_statistics() {
        let log = "INFO: Running with entropic power schedule (0xFF, 100).\n\
            #1195: cov: 5195 ft: 17254 corp: 417 exec/s: 89 oom/timeout/crash: 0/0/0 time: 16s job: 4 dft_time: 0\n\
            #not a status line\n\
            #2169: cov: 5199 ft: 17322 corp: 438 exec/s: 60 oom/timeout/crash: 1/2/3 time: 24s job: 6 dft_time: 0\n\
            INFO: fuzzed for 24 seconds, wrapping up soon\n";
        assert_eq!(
            stats(log),
            Some(Stats {
                runs: 2169,
                seconds: 24,
                cov: 5199,
                ooms: 1,
                timeouts: 2,
                crashes: 3,
            })
        );
        assert_eq!(stats("error: could not compile\n#12: cov: x\n"), None);
    }
}
