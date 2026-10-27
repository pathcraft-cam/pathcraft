//! `cargo xtask verify-corpus` and `cargo xtask floors` (oracle.md §5).
//!
//! Each `corpus/<part>/expect.json` names its job and holds **floors**: `min_<metric>` values
//! the measured metric must reach, `max_<metric>` values it must not exceed. Floors only get
//! stricter: a `min_` floor never falls and a `max_` floor never rises compared with `main` and
//! with `HEAD`, and none is removed. `floors --raise` writes the measured values where they are
//! stricter and never writes a weaker one.

use serde_json::Map;
use serde_json::Value;
use std::collections::BTreeMap;

/// The metrics a floor may name, read from a `job.run` result.
/// `gouge_mm` and `leftover_mm` are the report's `max_gouge_mm` and `max_leftover_mm`;
/// `warnings` counts the report's `warn` findings, from its per-code `counts` (the findings
/// list itself is capped).
pub const METRICS: &[&str] = &["coverage_pct", "gouge_mm", "leftover_mm", "warnings"];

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

pub fn floors(expect: &Value) -> Result<BTreeMap<String, f64>, String> {
    let obj = expect
        .get("floors")
        .and_then(Value::as_object)
        .ok_or("expect.json has no `floors` object")?;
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

/// The floors with every measured value that is stricter written in; never a weaker one.
/// Returns the changed keys.
pub fn raise(expect: &mut Value, measured: &Measured) -> Result<Vec<String>, String> {
    let current = floors(expect)?;
    let obj: &mut Map<String, Value> = expect
        .get_mut("floors")
        .and_then(Value::as_object_mut)
        .ok_or("expect.json has no `floors` object")?;
    let mut changed = Vec::new();
    for (k, &floor) in &current {
        let (bound, metric) = parse_floor(k)?;
        if let Some(&m) = measured.get(metric)
            && as_strict(bound, m, floor)
            && m != floor
        {
            let v = serde_json::Number::from_f64(m)
                .ok_or_else(|| format!("{k}: {m} is not a JSON number"))?;
            obj.insert(k.clone(), Value::Number(v));
            changed.push(format!("{k}: {floor} -> {m}"));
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
    for (metric, name) in [
        ("coverage_pct", "coverage_pct"),
        ("gouge_mm", "max_gouge_mm"),
        ("leftover_mm", "max_leftover_mm"),
    ] {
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
        let changed = raise(&mut e, &m).unwrap();
        assert_eq!(changed, ["min_coverage_pct: 98 -> 99.25"]);
        assert_eq!(e["floors"]["min_coverage_pct"], json!(99.25));
        // The worse leftover is not written: floors never get weaker.
        assert_eq!(e["floors"]["max_leftover_mm"], json!(0.5));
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
}
