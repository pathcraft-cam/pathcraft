use super::*;
use pathcraft_geom::Vertex;

const OVER: f64 = 2.4;
const RHO: f64 = 2.0;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// The square `(x0, y0)`–`(x1, y1)` as a region.
fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
    let pl = Polyline::new(
        [v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]
            .map(Vertex::line)
            .to_vec(),
        true,
    )
    .unwrap();
    Region::new(pl, Vec::new()).unwrap()
}

/// The disc of radius `r` around `c` as a closed curve (counter-clockwise).
fn circle(c: Vec2, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(c + v(r, 0.0), 1.0),
            Vertex::arc(c - v(r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// The zone of an open level: a frame `pad` mm around the outer curve's box with round islands
/// (centre, radius) cut out of it.
fn zone(outer: &Region, pad: f64, islands: &[(Vec2, f64)]) -> Vec<Region> {
    let bb = outer.bbox();
    let frame = square(
        bb.min.x - pad,
        bb.min.y - pad,
        bb.max.x + pad,
        bb.max.y + pad,
    );
    let holes: Vec<Polyline> = islands
        .iter()
        .map(|&(c, r)| circle(c, r).reversed())
        .collect();
    vec![Region::new(frame.outer().clone(), holes).unwrap()]
}

fn run(outer: &Region, zone_regions: &[Region]) -> Option<Vec<Pieces>> {
    passes(
        outer,
        zone_regions,
        &Zone::new(zone_regions),
        OVER,
        RHO,
        0.05,
        false,
        &Cancel::new(),
    )
    .unwrap()
}

fn routes(levels: &[Pieces]) -> Vec<Vec<Route>> {
    levels
        .iter()
        .map(|l| l.iter().map(|(r, _)| r.clone()).collect())
        .collect()
}

/// Checks what every set of morphed passes must hold: whole closed curves in the zone, the
/// first the outer curve, each level within the stepover of the next, the last within the
/// stepover of the walls, the walls' side on the right of travel.
fn check(levels: &[Pieces], outer: &Region, zone_regions: &[Region], walls: &[Polyline]) {
    assert!(!levels.is_empty());
    let z = Zone::new(zone_regions);
    for level in levels {
        for (route, whole) in level {
            assert!(*whole);
            let segs: Vec<_> = route.segments().collect();
            assert!(z.holds(&segs, 0.05), "a curve leaves the zone");
            // Closed.
            let (a, _) = route.at(0.0).unwrap();
            let (b, _) = route.at(route.len()).unwrap();
            assert!((a - b).length() < 1e-6, "{a:?} {b:?}");
            // Clockwise around the walls: negative signed area.
            let area: f64 = segs.iter().map(|s| s.a.cross(s.b)).sum();
            assert!(area < 0.0, "the walls must be on the right of travel");
        }
    }
    let first = routes(levels).remove(0);
    let outer_route = vec![Route::of(outer.outer(), true)];
    assert!(gap(&first, &outer_route, 0.1).unwrap() < 1e-6);
    let all = routes(levels);
    for pair in all.windows(2) {
        let g = gap(&pair[0], &pair[1], 0.05)
            .unwrap()
            .max(gap(&pair[1], &pair[0], 0.05).unwrap());
        assert!(g <= OVER * (1.0 + 2.0 * GAP_SLACK), "levels {g} mm apart");
    }
    let wall_routes: Vec<Route> = walls.iter().map(|w| Route::of(w, false)).collect();
    let last = all.last().unwrap();
    let g = gap(last, &wall_routes, 0.05)
        .unwrap()
        .max(gap(&wall_routes, last, 0.05).unwrap());
    assert!(g <= OVER * (1.0 + 2.0 * GAP_SLACK), "the walls {g} mm off");
    assert!(
        room(
            last,
            &Buckets::new(boundary(&walls_regions(walls)), 1.0).unwrap(),
            0.05
        ) >= WALL_KEEP * 0.5
    );
}

fn walls_regions(walls: &[Polyline]) -> Vec<Region> {
    walls
        .iter()
        .map(|w| Region::new(w.clone(), Vec::new()).unwrap())
        .collect()
}

#[test]
fn an_open_level_around_one_island_is_one_family_of_closed_curves() {
    // A 60 mm square outer curve around a round island of radius 12 in its middle.
    let outer = square(0.0, 0.0, 60.0, 60.0);
    let c = v(30.0, 30.0);
    let z = zone(&outer, 5.0, &[(c, 12.0)]);
    let levels = run(&outer, &z).expect("the morph applies");
    check(&levels, &outer, &z, &[circle(c, 12.0)]);
    // One curve a level: no pieces, no second family.
    assert!(levels.iter().all(|l| l.len() == 1));
    // About as many levels as the widest part (the corners) needs at the stepover.
    let widest = 30.0 * 2f64.sqrt() - 12.0;
    let n = levels.len() as f64;
    assert!(
        n >= (widest / OVER).floor() && n <= (widest / OVER).ceil() + 2.0,
        "{n} levels"
    );
}

#[test]
fn a_narrow_side_band_bunches_the_curves_there() {
    // The island stands 1 mm off the outer curve's left side: the curves pass through that
    // band, closer than the stepover, and still each lies whole in the zone.
    let outer = square(0.0, 0.0, 60.0, 40.0);
    let c = v(16.0, 20.0);
    let z = zone(&outer, 5.0, &[(c, 15.0)]);
    let levels = run(&outer, &z).expect("the morph applies");
    check(&levels, &outer, &z, &[circle(c, 15.0)]);
    assert!(levels.iter().all(|l| l.len() == 1));
    assert!(levels.len() >= 10, "{} levels", levels.len());
}

#[test]
fn a_band_narrower_than_the_stepover_is_the_outer_curve_alone() {
    // The island leaves a band of 1 mm all round: the outer curve is within the stepover of
    // the walls, so it is the only level.
    let outer = square(0.0, 0.0, 30.0, 30.0);
    // A square island: the outer curve shrunk by 1 mm.
    let island = square(1.0, 1.0, 29.0, 29.0);
    let bb = outer.bbox();
    let frame = square(
        bb.min.x - 5.0,
        bb.min.y - 5.0,
        bb.max.x + 5.0,
        bb.max.y + 5.0,
    );
    let z = vec![Region::new(frame.outer().clone(), vec![island.outer().reversed()]).unwrap()];
    let levels = run(&outer, &z).expect("the morph applies");
    assert_eq!(levels.len(), 1);
    check(&levels, &outer, &z, &[island.outer().clone()]);
}

#[test]
fn no_island_and_an_island_across_the_outer_curve_leave_the_other_plans() {
    let outer = square(0.0, 0.0, 60.0, 60.0);
    // Nothing of the part inside the outer curve.
    let z = zone(&outer, 5.0, &[]);
    assert!(run(&outer, &z).is_none());
    // An island that crosses the outer curve.
    let z = zone(&outer, 5.0, &[(v(0.0, 30.0), 10.0)]);
    assert!(run(&outer, &z).is_none());
}

#[test]
fn two_islands_are_morphed_around_together() {
    let outer = square(0.0, 0.0, 80.0, 50.0);
    let (a, b) = (v(25.0, 25.0), v(55.0, 25.0));
    let z = zone(&outer, 5.0, &[(a, 8.0), (b, 8.0)]);
    // The curves go round both islands, then split into one round each.
    let levels = run(&outer, &z).expect("the morph applies");
    check(&levels, &outer, &z, &[circle(a, 8.0), circle(b, 8.0)]);
    assert_eq!(levels.first().map(Vec::len), Some(1));
    assert_eq!(levels.last().map(Vec::len), Some(2));
}

#[test]
fn a_traced_circle_and_square_are_fitted_with_few_moves() {
    // 400 points of a circle of radius 10: a few arcs, every point within the tolerance.
    let pts: Vec<Vec2> = (0..400)
        .map(|k| {
            let a = 2.0 * m::PI * k as f64 / 400.0;
            v(10.0 * m::cos(a), 10.0 * m::sin(a))
        })
        .collect();
    let fit = fit_closed(&pts, 1e-3);
    assert!(fit.len() <= 4, "{} moves", fit.len());
    let pl = Polyline::new(fit, true).unwrap();
    let route = Route::of(&pl, false);
    for p in &pts {
        assert!(route.nearest(*p).unwrap().0 <= 1e-3 + 1e-9);
    }
    // A square traced 0.5 mm apart: its four sides as lines.
    let sq: Vec<Vec2> = (0..20)
        .map(|i| v(0.5 * i as f64, 0.0))
        .chain((0..20).map(|i| v(10.0, 0.5 * i as f64)))
        .chain((0..20).map(|i| v(10.0 - 0.5 * i as f64, 10.0)))
        .chain((0..20).map(|i| v(0.0, 10.0 - 0.5 * i as f64)))
        .collect();
    let fit = fit_closed(&sq, 1e-6);
    assert_eq!(fit.len(), 4, "{fit:?}");
    assert!(fit.iter().all(|x| x.bulge == 0.0));
}

#[test]
fn slivers_are_merged_into_their_neighbours() {
    // A square whose corner at (10, 0) carries an arc 0.6 um long.
    let pl = Polyline::new(
        vec![
            Vertex::line(v(0.0, 0.0)),
            Vertex::arc(v(10.0, 0.0), 0.01),
            Vertex::line(v(10.0, 0.0006)),
            Vertex::line(v(10.0, 10.0)),
            Vertex::line(v(0.0, 10.0)),
        ],
        true,
    )
    .unwrap();
    let out = without_slivers(&pl).unwrap();
    assert_eq!(out.vertices().len(), 4);
    assert!(out.segments().all(|s| (s.b - s.a).length() >= MIN_MOVE));
    // The square itself is kept as it was.
    let sq = square(0.0, 0.0, 10.0, 10.0);
    assert_eq!(without_slivers(sq.outer()).unwrap().vertices().len(), 4);
}

/// M2l.4: the index of the outer curve's moves finds, at every point on its grid, exactly the
/// distance a scan of every move finds (bit for bit), and answers nothing off its grid, where
/// the field scans instead.
#[test]
fn the_index_finds_the_scans_nearest_distance_bit_for_bit() {
    let disc = Region::new(circle(v(0.0, 0.0), 23.0), Vec::new()).unwrap();
    for outer in [square(-30.0, -20.0, 35.0, 25.0), disc] {
        let pieces = boundary(std::slice::from_ref(&outer));
        let scan = |p: Vec2| {
            pieces
                .iter()
                .map(|e| e.nearest(p).0)
                .fold(f64::INFINITY, f64::min)
        };
        for cell in [OVER * CELL_SHARE, 4.0 * OVER, 17.0] {
            let index = Buckets::new(pieces.clone(), cell).unwrap();
            let bb = outer.bbox();
            let (mut inside, mut off) = (0, 0);
            for j in -10..=70 {
                for i in -10..=80 {
                    let p = v(
                        bb.min.x - 5.0 + 0.97 * f64::from(i),
                        bb.min.y - 5.0 + 0.83 * f64::from(j),
                    );
                    match index.nearest_inside(p) {
                        Some(d) => {
                            assert_eq!(d.to_bits(), scan(p).to_bits(), "{p:?} at cell {cell}");
                            inside += 1;
                        }
                        None => {
                            assert!(!bb.contains(p) || p.x == bb.max.x || p.y == bb.max.y);
                            off += 1;
                        }
                    }
                }
            }
            assert!(inside > 1000 && off > 100, "{inside} {off}");
        }
    }
}

/// Rule 3: a level whose grid would pass MAX_NODES has no morphed passes, decided before any
/// index is built; and an index of moves with more cells than MAX_NODES is refused before its
/// cells are made.
#[test]
fn a_huge_grid_is_refused_before_anything_is_allocated() {
    // A 2 km stock with one island at a 0.01 mm stepover: about 10¹² grid nodes.
    let outer = square(0.0, 0.0, 2.0e6, 2.0e6);
    let zone = zone(&outer, 10.0, &[(v(1.0e6, 1.0e6), 50.0)]);
    let r = passes(
        &outer,
        &zone,
        &Zone::new(&zone),
        0.01,
        0.0,
        0.05,
        false,
        &Cancel::new(),
    );
    assert!(matches!(r, Ok(None)), "{:?}", r.map(|x| x.is_some()));

    let pieces = boundary(std::slice::from_ref(&square(0.0, 0.0, 1.0e5, 1.0e5)));
    assert!(matches!(
        Buckets::new(pieces.clone(), 10.0),
        Err(Fail::TooLarge(_))
    ));
    // The same moves with cells the cap allows are indexed.
    assert!(Buckets::new(pieces, 100.0).is_ok());
}
