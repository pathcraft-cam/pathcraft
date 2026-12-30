//! `cargo xtask verify-corpus` and `cargo xtask floors` (oracle.md §5).
//!
//! Each `corpus/<part>/expect.json` names its job and holds **floors**: `min_<metric>` values
//! the measured metric must reach, `max_<metric>` values it must not exceed. Floors only get
//! stricter: a `min_` floor never falls and a `max_` floor never rises compared with `main` and
//! with `HEAD`, and none is removed. `floors --raise` writes the measured values where they are
//! stricter and never writes a weaker one.
//!
//! The one exception is a lowering the owner approved (D86): the file's `lowered` list records
//! it as `{"floor": "<set>.<key>", "from": <old>, "to": <new>, "by": "Dn"}`, and a weaker floor
//! passes only when an entry names exactly that floor, its value on the revision compared with
//! and its new value ([`lowerings`]). The entries stay in the file as the record; a removed
//! floor is never accepted.
//!
//! The corpus runs on every dialect of the build (M5.21). `floors` are those of the job's
//! machine's own dialect; `dialects` holds, for every other dialect, either the floors of the
//! job on the same machine with that controller (`{ "floors": { ... } }`) or why the job does
//! not apply there (`{ "skip": "<reason>" }`), so no part is dropped silently. A floors entry
//! may add `"golden": false`: the job still runs there and meets its floors here, but the
//! engine's golden test stores only its verify report, the one `verify-corpus` reads, and no
//! program (M1.18, D128: a dialect's programs on a few parts only, where the rest would repeat
//! what other dialects' goldens test). The engine's
//! `corpus_tests::every_part_names_every_other_dialect` checks the entries against the posts of
//! the build; a dialect's floors name every metric, and `floors --raise` sets a missing one to
//! the measured value (a dialect that is new to the corpus starts from `{ "floors": {} }`).

use serde_json::Map;
use serde_json::Value;
use std::collections::BTreeMap;

/// The metrics a floor may name, read from a `job.run` result.
/// `gouge_mm` and `leftover_mm` are the report's `max_gouge_mm` and `max_leftover_mm`;
/// `warnings` counts the report's `warn` findings, from its per-code `counts` (the findings
/// list itself is capped). A laser program's report (oracle.md §2b) measures the drawing it
/// burns instead of a stock: `laser_coverage_pct` and `laser_off_track_mm` replace the first
/// three ([`measure`]), and a projected laser line's `laser_focus_off_mm` (the focus's farthest
/// distance from its surface, oracle.md §2b, D159) is measured where the report gives it. A rotary setup's report gives the coverage per face of the part
/// (`coverage_by_face`, oracle.md §2 step 4a): `face_coverage_pct` is the lowest of them, read
/// from the report, never recomputed, and measured only where the report has them (M6.18).
/// `ignored_leftover_area_mm2` is the area of leftover the job's ignore regions excuse (its tabs
/// and its declared `verify_ignore` regions, oracle.md §2 and §5): a ceiling that may only
/// shrink, so a region grown to excuse a defect fails the corpus. A part that excuses nothing
/// needs no floor of it ([`missing_metrics`]).
pub const METRICS: &[&str] = &[
    "coverage_pct",
    "face_coverage_pct",
    "gouge_mm",
    "leftover_mm",
    "warnings",
    "laser_coverage_pct",
    "laser_off_track_mm",
    "laser_focus_off_mm",
    "ignored_leftover_area_mm2",
];

/// The metrics a part needs no floor of while it measures 0.
const FLOOR_ONLY_ABOVE_ZERO: &[&str] = &["ignored_leftover_area_mm2"];

/// Whether a floor of `metric` is a minimum (coverage) or a maximum (everything else).
fn bound_of(metric: &str) -> Bound {
    if metric.ends_with("coverage_pct") {
        Bound::Min
    } else {
        Bound::Max
    }
}

/// Measured metrics of one corpus part.
pub type Measured = BTreeMap<String, f64>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bound {
    /// The metric must be at least the floor.
    Min,
    /// The metric must be at most the floor.
    Max,
}

/// `min_coverage_pct` -> (Min, "coverage_pct"); `max_gouge_mm` -> (Max, "gouge_mm").
pub fn parse_floor(key: &str) -> Result<(Bound, &'static str), String> {
    let (bound, rest) = match (key.strip_prefix("min_"), key.strip_prefix("max_")) {
        (Some(r), _) => (Bound::Min, r),
        (_, Some(r)) => (Bound::Max, r),
        _ => return Err(format!("floor `{key}` must start with min_ or max_")),
    };
    let metric = METRICS.iter().find(|m| **m == rest).ok_or_else(|| {
        format!(
            "floor `{key}` names no known metric ({})",
            METRICS.join(", ")
        )
    })?;
    Ok((bound, metric))
}

/// The floors of the job's machine's own dialect (`expect.json` `floors`).
pub fn floors(expect: &Value) -> Result<BTreeMap<String, f64>, String> {
    floors_in(expect.get("floors")).map_err(|e| format!("`floors`: {e}"))
}

/// A `floors` object.
fn floors_in(v: Option<&Value>) -> Result<BTreeMap<String, f64>, String> {
    let obj = v
        .and_then(Value::as_object)
        .ok_or("there is no `floors` object")?;
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        parse_floor(k)?;
        let x = v
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("floor `{k}` is not a finite number"))?;
        out.insert(k.clone(), x);
    }
    Ok(out)
}

