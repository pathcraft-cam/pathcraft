//! The joins of a level's passes (`join`).

use super::join::*;
use super::*;
use pathcraft_geom::Vertex;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
    let pl = Polyline::new(
        [v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]
            .into_iter()
            .map(Vertex::line)
            .collect(),
        true,
    )
    .unwrap();
    Region::new(pl, Vec::new()).unwrap()
}

/// The zone's edges and boundaries, as `clear` traces them.
fn traced(zone: &[Region]) -> (Edges, Vec<Traced>) {
    let mut budget = MAX_POINTS;
    let rings: Vec<Traced> = zone
        .iter()
        .flat_map(|z| std::iter::once(z.outer().clone()).chain(z.holes().iter().cloned()))
        .map(|b| ring(&b, false, &mut budget).unwrap())
        .collect();
    let edges = Edges(rings.iter().flat_map(|r| r.edges()).collect());
    (edges, rings)
}

fn joined(zone: &[Region], paths: Vec<Track>, over: f64) -> Vec<(Track, usize)> {
    let (edges, rings) = traced(zone);
    let z = Zone {
        regions: zone,
        edges: &edges,
        rings: rings.iter().map(|r| r.lin.as_slice()).collect(),
    };
    join(paths, &z, over, true, &Default::default()).unwrap()
}

/// A line is joined to the next where the way there lies within the stepover of what is cut,
/// never where any of it lies further: the next line's start a stepover beside the end of the
/// one before is joined, one a little further is not.
#[test]
fn a_join_stays_within_the_stepover_of_the_cut() {
    let zone = vec![square(0.0, 0.0, 40.0, 40.0)];
    let over = 2.5;
    let a = Track::lines(vec![v(5.0, 10.0), v(30.0, 10.0)]);
    for (gap, one) in [(2.5, true), (2.4, true), (2.6, false), (5.0, false)] {
        let b = Track::lines(vec![v(30.0, 10.0 + gap), v(5.0, 10.0 + gap)]);
        let out = joined(&zone, vec![a.clone(), b], over);
        assert_eq!(out.len() == 1, one, "gap {gap}: {} chains", out.len());
        if one {
            let (t, first) = &out[0];
            assert_eq!(*first, 0);
            assert_eq!(t.pts.len(), 4, "{:?}", t.pts);
        }
    }
}

/// A straight open pass may run backwards to start where the chain ends; a long way through
/// what is not cut yet is never taken, however short.
#[test]
fn a_zigzag_piece_runs_backwards_and_uncut_area_is_never_crossed() {
    let zone = vec![square(0.0, 0.0, 40.0, 40.0)];
    let a = Track::lines(vec![v(5.0, 10.0), v(30.0, 10.0)]);
    // Its start lies far away, its end a stepover from where a ends.
    let b = Track::lines(vec![v(5.0, 12.0), v(30.0, 12.0)]);
    let out = joined(&zone, vec![a.clone(), b], 2.5);
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].0.pts,
        vec![v(5.0, 10.0), v(30.0, 10.0), v(30.0, 12.0), v(5.0, 12.0)]
    );
    // A pass 20 mm further up: the straight way there crosses uncut stock.
    let c = Track::lines(vec![v(30.0, 32.0), v(5.0, 32.0)]);
    let out = joined(&zone, vec![a, c], 2.5);
    assert_eq!(out.len(), 2);
}

/// A finishing ring starts where the chain ends on it, at a point inside one of its moves.
#[test]
fn a_finishing_ring_starts_where_the_chain_ends() {
    let zone = vec![square(0.0, 0.0, 20.0, 20.0)];
    let ring = Track::lines(vec![
        v(0.0, 0.0),
        v(20.0, 0.0),
        v(20.0, 20.0),
        v(0.0, 20.0),
        v(0.0, 0.0),
    ]);
    // Lines across the zone, 2 apart, ending on its left edge at y = 18.
    let mut pts = Vec::new();
    for k in 0..10 {
        let y = 0.0 + 2.0 * k as f64;
        if k % 2 == 0 {
            pts.extend([v(0.0, y), v(20.0, y)]);
        } else {
            pts.extend([v(20.0, y), v(0.0, y)]);
        }
    }
    let zz = Track::lines(pts);
    let end = zz.last().unwrap();
    let out = joined(&zone, vec![zz, ring], 2.5);
    assert_eq!(out.len(), 1);
    let t = &out[0].0;
    // The ring follows from the zigzag's end, round to it again.
    assert_eq!(t.last(), Some(end));
    let n = t.pts.len();
    assert_eq!(t.pts[n - 6], end);
}

