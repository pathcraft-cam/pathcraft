//! `cargo xtask queue`: the decisions of the label-driven merge queue (D80, D83;
//! docs/workflow.md, "Merge queue"), kept here so that they have tests;
//! `.github/workflows/queue.yml` and `.github/workflows/ci.yml` only fetch, run and write.
//!
//! - `select` picks the next batch: a ready pull request into `main` labelled `queue-single`
//!   (the earliest labelled one, alone), or else up to [`MAX_BATCH`] labelled `merge-queue`, in
//!   the order the label was added. A pull request is taken only when the latest [`CHECK`] and
//!   [`OWNER_PATHS`] checks of its head passed.
//! - `plan` turns the gate's outcome into the statuses, comments, label changes and merges the
//!   report job writes. A green batch is merged in the tested order, each pull request pinned to
//!   its tested head, and only while `main` is still at the batch's base, so that what lands is
//!   the tested tree. A pull request closed or pushed to after testing stops the merging there;
//!   the ones after it stay in the queue.
//! - `requeue` answers a merge the report job could not make (main moved meanwhile, or GitHub
//!   refused it): nothing more is merged, and the pull requests from that one on are commented
//!   and stay in the queue, except one GitHub refused with its tested head, which leaves it.
//! - `gated` decides whether a push to `main` was already gated: walking the first-parent history
//!   from the pushed commit back to a batch's base, every commit must have merged (a merge
//!   commit's second parent, or a squash merge's pull request head) a head that carries a
//!   success [`CONTEXT`] status of one and the same batch on that base. Anything else, an API
//!   error included, runs the full check.
//!
//! Everything read from the API is hostile input (AGENTS.md golden rule 3): fields are checked,
//! SHAs must be 40 hex digits, lists and pages are capped, and an error is returned, never a
//! panic. The API is reached through [`Api`], which the tests replace with fixtures.

use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;
use std::process::Command;

/// The label the owner adds to a green pull request to queue it.
pub const LABEL_QUEUE: &str = "merge-queue";
/// A pull request that failed in a batch of several, tested alone next.
pub const LABEL_SINGLE: &str = "queue-single";
/// The batch passed; merge in the order of the queue's comment.
pub const LABEL_PASSED: &str = "queue-passed";
/// Tested alone, it failed the full gate.
pub const LABEL_FAILED: &str = "queue-failed";
/// The commit status the queue sets on each tested head.
pub const CONTEXT: &str = "merge-queue";
/// The check of a pull request's quick check that must have passed.
pub const CHECK: &str = "gates (ubuntu-24.04)";
/// The second check that must have passed: owner-paths.yml, which fails a pull request mixing the
/// oracle's paths with other files unless the owner labelled it `oracle-mixed` (D33, D35).
pub const OWNER_PATHS: &str = "owner-paths";
/// The branch the queue merges onto.
pub const BASE_BRANCH: &str = "main";
/// The most pull requests in one batch.
pub const MAX_BATCH: usize = 5;
/// The most pages of 100 read from one list endpoint.
const MAX_PAGES: usize = 10;
const PER_PAGE: usize = 100;

/// A GET of the repository's REST API: `path` is relative to `repos/{owner}/{repo}/`.
pub trait Api {
    fn get(&self, path: &str) -> Result<Value, String>;
}

/// The real API, through `gh api` (its token comes from `GH_TOKEN`).
pub struct Gh {
    pub repo: String,
}

impl Api for Gh {
    fn get(&self, path: &str) -> Result<Value, String> {
        let out = Command::new("gh")
            .args(["api", "-H", "Accept: application/vnd.github+json"])
            .arg(format!("repos/{}/{path}", self.repo))
            .output()
            .map_err(|e| format!("cannot run gh: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "gh api {path} failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        serde_json::from_slice(&out.stdout).map_err(|e| format!("gh api {path}: invalid JSON: {e}"))
    }
}

/// `cargo xtask queue <select | plan | gated> ...`; prints the result as JSON on stdout.
pub fn run(args: &[String]) -> Result<(), String> {
    let (cmd, rest) = args
        .split_first()
        .ok_or_else(|| "queue: needs select, plan or gated".to_owned())?;
    let opts = Opts::parse(rest)?;
    let repo = match opts.value("--repo") {
        Some(r) => r.to_owned(),
        None => std::env::var("GITHUB_REPOSITORY")
            .map_err(|_| "queue: --repo or $GITHUB_REPOSITORY is needed".to_owned())?,
    };
    if !valid_repo(&repo) {
        return Err(format!("queue: {repo:?} is no owner/name"));
    }
    let api = Gh { repo };
    let out = match cmd.as_str() {
        "select" => select(&api)?.to_json(),
        "plan" => {
            let batch = Batch::from_json(&read_json(opts.need("--batch")?)?)?;
            let merge = read_merge(opts.need("--merge")?)?;
            let run = run_info(&opts)?;
            plan(&api, &batch, merge.as_ref(), opts.need("--result")?, &run)?.to_json()
        }
        "requeue" => {
            let batch = Batch::from_json(&read_json(opts.need("--batch")?)?)?;
            let merge = read_merge(opts.need("--merge")?)?
                .ok_or_else(|| "queue requeue: --merge is empty".to_owned())?;
            let stop = match (opts.value("--main-moved"), opts.value("--error")) {
                (Some(sha), None) => Stop::MainMoved(sha.to_owned()),
                (None, Some(e)) => Stop::Refused(e.to_owned()),
                _ => return Err("queue requeue: one of --main-moved or --error".to_owned()),
            };
            let failed = parse_u64(opts.need("--failed")?)?;
            requeue(&api, &batch, &merge, failed, &stop, &run_info(&opts)?)?.to_json()
        }
        // Never fails on the API: an error means the full check runs.
        "gated" => {
            let head = opts.need("--head")?;
            match gated(&api, head) {
                Ok(d) => d.to_json(),
                Err(e) => Decision {
                    full: true,
                    reason: format!("the history could not be checked ({e})"),
                }
                .to_json(),
            }
        }
        other => return Err(format!("queue: unknown subcommand {other:?}")),
    };
    println!("{out}");
    Ok(())
}

struct Opts(Vec<(String, String)>);

impl Opts {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut pairs = Vec::new();
        let mut rest = args;
        loop {
            match rest {
                [] => return Ok(Opts(pairs)),
                [flag, value, tail @ ..] if flag.starts_with("--") && !value.starts_with("--") => {
                    if pairs.iter().any(|(f, _)| f == flag) {
                        return Err(format!("queue: {flag} given twice"));
                    }
                    pairs.push((flag.clone(), value.clone()));
                    rest = tail;
                }
                [other, ..] => return Err(format!("queue: unexpected argument {other:?}")),
            }
        }
    }
    fn value(&self, flag: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(f, _)| f == flag)
            .map(|(_, v)| v.as_str())
    }
    fn need(&self, flag: &str) -> Result<&str, String> {
        self.value(flag)
            .ok_or_else(|| format!("queue: {flag} is needed"))
    }
}

fn read_json(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path}: invalid JSON: {e}"))
}

/// The gate's merge outcome; an empty file (the gate job did not get that far) is `None`.
fn read_merge(path: &str) -> Result<Option<MergeOutcome>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("queue: --merge: {e}"))?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    let v =
        serde_json::from_str(&text).map_err(|e| format!("queue: --merge: invalid JSON: {e}"))?;
    Ok(Some(MergeOutcome::from_json(&v)?))
}

fn run_info(opts: &Opts) -> Result<RunInfo, String> {
    Ok(RunInfo {
        id: parse_u64(opts.need("--run-id")?)?,
        url: opts.need("--run-url")?.to_owned(),
    })
}

fn parse_u64(s: &str) -> Result<u64, String> {
    s.parse::<u64>()
        .map_err(|_| format!("queue: {s:?} is no number"))
}

fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |p: Option<&str>| {
        p.is_some_and(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn is_sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

fn field<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(v, |v, k| v.get(*k))
}

fn str_at<'a>(v: &'a Value, path: &[&str], what: &str) -> Result<&'a str, String> {
    field(v, path)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{what}: no string at {}", path.join(".")))
}

fn sha_at(v: &Value, path: &[&str], what: &str) -> Result<String, String> {
    let s = str_at(v, path, what)?;
    if is_sha(s) {
        Ok(s.to_owned())
    } else {
        Err(format!("{what}: {s:?} at {} is no SHA", path.join(".")))
    }
}

fn u64_at(v: &Value, path: &[&str], what: &str) -> Result<u64, String> {
    field(v, path)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{what}: no number at {}", path.join(".")))
}

fn array<'a>(v: &'a Value, what: &str) -> Result<&'a Vec<Value>, String> {
    v.as_array()
        .ok_or_else(|| format!("{what}: expected a list"))
}

/// Every item of a paged list endpoint, at most [`MAX_PAGES`] pages.
fn paged(api: &dyn Api, path: &str) -> Result<Vec<Value>, String> {
    let mut all = Vec::new();
    for page in 1..=MAX_PAGES {
        let sep = if path.contains('?') { '&' } else { '?' };
        let v = api.get(&format!("{path}{sep}per_page={PER_PAGE}&page={page}"))?;
        let items = array(&v, path)?;
        all.extend(items.iter().cloned());
        if items.len() < PER_PAGE {
            return Ok(all);
        }
    }
    Err(format!("{path}: more than {MAX_PAGES} pages"))
}

