//! The pipeline gives each strategy that reads it the setup's in-process material: the stock
//! after the enabled operations before it, in order (M4.2, architecture §3); the others get
//! none (`strategy::reads_material`, M2e.13).

use crate::corpus_tests::ctx;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::pipeline::tests_hook;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use serde_json::Value;
use serde_json::json;

/// `corpus/15-plate-two-tools` (face, holes, pocket, outline), its parts' paths made relative to
/// the repository root, with operation `holes` disabled, the pocket with feed modulation (it
/// reads the material) and a rest pocket `rest` of the same region last.
fn job() -> Value {
    let name = "15-plate-two-tools";
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus")
            .join(name)
            .join("job.json"),
    )
    .unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    for part in job["parts"].as_array_mut().unwrap() {
        let source = &mut part["source"]["path"];
        *source = json!(format!("corpus/{name}/{}", source.as_str().unwrap()));
    }
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    assert_eq!(ops[1]["id"], "holes");
    ops[1]["enabled"] = json!(false);
    ops[2]["kind"]["pocket"]["feed_modulation"] = json!(true);
    let mut rest = ops[2].clone();
    rest["id"] = json!("rest");
    rest["kind"] = json!({ "pocket": { "rest": true } });
    ops.push(rest);
    job
}

#[test]
fn each_strategy_that_reads_it_gets_the_material_after_the_enabled_operations_before_it() {
    let loaded = load_job(
        &ctx(),
        &JobSource {
            path: None,
            job: Some(job()),
            session: false,
        },
    )
    .unwrap();
    tests_hook::take();
    let g = pipeline::generate(&ctx(), &loaded, None).unwrap();
    let seen = tests_hook::take();
    let ids: Vec<&str> = seen.iter().map(|(id, _)| id.as_str()).collect();
    // The disabled operation is not planned, and counts for nothing.
    assert_eq!(ids, ["face", "pocket", "outline", "rest"]);
    // Facing and profiles read no material: they get none.
    assert!(seen[0].1.is_none() && seen[2].1.is_none());
    let cut_ops = |i: usize| -> Vec<String> {
        let m = seen[i].1.as_ref().unwrap();
        assert_eq!(m.stock(), g.context.stock);
        m.cuts().iter().map(|c| c.op_pointer.clone()).collect()
    };
    assert_eq!(cut_ops(1), ["/setups/0/operations/0"]);
    assert_eq!(
        cut_ops(3),
        [
            "/setups/0/operations/0",
            "/setups/0/operations/2",
            "/setups/0/operations/3"
        ]
    );
    let before_rest = seen[3].1.as_ref().unwrap();
    assert_eq!(before_rest.op_pointer(), "/setups/0/operations/4");
    // The cuts are the earlier strategies' own: the same chains as the material before the
    // modulated pocket holds for the face, and the pocket cut with its tool.
    let pocket = &before_rest.cuts()[1];
    assert_eq!(pocket.tool.effective_diameter(), 6.0);
    assert!(!pocket.toolpath.chains.is_empty());
    assert_eq!(
        &seen[1].1.as_ref().unwrap().cuts()[0],
        &before_rest.cuts()[0]
    );

    // Facing took the top 0.5 mm off the whole stock; the pocket is cut to −4.
    let stock = g.context.stock;
    let full = (stock.max.x - stock.min.x) * (stock.max.y - stock.min.y);
    let area = |z: f64| -> f64 {
        before_rest
            .regions_at(UnitVec3::Z, z, 0.01)
            .unwrap()
            .iter()
            .map(|r| r.area())
            .sum()
    };
    assert!(area(-0.25) < 1e-6, "{}", area(-0.25));
    let at_two = area(-2.0);
    assert!(
        at_two > 0.5 * full && at_two < full - 100.0,
        "{at_two} of {full}"
    );
    // The pocket is cut to −4, the outline around the plate to −8.
    assert!(area(-4.01) > area(-3.99) + 100.0);
    assert!((area(-8.01) - full).abs() < 1e-6);
    let hf = before_rest.heightfield(UnitVec3::Z, 1.0, 0.01).unwrap();
    let centre = Vec2::new(
        (stock.min.x + stock.max.x) / 2.0,
        (stock.min.y + stock.max.y) / 2.0,
    );
    let top = hf.height_at(centre).unwrap();
    assert!(top <= -0.5 + 1e-9, "{top}");
}