/// A closed pass no chain's end reaches goes into the chain that passes beside it: out from the
/// chain's nearest point and back to it.
#[test]
fn a_ring_beside_a_chain_goes_in_as_a_detour() {
    let zone = vec![square(0.0, 0.0, 40.0, 40.0)];
    let a = Track::lines(vec![v(2.0, 10.0), v(38.0, 10.0), v(38.0, 30.0)]);
    let ring = Track::lines(vec![
        v(19.0, 11.0),
        v(21.0, 11.0),
        v(21.0, 12.0),
        v(19.0, 12.0),
        v(19.0, 11.0),
    ]);
    let out = joined(&zone, vec![a, ring], 2.5);
    assert_eq!(out.len(), 1, "{out:?}");
    let t = &out[0].0;
    assert_eq!(t.first(), Some(v(2.0, 10.0)));
    assert_eq!(t.last(), Some(v(38.0, 30.0)));
    // Out from the line to the ring, round it, and back.
    let k = t.pts.iter().position(|p| p.y > 10.5).unwrap();
    let from = t.pts[k - 1];
    assert!((from.y - 10.0).abs() < 1e-9);
    assert_eq!(t.pts[k + 5], from, "{:?}", t.pts);
}

/// A join never leaves the zone: two passes on either side of an island are not joined across
/// it, however much was cut around it.
#[test]
fn a_join_never_crosses_an_island() {
    let outer = square(0.0, 0.0, 40.0, 40.0);
    let hole = square(18.0, 0.0, 22.0, 30.0);
    let zone = pathcraft_geom::difference(&[outer], &[hole], OffsetLimits::default()).unwrap();
    assert_eq!(zone.len(), 1);
    let a = Track::lines(vec![v(16.0, 5.0), v(16.0, 25.0)]);
    let b = Track::lines(vec![v(24.0, 5.0), v(24.0, 25.0)]);
    let out = joined(&zone, vec![a, b], 10.0);
    assert_eq!(out.len(), 2, "{out:?}");
}

fn polygon(cx: f64, cy: f64, r: f64, n: usize) -> Vec<Vec2> {
    (0..n)
        .map(|k| {
            let a = 2.0 * pathcraft_geom::m::PI * k as f64 / n as f64;
            v(
                cx + r * pathcraft_geom::m::cos(a),
                cy + r * pathcraft_geom::m::sin(a),
            )
        })
        .collect()
}

/// A way made of moves shorter than the stepover never covers itself: along a 360-sided wall
/// from one pass to the other, every move lies beside uncut stock, so the passes stay two
/// chains (each move was checked against the moves before it in the same way, so 63 mm of the
/// wall were cut as a slot at the pass feed).
#[test]
fn a_way_of_short_moves_never_covers_itself() {
    for n in [8, 360] {
        let outer = Polyline::new(
            polygon(0.0, 0.0, 20.0, n)
                .into_iter()
                .map(Vertex::line)
                .collect(),
            true,
        )
        .unwrap();
        let outer = Region::new(outer, Vec::new()).unwrap();
        let hole = square(-8.0, -8.0, 8.0, 8.0);
        let zone = pathcraft_geom::difference(&[outer], &[hole], OffsetLimits::default()).unwrap();
        let a = Track::lines(vec![v(18.0, 0.0), v(20.0, 0.0)]);
        let b = Track::lines(vec![v(-20.0, 0.0), v(-18.0, 0.0)]);
        let out = joined(&zone, vec![a, b], 2.5);
        assert_eq!(out.len(), 2, "{n} sides: {out:?}");
    }
}

/// A ring of short chords beside uncut stock does not go into a chain as a detour: only its
/// near side lies within the stepover of the chain, and its chords never cover each other.
#[test]
fn a_ring_of_short_chords_beside_uncut_stock_stays_out() {
    let zone = vec![square(0.0, 0.0, 40.0, 40.0)];
    // A detour leaves from a point of the chain: one every millimetre along y = 10.
    let mut line: Vec<Vec2> = (2..=38).map(|x| v(x as f64, 10.0)).collect();
    line.push(v(38.0, 30.0));
    let a = Track::lines(line);
    let mut pts = polygon(20.0, 15.0, 3.0, 64);
    pts.push(pts[0]);
    let ring = Track::lines(pts);
    let out = joined(&zone, vec![a, ring], 2.5);
    assert_eq!(out.len(), 2, "{out:?}");
}