// ---------------------------------------------------------------------------------------------
// select

/// A pull request of a batch: its number, the head that is tested and the label it was taken by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedPr {
    pub number: u64,
    pub head: String,
    pub label: String,
}

/// The next batch, or none (`prs` empty) with the reason in `note`.
#[derive(Debug, PartialEq, Eq)]
pub struct Batch {
    /// `main` when the batch was picked; the gate merges onto exactly this commit.
    pub base: Option<String>,
    pub single: bool,
    pub prs: Vec<QueuedPr>,
    /// Labelled pull requests left out, with why.
    pub skipped: Vec<(u64, String)>,
    pub note: Option<String>,
}

impl Batch {
    fn none(note: String) -> Self {
        Batch {
            base: None,
            single: false,
            prs: Vec::new(),
            skipped: Vec::new(),
            note: Some(note),
        }
    }

    pub fn to_json(&self) -> String {
        json!({
            "base": self.base,
            "single": self.single,
            "prs": self.prs.iter().map(|p| json!({
                "number": p.number, "head": p.head, "label": p.label,
            })).collect::<Vec<_>>(),
            "skipped": self.skipped.iter().map(|(n, why)| json!({
                "number": n, "reason": why,
            })).collect::<Vec<_>>(),
            "note": self.note,
        })
        .to_string()
    }

    /// Reads [`Batch::to_json`]'s output back (it passes through the workflow's job outputs).
    pub fn from_json(v: &Value) -> Result<Self, String> {
        const WHAT: &str = "batch";
        let base = match v.get("base") {
            None | Some(Value::Null) => None,
            Some(_) => Some(sha_at(v, &["base"], WHAT)?),
        };
        let prs = array(v.get("prs").unwrap_or(&Value::Null), WHAT)?;
        if prs.len() > MAX_BATCH {
            return Err(format!("batch: {} pull requests", prs.len()));
        }
        let mut list = Vec::new();
        for p in prs {
            let label = str_at(p, &["label"], WHAT)?;
            if label != LABEL_QUEUE && label != LABEL_SINGLE {
                return Err(format!("batch: label {label:?}"));
            }
            let number = u64_at(p, &["number"], WHAT)?;
            if list.iter().any(|q: &QueuedPr| q.number == number) {
                return Err(format!("batch: #{number} twice"));
            }
            list.push(QueuedPr {
                number,
                head: sha_at(p, &["head"], WHAT)?,
                label: label.to_owned(),
            });
        }
        if !list.is_empty() && base.is_none() {
            return Err("batch: pull requests without a base".to_owned());
        }
        Ok(Batch {
            base,
            single: v.get("single").and_then(Value::as_bool).unwrap_or(false),
            prs: list,
            skipped: Vec::new(),
            note: None,
        })
    }
}

