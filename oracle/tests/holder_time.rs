//! Issue #276: the holder check on a table setup (oracle.md §2 step 3, "Shank and holder") ends
//! within a time budget when a wide holder reaches into the stock, and still reports the
//! contact at its depth. Before the fix, in a release build, the 40 mm case took about 166 s
//! against the stock alone; with the part reached too (corpus 07 with a 40 mm holder, the
//! reproducer of #276) about 490 s.

mod common;
use common::*;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_tool::HolderSection;
use std::time::Instant;

/// Generous for a slow machine, and far under the times before the fix.
const BUDGET_S: f64 = 20.0;

/// A 6 mm flat cutter whose holder (Ø`d`, from 2 mm above the tip) reaches 1 mm into the
/// 60 × 60 mm plate while it faces a 30 × 30 mm square 3 mm deep: every feed move at depth is
/// in contact, 1 mm deep. The part is the plate below the square's floor (`part_top` −3: the
/// stock check, `Heightmap::probe_pieces`) or the whole plate (`part_top` 0: the exact check of
/// the part, `ExactPart::piece_contact`, too; the cutter then gouges it as well).
#[test]
// A time budget is the test's subject: the wall clock is read here only, never in the oracle.
#[allow(clippy::disallowed_methods)]
fn a_wide_holder_in_the_stock_is_reported_within_a_time_budget() {
    for (d, part_top) in [(12.0, -3.0), (40.0, -3.0), (12.0, 0.0), (40.0, 0.0)] {
        let mut t = flat_tool(1, 6.0);
        t.flute_length = 2.0;
        t.stickout = 2.0;
        t.gauge_length = 50.0;
        t.holder = vec![HolderSection {
            z0: 2.0,
            z1: 20.0,
            d0: d,
            d1: d,
        }];
        let mut inp = input(
            box_mesh(v(0.0, 0.0, -20.0), v(60.0, 60.0, part_top)),
            v(0.0, 0.0, -20.0),
            v(60.0, 60.0, 0.0),
        );
        inp.tools.insert(1, t);
        let body = facing(15.0, 45.0, 15.0, 45.0, -3.0, 4.0);
        let start = Instant::now();
        let r = verify(&text(&program(&body)), &inp);
        let secs = start.elapsed().as_secs_f64();
        assert!(
            secs < BUDGET_S,
            "holder Ø{d}, part top {part_top}: {secs} s"
        );
        assert!(!r.pass);
        let hits: Vec<_> = r.with_code(code::HOLDER_CONTACT).collect();
        assert!(!hits.is_empty(), "Ø{d}: {:?}", blocks(&r));
        // The stock 1 mm inside the holder; the exact check reads the part to its own accuracy.
        let deepest = hits.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
        assert!((deepest - 1.0).abs() < 1e-6, "Ø{d}: {deepest}");
        if part_top == 0.0 {
            assert!(
                hits.iter().any(|f| f.message.contains("into the part")),
                "Ø{d}: {:?}",
                blocks(&r)
            );
        }
    }
}
