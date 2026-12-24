//! The tri-dexel stock against the heightmap on every M0–M3 corpus program (corpus jobs 01–20,
//! oracle.md §3, M5.47): the same observations on every feed move and rapid, the same final
//! heights, the three ray directions agreeing at every lattice point inside the stock box to
//! rounding, and each direction's removed volume within its sampling of the heightmap's.

mod common;
mod corpus;
use corpus::*;
use pathcraft_geom::Cancel;
use pathcraft_oracle::stock_agreement;

/// Corpus jobs 01–20 are the M0–M3 parts (the later ones start with M4's rest machining).
fn m0_to_m3(name: &str) -> bool {
    name.get(..2)
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=20).contains(&n))
}

/// The M0–M3 corpus, on table setups: the heightmap models a table setup's stock only, so rotary
/// setups are outside this test (the corpus helper leaves them out, `corpus/mod.rs`: the parts
/// of `corpus::ROTARY_PARTS`, 49-hex-bar and 51-stepped-bar, which `check_rotary_parts` holds to
/// the corpus). Laser jobs remove no stock either model holds.
#[test]
// A measurement printed for people, never an output path (architecture §10).
#[allow(clippy::disallowed_methods)]
fn tri_dexel_agrees_with_the_heightmap_on_the_m0_to_m3_corpus() {
    check_rotary_parts();
    let mut jobs = 0;
    for CorpusJob {
        name,
        files,
        input: mut inp,
        laser,
    } in corpus_jobs()
    {
        if laser || !m0_to_m3(&name) {
            continue;
        }
        // 0.1 mm cells keep the test to minutes in a debug build; the agreement is a property
        // of the two models, not of the cell (the hand-written cases use 0.05 mm and finer).
        inp.resolution.cell = 0.1;
        let t = std::time::Instant::now();
        let (_, agree) = stock_agreement(&files, &inp, &Cancel::never()).unwrap();
        let a = agree.unwrap_or_else(|| panic!("{name}: no stock model"));
        println!(
            "{name}: {:?}, cell {}, {} rays, {} feeds, {} rapids, {} lattice points ({} disagree, worst {:.2e} mm), volume {:.1} / x {:.1} / y {:.1} mm³",
            t.elapsed(),
            a.cell,
            a.rays,
            a.feeds,
            a.rapids,
            a.lattice_points,
            a.lattice_disagree,
            a.lattice_worst_mm,
            a.heightmap_mm3,
            a.x_mm3,
            a.y_mm3
        );
        assert_eq!(a.error, None, "{name}");
        assert_eq!(a.feed_mismatches, 0, "{name}: {:?}", a.first_mismatch);
        assert_eq!(a.rapid_mismatches, 0, "{name}: {:?}", a.first_mismatch);
        assert_eq!(a.top_mismatches, 0, "{name}");
        assert!(a.feeds > 0, "{name}: no feed move");
        assert!(a.lattice_worst_mm <= 1e-4, "{name}: {}", a.lattice_worst_mm);
        for side in [a.x_mm3, a.y_mm3] {
            assert!(
                (side - a.heightmap_mm3).abs() <= 0.02 * a.heightmap_mm3.max(1.0),
                "{name}: {side} against {}",
                a.heightmap_mm3
            );
        }
        jobs += 1;
    }
    assert_eq!(jobs, 20, "M0–M3 cutter jobs");
}