/// Picks the next batch.
pub fn select(api: &dyn Api) -> Result<Batch, String> {
    let pulls = paged(api, &format!("pulls?state=open&base={BASE_BRANCH}"))?;
    // (single?, label time, number, head, label)
    let mut eligible: Vec<(bool, Option<String>, u64, String, String)> = Vec::new();
    let mut skipped = Vec::new();
    for pr in &pulls {
        let number = u64_at(pr, &["number"], "pull request")?;
        let labels: Vec<&str> = pr
            .get("labels")
            .and_then(Value::as_array)
            .map(|l| {
                l.iter()
                    .filter_map(|l| l.get("name").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let label = if labels.contains(&LABEL_SINGLE) {
            LABEL_SINGLE
        } else if labels.contains(&LABEL_QUEUE) {
            LABEL_QUEUE
        } else {
            continue;
        };
        if str_at(pr, &["base", "ref"], "pull request")? != BASE_BRANCH {
            continue;
        }
        if pr.get("draft").and_then(Value::as_bool) != Some(false) {
            skipped.push((number, "a draft".to_owned()));
            continue;
        }
        let head = sha_at(pr, &["head", "sha"], "pull request")?;
        if let Err(why) =
            check_passed(api, &head, CHECK).and_then(|()| check_passed(api, &head, OWNER_PATHS))
        {
            skipped.push((number, why));
            continue;
        }
        let when = label_time(api, number, label)?;
        eligible.push((label == LABEL_SINGLE, when, number, head, label.to_owned()));
    }
    // Earliest label first; a pull request without a `labeled` event last; then by number.
    eligible.sort_by(|a, b| (a.1.is_none(), &a.1, a.2).cmp(&(b.1.is_none(), &b.1, b.2)));
    let single = eligible.iter().any(|e| e.0);
    let prs: Vec<QueuedPr> = eligible
        .into_iter()
        .filter(|e| e.0 == single)
        .take(if single { 1 } else { MAX_BATCH })
        .map(|(_, _, number, head, label)| QueuedPr {
            number,
            head,
            label,
        })
        .collect();
    if prs.is_empty() {
        let mut b = Batch::none("no labelled pull request is ready".to_owned());
        b.skipped = skipped;
        return Ok(b);
    }
    let main = api.get(&format!("branches/{BASE_BRANCH}"))?;
    Ok(Batch {
        base: Some(sha_at(&main, &["commit", "sha"], "branch")?),
        single,
        prs,
        skipped,
        note: None,
    })
}

/// The check runs of `head` named `name` (one of this module's constants).
fn check_runs_path(head: &str, name: &str) -> String {
    let query: String = name
        .chars()
        .map(|c| match c {
            ' ' => "%20".to_owned(),
            '(' => "%28".to_owned(),
            ')' => "%29".to_owned(),
            c => c.to_string(),
        })
        .collect();
    format!("commits/{head}/check-runs?check_name={query}&per_page=100")
}

/// Ok when the latest check run `name` of `head` passed, else why not.
fn check_passed(api: &dyn Api, head: &str, name: &str) -> Result<(), String> {
    let v = api.get(&check_runs_path(head, name))?;
    let runs = array(v.get("check_runs").unwrap_or(&Value::Null), "check runs")?;
    let latest = runs
        .iter()
        .filter(|r| r.get("name").and_then(Value::as_str) == Some(name))
        .max_by_key(|r| r.get("id").and_then(Value::as_u64).unwrap_or(0));
    let Some(latest) = latest else {
        return Err(format!("no `{name}` check on {}", short(head)));
    };
    let status = latest.get("status").and_then(Value::as_str).unwrap_or("");
    let conclusion = latest
        .get("conclusion")
        .and_then(Value::as_str)
        .unwrap_or("");
    if status == "completed" && conclusion == "success" {
        Ok(())
    } else {
        Err(format!(
            "`{name}` on {} is {}",
            short(head),
            if status == "completed" {
                conclusion
            } else {
                status
            }
        ))
    }
}

/// When `label` was last added to the pull request (an ISO 8601 time, which sorts as text).
fn label_time(api: &dyn Api, number: u64, label: &str) -> Result<Option<String>, String> {
    let events = paged(api, &format!("issues/{number}/events"))?;
    Ok(events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("labeled")
                && field(e, &["label", "name"]).and_then(Value::as_str) == Some(label)
        })
        .filter_map(|e| e.get("created_at").and_then(Value::as_str))
        .max()
        .map(str::to_owned))
}

// ---------------------------------------------------------------------------------------------
// plan

/// What the gate job's merge step did: merged in order, and dropped with a reason.
#[derive(Debug, PartialEq, Eq)]
pub struct MergeOutcome {
    pub merged: Vec<u64>,
    pub dropped: Vec<(u64, Drop)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// `git merge` stopped on a conflict.
    Conflict,
    /// The head could not be fetched (pushed over since it was picked).
    Fetch,
}

impl MergeOutcome {
    pub fn from_json(v: &Value) -> Result<Self, String> {
        const WHAT: &str = "merge outcome";
        let merged = array(v.get("merged").unwrap_or(&Value::Null), WHAT)?
            .iter()
            .map(|n| {
                n.as_u64()
                    .ok_or_else(|| format!("{WHAT}: {n} is no number"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut dropped = Vec::new();
        for d in array(v.get("dropped").unwrap_or(&Value::Null), WHAT)? {
            let why = match str_at(d, &["reason"], WHAT)? {
                "conflict" => Drop::Conflict,
                "fetch" => Drop::Fetch,
                other => return Err(format!("{WHAT}: reason {other:?}")),
            };
            dropped.push((u64_at(d, &["number"], WHAT)?, why));
        }
        Ok(MergeOutcome { merged, dropped })
    }
}

pub struct RunInfo {
    pub id: u64,
    pub url: String,
}

/// One write of the report job.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Status {
        sha: String,
        state: &'static str,
        description: String,
        target_url: String,
    },
    Comment {
        pr: u64,
        body: String,
    },
    AddLabel {
        pr: u64,
        label: &'static str,
    },
    /// Removing a label the pull request does not carry is not an error.
    RemoveLabel {
        pr: u64,
        label: String,
    },
    /// Merge the pull request with a merge commit, only with head `sha`, and only while `main` is
    /// where the batch's base or the previous merge of this plan left it; else the report job
    /// stops and asks [`requeue`].
    Merge {
        pr: u64,
        sha: String,
        title: String,
    },
}

/// The report job's writes, and a reason to fail the job once they are done.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub fail: Option<String>,
}

impl Plan {
    pub fn to_json(&self) -> String {
        let actions: Vec<Value> = self
            .actions
            .iter()
            .map(|a| match a {
                Action::Status {
                    sha,
                    state,
                    description,
                    target_url,
                } => json!({"kind": "status", "sha": sha, "state": state,
                    "description": description, "target_url": target_url}),
                Action::Comment { pr, body } => json!({"kind": "comment", "pr": pr, "body": body}),
                Action::AddLabel { pr, label } => {
                    json!({"kind": "add_label", "pr": pr, "label": label})
                }
                Action::RemoveLabel { pr, label } => {
                    json!({"kind": "remove_label", "pr": pr, "label": label})
                }
                Action::Merge { pr, sha, title } => {
                    json!({"kind": "merge", "pr": pr, "sha": sha, "title": title})
                }
            })
            .collect();
        json!({"actions": actions, "fail": self.fail}).to_string()
    }
}

/// The status description main's skip rule reads back ([`parse_description`]).
pub fn description(run: u64, base: &str, prs: &[u64]) -> String {
    let list: Vec<String> = prs.iter().map(u64::to_string).collect();
    format!("batch {run} base {} prs {}", short(base), list.join(","))
}

fn pr_list(prs: &[u64]) -> String {
    let list: Vec<String> = prs.iter().map(|n| format!("#{n}")).collect();
    list.join(", ")
}

/// The writes for a batch whose gate job ended with `result` (`needs.gate.result`).
pub fn plan(
    api: &dyn Api,
    batch: &Batch,
    merge: Option<&MergeOutcome>,
    result: &str,
    run: &RunInfo,
) -> Result<Plan, String> {
    if !run.url.starts_with("https://") || run.url.chars().any(char::is_control) {
        return Err(format!("plan: run URL {:?}", run.url));
    }
    let base = match (&batch.base, batch.prs.is_empty()) {
        (_, true) => {
            return Ok(Plan {
                actions: Vec::new(),
                fail: None,
            });
        }
        (Some(b), false) => b.clone(),
        (None, false) => return Err("plan: a batch without a base".to_owned()),
    };
    let Some(merge) = merge else {
        return Ok(Plan {
            actions: Vec::new(),
            fail: Some(format!(
                "the gate job ended {result} without a merge outcome; labels unchanged, the next run takes the batch again"
            )),
        });
    };
    let find = |n: u64| {
        batch
            .prs
            .iter()
            .find(|p| p.number == n)
            .ok_or_else(|| format!("plan: #{n} is not in the batch"))
    };
    let mut seen = BTreeSet::new();
    for n in merge
        .merged
        .iter()
        .chain(merge.dropped.iter().map(|(n, _)| n))
    {
        find(*n)?;
        if !seen.insert(*n) {
            return Err(format!("plan: #{n} merged or dropped twice"));
        }
    }

    let mut actions = Vec::new();
    // Dropped pull requests leave the queue whatever the gate did.
    let mut merged_before: Vec<u64> = Vec::new();
    for p in &batch.prs {
        if merge.merged.contains(&p.number) {
            merged_before.push(p.number);
            continue;
        }
        let Some((_, why)) = merge.dropped.iter().find(|(n, _)| *n == p.number) else {
            continue;
        };
        let body = match why {
            Drop::Conflict if merged_before.is_empty() => format!(
                "The merge queue dropped this pull request from batch {}: its head {} does not merge cleanly onto main {}. Merge main into it, and add `{LABEL_QUEUE}` again once its check is green: {}",
                run.id,
                short(&p.head),
                short(&base),
                run.url
            ),
            Drop::Conflict => format!(
                "The merge queue dropped this pull request from batch {}: its head {} conflicts with main {} plus {} of the same batch. Add `{LABEL_QUEUE}` again once those are merged and this one is updated: {}",
                run.id,
                short(&p.head),
                short(&base),
                pr_list(&merged_before),
                run.url
            ),
            Drop::Fetch => format!(
                "The merge queue dropped this pull request from batch {}: its head {} could not be fetched (pushed over?). Add `{LABEL_QUEUE}` again: {}",
                run.id,
                short(&p.head),
                run.url
            ),
        };
        actions.push(Action::Comment { pr: p.number, body });
        actions.push(Action::RemoveLabel {
            pr: p.number,
            label: p.label.clone(),
        });
    }
    let merged: Vec<&QueuedPr> = batch
        .prs
        .iter()
        .filter(|p| merge.merged.contains(&p.number))
        .collect();
    // The batch's order is the order the gate merged them in.
    let numbers: Vec<u64> = merged.iter().map(|p| p.number).collect();
    if numbers != merge.merged {
        return Err("plan: merged out of the batch's order".to_owned());
    }
    if merged.is_empty() {
        return Ok(Plan {
            actions,
            fail: None,
        });
    }
    let desc = description(run.id, &base, &numbers);
    match result {
        "success" => {
            // What lands must be the tested tree: main still at the base, and each head as tested.
            let main = api.get(&format!("branches/{BASE_BRANCH}"))?;
            let now = sha_at(&main, &["commit", "sha"], "branch")?;
            if now != base {
                for p in &merged {
                    actions.push(Action::Comment {
                        pr: p.number,
                        body: format!(
                            "Batch {} ({} on main {}) passed the full gate, but main is now {}: nothing was merged, so that main only gets a tree the queue tested. This pull request stays in the queue and is tested again on the new main: {}",
                            run.id, pr_list(&numbers), short(&base), short(&now), run.url
                        ),
                    });
                }
                return Ok(Plan {
                    actions,
                    fail: None,
                });
            }
            let mut stopped: Option<u64> = None;
            for p in &merged {
                if let Some(k) = stopped {
                    actions.push(Action::Comment {
                        pr: p.number,
                        body: format!(
                            "Batch {} passed the full gate, but #{k} before this pull request changed after testing, so the queue stopped merging there. This pull request was not merged; it stays in the queue and is tested again on the new main: {}",
                            run.id, run.url
                        ),
                    });
                    continue;
                }
                let pr = api.get(&format!("pulls/{}", p.number))?;
                let head = sha_at(&pr, &["head", "sha"], "pull request")?;
                let open = pr.get("state").and_then(Value::as_str) == Some("open");
                if open && head == p.head {
                    actions.push(Action::Status {
                        sha: p.head.clone(),
                        state: "success",
                        description: desc.clone(),
                        target_url: run.url.clone(),
                    });
                    actions.push(Action::Merge {
                        pr: p.number,
                        sha: p.head.clone(),
                        title: format!(
                            "Merge pull request #{} (merge queue batch {})",
                            p.number, run.id
                        ),
                    });
                    actions.push(Action::Comment {
                        pr: p.number,
                        body: format!(
                            "Merged by the queue: batch {} passed the full gate (`cargo xtask ci` with the STEP corpus, and cargo deny) on main {} with {} merged in that order, and this pull request was merged with its tested head {}: {}",
                            run.id, short(&base), pr_list(&numbers), short(&p.head), run.url
                        ),
                    });
                    actions.push(Action::RemoveLabel {
                        pr: p.number,
                        label: p.label.clone(),
                    });
                    actions.push(Action::RemoveLabel {
                        pr: p.number,
                        label: LABEL_FAILED.to_owned(),
                    });
                    actions.push(Action::AddLabel {
                        pr: p.number,
                        label: LABEL_PASSED,
                    });
                } else {
                    stopped = Some(p.number);
                    let body = if open {
                        format!(
                            "Batch {} passed with this pull request's head {}, but its head is now {}, which was not tested, so it was not merged. Add `{LABEL_QUEUE}` again once its check is green: {}",
                            run.id,
                            short(&p.head),
                            short(&head),
                            run.url
                        )
                    } else {
                        format!(
                            "Batch {} passed with this pull request, but it was closed meanwhile, so it was not merged: {}",
                            run.id, run.url
                        )
                    };
                    actions.push(Action::Comment { pr: p.number, body });
                    actions.push(Action::RemoveLabel {
                        pr: p.number,
                        label: p.label.clone(),
                    });
                }
            }
            Ok(Plan {
                actions,
                fail: None,
            })
        }
        "failure" if merged.len() > 1 => {
            for p in &merged {
                actions.push(Action::Comment {
                    pr: p.number,
                    body: format!(
                        "Batch {} ({} on main {}) failed the full gate: {}\n\nEach of them is tested alone next (`{LABEL_SINGLE}`).",
                        run.id, pr_list(&numbers), short(&base), run.url
                    ),
                });
                actions.push(Action::RemoveLabel {
                    pr: p.number,
                    label: p.label.clone(),
                });
                actions.push(Action::AddLabel {
                    pr: p.number,
                    label: LABEL_SINGLE,
                });
            }
            Ok(Plan {
                actions,
                fail: None,
            })
        }
        "failure" => {
            for p in &merged {
                actions.push(Action::Status {
                    sha: p.head.clone(),
                    state: "failure",
                    description: desc.clone(),
                    target_url: run.url.clone(),
                });
                actions.push(Action::Comment {
                    pr: p.number,
                    body: format!(
                        "This pull request failed the full gate on main {} (batch {}): {}\n\nFix it, then add `{LABEL_QUEUE}` again once its check is green.",
                        short(&base), run.id, run.url
                    ),
                });
                actions.push(Action::RemoveLabel {
                    pr: p.number,
                    label: p.label.clone(),
                });
                actions.push(Action::RemoveLabel {
                    pr: p.number,
                    label: LABEL_PASSED.to_owned(),
                });
                actions.push(Action::AddLabel {
                    pr: p.number,
                    label: LABEL_FAILED,
                });
            }
            Ok(Plan {
                actions,
                fail: None,
            })
        }
        other => Ok(Plan {
            actions,
            fail: Some(format!(
                "the gate job ended {other:?}; labels of the merged pull requests unchanged, run the queue again"
            )),
        }),
    }
}

// ---------------------------------------------------------------------------------------------
// requeue

/// Why the report job stopped merging.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// `main` was not where the batch's base or the previous merge left it (its SHA then).
    MainMoved(String),
    /// GitHub refused the merge (its message).
    Refused(String),
}

/// The writes after the report job stopped before merging `failed`: the merges before it landed,
/// nothing after it does. The pull requests from `failed` on are commented and stay in the
/// queue, so the next run tests them on the new main; only one that GitHub refused with its
/// tested head, still open, leaves the queue, so that the same refusal does not repeat.
pub fn requeue(
    api: &dyn Api,
    batch: &Batch,
    merge: &MergeOutcome,
    failed: u64,
    stop: &Stop,
    run: &RunInfo,
) -> Result<Plan, String> {
    if !run.url.starts_with("https://") || run.url.chars().any(char::is_control) {
        return Err(format!("requeue: run URL {:?}", run.url));
    }
    let Some(pos) = merge.merged.iter().position(|n| *n == failed) else {
        return Err(format!("requeue: #{failed} was not merged in the gate"));
    };
    let (landed, rest) = merge.merged.split_at(pos);
    let reason = match stop {
        Stop::MainMoved(sha) if is_sha(sha) => format!("main moved to {}", short(sha)),
        Stop::MainMoved(sha) => return Err(format!("requeue: main {sha:?} is no SHA")),
        Stop::Refused(msg) => {
            // GitHub's message, on one line and short.
            let msg: String = msg
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(300)
                .collect();
            format!("GitHub refused the merge: {}", msg.trim())
        }
    };
    let landed_text = if landed.is_empty() {
        "Nothing of the batch was merged.".to_owned()
    } else {
        format!("Merged before it: {}.", pr_list(landed))
    };
    let mut actions = Vec::new();
    for n in rest {
        let Some(p) = batch.prs.iter().find(|p| p.number == *n) else {
            return Err(format!("requeue: #{n} is not in the batch"));
        };
        let mut leaves = false;
        if *n == failed && matches!(stop, Stop::Refused(_)) {
            let pr = api.get(&format!("pulls/{n}"))?;
            let head = sha_at(&pr, &["head", "sha"], "pull request")?;
            let open = pr.get("state").and_then(Value::as_str) == Some("open");
            leaves = !open || head == p.head;
        }
        let body = if *n == failed && leaves {
            format!(
                "Batch {} passed the full gate, but the queue could not merge this pull request ({reason}). {landed_text} It leaves the queue; add `{LABEL_QUEUE}` again once the cause is fixed: {}",
                run.id, run.url
            )
        } else if *n == failed {
            format!(
                "Batch {} passed the full gate, but the queue could not merge this pull request ({reason}). {landed_text} It stays in the queue and is tested again on the new main: {}",
                run.id, run.url
            )
        } else {
            format!(
                "Batch {} passed the full gate, but the queue stopped before this pull request: #{failed} could not be merged ({reason}). {landed_text} This pull request was not merged; it stays in the queue and is tested again on the new main: {}",
                run.id, run.url
            )
        };
        actions.push(Action::Comment { pr: *n, body });
        if leaves {
            actions.push(Action::RemoveLabel {
                pr: *n,
                label: p.label.clone(),
            });
        }
    }
    Ok(Plan {
        actions,
        fail: None,
    })
}

// ---------------------------------------------------------------------------------------------
// gated

/// Whether main's full check runs, and why.
#[derive(Debug, PartialEq, Eq)]
pub struct Decision {
    pub full: bool,
    pub reason: String,
}

impl Decision {
    fn run(reason: String) -> Result<Self, String> {
        Ok(Decision { full: true, reason })
    }
    pub fn to_json(&self) -> String {
        json!({"full": self.full, "reason": self.reason}).to_string()
    }
}

/// A success `merge-queue` status, read back from [`description`].
#[derive(Debug, PartialEq, Eq)]
struct Tested {
    run: u64,
    base: String,
    prs: Vec<u64>,
}

fn parse_description(d: &str) -> Option<Tested> {
    let words: Vec<&str> = d.split(' ').collect();
    let [w_batch, run, w_base, base, w_prs, prs] = words.as_slice() else {
        return None;
    };
    if (*w_batch, *w_base, *w_prs) != ("batch", "base", "prs") {
        return None;
    }
    if base.len() != 7
        || !base
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let prs: Vec<u64> = prs
        .split(',')
        .map(|n| n.parse::<u64>().ok())
        .collect::<Option<_>>()?;
    if prs.is_empty() || prs.len() > MAX_BATCH {
        return None;
    }
    Some(Tested {
        run: run.parse().ok()?,
        base: (*base).to_owned(),
        prs,
    })
}

/// The latest `merge-queue` status of `sha`, when it is a success of a batch.
fn tested(api: &dyn Api, sha: &str) -> Result<Option<Tested>, String> {
    let v = api.get(&format!("commits/{sha}/status?per_page=100"))?;
    let statuses = array(v.get("statuses").unwrap_or(&Value::Null), "status")?;
    // The combined status holds the latest status of each context.
    let Some(s) = statuses
        .iter()
        .find(|s| s.get("context").and_then(Value::as_str) == Some(CONTEXT))
    else {
        return Ok(None);
    };
    if s.get("state").and_then(Value::as_str) != Some("success") {
        return Ok(None);
    }
    Ok(s.get("description")
        .and_then(Value::as_str)
        .and_then(parse_description))
}

/// The head a single-parent commit merged as a squash merge, with its pull request's number.
fn squashed_head(api: &dyn Api, sha: &str) -> Result<Option<(String, u64)>, String> {
    let v = api.get(&format!("commits/{sha}/pulls?per_page=100"))?;
    for pr in array(&v, "commit pulls")? {
        let merged_here = pr.get("merge_commit_sha").and_then(Value::as_str) == Some(sha)
            && pr.get("merged_at").is_some_and(|m| m.is_string());
        if merged_here {
            return Ok(Some((
                sha_at(pr, &["head", "sha"], "pull request")?,
                u64_at(pr, &["number"], "pull request")?,
            )));
        }
    }
    Ok(None)
}

/// Whether the push of `head` to main needs the full check (module docs).
pub fn gated(api: &dyn Api, head: &str) -> Result<Decision, String> {
    if !is_sha(head) {
        return Err(format!("{head:?} is no SHA"));
    }
    let mut commit = head.to_owned();
    let mut batch: Option<Tested> = None;
    let mut heads = BTreeSet::new();
    let mut steps = 0usize;
    loop {
        if let Some(b) = &batch {
            if commit.starts_with(&b.base) {
                return Ok(Decision {
                    full: false,
                    reason: format!(
                        "every commit since main {} ({steps}) merged a tested head of batch {} (prs {}): the merge queue gated this state",
                        b.base,
                        b.run,
                        pr_list(&b.prs)
                    ),
                });
            }
            if steps >= b.prs.len() {
                return Decision::run(format!(
                    "{} commits since the first one of batch {} without reaching its base {}",
                    steps, b.run, b.base
                ));
            }
        }
        if steps >= MAX_BATCH {
            return Decision::run(format!(
                "more than {MAX_BATCH} commits without a batch base"
            ));
        }
        let c = api.get(&format!("commits/{commit}"))?;
        let parents = array(c.get("parents").unwrap_or(&Value::Null), "commit")?
            .iter()
            .map(|p| sha_at(p, &["sha"], "commit parent"))
            .collect::<Result<Vec<_>, _>>()?;
        let (merged, number) = match parents.as_slice() {
            [_, second] => (second.clone(), None),
            [_] => match squashed_head(api, &commit)? {
                Some((h, n)) => (h, Some(n)),
                None => {
                    return Decision::run(format!(
                        "{} is neither a merge commit nor a squash merge of a pull request",
                        short(&commit)
                    ));
                }
            },
            _ => return Decision::run(format!("{} has {} parents", short(&commit), parents.len())),
        };
        let Some(t) = tested(api, &merged)? else {
            return Decision::run(format!(
                "{} merged {}, which has no success `{CONTEXT}` status",
                short(&commit),
                short(&merged)
            ));
        };
        if let Some(n) = number.filter(|n| !t.prs.contains(n)) {
            return Decision::run(format!(
                "{} squash-merged #{n}, which batch {} did not test",
                short(&commit),
                t.run
            ));
        }
        match &batch {
            None => batch = Some(t),
            Some(b) if b.run == t.run && b.base == t.base => {}
            Some(b) => {
                return Decision::run(format!(
                    "{} merged a head of batch {} on {}, a later commit one of batch {} on {}",
                    short(&commit),
                    t.run,
                    t.base,
                    b.run,
                    b.base
                ));
            }
        }
        if !heads.insert(merged.clone()) {
            return Decision::run(format!("{} is merged twice", short(&merged)));
        }
        steps += 1;
        let Some(first) = parents.into_iter().next() else {
            return Decision::run("a commit without a parent".to_owned());
        };
        commit = first;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The API as a map from path to response; a missing path is an error.
    #[derive(Default)]
    struct Fixture(BTreeMap<String, Value>);

    impl Api for Fixture {
        fn get(&self, path: &str) -> Result<Value, String> {
            self.0
                .get(path)
                .cloned()
                .ok_or_else(|| format!("fixture: no {path}"))
        }
    }

    impl Fixture {
        fn set(&mut self, path: &str, v: Value) {
            self.0.insert(path.to_owned(), v);
        }
    }

    /// A SHA made from a tag: `sha('b')` is "bbbb…".
    fn sha(c: char) -> String {
        std::iter::repeat_n(c, 40).collect()
    }

    // --- gated ---

    struct History(Fixture);

    impl History {
        fn new() -> Self {
            History(Fixture::default())
        }
        /// A merge commit `c` on `first`, merging `second`.
        fn merge(&mut self, c: &str, first: &str, second: &str) {
            self.0.set(
                &format!("commits/{c}"),
                json!({"sha": c, "parents": [{"sha": first}, {"sha": second}]}),
            );
        }
        /// A squash merge `c` on `first` of pull request `n` with head `head`.
        fn squash(&mut self, c: &str, first: &str, n: u64, head: &str) {
            self.0.set(
                &format!("commits/{c}"),
                json!({"sha": c, "parents": [{"sha": first}]}),
            );
            self.0.set(
                &format!("commits/{c}/pulls?per_page=100"),
                json!([{"number": n, "merge_commit_sha": c, "merged_at": "2026-12-06T10:00:00Z",
                        "head": {"sha": head}}]),
            );
        }
        fn status(&mut self, sha: &str, state: &str, desc: &str) {
            self.0.set(
                &format!("commits/{sha}/status?per_page=100"),
                json!({"state": state, "statuses": [
                    {"context": "other", "state": "success", "description": "x"},
                    {"context": CONTEXT, "state": state, "description": desc},
                ]}),
            );
        }
        fn no_status(&mut self, sha: &str) {
            self.0.set(
                &format!("commits/{sha}/status?per_page=100"),
                json!({"state": "pending", "statuses": []}),
            );
        }
        fn decide(&self, head: &str) -> Decision {
            match gated(&self.0, head) {
                Ok(d) => d,
                Err(e) => Decision {
                    full: true,
                    reason: format!("error: {e}"),
                },
            }
        }
    }

    /// Batch 77 on base B (`b…`) of #1 (head 1…), #2 (head 2…), #3 (head 3…), merged as
    /// M1 (`c…`), M2 (`d…`), M3 (`e…`).
    fn batch_of_three() -> History {
        let mut h = History::new();
        let (b, m1, m2, m3) = (sha('b'), sha('c'), sha('d'), sha('e'));
        let desc = description(77, &b, &[1, 2, 3]);
        for (head, _) in [(sha('1'), 1), (sha('2'), 2), (sha('3'), 3)] {
            h.status(&head, "success", &desc);
        }
        h.merge(&m1, &b, &sha('1'));
        h.merge(&m2, &m1, &sha('2'));
        h.merge(&m3, &m2, &sha('3'));
        h
    }

    #[test]
    fn a_full_batch_merged_in_order_skips() {
        let d = batch_of_three().decide(&sha('e'));
        assert!(!d.full, "{}", d.reason);
        assert!(d.reason.contains("batch 77"), "{}", d.reason);
    }

    #[test]
    fn a_partial_batch_skips() {
        let d = batch_of_three().decide(&sha('d'));
        assert!(!d.full, "{}", d.reason);
        let d = batch_of_three().decide(&sha('c'));
        assert!(!d.full, "{}", d.reason);
    }

    #[test]
    fn a_merge_from_outside_the_batch_in_between_runs() {
        let mut h = batch_of_three();
        // M1, then X merging an untested head 9…, then #2 on top of X.
        let (b, m1, x, m2) = (sha('b'), sha('c'), sha('f'), sha('a'));
        h.merge(&m1, &b, &sha('1'));
        h.merge(&x, &m1, &sha('9'));
        h.no_status(&sha('9'));
        h.merge(&m2, &x, &sha('2'));
        let d = h.decide(&m2);
        assert!(d.full, "{}", d.reason);
        assert!(d.reason.contains("no success"), "{}", d.reason);
    }

    #[test]
    fn a_squash_merge_skips_when_the_head_matches() {
        let mut h = batch_of_three();
        let (b, s1) = (sha('b'), sha('7'));
        h.squash(&s1, &b, 1, &sha('1'));
        let d = h.decide(&s1);
        assert!(!d.full, "{}", d.reason);
        // A squash merge mixed with merge commits of the same batch.
        h.merge(&sha('8'), &s1, &sha('2'));
        assert!(!h.decide(&sha('8')).full);
    }

    #[test]
    fn a_squash_merge_of_another_head_or_pull_request_runs() {
        let mut h = batch_of_three();
        let (b, s1) = (sha('b'), sha('7'));
        // #1 got a new head 6… after the batch: the squash merged 6…, which has no status.
        h.squash(&s1, &b, 1, &sha('6'));
        h.no_status(&sha('6'));
        assert!(h.decide(&s1).full);
        // A pull request outside the batch whose head happens to carry its status.
        h.squash(&s1, &b, 42, &sha('1'));
        let d = h.decide(&s1);
        assert!(d.full && d.reason.contains("#42"), "{}", d.reason);
    }

    #[test]
    fn a_head_pushed_after_testing_runs() {
        let mut h = batch_of_three();
        // #2's head moved to 5… after the batch passed; the merge commit merged 5….
        h.no_status(&sha('5'));
        h.merge(&sha('d'), &sha('c'), &sha('5'));
        let d = h.decide(&sha('d'));
        assert!(d.full, "{}", d.reason);
    }

    #[test]
    fn two_batches_on_the_same_base_merged_together_run() {
        let mut h = batch_of_three();
        // Batch 78, also on B, tested #4 (head 4…) without #1–#3.
        h.status(&sha('4'), "success", &description(78, &sha('b'), &[4]));
        h.merge(&sha('f'), &sha('e'), &sha('4'));
        let d = h.decide(&sha('f'));
        assert!(d.full, "{}", d.reason);
        // With batch 78 of two pull requests, the walk meets batch 77's heads before its base.
        let mut h = batch_of_three();
        let desc = description(78, &sha('b'), &[4, 5]);
        h.status(&sha('4'), "success", &desc);
        h.merge(&sha('f'), &sha('e'), &sha('4'));
        let d = h.decide(&sha('f'));
        assert!(d.full, "{}", d.reason);
        assert!(
            d.reason.contains("78") && d.reason.contains("77"),
            "{}",
            d.reason
        );
        // Batch 78 merged first, then batch 77's #1: also not gated.
        let mut h = batch_of_three();
        h.status(&sha('4'), "success", &description(78, &sha('b'), &[4]));
        h.merge(&sha('f'), &sha('b'), &sha('4'));
        h.merge(&sha('a'), &sha('f'), &sha('1'));
        assert!(h.decide(&sha('a')).full);
    }

    #[test]
    fn a_missing_or_failed_status_runs() {
        let mut h = batch_of_three();
        h.no_status(&sha('3'));
        assert!(h.decide(&sha('e')).full);
        let mut h = batch_of_three();
        h.status(
            &sha('3'),
            "failure",
            &description(77, &sha('b'), &[1, 2, 3]),
        );
        assert!(h.decide(&sha('e')).full);
        let mut h = batch_of_three();
        h.status(&sha('3'), "success", "passed somehow");
        assert!(h.decide(&sha('e')).full);
        // No status endpoint at all (an API error): the full check runs.
        let mut h = batch_of_three();
        h.0.0
            .remove(&format!("commits/{}/status?per_page=100", sha('3')));
        assert!(h.decide(&sha('e')).full);
    }

    #[test]
    fn a_plain_commit_or_a_repeated_head_runs() {
        let mut h = batch_of_three();
        // A direct push: one parent, no pull request.
        h.0.set(
            &format!("commits/{}", sha('f')),
            json!({"parents": [{"sha": sha('e')}]}),
        );
        h.0.set(
            &format!("commits/{}/pulls?per_page=100", sha('f')),
            json!([]),
        );
        assert!(h.decide(&sha('f')).full);
        // The same head merged twice.
        let mut h = batch_of_three();
        h.merge(&sha('d'), &sha('c'), &sha('1'));
        assert!(h.decide(&sha('e')).full);
    }

    #[test]
    fn more_commits_than_the_batch_has_prs_run() {
        // A batch of one, then a second merge of another head carrying the same status
        // (impossible from the queue, but a forged or copied status must not stretch a batch).
        let mut h = History::new();
        let desc = description(5, &sha('b'), &[1]);
        h.status(&sha('1'), "success", &desc);
        h.status(&sha('2'), "success", &desc);
        h.merge(&sha('c'), &sha('b'), &sha('1'));
        h.merge(&sha('d'), &sha('c'), &sha('2'));
        assert!(!h.decide(&sha('c')).full);
        assert!(h.decide(&sha('d')).full);
    }

    #[test]
    fn hostile_history_is_an_error_not_a_panic() {
        let mut h = History::new();
        h.0.set(&format!("commits/{}", sha('c')), json!({"parents": "x"}));
        assert!(h.decide(&sha('c')).full);
        h.0.set(
            &format!("commits/{}", sha('c')),
            json!({"parents": [{"sha": "../../x"}, {"sha": sha('1')}]}),
        );
        assert!(h.decide(&sha('c')).full);
        assert!(gated(&h.0, "HEAD").is_err());
        assert!(h.decide("").full);
    }

    #[test]
    fn descriptions_read_back() {
        let d = description(123, &sha('a'), &[370, 382, 385]);
        assert_eq!(d, "batch 123 base aaaaaaa prs 370,382,385");
        assert_eq!(
            parse_description(&d),
            Some(Tested {
                run: 123,
                base: "aaaaaaa".to_owned(),
                prs: vec![370, 382, 385]
            })
        );
        for bad in [
            "",
            "batch 1 base aaaaaaa prs",
            "batch 1 base aaaaaa prs 1",
            "batch 1 base AAAAAAA prs 1",
            "batch x base aaaaaaa prs 1",
            "batch 1 base aaaaaaa prs 1,,2",
            "batch 1 base aaaaaaa prs 1,2,3,4,5,6",
            "batch 1 base aaaaaaa prs 1 extra",
            "batch 99999999999999999999999 base aaaaaaa prs 1",
        ] {
            assert_eq!(parse_description(bad), None, "{bad:?}");
        }
    }

    // --- select ---

    fn pr(n: u64, labels: &[&str], draft: bool, head: &str) -> Value {
        let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
        json!({"number": n, "draft": draft, "labels": labels,
               "head": {"sha": head}, "base": {"ref": "main"}})
    }

    fn queue_fixture(prs: Vec<Value>) -> Fixture {
        let mut f = Fixture::default();
        f.set(
            "pulls?state=open&base=main&per_page=100&page=1",
            Value::Array(prs),
        );
        f.set("branches/main", json!({"commit": {"sha": sha('b')}}));
        f
    }

    fn check(f: &mut Fixture, head: &str, runs: Value) {
        f.set(
            &format!(
                "commits/{head}/check-runs?check_name=gates%20%28ubuntu-24.04%29&per_page=100"
            ),
            json!({"total_count": 1, "check_runs": runs}),
        );
    }

    fn owner_paths(f: &mut Fixture, head: &str, runs: Value) {
        f.set(
            &format!("commits/{head}/check-runs?check_name=owner-paths&per_page=100"),
            json!({"total_count": 1, "check_runs": runs}),
        );
    }

    fn green(f: &mut Fixture, head: &str) {
        check(
            f,
            head,
            json!([{"id": 9, "name": CHECK, "status": "completed", "conclusion": "success"}]),
        );
        owner_paths(
            f,
            head,
            json!([{"id": 8, "name": OWNER_PATHS, "status": "completed", "conclusion": "success"}]),
        );
    }

    fn labelled(f: &mut Fixture, n: u64, events: &[(&str, &str)]) {
        let events: Vec<Value> = events
            .iter()
            .map(|(l, t)| json!({"event": "labeled", "label": {"name": l}, "created_at": t}))
            .collect();
        f.set(
            &format!("issues/{n}/events?per_page=100&page=1"),
            Value::Array(events),
        );
    }

    fn numbers(b: &Batch) -> Vec<u64> {
        b.prs.iter().map(|p| p.number).collect()
    }

    #[test]
    fn select_takes_up_to_five_in_label_order() {
        let heads: Vec<String> = ['1', '2', '3', '4', '5', '6', '7']
            .iter()
            .map(|c| sha(*c))
            .collect();
        let prs = heads
            .iter()
            .enumerate()
            .map(|(i, h)| pr(10 + i as u64, &[LABEL_QUEUE, "other"], false, h))
            .collect();
        let mut f = queue_fixture(prs);
        for (i, h) in heads.iter().enumerate() {
            green(&mut f, h);
            // Labelled in reverse order of their numbers.
            let t = format!("2026-12-06T10:{:02}:00Z", 59 - i);
            labelled(
                &mut f,
                10 + i as u64,
                &[(LABEL_QUEUE, &t), ("other", "2026-01-01T00:00:00Z")],
            );
        }
        let b = select(&f).unwrap();
        assert_eq!(numbers(&b), vec![16, 15, 14, 13, 12]);
        assert!(!b.single);
        assert_eq!(b.base, Some(sha('b')));
        assert_eq!(b.prs[0].head, sha('7'));
    }

    #[test]
    fn select_prefers_one_queue_single() {
        let mut f = queue_fixture(vec![
            pr(1, &[LABEL_QUEUE], false, &sha('1')),
            pr(2, &[LABEL_SINGLE], false, &sha('2')),
            pr(3, &[LABEL_SINGLE, LABEL_QUEUE], false, &sha('3')),
        ]);
        for c in ['1', '2', '3'] {
            green(&mut f, &sha(c));
        }
        labelled(&mut f, 1, &[(LABEL_QUEUE, "2026-12-06T09:00:00Z")]);
        labelled(&mut f, 2, &[(LABEL_SINGLE, "2026-12-06T11:00:00Z")]);
        // Labelled twice; the latest time counts.
        labelled(
            &mut f,
            3,
            &[
                (LABEL_SINGLE, "2026-12-06T08:00:00Z"),
                (LABEL_SINGLE, "2026-12-06T10:00:00Z"),
            ],
        );
        let b = select(&f).unwrap();
        assert_eq!(numbers(&b), vec![3]);
        assert!(b.single);
        assert_eq!(b.prs[0].label, LABEL_SINGLE);
    }

    #[test]
    fn select_skips_drafts_red_and_missing_checks() {
        let mut f = queue_fixture(vec![
            pr(1, &[LABEL_QUEUE], true, &sha('1')),
            pr(2, &[LABEL_QUEUE], false, &sha('2')),
            pr(3, &[LABEL_QUEUE], false, &sha('3')),
            pr(4, &[LABEL_QUEUE], false, &sha('4')),
            pr(5, &[], false, &sha('5')),
            pr(6, &[LABEL_QUEUE], false, &sha('6')),
        ]);
        // #2: an older green run, the latest one failed.
        check(
            &mut f,
            &sha('2'),
            json!([
                {"id": 1, "name": CHECK, "status": "completed", "conclusion": "success"},
                {"id": 2, "name": CHECK, "status": "completed", "conclusion": "failure"},
            ]),
        );
        // #3: still running.
        check(
            &mut f,
            &sha('3'),
            json!([{"id": 3, "name": CHECK, "status": "in_progress"}]),
        );
        // #4: no check.
        check(&mut f, &sha('4'), json!([]));
        green(&mut f, &sha('6'));
        labelled(&mut f, 6, &[(LABEL_QUEUE, "2026-12-06T09:00:00Z")]);
        let b = select(&f).unwrap();
        assert_eq!(numbers(&b), vec![6]);
        let skipped: Vec<u64> = b.skipped.iter().map(|(n, _)| *n).collect();
        assert_eq!(skipped, vec![1, 2, 3, 4]);
        assert!(b.skipped[1].1.contains("failure"), "{:?}", b.skipped);
        assert!(b.skipped[2].1.contains("in_progress"), "{:?}", b.skipped);
    }

    #[test]
    fn select_needs_a_green_owner_paths_check() {
        let mut f = queue_fixture(vec![
            pr(1, &[LABEL_QUEUE], false, &sha('1')),
            pr(2, &[LABEL_QUEUE], false, &sha('2')),
            pr(3, &[LABEL_QUEUE], false, &sha('3')),
        ]);
        for c in ['1', '2', '3'] {
            green(&mut f, &sha(c));
        }
        // #1: owner paths mixed with other files (owner-paths failed); #2: no owner-paths run.
        owner_paths(
            &mut f,
            &sha('1'),
            json!([{"id": 8, "name": OWNER_PATHS, "status": "completed", "conclusion": "failure"}]),
        );
        owner_paths(&mut f, &sha('2'), json!([]));
        labelled(&mut f, 3, &[(LABEL_QUEUE, "2026-12-06T09:00:00Z")]);
        let b = select(&f).unwrap();
        assert_eq!(numbers(&b), vec![3]);
        assert_eq!(b.skipped.len(), 2);
        assert!(b.skipped[0].1.contains("`owner-paths`") && b.skipped[0].1.contains("failure"));
        assert!(b.skipped[1].1.contains("no `owner-paths` check"));
    }

    #[test]
    fn select_with_nothing_ready_is_empty() {
        let f = queue_fixture(vec![pr(5, &["bug"], false, &sha('5'))]);
        let b = select(&f).unwrap();
        assert!(b.prs.is_empty() && b.base.is_none() && b.note.is_some());
    }

    #[test]
    fn select_rejects_hostile_lists() {
        let mut f = queue_fixture(vec![json!({"number": "1"})]);
        assert!(select(&f).is_err());
        f.set(
            "pulls?state=open&base=main&per_page=100&page=1",
            json!({"x": 1}),
        );
        assert!(select(&f).is_err());
        let mut f = queue_fixture(vec![pr(1, &[LABEL_QUEUE], false, "not-a-sha")]);
        green(&mut f, "not-a-sha");
        assert!(select(&f).is_err());
        // An endless list stops after MAX_PAGES pages.
        let mut f = Fixture::default();
        let full: Vec<Value> = (0..PER_PAGE)
            .map(|i| pr(i as u64, &[], false, &sha('1')))
            .collect();
        for page in 1..=MAX_PAGES {
            f.set(
                &format!("pulls?state=open&base=main&per_page=100&page={page}"),
                Value::Array(full.clone()),
            );
        }
        assert!(select(&f).is_err_and(|e| e.contains("pages")));
    }

    #[test]
    fn batches_round_trip_and_reject_tampering() {
        let b = Batch {
            base: Some(sha('b')),
            single: false,
            prs: vec![
                QueuedPr {
                    number: 3,
                    head: sha('3'),
                    label: LABEL_QUEUE.to_owned(),
                },
                QueuedPr {
                    number: 4,
                    head: sha('4'),
                    label: LABEL_QUEUE.to_owned(),
                },
            ],
            skipped: vec![(9, "a draft".to_owned())],
            note: None,
        };
        let v: Value = serde_json::from_str(&b.to_json()).unwrap_or_default();
        let back = Batch::from_json(&v);
        assert_eq!(back.as_ref().map(|b| &b.prs), Ok(&b.prs));
        for bad in [
            json!({"base": sha('b'), "prs": [{"number": 1, "head": sha('1'), "label": "x"}]}),
            json!({"base": sha('b'), "prs": [{"number": 1, "head": "$(id)", "label": LABEL_QUEUE}]}),
            json!({"base": null, "prs": [{"number": 1, "head": sha('1'), "label": LABEL_QUEUE}]}),
            json!({"base": sha('b'), "prs": [{"number": 1, "head": sha('1'), "label": LABEL_QUEUE},
                                              {"number": 1, "head": sha('2'), "label": LABEL_QUEUE}]}),
            json!({"base": sha('b')}),
        ] {
            assert!(Batch::from_json(&bad).is_err(), "{bad}");
        }
    }

    // --- plan ---

    fn batch(prs: &[(u64, char)], label: &str) -> Batch {
        Batch {
            base: Some(sha('b')),
            single: label == LABEL_SINGLE,
            prs: prs
                .iter()
                .map(|(n, c)| QueuedPr {
                    number: *n,
                    head: sha(*c),
                    label: label.to_owned(),
                })
                .collect(),
            skipped: Vec::new(),
            note: None,
        }
    }

    fn run_info() -> RunInfo {
        RunInfo {
            id: 123,
            url: "https://github.com/o/r/actions/runs/123".to_owned(),
        }
    }

    /// Open pull requests with these heads, and main at the batch's base.
    fn heads(prs: &[(u64, char)]) -> Fixture {
        let mut f = Fixture::default();
        for (n, c) in prs {
            f.set(
                &format!("pulls/{n}"),
                json!({"number": n, "state": "open", "head": {"sha": sha(*c)}}),
            );
        }
        f.set("branches/main", json!({"commit": {"sha": sha('b')}}));
        f
    }

    fn merges(p: &Plan) -> Vec<(u64, &str, &str)> {
        p.actions
            .iter()
            .filter_map(|a| match a {
                Action::Merge { pr, sha, title } => Some((*pr, sha.as_str(), title.as_str())),
                _ => None,
            })
            .collect()
    }

    fn adds(p: &Plan, pr: u64) -> Vec<&'static str> {
        p.actions
            .iter()
            .filter_map(|a| match a {
                Action::AddLabel { pr: n, label } if *n == pr => Some(*label),
                _ => None,
            })
            .collect()
    }

    fn removes(p: &Plan, pr: u64) -> Vec<&str> {
        p.actions
            .iter()
            .filter_map(|a| match a {
                Action::RemoveLabel { pr: n, label } if *n == pr => Some(label.as_str()),
                _ => None,
            })
            .collect()
    }

    fn statuses(p: &Plan) -> Vec<(&str, &'static str, &str)> {
        p.actions
            .iter()
            .filter_map(|a| match a {
                Action::Status {
                    sha,
                    state,
                    description,
                    ..
                } => Some((sha.as_str(), *state, description.as_str())),
                _ => None,
            })
            .collect()
    }

    fn comments(p: &Plan, pr: u64) -> Vec<&str> {
        p.actions
            .iter()
            .filter_map(|a| match a {
                Action::Comment { pr: n, body } if *n == pr => Some(body.as_str()),
                _ => None,
            })
            .collect()
    }

    fn outcome(merged: &[u64], dropped: &[(u64, Drop)]) -> MergeOutcome {
        MergeOutcome {
            merged: merged.to_vec(),
            dropped: dropped.to_vec(),
        }
    }

    #[test]
    fn a_green_batch_gets_statuses_order_and_labels() {
        let prs = [(370, '1'), (382, '2'), (385, '3')];
        let p = plan(
            &heads(&prs),
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(&[370, 382, 385], &[])),
            "success",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert_eq!(p.fail, None);
        let s = statuses(&p);
        assert_eq!(s.len(), 3);
        for (i, (sha_, state, desc)) in s.iter().enumerate() {
            assert_eq!(*sha_, sha(prs[i].1));
            assert_eq!(*state, "success");
            assert_eq!(*desc, "batch 123 base bbbbbbb prs 370,382,385");
        }
        // Merged in the tested order, each pinned to its tested head.
        let m = merges(&p);
        assert_eq!(
            m,
            vec![
                (
                    370,
                    sha('1').as_str(),
                    "Merge pull request #370 (merge queue batch 123)"
                ),
                (
                    382,
                    sha('2').as_str(),
                    "Merge pull request #382 (merge queue batch 123)"
                ),
                (
                    385,
                    sha('3').as_str(),
                    "Merge pull request #385 (merge queue batch 123)"
                ),
            ]
        );
        for (n, _) in prs {
            assert_eq!(adds(&p, n), vec![LABEL_PASSED]);
            assert_eq!(removes(&p, n), vec![LABEL_QUEUE, LABEL_FAILED]);
            let c = comments(&p, n);
            assert_eq!(c.len(), 1);
            assert!(c[0].starts_with("Merged by the queue"), "{}", c[0]);
            assert!(
                c[0].contains("#370, #382, #385 merged in that order"),
                "{}",
                c[0]
            );
        }
        // Per pull request: its status, then the merge, and only then what says it merged, so a
        // merge the report job cannot make leaves no comment or label claiming it.
        let kinds: Vec<&str> = p
            .actions
            .iter()
            .take(6)
            .map(|a| match a {
                Action::Status { .. } => "status",
                Action::Merge { .. } => "merge",
                Action::Comment { .. } => "comment",
                Action::AddLabel { .. } => "add",
                Action::RemoveLabel { .. } => "remove",
            })
            .collect();
        assert_eq!(
            kinds,
            vec!["status", "merge", "comment", "remove", "remove", "add"]
        );
    }

    #[test]
    fn main_moved_after_the_gate_merges_nothing_and_requeues() {
        let prs = [(1, '1'), (2, '2')];
        let mut f = heads(&prs);
        f.set("branches/main", json!({"commit": {"sha": sha('c')}}));
        let p = plan(
            &f,
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(&[1, 2], &[])),
            "success",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert_eq!(p.fail, None);
        assert!(merges(&p).is_empty() && statuses(&p).is_empty());
        for n in [1, 2] {
            // Still labelled `merge-queue`: the next run tests it on the new main.
            assert!(adds(&p, n).is_empty() && removes(&p, n).is_empty());
            assert!(comments(&p, n)[0].contains("main is now ccccccc"));
        }
    }

    #[test]
    fn a_red_batch_of_several_goes_single() {
        let prs = [(1, '1'), (2, '2')];
        let p = plan(
            &heads(&prs),
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(&[1, 2], &[])),
            "failure",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert!(statuses(&p).is_empty());
        for n in [1, 2] {
            assert_eq!(adds(&p, n), vec![LABEL_SINGLE]);
            assert_eq!(removes(&p, n), vec![LABEL_QUEUE]);
            assert!(comments(&p, n)[0].contains("actions/runs/123"));
        }
    }

    #[test]
    fn a_red_single_fails() {
        let prs = [(7, '7')];
        let p = plan(
            &heads(&prs),
            &batch(&prs, LABEL_SINGLE),
            Some(&outcome(&[7], &[])),
            "failure",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert_eq!(
            statuses(&p),
            vec![(sha('7').as_str(), "failure", "batch 123 base bbbbbbb prs 7")]
        );
        assert_eq!(adds(&p, 7), vec![LABEL_FAILED]);
        assert_eq!(removes(&p, 7), vec![LABEL_SINGLE, LABEL_PASSED]);
    }

    #[test]
    fn conflicts_are_dropped_and_the_rest_reported() {
        let prs = [(1, '1'), (2, '2'), (3, '3')];
        let p = plan(
            &heads(&prs),
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(&[1, 3], &[(2, Drop::Conflict)])),
            "success",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert_eq!(removes(&p, 2), vec![LABEL_QUEUE]);
        assert!(adds(&p, 2).is_empty());
        assert!(comments(&p, 2)[0].contains("#1"), "{}", comments(&p, 2)[0]);
        assert_eq!(statuses(&p).len(), 2);
        assert!(statuses(&p)[0].2.ends_with("prs 1,3"));
        // Everything dropped: only the drops, and the run does not fail.
        let p = plan(
            &heads(&prs),
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(
                &[],
                &[(1, Drop::Conflict), (2, Drop::Fetch), (3, Drop::Conflict)],
            )),
            "success",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert!(statuses(&p).is_empty() && p.fail.is_none());
        assert!(comments(&p, 1)[0].contains("onto main bbbbbbb"));
        assert!(comments(&p, 2)[0].contains("could not be fetched"));
    }

    #[test]
    fn a_head_moved_during_the_run_is_not_passed() {
        let prs = [(1, '1'), (2, '2')];
        let mut now = heads(&prs);
        now.set(
            "pulls/2",
            json!({"number": 2, "state": "open", "head": {"sha": sha('9')}}),
        );
        let p = plan(
            &now,
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(&[1, 2], &[])),
            "success",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert_eq!(adds(&p, 1), vec![LABEL_PASSED]);
        assert!(adds(&p, 2).is_empty());
        assert_eq!(removes(&p, 2), vec![LABEL_QUEUE]);
        assert!(comments(&p, 2)[0].contains("9999999"));
        assert_eq!(merges(&p).len(), 1);
        assert_eq!(merges(&p)[0].0, 1);
    }

    #[test]
    fn a_changed_pull_request_stops_the_merging_and_the_rest_stay_queued() {
        let prs = [(1, '1'), (2, '2'), (3, '3')];
        let mut now = heads(&prs);
        // #2 was closed (declined) while the batch ran.
        now.set(
            "pulls/2",
            json!({"number": 2, "state": "closed", "head": {"sha": sha('2')}}),
        );
        let p = plan(
            &now,
            &batch(&prs, LABEL_QUEUE),
            Some(&outcome(&[1, 2, 3], &[])),
            "success",
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        let merged: Vec<u64> = merges(&p).iter().map(|m| m.0).collect();
        assert_eq!(merged, vec![1]);
        assert!(comments(&p, 2)[0].contains("closed"));
        // #3 was tested on top of #2: not merged, no status, still labelled.
        assert!(adds(&p, 3).is_empty() && removes(&p, 3).is_empty());
        assert!(comments(&p, 3)[0].contains("#2"));
        assert_eq!(statuses(&p).len(), 1);
    }

    #[test]
    fn a_failed_merge_mid_batch_requeues_the_rest() {
        let prs = [(1, '1'), (2, '2'), (3, '3')];
        let b = batch(&prs, LABEL_QUEUE);
        let o = outcome(&[1, 2, 3], &[]);
        // GitHub refused #2 with its tested head: #2 leaves the queue, #3 stays.
        let p = requeue(
            &heads(&prs),
            &b,
            &o,
            2,
            &Stop::Refused("Pull Request is not mergeable\n(HTTP 405)".to_owned()),
            &run_info(),
        );
        let Ok(p) = p else { panic!("{p:?}") };
        assert!(comments(&p, 1).is_empty() && removes(&p, 1).is_empty());
        assert_eq!(removes(&p, 2), vec![LABEL_QUEUE]);
        let c = comments(&p, 2)[0];
        assert!(
            c.contains("Merged before it: #1.") && c.contains("leaves the queue"),
            "{c}"
        );
        assert!(c.contains("not mergeable (HTTP 405)"), "{c}");
        assert!(removes(&p, 3).is_empty());
        assert!(comments(&p, 3)[0].contains("stays in the queue"));
        assert!(p.actions.iter().all(|a| !matches!(a, Action::Merge { .. })));

        // Its head moved after testing (the 409 case): it stays in the queue too.
        let mut moved = heads(&prs);
        moved.set(
            "pulls/2",
            json!({"number": 2, "state": "open", "head": {"sha": sha('9')}}),
        );
        let p = requeue(
            &moved,
            &b,
            &o,
            2,
            &Stop::Refused("409".to_owned()),
            &run_info(),
        )
        .unwrap();
        assert!(removes(&p, 2).is_empty());
        assert!(comments(&p, 2)[0].contains("stays in the queue"));

        // Main moved before the first merge: nothing landed, everything stays.
        let p = requeue(
            &heads(&prs),
            &b,
            &o,
            1,
            &Stop::MainMoved(sha('c')),
            &run_info(),
        )
        .unwrap();
        for n in [1, 2, 3] {
            assert!(removes(&p, n).is_empty());
            let c = comments(&p, n)[0];
            assert!(
                c.contains("Nothing of the batch was merged") && c.contains("ccccccc"),
                "{c}"
            );
        }
    }

    #[test]
    fn a_hostile_requeue_is_an_error() {
        let prs = [(1, '1'), (2, '2')];
        let b = batch(&prs, LABEL_QUEUE);
        let f = heads(&prs);
        let o = outcome(&[1, 2], &[]);
        let r = run_info();
        assert!(requeue(&f, &b, &o, 9, &Stop::Refused(String::new()), &r).is_err());
        assert!(requeue(&f, &b, &o, 1, &Stop::MainMoved("main".to_owned()), &r).is_err());
        assert!(
            requeue(
                &f,
                &b,
                &outcome(&[1, 7], &[]),
                1,
                &Stop::MainMoved(sha('c')),
                &r
            )
            .is_err()
        );
        let bad_url = RunInfo {
            id: 1,
            url: "http://x".to_owned(),
        };
        assert!(requeue(&f, &b, &o, 1, &Stop::MainMoved(sha('c')), &bad_url).is_err());
        // A long message with control characters is cut to one line.
        let long = format!("{}\u{7}end", "x".repeat(1000));
        let p = requeue(&f, &b, &o, 2, &Stop::Refused(long), &r).unwrap();
        let c = comments(&p, 2)[0];
        assert!(c.len() < 800 && !c.chars().any(char::is_control), "{c}");
    }

    #[test]
    fn a_cancelled_gate_changes_no_labels_and_fails_the_report() {
        let prs = [(1, '1')];
        for (merge, result) in [(Some(outcome(&[1], &[])), "cancelled"), (None, "failure")] {
            let p = plan(
                &heads(&prs),
                &batch(&prs, LABEL_QUEUE),
                merge.as_ref(),
                result,
                &run_info(),
            );
            let Ok(p) = p else { panic!("{p:?}") };
            assert!(p.actions.is_empty(), "{p:?}");
            assert!(p.fail.is_some());
        }
    }

    #[test]
    fn a_tampered_outcome_is_an_error() {
        let prs = [(1, '1'), (2, '2')];
        let b = batch(&prs, LABEL_QUEUE);
        let f = heads(&prs);
        for o in [
            outcome(&[1, 99], &[]),
            outcome(&[1], &[(1, Drop::Conflict)]),
            outcome(&[2, 1], &[]),
        ] {
            assert!(
                plan(&f, &b, Some(&o), "success", &run_info()).is_err(),
                "{o:?}"
            );
        }
        let bad_url = RunInfo {
            id: 1,
            url: "javascript:x".to_owned(),
        };
        assert!(plan(&f, &b, Some(&outcome(&[1], &[])), "success", &bad_url).is_err());
        assert!(
            MergeOutcome::from_json(
                &json!({"merged": [1], "dropped": [{"number": 2, "reason": "x"}]})
            )
            .is_err()
        );
        assert!(MergeOutcome::from_json(&json!({"merged": ["1"], "dropped": []})).is_err());
    }

    #[test]
    fn options_parse() {
        let args: Vec<String> = ["--repo", "o/r", "--head", "x"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let o = Opts::parse(&args).unwrap_or(Opts(Vec::new()));
        assert_eq!(o.value("--repo"), Some("o/r"));
        assert!(Opts::parse(&args[..1]).is_err());
        assert!(
            Opts::parse(&[
                "--a".to_owned(),
                "1".to_owned(),
                "--a".to_owned(),
                "2".to_owned()
            ])
            .is_err()
        );
        assert!(valid_repo("p3rd1x/pathcraft"));
        for bad in ["", "a", "a/b/c", "../b", "a/b?x=1", "a /b"] {
            assert!(!valid_repo(bad), "{bad}");
        }
    }
}
