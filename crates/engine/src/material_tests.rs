//! The pipeline gives each strategy the setup's in-process material: the stock after the
//! enabled operations before it, in order (M4.2, architecture §3).

use crate::corpus_tests::ctx;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::pipeline::tests_hook;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use serde_json::Value;
use serde_json::json;

/// `corpus/15-plate-two-tools` (face, holes, pocket, outline), its part's path made relative to
/// the repository root, with operation `holes` disabled.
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
    let source = &mut job["parts"][0]["source"]["path"];
    *source = json!(format!("corpus/{name}/{}", source.as_str().unwrap()));
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    assert_eq!(ops[1]["id"], "holes");
    ops[1]["enabled"] = json!(false);
    job
}

#[test]
fn each_strategy_gets_the_material_after_the_enabled_operations_before_it() {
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
    assert_eq!(ids, ["face", "pocket", "outline"]);
    let cut_ops = |i: usize| -> Vec<String> {
        let m = seen[i].1.as_ref().unwrap();
        assert_eq!(m.stock(), g.context.stock);
        m.cuts().iter().map(|c| c.op_pointer.clone()).collect()
    };
    assert!(cut_ops(0).is_empty());
    assert_eq!(cut_ops(1), ["/setups/0/operations/0"]);
    assert_eq!(
        cut_ops(2),
        ["/setups/0/operations/0", "/setups/0/operations/2"]
    );
    let before_outline = seen[2].1.as_ref().unwrap();
    assert_eq!(before_outline.op_pointer(), "/setups/0/operations/3");
    // The cuts are the earlier strategies' own: the same chains as the material before the
    // outline holds for the pocket, cut with the pocket's tool.
    let pocket = &before_outline.cuts()[1];
    assert_eq!(pocket.tool.effective_diameter(), 6.0);
    assert!(!pocket.toolpath.chains.is_empty());
    assert_eq!(
        &seen[1].1.as_ref().unwrap().cuts()[0],
        &before_outline.cuts()[0]
    );

    // Facing took the top 0.5 mm off the whole stock; the pocket is cut to −4.
    let stock = g.context.stock;
    let full = (stock.max.x - stock.min.x) * (stock.max.y - stock.min.y);
    let area = |z: f64| -> f64 {
        before_outline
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
    assert!((area(-4.01) - full).abs() < 1e-6);
    let hf = before_outline.heightfield(UnitVec3::Z, 1.0, 0.01).unwrap();
    let centre = Vec2::new(
        (stock.min.x + stock.max.x) / 2.0,
        (stock.min.y + stock.max.y) / 2.0,
    );
    let top = hf.height_at(centre).unwrap();
    assert!(top <= -0.5 + 1e-9, "{top}");
}