/// What a corpus job does on a dialect other than its machine's own (`expect.json` `dialects`).
#[derive(Debug, Clone, PartialEq)]
pub enum OnDialect {
    /// It runs on its machine with that controller and meets these floors.
    Floors(BTreeMap<String, f64>),
    /// It does not apply to that dialect, for this reason.
    Skip(String),
}

/// Whether `id` can be a dialect id: it names a directory under `target/corpus/machines` and
/// `tests/golden/<part>`, so only lowercase ASCII letters, digits, `-` and `.` (not leading).
pub fn is_dialect_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
}

/// The `dialects` entries of an `expect.json` (none when it has no `dialects`).
pub fn dialects(expect: &Value) -> Result<BTreeMap<String, OnDialect>, String> {
    let Some(v) = expect.get("dialects") else {
        return Ok(BTreeMap::new());
    };
    let obj = v.as_object().ok_or("`dialects` is not an object")?;
    let mut out = BTreeMap::new();
    for (id, entry) in obj {
        if !is_dialect_id(id) {
            return Err(format!(
                "`dialects`: `{id}` is not a dialect id (lowercase letters, digits, - and .)"
            ));
        }
        let e = entry
            .as_object()
            .ok_or_else(|| format!("`dialects.{id}` is not an object"))?;
        // `golden: false` may stand beside floors; the golden test reads it, not this file.
        let golden = match e.get("golden") {
            None => 0,
            Some(Value::Bool(false)) if e.contains_key("floors") => 1,
            Some(_) => {
                return Err(format!(
                    "`dialects.{id}.golden` may only be `false`, beside `floors`"
                ));
            }
        };
        let on = match (e.get("floors"), e.get("skip"), e.len() - golden) {
            (Some(f), None, 1) => OnDialect::Floors(
                floors_in(Some(f)).map_err(|err| format!("`dialects.{id}`: {err}"))?,
            ),
            (None, Some(s), 1) => match s.as_str().map(str::trim) {
                Some(reason) if !reason.is_empty() => OnDialect::Skip(reason.to_owned()),
                _ => return Err(format!("`dialects.{id}.skip` must give the reason as text")),
            },
            _ => {
                return Err(format!(
                    "`dialects.{id}` must hold exactly one of `floors` or `skip`"
                ));
            }
        };
        out.insert(id.clone(), on);
    }
    Ok(out)
}

/// Every floor set of an `expect.json` by its place in the file: `floors`, and
/// `dialects.<id>.floors` for each dialect the job runs on.
pub fn floor_sets(expect: &Value) -> Result<BTreeMap<String, BTreeMap<String, f64>>, String> {
    let mut out = BTreeMap::from([("floors".to_owned(), floors(expect)?)]);
    for (id, on) in dialects(expect)? {
        if let OnDialect::Floors(f) = on {
            out.insert(format!("dialects.{id}.floors"), f);
        }
    }
    Ok(out)
}

/// The metrics a run measured that its floor set names no floor for.
pub fn missing_metrics(floors: &BTreeMap<String, f64>, measured: &Measured) -> Vec<&'static str> {
    METRICS
        .iter()
        .copied()
        .filter(|m| {
            measured
                .get(*m)
                .is_some_and(|&v| v != 0.0 || !FLOOR_ONLY_ABOVE_ZERO.contains(m))
        })
        .filter(|m| {
            !floors
                .keys()
                .any(|k| parse_floor(k).is_ok_and(|(_, metric)| metric == *m))
        })
        .collect()
}

/// Whether `a` is at least as strict as `b` for this kind of floor.
fn as_strict(bound: Bound, a: f64, b: f64) -> bool {
    match bound {
        Bound::Min => a >= b,
        Bound::Max => a <= b,
    }
}

/// Metrics that miss their floor.
pub fn check_metrics(floors: &BTreeMap<String, f64>, measured: &Measured) -> Vec<String> {
    let mut errs = Vec::new();
    for (k, &floor) in floors {
        let Ok((bound, metric)) = parse_floor(k) else {
            continue;
        };
        match measured.get(metric) {
            None => errs.push(format!("{k}: the run reported no {metric}")),
            Some(&m) if !as_strict(bound, m, floor) => {
                errs.push(format!("{k}: measured {m}, floor {floor}"))
            }
            Some(_) => {}
        }
    }
    errs
}

/// The most entries an `expect.json` `lowered` list may hold.
pub const MAX_LOWERED: usize = 64;

/// One owner-approved lowering of a floor, recorded in `expect.json` `lowered` (D86).
#[derive(Debug, Clone, PartialEq)]
pub struct Lowering {
    /// The floor's path as the floor errors name it: `floors.<key>` or
    /// `dialects.<id>.floors.<key>`.
    pub floor: String,
    /// Its value before the lowering.
    pub from: f64,
    /// Its value after the lowering.
    pub to: f64,
    /// The decision that approved it, `D<number>`.
    pub by: String,
}

