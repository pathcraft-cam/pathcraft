//! The corpus hemisphere's rough (`corpus/17-hemisphere-r25`, operation `rough`: adaptive
//! passes on Z-levels, an 8 mm flat end mill at stepover 0.3) clears its lower levels with the
//! morphed passes (`pathcraft_strategy::adaptive`'s `morph`): one family of closed curves from
//! the stock's edge to the dome, in one chain a level. Before them each level was the passes
//! around the stock's outline, cut apart by the dome, and the region's own rings, which took the
//! band along the wall as a slot with trochoid loops (the owner's finding of 2026-12-07). The
//! gate between a level's plans (`adaptive::cost`, the feed as the machine runs it,
//! `Context::feed_cap`) keeps the morphed passes unless they cost more than 30 % more than the
//! cheapest other plan (D152): every level of this rough keeps them, the three top levels
//! included (they took the passes from the stock's edge before, which cost a little less).

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// What a level of the rough holds: its height, the chains that cut there (entries from
/// above), and the length of its arcs tighter than the tool (the loops of a slot).
#[derive(Debug)]
struct Level {
    z: f64,
    chains: usize,
    loops_mm: f64,
}

/// The corpus job's rough alone, generated: its levels in order.
fn rough_levels() -> Vec<Level> {
    let dir = root().join("corpus/17-hemisphere-r25");
    let host = MemHost::default();
    host.0.borrow_mut().insert(
        "h/part.stl".to_owned(),
        std::fs::read(dir.join("part.stl")).unwrap(),
    );
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    let rough = job["setups"][0]["operations"][0].clone();
    assert_eq!(rough["id"], "rough");
    assert_eq!(rough["kind"]["zlevel"]["adaptive"]["stepover"], 0.3);
    job["setups"][0]["operations"] = Value::Array(vec![rough]);
    host.0.borrow_mut().insert(
        "h/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    let m = Machine::from_json(MACHINE).unwrap();
    let ctx = Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]));
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("h/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let generated = pipeline::generate(&ctx, &loaded, None).unwrap();
    let mut levels: Vec<Level> = Vec::new();
    let mut at: Option<pathcraft_geom::Vec3> = None;
    let mut descending = false;
    for block in &generated.program.blocks {
        assert_eq!(block.source.op_id, "rough");
        for item in &block.items {
            let pathcraft_ir::Item::Move(mv) = item else {
                continue;
            };
            let to = mv.to.p;
            let from = at.replace(to);
            let Some(from) = from else { continue };
            match mv.kind {
                pathcraft_ir::MoveKind::Rapid => {
                    descending = descending || to.z < from.z;
                }
                pathcraft_ir::MoveKind::Feed { .. } if (to.z - from.z).abs() < 1e-9 => {
                    if levels.last().is_none_or(|l| (l.z - to.z).abs() > 1e-6) {
                        levels.push(Level {
                            z: to.z,
                            chains: 0,
                            loops_mm: 0.0,
                        });
                        descending = true;
                    }
                    let level = levels.last_mut().unwrap();
                    if descending {
                        level.chains += 1;
                        descending = false;
                    }
                    if let pathcraft_ir::Shape::Arc { center, .. } = mv.shape {
                        let r = (from - center).length();
                        if r < 0.975 * 4.0 {
                            let a = from - center;
                            let b = to - center;
                            let turn = pathcraft_geom::m::atan2(
                                a.x * b.y - a.y * b.x,
                                a.x * b.x + a.y * b.y,
                            )
                            .abs();
                            levels.last_mut().unwrap().loops_mm += r * turn;
                        }
                    }
                }
                pathcraft_ir::MoveKind::Feed { .. } => {
                    descending = descending || to.z < from.z;
                }
                pathcraft_ir::MoveKind::Beam { .. } => panic!("a laser move in a milling rough"),
            }
        }
    }
    levels
}

#[test]
fn the_hemisphere_rough_clears_every_level_in_one_chain_without_loops() {
    let levels = rough_levels();
    let zs: Vec<f64> = levels.iter().map(|l| l.z).collect();
    assert_eq!(levels.len(), 13, "{zs:?}");
    // Every level: the morphed passes, one chain and no slot's loops. Before them the levels
    // from z = −8 down held 5 to 210 mm of loops each (48 to 210 from z = −10 down), and before
    // D152 the three levels above were the passes from the stock's edge.
    for l in &levels {
        assert_eq!(l.chains, 1, "{l:?}");
        assert!(l.loops_mm < 10.0, "{l:?}");
    }
}
