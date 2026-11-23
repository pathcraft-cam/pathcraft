//! Two rectangles packed by sparrow from a fixed seed under a deterministic budget: the
//! dependencies build, link and run, and the same seed gives the same placements bit for bit.

use jagua_rs::Instant;
use jagua_rs::entities::Layout;
use jagua_rs::io::ext_repr::{ExtItem as BaseItem, ExtOrientation, ExtRotation, ExtShape};
use jagua_rs::io::import::Importer;
use jagua_rs::probs::spp::io::ext_repr::{ExtItem, ExtSPInstance};
use rand::SeedableRng;
use rand::rngs::Xoshiro256PlusPlus;
use sparrow::config::{DEFAULT_SPARROW_CONFIG, ShrinkDecayStrategy};
use sparrow::optimizer::optimize;
use sparrow::util::listener::DummySolListener;
use sparrow::util::terminator::Terminator;
use std::cell::Cell;
use std::time::Duration;

/// Ends each phase after a fixed number of termination checks instead of a timeout: the checks
/// come in the same order on every run, so the budget is spent the same way every time.
struct CheckBudget {
    per_phase: u64,
    left: Cell<u64>,
}

impl Terminator for CheckBudget {
    fn kill(&self) -> bool {
        let left = self.left.get();
        self.left.set(left.saturating_sub(1));
        left == 0
    }

    /// sparrow passes each phase's time limit here; the budget replaces it.
    fn new_timeout(&mut self, _timeout: Duration) {
        self.left.set(self.per_phase);
    }

    fn timeout_at(&self) -> Option<Instant> {
        None
    }
}

fn rectangle(id: u64, width: f32, height: f32) -> ExtItem {
    ExtItem {
        base: BaseItem {
            id,
            orientation: ExtOrientation {
                rotation: ExtRotation::Discrete {
                    angles: vec![0.0, 90.0],
                },
                reflection_axes: Vec::new(),
            },
            shape: ExtShape::Rectangle {
                x_min: 0.0,
                y_min: 0.0,
                width,
                height,
            },
            min_quality: None,
        },
        demand: 1,
    }
}

/// Packs a 30 × 10 and a 20 × 10 rectangle into a strip 21 high; returns the strip width and
/// each placement as (item id, rotation, x, y) in raw bits.
fn pack(seed: u64) -> (u32, Vec<(u64, u32, u32, u32)>) {
    let mut config = DEFAULT_SPARROW_CONFIG;
    // The time-based decay reads the clock; the failure-based one depends only on the search.
    config.cmpr_cfg.shrink_decay = ShrinkDecayStrategy::FailureBased(0.9);
    let instance = ExtSPInstance {
        name: "two rectangles".to_owned(),
        min_item_separation: 0.0,
        items: vec![rectangle(1, 30.0, 10.0), rectangle(2, 20.0, 10.0)],
        strip_height: 21.0,
    };
    let importer = Importer::new(
        config.cde_config,
        config.poly_simpl_tolerance,
        config.narrow_concavity_cutoff_ratio,
    );
    let instance = jagua_rs::probs::spp::io::import_instance(&importer, &instance).unwrap();
    let mut budget = CheckBudget {
        per_phase: 200,
        left: Cell::new(0),
    };
    let solution = optimize(
        instance,
        Xoshiro256PlusPlus::seed_from_u64(seed),
        &mut DummySolListener,
        &mut budget,
        &config.expl_cfg,
        &config.cmpr_cfg,
        None,
    )
    .unwrap();

    let snapshot = solution.layout_snapshot();
    assert!(Layout::from_snapshot(snapshot).is_collision_free());
    let mut placements: Vec<_> = snapshot
        .placed_items()
        .values()
        .map(|p| {
            let t = p.d_transf();
            let (x, y) = t.translation();
            (
                p.item().external_id(),
                t.rotation().to_bits(),
                x.to_bits(),
                y.to_bits(),
            )
        })
        .collect();
    placements.sort_unstable();
    (solution.strip_width().to_bits(), placements)
}

#[test]
fn two_rectangles_pack_the_same_from_the_same_seed() {
    let first = pack(7);
    assert_eq!(first, pack(7));
    let ids: Vec<u64> = first.1.iter().map(|p| p.0).collect();
    assert_eq!(ids, [1, 2]);
    // Stacked, the two need a strip as wide as the longer one (30); side by side, 50.
    let width = f32::from_bits(first.0);
    assert!((30.0..=30.1).contains(&width), "strip width {width}");
}