/// Whether `by` names a decision: `D` and 1 to 6 digits.
fn is_decision(by: &str) -> bool {
    by.strip_prefix('D')
        .is_some_and(|n| (1..=6).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The bound of the floor at `path` (`floors.<key>` or `dialects.<id>.floors.<key>`).
fn floor_path_bound(path: &str) -> Result<Bound, String> {
    let key = match (path.strip_prefix("floors."), path.strip_prefix("dialects.")) {
        (Some(key), _) => key,
        (None, Some(rest)) => {
            let (id, key) = rest
                .rsplit_once(".floors.")
                .ok_or_else(|| format!("`{path}` names no floor set"))?;
            if !is_dialect_id(id) {
                return Err(format!("`{path}`: `{id}` is not a dialect id"));
            }
            key
        }
        (None, None) => {
            return Err(format!(
                "`{path}` is neither `floors.<key>` nor `dialects.<id>.floors.<key>`"
            ));
        }
    };
    Ok(parse_floor(key).map_err(|e| format!("`{path}`: {e}"))?.0)
}

/// The recorded lowerings of an `expect.json` (`lowered`, none when absent). Strict: every
/// entry holds exactly `floor`, `from`, `to` and `by`, names a floor, lowers it, and is listed
/// once; the list holds at most [`MAX_LOWERED`] entries.
pub fn lowerings(expect: &Value) -> Result<Vec<Lowering>, String> {
    let Some(v) = expect.get("lowered") else {
        return Ok(Vec::new());
    };
    let list = v.as_array().ok_or("`lowered` is not a list")?;
    if list.len() > MAX_LOWERED {
        return Err(format!(
            "`lowered` holds {} entries, at most {MAX_LOWERED}",
            list.len()
        ));
    }
    let mut out: Vec<Lowering> = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let at = |what: String| format!("`lowered[{i}]`: {what}");
        let obj = e.as_object().ok_or_else(|| at("not an object".into()))?;
        if let Some(k) = obj
            .keys()
            .find(|k| !["floor", "from", "to", "by"].contains(&k.as_str()))
        {
            return Err(at(format!("unknown field `{k}`")));
        }
        let floor = obj
            .get("floor")
            .and_then(Value::as_str)
            .filter(|f| f.len() <= 128)
            .ok_or_else(|| at("`floor` must be the floor's path as text".into()))?;
        let bound = floor_path_bound(floor).map_err(at)?;
        let number = |name: &str| {
            obj.get(name)
                .and_then(Value::as_f64)
                .filter(|x| x.is_finite())
                .ok_or_else(|| at(format!("`{name}` must be a finite number")))
        };
        let (from, to) = (number("from")?, number("to")?);
        if as_strict(bound, to, from) {
            return Err(at(format!("{from} -> {to} does not lower `{floor}`")));
        }
        let by = obj
            .get("by")
            .and_then(Value::as_str)
            .filter(|b| is_decision(b))
            .ok_or_else(|| at("`by` must name the decision that approved it (`Dn`)".into()))?;
        let entry = Lowering {
            floor: floor.to_owned(),
            from,
            to,
            by: by.to_owned(),
        };
        if out.contains(&entry) {
            return Err(at("listed twice".into()));
        }
        out.push(entry);
    }
    Ok(out)
}

/// Floors of the set `set` that are weaker than (or missing compared with) the same file at
/// `rev`, except a lowering `allowed` records exactly (D86).
pub fn check_not_lowered(
    set: &str,
    now: &BTreeMap<String, f64>,
    before: &BTreeMap<String, f64>,
    rev: &str,
    allowed: &[Lowering],
) -> Vec<String> {
    let mut errs = Vec::new();
    for (k, &old) in before {
        let Ok((bound, _)) = parse_floor(k) else {
            continue;
        };
        let path = format!("{set}.{k}");
        match now.get(k) {
            None => errs.push(format!(
                "{path}: removed (it is {old} on {rev}); floors only rise"
            )),
            Some(&new) if !as_strict(bound, new, old) => {
                let recorded = allowed
                    .iter()
                    .any(|l| l.floor == path && l.from == old && l.to == new);
                if !recorded {
                    errs.push(format!(
                        "{path}: {new} is weaker than {old} on {rev}; floors only rise, unless \
                         `lowered` records this lowering with the decision that approved it"
                    ));
                }
            }
            Some(_) => {}
        }
    }
    errs
}

/// [`check_not_lowered`] for every floor set (by [`floor_sets`] name) that `before` has: a set
/// that is gone (a dialect's floors replaced by a skip, say) is removed too.
pub fn check_sets_not_lowered(
    now: &BTreeMap<String, BTreeMap<String, f64>>,
    before: &BTreeMap<String, BTreeMap<String, f64>>,
    rev: &str,
    allowed: &[Lowering],
) -> Vec<String> {
    let empty = BTreeMap::new();
    let mut errs = Vec::new();
    for (set, old) in before {
        let new = now.get(set).unwrap_or(&empty);
        errs.extend(check_not_lowered(set, new, old, rev, allowed));
    }
    errs
}

/// The floors of the job's own dialect (`dialect: None`) or of another one, with every measured
/// value that is stricter written in, never a weaker one; a metric the set names no floor for
/// gets the measured value. Returns the changed keys.
pub fn raise(
    expect: &mut Value,
    dialect: Option<&str>,
    measured: &Measured,
) -> Result<Vec<String>, String> {
    let (current, obj): (_, &mut Map<String, Value>) = match dialect {
        None => (
            floors(expect)?,
            expect
                .get_mut("floors")
                .and_then(Value::as_object_mut)
                .ok_or("expect.json has no `floors` object")?,
        ),
        Some(id) => {
            let Some(OnDialect::Floors(f)) = dialects(expect)?.remove(id) else {
                return Err(format!("`dialects.{id}` holds no floors"));
            };
            (
                f,
                expect
                    .get_mut("dialects")
                    .and_then(|d| d.get_mut(id))
                    .and_then(|d| d.get_mut("floors"))
                    .and_then(Value::as_object_mut)
                    .ok_or_else(|| format!("`dialects.{id}` holds no floors"))?,
            )
        }
    };
    let number = |k: &str, m: f64| {
        serde_json::Number::from_f64(m)
            .map(Value::Number)
            .ok_or_else(|| format!("{k}: {m} is not a JSON number"))
    };
    let mut changed = Vec::new();
    for (k, &floor) in &current {
        let (bound, metric) = parse_floor(k)?;
        if let Some(&m) = measured.get(metric)
            && as_strict(bound, m, floor)
            && m != floor
        {
            obj.insert(k.clone(), number(k, m)?);
            changed.push(format!("{k}: {floor} -> {m}"));
        }
    }
    for metric in missing_metrics(&current, measured) {
        // Coverage is a minimum; gouge, leftover, warnings, the off-track distance and the
        // excused area are maxima.
        let k = match bound_of(metric) {
            Bound::Min => format!("min_{metric}"),
            Bound::Max => format!("max_{metric}"),
        };
        if let Some(&m) = measured.get(metric) {
            obj.insert(k.clone(), number(&k, m)?);
            changed.push(format!("{k}: set to {m}"));
        }
    }
    Ok(changed)
}

/// The metrics of a `pathcraft-cli run` result (`{ ok, value: { report }, diagnostics }`).
pub fn measure(result: &Value) -> Result<Measured, String> {
    let report = &result["value"]["report"];
    let metrics = &report["metrics"];
    let num = |v: &Value, name: &str| {
        v.as_f64()
            .ok_or_else(|| format!("the report has no number `{name}`"))
    };
    let mut m = Measured::new();
    // A laser program's report measures its drawing: it has no stock grid, so its coverage,
    // gouge and leftover are not measured (they are 0 there).
    let laser = metrics["laser_coverage_pct"].is_number();
    let names: &[(&str, &str)] = if laser {
        &[
            ("laser_coverage_pct", "laser_coverage_pct"),
            ("laser_off_track_mm", "laser_off_track_mm"),
        ]
    } else {
        &[
            ("coverage_pct", "coverage_pct"),
            ("gouge_mm", "max_gouge_mm"),
            ("leftover_mm", "max_leftover_mm"),
        ]
    };
    for &(metric, name) in names {
        m.insert(metric.to_owned(), num(&metrics[name], name)?);
    }
    // A projected laser line's focus off its surface (D159), where the report gives it.
    if laser && !metrics["laser_focus_off_mm"].is_null() {
        let d = num(&metrics["laser_focus_off_mm"], "laser_focus_off_mm")?;
        m.insert("laser_focus_off_mm".to_owned(), d);
    }
    // The area the ignore regions excuse, where the report gives it (a laser report has none).
    if !laser && !metrics["ignored_leftover_area_mm2"].is_null() {
        let a = num(
            &metrics["ignored_leftover_area_mm2"],
            "ignored_leftover_area_mm2",
        )?;
        m.insert("ignored_leftover_area_mm2".to_owned(), a);
    }
    // The lowest coverage of a face; a face without samples has no coverage and is not one.
    if let Some(faces) = metrics.get("coverage_by_face") {
        let faces = faces
            .as_array()
            .ok_or("the report's `coverage_by_face` is not a list")?;
        let lowest = faces
            .iter()
            .filter_map(|f| f.get("coverage_pct"))
            .map(|c| num(c, "coverage_by_face[].coverage_pct"))
            .try_fold(None, |low: Option<f64>, c| {
                c.map(|c| Some(low.map_or(c, |l: f64| l.min(c))))
            })?;
        if let Some(low) = lowest {
            m.insert("face_coverage_pct".to_owned(), low);
        }
    }
    let findings = report["findings"]
        .as_array()
        .ok_or("the report has no findings")?;
    let counts = report["counts"]
        .as_object()
        .ok_or("the report has no counts")?;
    // A code's severity is that of its findings; the counts are not capped.
    let mut warnings = 0.0;
    for (code, n) in counts {
        let warn = findings
            .iter()
            .find(|f| f["code"].as_str() == Some(code.as_str()))
            .is_some_and(|f| f["severity"] == "warn");
        if warn {
            warnings += num(n, code)?;
        }
    }
    m.insert("warnings".to_owned(), warnings);
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn f(v: Value) -> BTreeMap<String, f64> {
        floors(&json!({ "floors": v })).unwrap()
    }

    #[test]
    fn floor_names() {
        assert_eq!(
            parse_floor("min_coverage_pct").unwrap(),
            (Bound::Min, "coverage_pct")
        );
        assert_eq!(
            parse_floor("max_gouge_mm").unwrap(),
            (Bound::Max, "gouge_mm")
        );
        assert_eq!(
            parse_floor("max_warnings").unwrap(),
            (Bound::Max, "warnings")
        );
        assert!(parse_floor("coverage_pct").is_err());
        assert!(parse_floor("min_nonsense").is_err());
        assert!(floors(&json!({ "floors": { "min_coverage_pct": "x" } })).is_err());
    }

    #[test]
    fn metrics_must_meet_their_floors() {
        let fl = f(json!({ "min_coverage_pct": 99.0, "max_gouge_mm": 0.0 }));
        let ok = Measured::from([("coverage_pct".into(), 99.5), ("gouge_mm".into(), 0.0)]);
        assert!(check_metrics(&fl, &ok).is_empty());
        let bad = Measured::from([("coverage_pct".into(), 98.0), ("gouge_mm".into(), 0.1)]);
        assert_eq!(check_metrics(&fl, &bad).len(), 2);
        assert_eq!(check_metrics(&fl, &Measured::new()).len(), 2);
    }

    #[test]
    fn floors_may_not_be_lowered_or_removed() {
        let main = f(json!({ "min_coverage_pct": 99.0, "max_gouge_mm": 0.0 }));
        let raised = f(json!({ "min_coverage_pct": 100.0, "max_gouge_mm": 0.0 }));
        assert!(check_not_lowered("floors", &raised, &main, "main", &[]).is_empty());
        let lowered = f(json!({ "min_coverage_pct": 98.0, "max_gouge_mm": 0.01 }));
        assert_eq!(
            check_not_lowered("floors", &lowered, &main, "main", &[]).len(),
            2
        );
        let removed = f(json!({ "min_coverage_pct": 99.0 }));
        assert_eq!(
            check_not_lowered("floors", &removed, &main, "main", &[]).len(),
            1
        );
    }

    #[test]
    fn raise_writes_only_stricter_values() {
        let mut e = json!({ "floors": { "min_coverage_pct": 98.0, "max_leftover_mm": 0.5, "max_warnings": 0 } });
        let m = Measured::from([
            ("coverage_pct".into(), 99.25),
            ("leftover_mm".into(), 0.75),
            ("warnings".into(), 0.0),
        ]);
        let changed = raise(&mut e, None, &m).unwrap();
        // No gouge was measured, so the missing gouge floor stays missing.
        assert_eq!(changed, ["min_coverage_pct: 98 -> 99.25"]);
        assert_eq!(e["floors"]["min_coverage_pct"], json!(99.25));
        // The worse leftover is not written: floors never get weaker.
        assert_eq!(e["floors"]["max_leftover_mm"], json!(0.5));
    }

    /// xtask reads the entry forms as the engine's golden test does: both hold to the shared list
    /// of `corpus_entry_cases.json`.
    #[test]
    fn dialect_entries_are_read_as_the_engine_reads_them() {
        let cases: Value = serde_json::from_str(include_str!("corpus_entry_cases.json")).unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let expect = json!({ "floors": {}, "dialects": { "x": case["entry"].clone() } });
            let read = dialects(&expect);
            assert_eq!(
                read.is_ok(),
                case["valid"] == json!(true),
                "{case}: {read:?}"
            );
        }
    }

    #[test]
    fn dialect_entries_hold_floors_or_a_skip_reason() {
        let e = json!({ "floors": {}, "dialects": {
            "linuxcnc": { "floors": { "min_coverage_pct": 100.0 } },
            "smoothie": { "skip": "  no arcs on this part's machine " }
        } });
        let d = dialects(&e).unwrap();
        assert_eq!(
            d["linuxcnc"],
            OnDialect::Floors(BTreeMap::from([("min_coverage_pct".into(), 100.0)]))
        );
        assert_eq!(
            d["smoothie"],
            OnDialect::Skip("no arcs on this part's machine".into())
        );
        assert!(dialects(&json!({})).unwrap().is_empty());
        for bad in [
            json!({ "dialects": [] }),
            json!({ "dialects": { "x": 1 } }),
            json!({ "dialects": { "x": {} } }),
            json!({ "dialects": { "x": { "skip": " " } } }),
            json!({ "dialects": { "x": { "skip": 3 } } }),
            json!({ "dialects": { "x": { "skip": "why", "floors": {} } } }),
            json!({ "dialects": { "x": { "floors": { "min_nonsense": 1 } } } }),
            json!({ "dialects": { "../x": { "skip": "why" } } }),
            json!({ "dialects": { "GRBL": { "skip": "why" } } }),
            json!({ "dialects": { "x": { "skip": "why", "golden": false } } }),
            json!({ "dialects": { "x": { "floors": {}, "golden": true } } }),
            json!({ "dialects": { "x": { "floors": {}, "golden": "no" } } }),
            json!({ "dialects": { "x": { "golden": false } } }),
        ] {
            assert!(dialects(&bad).is_err(), "{bad}");
        }
        // Floors without a stored golden are floors all the same: verify-corpus checks them.
        let g = json!({ "floors": {}, "dialects": { "x": { "floors": { "max_gouge_mm": 0.0 }, "golden": false } } });
        assert_eq!(
            dialects(&g).unwrap()["x"],
            OnDialect::Floors(BTreeMap::from([("max_gouge_mm".into(), 0.0)]))
        );
        assert!(floor_sets(&g).unwrap().contains_key("dialects.x.floors"));
        assert!(is_dialect_id("grbl-1.1"));
        assert!(!is_dialect_id(".."));
        assert!(!is_dialect_id("a/b"));
        assert!(!is_dialect_id(""));
    }

    #[test]
    fn every_floor_set_is_kept_from_lowering() {
        let main = json!({ "floors": { "min_coverage_pct": 99.0 }, "dialects": {
            "linuxcnc": { "floors": { "min_coverage_pct": 99.0, "max_gouge_mm": 0.0 } }
        } });
        let sets = |v: &Value| floor_sets(v).unwrap();
        assert_eq!(
            sets(&main).keys().collect::<Vec<_>>(),
            ["dialects.linuxcnc.floors", "floors"]
        );
        assert!(check_sets_not_lowered(&sets(&main), &sets(&main), "main", &[]).is_empty());
        let lowered = json!({ "floors": { "min_coverage_pct": 99.0 }, "dialects": {
            "linuxcnc": { "floors": { "min_coverage_pct": 98.0, "max_gouge_mm": 0.0 } }
        } });
        assert_eq!(
            check_sets_not_lowered(&sets(&lowered), &sets(&main), "main", &[]),
            [
                "dialects.linuxcnc.floors.min_coverage_pct: 98 is weaker than 99 on main; floors \
                 only rise, unless `lowered` records this lowering with the decision that \
                 approved it"
            ]
        );
        // Replacing a dialect's floors by a skip removes them.
        let skipped = json!({ "floors": { "min_coverage_pct": 99.0 }, "dialects": {
            "linuxcnc": { "skip": "why" }
        } });
        assert_eq!(
            check_sets_not_lowered(&sets(&skipped), &sets(&main), "main", &[]).len(),
            2
        );
        // A dialect new to the corpus has nothing to compare with.
        let before = json!({ "floors": { "min_coverage_pct": 99.0 } });
        assert!(check_sets_not_lowered(&sets(&main), &sets(&before), "main", &[]).is_empty());
    }

    /// corpus 20's case (D84): `max_warnings` from 1 to 4 on grbl, linuxcnc unchanged.
    fn lowering_case() -> (Value, Value) {
        let main = json!({ "floors": { "max_warnings": 0.0 }, "dialects": {
            "grbl": { "floors": { "max_warnings": 1.0 } },
            "linuxcnc": { "floors": { "max_warnings": 1.0 } }
        } });
        let now = json!({ "floors": { "max_warnings": 0.0 }, "dialects": {
            "grbl": { "floors": { "max_warnings": 4.0 } },
            "linuxcnc": { "floors": { "max_warnings": 1.0 } }
        } });
        (main, now)
    }

    fn lowering_errors(now: &Value, before: &Value, lowered: Value) -> Result<Vec<String>, String> {
        let mut now = now.clone();
        now["lowered"] = lowered;
        let allowed = lowerings(&now)?;
        Ok(check_sets_not_lowered(
            &floor_sets(&now)?,
            &floor_sets(before)?,
            "main",
            &allowed,
        ))
    }

    #[test]
    fn a_recorded_lowering_passes_and_nothing_else_does() {
        let (main, now) = lowering_case();
        let entry = |floor: &str, from: f64, to: f64, by: &str| json!([{ "floor": floor, "from": from, "to": to, "by": by }]);
        // Listed exactly: passes.
        let listed = entry("dialects.grbl.floors.max_warnings", 1.0, 4.0, "D84");
        assert_eq!(lowering_errors(&now, &main, listed.clone()), Ok(vec![]));
        // Unlisted: fails, naming the floor as an entry names it.
        let errs = lowering_errors(&now, &main, json!([])).unwrap();
        assert_eq!(errs.len(), 1);
        assert!(
            errs[0].starts_with("dialects.grbl.floors.max_warnings: 4 is weaker than 1 on main"),
            "{errs:?}"
        );
        // A wrong `from` or `to` does not cover it.
        for wrong in [
            entry("dialects.grbl.floors.max_warnings", 2.0, 4.0, "D84"),
            entry("dialects.grbl.floors.max_warnings", 1.0, 3.0, "D84"),
            entry("dialects.grbl.floors.max_warnings", 1.0, 5.0, "D84"),
        ] {
            assert_eq!(lowering_errors(&now, &main, wrong).unwrap().len(), 1);
        }
        // An entry for another dialect's floor, or for the own dialect's, does not cover it.
        for other in [
            entry("dialects.linuxcnc.floors.max_warnings", 1.0, 4.0, "D84"),
            entry("floors.max_warnings", 1.0, 4.0, "D84"),
        ] {
            assert_eq!(lowering_errors(&now, &main, other).unwrap().len(), 1);
        }
        // A missing or malformed `by` is an error of the file.
        for by in ["", "D", "d84", "D84a", "84", "D1234567", " D84"] {
            let bad = entry("dialects.grbl.floors.max_warnings", 1.0, 4.0, by);
            assert!(lowering_errors(&now, &main, bad).is_err(), "{by:?}");
        }
        let no_by = json!([{ "floor": "dialects.grbl.floors.max_warnings", "from": 1, "to": 4 }]);
        assert!(lowering_errors(&now, &main, no_by).is_err());
        // An entry that matches no current lowering stays as the record.
        let mut later = now.clone();
        later["dialects"]["grbl"]["floors"]["max_warnings"] = json!(2.0);
        assert_eq!(lowering_errors(&later, &now, listed.clone()), Ok(vec![]));
        // A recorded lowering does not allow removing the floor.
        let mut removed = now.clone();
        removed["dialects"]["grbl"] = json!({ "skip": "why" });
        assert_eq!(lowering_errors(&removed, &main, listed).unwrap().len(), 1);
    }

    #[test]
    fn the_lowered_list_is_read_strictly() {
        let ok = json!({ "lowered": [
            { "floor": "dialects.grbl-1.1.floors.max_warnings", "from": 1, "to": 4, "by": "D84" },
            { "floor": "floors.min_coverage_pct", "from": 99.5, "to": 99, "by": "D9" }
        ] });
        let l = lowerings(&ok).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].floor, "dialects.grbl-1.1.floors.max_warnings");
        assert_eq!((l[1].from, l[1].to), (99.5, 99.0));
        assert!(lowerings(&json!({})).unwrap().is_empty());
        let e = |v: Value| json!({ "lowered": [v] });
        for bad in [
            json!({ "lowered": {} }),
            e(json!("floors.max_warnings")),
            // An unknown field.
            e(
                json!({ "floor": "floors.max_warnings", "from": 1, "to": 4, "by": "D84", "why": "x" }),
            ),
            // A floor path that names no floor.
            e(json!({ "floor": "max_warnings", "from": 1, "to": 4, "by": "D84" })),
            e(json!({ "floor": "floors.max_nonsense", "from": 1, "to": 4, "by": "D84" })),
            e(
                json!({ "floor": "dialects.GRBL.floors.max_warnings", "from": 1, "to": 4, "by": "D84" }),
            ),
            e(json!({ "floor": "dialects.grbl.max_warnings", "from": 1, "to": 4, "by": "D84" })),
            e(json!({ "floor": 3, "from": 1, "to": 4, "by": "D84" })),
            // Numbers that are not numbers, and a "lowering" that raises the floor.
            e(json!({ "floor": "floors.max_warnings", "from": "1", "to": 4, "by": "D84" })),
            e(json!({ "floor": "floors.max_warnings", "from": 1, "by": "D84" })),
            e(json!({ "floor": "floors.max_warnings", "from": 4, "to": 1, "by": "D84" })),
            e(json!({ "floor": "floors.min_coverage_pct", "from": 99, "to": 100, "by": "D84" })),
            e(json!({ "floor": "floors.max_warnings", "from": 1, "to": 1, "by": "D84" })),
        ] {
            assert!(lowerings(&bad).is_err(), "{bad}");
        }
        // Listed twice, and too long a list.
        let one = json!({ "floor": "floors.max_warnings", "from": 1, "to": 4, "by": "D84" });
        assert!(lowerings(&json!({ "lowered": [one.clone(), one.clone()] })).is_err());
        let many: Vec<Value> = (0..=MAX_LOWERED)
            .map(|i| json!({ "floor": "floors.max_warnings", "from": i, "to": i + 1, "by": "D84" }))
            .collect();
        assert!(lowerings(&json!({ "lowered": many })).is_err());
        let long = format!("dialects.{}.floors.max_warnings", "a".repeat(200));
        assert!(
            lowerings(&e(
                json!({ "floor": long, "from": 1, "to": 4, "by": "D84" })
            ))
            .is_err()
        );
    }

    #[test]
    fn a_new_dialects_floors_are_set_to_the_measured_values() {
        let mut e = json!({ "floors": {}, "dialects": { "linuxcnc": { "floors": {
            "min_coverage_pct": 98.0
        } } } });
        let all = Measured::from([
            ("coverage_pct".into(), 0.0),
            ("gouge_mm".into(), 0.0),
            ("leftover_mm".into(), 0.0),
            ("warnings".into(), 0.0),
        ]);
        assert_eq!(
            missing_metrics(
                &dialects(&e)
                    .unwrap()
                    .remove("linuxcnc")
                    .map_or_else(BTreeMap::new, |d| match d {
                        OnDialect::Floors(f) => f,
                        OnDialect::Skip(_) => BTreeMap::new(),
                    }),
                &all
            ),
            ["gouge_mm", "leftover_mm", "warnings"]
        );
        let m = Measured::from([
            ("coverage_pct".into(), 97.0),
            ("gouge_mm".into(), 0.0),
            ("leftover_mm".into(), 0.25),
            ("warnings".into(), 2.0),
        ]);
        let changed = raise(&mut e, Some("linuxcnc"), &m).unwrap();
        assert_eq!(
            changed,
            [
                "max_gouge_mm: set to 0",
                "max_leftover_mm: set to 0.25",
                "max_warnings: set to 2"
            ]
        );
        // The existing floor is not lowered to the worse measurement.
        assert_eq!(
            e["dialects"]["linuxcnc"]["floors"],
            json!({ "min_coverage_pct": 98.0, "max_gouge_mm": 0.0,
                    "max_leftover_mm": 0.25, "max_warnings": 2.0 })
        );
        assert!(raise(&mut e, Some("grbl-1.1"), &m).is_err());
    }

    #[test]
    fn measure_reads_a_run_result() {
        let r = json!({ "value": { "report": {
            "metrics": { "coverage_pct": 100.0, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0 },
            "findings": [
                { "code": "unexpected_leftover", "severity": "warn" },
                { "code": "gouge", "severity": "block" },
                { "code": "coverage", "severity": "metric" }
            ],
            "counts": { "unexpected_leftover": 48, "gouge": 1 }
        } } });
        let m = measure(&r).unwrap();
        assert_eq!(m["coverage_pct"], 100.0);
        // The counts, not the (capped) findings list.
        assert_eq!(m["warnings"], 48.0);
        assert!(measure(&json!({})).is_err());
    }

    /// A rotary setup's report: `face_coverage_pct` is the lowest coverage of a face, read from
    /// `coverage_by_face` (a face without samples has none); a report without the list does not
    /// measure it, and a floor of it is a minimum that `floors --raise` sets.
    #[test]
    fn the_lowest_face_coverage_is_read_from_a_rotary_report() {
        let r = json!({ "value": { "report": {
            "metrics": { "coverage_pct": 99.9, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0,
                         "coverage_by_face": [
                            { "face": 0, "coverage_pct": 100.0, "samples": 10 },
                            { "face": 1, "samples": 0 },
                            { "face": 2, "coverage_pct": 99.6, "samples": 10 }
                         ] },
            "findings": [], "counts": {}
        } } });
        let m = measure(&r).unwrap();
        assert_eq!(m["face_coverage_pct"], 99.6);
        assert_eq!(
            parse_floor("min_face_coverage_pct").unwrap(),
            (Bound::Min, "face_coverage_pct")
        );
        let mut e = json!({ "floors": { "min_coverage_pct": 99.0 } });
        let changed = raise(&mut e, None, &m).unwrap();
        assert!(
            changed.contains(&"min_face_coverage_pct: set to 99.6".to_owned()),
            "{changed:?}"
        );
        let mut bad = r.clone();
        bad["value"]["report"]["metrics"]["coverage_by_face"] = json!({});
        assert!(measure(&bad).is_err());
        let mut none = r;
        none["value"]["report"]["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("coverage_by_face");
        assert!(!measure(&none).unwrap().contains_key("face_coverage_pct"));
    }

    /// The area ignore regions excuse (oracle.md §5): read from the report, a ceiling that
    /// `floors --raise` sets where it is above 0, that a part measuring 0 needs no floor of, and
    /// that a larger area misses.
    #[test]
    fn the_excused_area_is_a_ceiling_of_the_parts_that_excuse_any() {
        let report = |area: f64| {
            json!({ "value": { "report": {
                "metrics": { "coverage_pct": 100.0, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0,
                             "ignored_leftover_area_mm2": area },
                "findings": [], "counts": {}
            } } })
        };
        assert_eq!(
            parse_floor("max_ignored_leftover_area_mm2").unwrap(),
            (Bound::Max, "ignored_leftover_area_mm2")
        );
        let floors = BTreeMap::from([
            ("min_coverage_pct".to_owned(), 100.0),
            ("max_gouge_mm".to_owned(), 0.0),
            ("max_leftover_mm".to_owned(), 0.0),
            ("max_warnings".to_owned(), 0.0),
        ]);
        // Nothing excused: no floor asked for.
        let none = measure(&report(0.0)).unwrap();
        assert_eq!(none["ignored_leftover_area_mm2"], 0.0);
        assert!(missing_metrics(&floors, &none).is_empty());
        // Some excused: the floor is asked for and set to the measured area.
        let some = measure(&report(18.96)).unwrap();
        assert_eq!(
            missing_metrics(&floors, &some),
            ["ignored_leftover_area_mm2"]
        );
        let mut e = json!({ "floors": floors.clone() });
        let changed = raise(&mut e, None, &some).unwrap();
        assert_eq!(changed, ["max_ignored_leftover_area_mm2: set to 18.96"]);
        let set = super::floors(&e).unwrap();
        assert!(check_metrics(&set, &some).is_empty());
        // A region grown to excuse more misses it; one that excuses less raises it.
        let more = measure(&report(19.0)).unwrap();
        assert_eq!(
            check_metrics(&set, &more),
            ["max_ignored_leftover_area_mm2: measured 19, floor 18.96"]
        );
        let less = measure(&report(12.0)).unwrap();
        assert_eq!(
            raise(&mut e, None, &less).unwrap(),
            ["max_ignored_leftover_area_mm2: 18.96 -> 12"]
        );
        // The floor stays checked once set, though the part excuses nothing any more.
        assert!(check_metrics(&super::floors(&e).unwrap(), &none).is_empty());
        // A report without the metric (an older oracle's) does not measure it.
        let mut old = report(0.0);
        old["value"]["report"]["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("ignored_leftover_area_mm2");
        assert!(
            !measure(&old)
                .unwrap()
                .contains_key("ignored_leftover_area_mm2")
        );
    }

    /// A laser program's report: its drawing's coverage and off-track distance replace the
    /// stock's metrics, floors are asked only for what it measures, and a new set gets them.
    #[test]
    fn a_laser_report_is_measured_by_its_drawing() {
        let r = json!({ "value": { "report": {
            "metrics": { "coverage_pct": 0.0, "max_gouge_mm": 0.0, "max_leftover_mm": 0.0,
                         "laser_coverage_pct": 99.97, "laser_off_track_mm": 0.0012 },
            "findings": [{ "code": "unburnt", "severity": "warn" }],
            "counts": { "unburnt": 1 }
        } } });
        let m = measure(&r).unwrap();
        assert_eq!(
            m.keys().map(String::as_str).collect::<Vec<_>>(),
            ["laser_coverage_pct", "laser_off_track_mm", "warnings"]
        );
        assert_eq!(m["warnings"], 1.0);
        assert_eq!(
            missing_metrics(&BTreeMap::new(), &m),
            ["warnings", "laser_coverage_pct", "laser_off_track_mm"]
        );
        let mut e = json!({ "floors": {} });
        raise(&mut e, None, &m).unwrap();
        assert_eq!(
            e["floors"],
            json!({ "max_warnings": 1.0, "min_laser_coverage_pct": 99.97,
                    "max_laser_off_track_mm": 0.0012 })
        );
        assert_eq!(parse_floor("min_laser_coverage_pct").unwrap().0, Bound::Min);
        // A projected line's focus off its surface (D159), where the report gives it: a
        // ceiling.
        let mut r = r;
        r["value"]["report"]["metrics"]["laser_focus_off_mm"] = json!(0.017);
        let m = measure(&r).unwrap();
        assert_eq!(m["laser_focus_off_mm"], 0.017);
        assert!(missing_metrics(&BTreeMap::new(), &m).contains(&"laser_focus_off_mm"));
        assert_eq!(parse_floor("max_laser_focus_off_mm").unwrap().0, Bound::Max);
    }
}
