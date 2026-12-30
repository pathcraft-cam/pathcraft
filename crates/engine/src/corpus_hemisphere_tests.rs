//! `17-hemisphere-r25` links with keep-down moves (M2g.1, D77): the M2g exit criterion, counted
//! on the finishing file of its golden program (the ball's, after the end mill's rough), which `corpus_tests::goldens_match` keeps equal to what `job.run`
//! writes. Raster finishing (slopes up to 45°) crosses the steep ring between the cap and the
//! block top, and waterline (45° and steeper) steps from level to level; neither retracts there.

use serde_json::Value;

const JOB: &str = "corpus/17-hemisphere-r25/job.json";
const GOLDEN: &str = "tests/golden/17-hemisphere-r25/expected.T2.nc";

/// The retracts of a program (rapids straight up along Z after the first feed move), each with
/// the distance in the plane to where the tool feeds again (`None` after the last one).
fn retracts(program: &str) -> Vec<Option<f64>> {
    let (mut x, mut y, mut z) = (0.0_f64, 0.0_f64, f64::INFINITY);
    let mut fed = false;
    let mut open: Option<(f64, f64)> = None;
    let mut out = Vec::new();
    for line in program.lines() {
        let word = |c: char| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()))
        };
        let (nx, ny, nz) = (word('X'), word('Y'), word('Z'));
        let rapid = line.starts_with("G0 ");
        let feed = line.starts_with("G1 ") || line.starts_with("G2 ") || line.starts_with("G3 ");
        if rapid
            && fed
            && nx.is_none()
            && ny.is_none()
            && nz.is_some_and(|v| v > z)
            && open.is_none()
        {
            open = Some((x, y));
        }
        if feed {
            fed = true;
            if let Some((ax, ay)) = open.take() {
                out.push(Some(((x - ax) * (x - ax) + (y - ay) * (y - ay)).sqrt()));
            }
        }
        x = nx.unwrap_or(x);
        y = ny.unwrap_or(y);
        z = nz.unwrap_or(z);
    }
    if open.is_some() {
        out.push(None);
    }
    out
}

#[test]
fn hemisphere_raster_and_waterline_stay_down_within_the_keep_down_budget() {
    let root = crate::corpus_tests::root();
    let job: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(JOB)).unwrap()).unwrap();
    let ops = job["setups"][0]["operations"].as_array().unwrap();
    let ids: Vec<&str> = ops.iter().map(|o| o["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["rough", "foot", "shallow", "steep"]);
    // The 8 mm end mill's rough (adaptive passes, which enter on their own) and its finish of
    // the dome's foot have their own file, T1; the two finishing operations are the ball's
    // file, T2.
    for op in &ops[2..] {
        assert_eq!(op["tool"], "ball6", "{}", op["id"]);
        assert_eq!(op["linking"]["retract"], "keep_down", "{}", op["id"]);
    }
    assert_eq!(job["tools"][1]["tool"]["number"], 2);
    let program = std::fs::read_to_string(root.join(GOLDEN)).unwrap();
    // The 6 mm ball's budget: 18 mm.
    let budget = pathcraft_linking::keep_down_budget(3.0);
    assert_eq!(budget, 18.0);
    let found = retracts(&program);
    // Before keep-down: 84 retracts of the raster inside the part, 27 of the waterline between
    // its levels, 113 in all. Now one between the operations (the waterline starts on the other
    // side of the part), three in the steep waterline's bottom level, and one at the end. The
    // bottom level lies on the block top's own height, 0.0005 mm under the block top's flat
    // level, and does other work: at the flat level the block top is free and the loop goes
    // round the dome; on the block top's height the top blocks the cutter, and the loop goes
    // round the block's outline, rolling off its edge (as the waterline's
    // `a_pocket_with_an_island_gives_nested_loops_running_the_climb_way` shows on a floor).
    // By contact (D160, D166) the slope range keeps four pieces of that loop, each about 13 mm
    // long and 29 mm from the next.
    assert_eq!(found.len(), 5, "{found:?}");
    for d in found.iter().flatten() {
        assert!(*d > budget, "a retract before a cut {d} mm away");
    }
    assert_eq!(found.last(), Some(&None));
}

#[test]
fn the_retract_count_reads_rapids_up_after_the_first_cut() {
    let program = "G0 Z5\nG0 X1 Y0\nG0 Z1\nG1 Z-1 F100\nG1 X5\nG1 Z0\nG0 Z5\nG0 X9\nG0 Z1\n\
                   G1 Z-1\nG1 X12\nG0 Z5\n";
    assert_eq!(retracts(program), vec![Some(4.0), None]);
}
