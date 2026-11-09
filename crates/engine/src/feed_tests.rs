//! Feed modulation through the whole pipeline (M4.6): a pocket with `feed_modulation` posts
//! the same moves with their own F words, which the oracle verifies, and caps them within the
//! machine's limits with a diagnostic.

use crate::Registry;
use crate::corpus_tests::ctx;
use serde_json::Value;
use serde_json::json;

/// `corpus/07-pocket-rect` (a 60 × 40 mm pocket in two levels, helix entry), its part's path
/// made relative to the repository root, with the pocket's kind set to `pocket`.
fn job(pocket: Value) -> Value {
    let name = "07-pocket-rect";
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus")
            .join(name)
            .join("job.json"),
    )
    .unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    let source = &mut job["parts"][0]["source"]["path"];
    *source = json!(format!("corpus/{name}/{}", source.as_str().unwrap()));
    job["setups"][0]["operations"][0]["kind"] = json!({ "pocket": pocket });
    job
}

fn run(job: Value) -> Value {
    Registry::new()
        .invoke(&mut ctx(), "job.run", json!({ "job": job }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))
}

fn text(out: &Value) -> String {
    let files = out["value"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    files[0]["text"].as_str().unwrap().to_owned()
}

/// The F word of a line, if it has one.
fn f_word(line: &str) -> Option<f64> {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix('F').and_then(|v| v.parse().ok()))
}

/// The program without its F words.
fn without_f(text: &str) -> String {
    text.lines()
        .map(|l| {
            l.split_whitespace()
                .filter(|w| !w.starts_with('F'))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every F word changes the feed the controller has.
fn assert_f_only_on_change(text: &str) {
    let mut modal: Option<f64> = None;
    for line in text.lines() {
        if let Some(f) = f_word(line) {
            assert_ne!(modal, Some(f), "an F word that changes nothing: {line}");
            modal = Some(f);
        }
    }
}

fn codes(out: &Value, code: &str) -> Vec<Value> {
    out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == json!(code))
        .cloned()
        .collect()
}

#[test]
fn feed_modulation_off_posts_the_golden_byte_for_byte() {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/golden/07-pocket-rect/expected.nc"),
    )
    .unwrap();
    assert_eq!(text(&run(job(json!({})))), golden);
    assert_eq!(text(&run(job(json!({ "feed_modulation": false })))), golden);
}

#[test]
fn a_modulated_pocket_posts_its_own_feeds_and_verifies() {
    let plain = text(&run(job(json!({}))));
    let out = run(job(json!({ "feed_modulation": true })));
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report:#}");
    assert_eq!(report["findings"], json!([]), "{report:#}");
    let modulated = text(&out);
    // The same moves; only the feeds differ.
    assert_eq!(without_f(&modulated), without_f(&plain));
    assert_ne!(modulated, plain);
    assert_f_only_on_change(&modulated);
    assert_f_only_on_change(&plain);
    let mut feeds: Vec<f64> = modulated.lines().filter_map(f_word).collect();
    feeds.sort_by(f64::total_cmp);
    feeds.dedup();
    // The plunge and helix feeds stay; the cuts get several feeds, none above the machine's
    // max_cut (4000) and none below 0.2 times the cut feed (1000).
    assert!(feeds.len() > 4, "{feeds:?}");
    assert!(feeds.contains(&300.0));
    assert!(
        feeds.iter().all(|&f| (200.0..=4000.0).contains(&f)),
        "{feeds:?}"
    );
    // A 40 % stepover: a corner or a slot slows to 2·√(0.4 · 0.6) = 0.98 of the cut feed.
    assert!(feeds.contains(&979.8), "{feeds:?}");
}

#[test]
fn feeds_above_max_cut_are_capped_with_a_note() {
    // The pocket twice: the second cuts air at three times its 2000 mm/min, which the
    // machine's max_cut (4000) caps.
    let mut job = job(json!({}));
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    let mut again = ops[0].clone();
    again["id"] = json!("again");
    again["kind"] = json!({ "pocket": { "feed_modulation": true } });
    again["feeds"]["cut"] = json!(2000);
    ops.push(again);
    let out = run(job);
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report:#}");
    let program = text(&out);
    assert_f_only_on_change(&program);
    assert!(program.lines().filter_map(f_word).all(|f| f <= 4000.0));
    assert!(program.contains(" F3999.9\n"), "{program}");
    let limited = codes(&out, "feed_limited");
    assert_eq!(limited.len(), 1, "{:#}", out["diagnostics"]);
    let msg = limited[0]["message"].as_str().unwrap();
    assert!(
        msg.starts_with("operation again: ")
            && msg.contains("(max_cut)")
            && msg.contains("instead of F6000")
            && msg.contains("; the first ends at ("),
        "{msg}"
    );
    let bound = codes(&out, "feed_scale_bound");
    assert_eq!(bound.len(), 1, "{:#}", out["diagnostics"]);
    assert_eq!(bound[0]["severity"], json!("info"));
    assert!(
        bound[0]["message"]
            .as_str()
            .unwrap()
            .contains("engage little or no material"),
        "{bound:?}"
    );
}

#[test]
fn an_invalid_feed_modulation_is_rejected_where_it_was_given() {
    let mut ctx = ctx();
    let reg = Registry::new();
    reg.invoke(&mut ctx, "job.open", json!({ "job": job(json!({})) }))
        .unwrap();
    let at = "/setups/0/operations/0/kind/pocket/feed_modulation";
    for bad in [json!("yes"), json!(1), json!(null)] {
        let patch = json!([{ "op": "add", "path": at, "value": bad }]);
        let e = reg
            .invoke(&mut ctx, "job.edit", json!({ "patch": patch }))
            .unwrap_err();
        assert_eq!(e.code, "invalid_job", "{bad}: {e}");
        let d = &e.diagnostics[0];
        assert_eq!(d.code, "parse", "{bad}: {d:?}");
        assert!(
            d.message.contains("feed_modulation") || d.message.contains("bool"),
            "{d:?}"
        );
        assert_eq!(
            serde_json::to_value(&e.location).unwrap(),
            json!({ "kind": "param", "pointer": "/patch" }),
            "{bad}"
        );
    }
    // A misspelt field is an unknown field, never ignored.
    let patch = json!([{ "op": "add", "path": "/setups/0/operations/0/kind/pocket/feed_modulate", "value": true }]);
    let e = reg
        .invoke(&mut ctx, "job.edit", json!({ "patch": patch }))
        .unwrap_err();
    assert!(e.diagnostics[0].message.contains("unknown field"), "{e:?}");
    // A valid value is taken.
    let patch = json!([{ "op": "add", "path": at, "value": true }]);
    reg.invoke(&mut ctx, "job.edit", json!({ "patch": patch }))
        .unwrap();
}
