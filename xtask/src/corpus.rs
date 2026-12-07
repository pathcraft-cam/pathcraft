//! `cargo xtask verify-corpus` and `cargo xtask floors` (oracle.md §5).
//!
//! Each `corpus/<part>/expect.json` names its job and holds **floors**: `min_<metric>` values
//! the measured metric must reach, `max_<metric>` values it must not exceed. Floors only get
//! stricter: a `min_` floor never falls and a `max_` floor never rises compared with `main` and
//! with `HEAD`, and none is removed. `floors --raise` writes the measured values where they are
//! stricter and never writes a weaker one.
//!
//! The corpus runs on every dialect of the build (M5.21). `floors` are those of the job's
//! machine's own dialect; `dialects` holds, for every other dialect, either the floors of the
//! job on the same machine with that controller (`{ "floors": { ... } }`) or why the job does
//! not apply there (`{ "skip": "<reason>" }`), so no part is dropped silently. The engine's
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
/// three ([`measure`]).
pub const METRICS: &[&str] = &[
    "coverage_pct",
    "gouge_mm",
    "leftover_mm",
    "warnings",
    "laser_coverage_pct",
    "laser_off_track_mm",
];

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
        let on = match (e.get("floors"), e.get("skip"), e.len()) {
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
        .filter(|m| measured.contains_key(*m))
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

/// Floors that are weaker than (or missing compared with) the same file at `rev`.
pub fn check_not_lowered(
    now: &BTreeMap<String, f64>,
    before: &BTreeMap<String, f64>,
    rev: &str,
) -> Vec<String> {
    let mut errs = Vec::new();
    for (k, &old) in before {
        let Ok((bound, _)) = parse_floor(k) else {
            continue;
        };
        match now.get(k) {
            None => errs.push(format!(
                "{k}: removed (it is {old} on {rev}); floors only rise"
            )),
            Some(&new) if !as_strict(bound, new, old) => errs.push(format!(
                "{k}: {new} is weaker than {old} on {rev}; floors only rise"
            )),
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
) -> Vec<String> {
    let empty = BTreeMap::new();
    let mut errs = Vec::new();
    for (set, old) in before {
        let new = now.get(set).unwrap_or(&empty);
        errs.extend(
            check_not_lowered(new, old, rev)
                .into_iter()
                .map(|e| format!("{set}.{e}")),
        );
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
        // Coverage is a minimum; gouge, leftover, warnings and the off-track distance are
        // maxima.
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
        assert!(check_not_lowered(&raised, &main, "main").is_empty());
        let lowered = f(json!({ "min_coverage_pct": 98.0, "max_gouge_mm": 0.01 }));
        assert_eq!(check_not_lowered(&lowered, &main, "main").len(), 2);
        let removed = f(json!({ "min_coverage_pct": 99.0 }));
        assert_eq!(check_not_lowered(&removed, &main, "main").len(), 1);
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
        ] {
            assert!(dialects(&bad).is_err(), "{bad}");
        }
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
        assert!(check_sets_not_lowered(&sets(&main), &sets(&main), "main").is_empty());
        let lowered = json!({ "floors": { "min_coverage_pct": 99.0 }, "dialects": {
            "linuxcnc": { "floors": { "min_coverage_pct": 98.0, "max_gouge_mm": 0.0 } }
        } });
        assert_eq!(
            check_sets_not_lowered(&sets(&lowered), &sets(&main), "main"),
            [
                "dialects.linuxcnc.floors.min_coverage_pct: 98 is weaker than 99 on main; floors only rise"
            ]
        );
        // Replacing a dialect's floors by a skip removes them.
        let skipped = json!({ "floors": { "min_coverage_pct": 99.0 }, "dialects": {
            "linuxcnc": { "skip": "why" }
        } });
        assert_eq!(
            check_sets_not_lowered(&sets(&skipped), &sets(&main), "main").len(),
            2
        );
        // A dialect new to the corpus has nothing to compare with.
        let before = json!({ "floors": { "min_coverage_pct": 99.0 } });
        assert!(check_sets_not_lowered(&sets(&main), &sets(&before), "main").is_empty());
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
    }
}
