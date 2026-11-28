//! Items placed on one sheet with holes: sparrow's placement search on a jagua-rs layout.
//!
//! Source: G. Gardeyn and T. Vanden Berghe, "An open-source heuristic for the 2D irregular strip
//! packing problem", arXiv:2509.13329, §4: the left-bottom-fill construction (its initial
//! solution) with the sample search of Algorithm 6 (uniform samples over the container, refined
//! by coordinate descent) and its left-bottom evaluator, from sparrow's library
//! (`sample::search::search_placement`, `eval::lbf_evaluator::LBFEvaluator`); collision
//! detection by jagua-rs (`Layout`, `Container`), both unmodified.
//!
//! **Why not sparrow's optimiser.** sparrow's exploration and compression phases solve strip
//! packing: a rectangle of fixed height whose length they minimise. Their collision tracker
//! knows two hazards, other items and the strip's exterior, and stops on any other
//! (`unimplemented!` for a hole or a quality zone), and jagua-rs builds the strip as a plain
//! rectangle. A sheet with clamps, keep-outs and flaws is a fixed container with holes, which
//! jagua-rs models (holes as quality-0 zones, the bin-packing problem's containers) and which
//! sparrow's placement search handles, because it asks the collision engine about every
//! hazard. So each attempt places the items one by one where the search finds a free place
//! nearest the sheet's left and bottom edges (the evaluator's cost: ten times x plus y), the
//! largest first (sparrow's order: convex hull area times diameter). The first attempt that
//! places every item is the result; there is no compaction step.
//!
//! **Budget and seed.** The work is a count, never the clock: at most `attempts` attempts, each
//! of a fixed number of samples per item (1000 over the sheet and 3 refinements, sparrow's
//! construction settings). Attempt k draws from a generator seeded with the caller's seed and k;
//! after the first, the order is the size order with each item's key scaled by a random factor
//! from 0.5 to 1.5. The search runs on the calling thread and jagua-rs reads no clock here
//! (no solution is saved), so the same inputs give the same placements bit for bit on one
//! platform, whatever the thread count. jagua-rs turns items with `f32::sin_cos`, so another
//! platform may place them differently (ATTRIBUTION.md, "Nesting"); the placements are stored.
//!
//! **f32.** jagua-rs works in `f32` from the sheet's centre. The caller grows every polygon by
//! [`crate::margin`] beyond the separation; the placements are mapped back to the job's turn
//! (one of the item's given angles, exactly) and move in `f64`, and the caller checks them
//! with [`crate::check`].
//!
//! **Panics.** jagua-rs and sparrow assert and `unwrap` inside; wasm has no panic guard. Every
//! input is checked first: finite coordinates within [`crate::MAX_COORD`], at most
//! [`crate::MAX_VERTICES`] vertices, polygons jagua-rs accepts as simple (else their convex
//! hull, else an error), sizes above [`crate::shape::MIN_SIZE`], counts capped, rotations
//! finite. Nothing here saves a solution, exports or reads the clock.

use crate::MAX_ATTEMPTS;
use crate::MAX_COORD;
use crate::MAX_HOLES;
use crate::MAX_ITEMS;
use crate::MAX_ROTATIONS;
use crate::MAX_VERTICES;
use crate::NestError;
use crate::Placement;
use crate::Rect;
use crate::shape::MIN_SIZE;
use crate::shape::bounds;
use crate::shape::convex_hull;
use jagua_rs::entities::Container;
use jagua_rs::entities::InferiorQualityZone;
use jagua_rs::entities::Item;
use jagua_rs::entities::Layout;
use jagua_rs::geometry::AllowedOrientations;
use jagua_rs::geometry::DTransformation;
use jagua_rs::geometry::OriginalShape;
use jagua_rs::geometry::geo_enums::RotationRange;
use jagua_rs::geometry::normalize_rotation;
use jagua_rs::geometry::primitives::Point;
use jagua_rs::geometry::primitives::SPolygon;
use jagua_rs::geometry::shape_modification::ShapeModifyConfig;
use jagua_rs::geometry::shape_modification::ShapeModifyMode;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use rand::Rng;
use rand::SeedableRng;
use rand::rngs::Xoshiro256PlusPlus;
use sparrow::config::DEFAULT_SPARROW_CONFIG;
use sparrow::consts::LBF_SAMPLE_CONFIG;
use sparrow::eval::lbf_evaluator::LBFEvaluator;
use sparrow::eval::sample_eval::SampleEval;
use sparrow::sample::search::search_placement;
use std::sync::Arc;

/// One item to place: its polygon in the job frame (counter-clockwise or not, simple, holding
/// the part's grown outline) and the turns it may take (degrees).
#[derive(Debug, Clone, PartialEq)]
pub struct PackItem {
    pub points: Vec<Vec2>,
    pub rotations_deg: Vec<f64>,
}

/// The sheet: the rectangle the items' polygons must lie in and the holes they must keep out
/// of, in the job frame (mm). The caller grows both by what the polygons were grown.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub area: Rect,
    pub holes: Vec<Rect>,
}

/// How long to search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub seed: u64,
    /// Attempts, 1 to [`MAX_ATTEMPTS`].
    pub attempts: u32,
}

/// Every item placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Packed {
    /// One per item, in the items' order.
    pub placements: Vec<Placement>,
    /// The attempts made (the last one placed every item).
    pub attempts: u32,
}

/// Why no layout was found.
#[derive(Debug, Clone, PartialEq)]
pub enum PackError {
    /// An input the packer does not take.
    Nest(NestError),
    /// Some items found no place. `larger` lists the items that fit the sheet's rectangle in no
    /// allowed turn (no attempt was made then); otherwise `unplaced` lists the items the best
    /// attempt (the fewest left over, the first of equals) could not place, after `attempts`.
    DoesNotFit {
        larger: Vec<usize>,
        unplaced: Vec<usize>,
        attempts: u32,
    },
}

impl From<NestError> for PackError {
    fn from(e: NestError) -> Self {
        PackError::Nest(e)
    }
}

fn invalid(item: Option<usize>, message: impl Into<String>) -> PackError {
    PackError::Nest(NestError::Invalid {
        item,
        message: message.into(),
    })
}

fn too_large(item: Option<usize>, message: impl Into<String>) -> PackError {
    PackError::Nest(NestError::TooLarge {
        item,
        message: message.into(),
    })
}

/// An item made ready for jagua-rs.
struct Prepared {
    item: Arc<Item>,
    /// The point of the job frame at the item's local origin (its box centre).
    reference: Vec2,
    /// Its turns: jagua-rs's normalised `f32` radians and the caller's degrees, deduplicated by
    /// the radians.
    turns: Vec<(f32, f64)>,
    /// Its largest box over the turns, for the size order.
    key: f64,
}

/// Places `items` on `sheet` (module docs). An item that cannot be placed is
/// [`PackError::DoesNotFit`], never left out.
pub fn pack(
    items: &[PackItem],
    sheet: &Sheet,
    budget: Budget,
    cancel: &Cancel,
) -> Result<Packed, PackError> {
    if items.is_empty() {
        return Err(invalid(None, "nothing to place"));
    }
    if items.len() > MAX_ITEMS {
        return Err(too_large(
            None,
            format!(
                "{} items; at most {MAX_ITEMS} are placed at once",
                items.len()
            ),
        ));
    }
    if !(1..=MAX_ATTEMPTS).contains(&budget.attempts) {
        return Err(invalid(
            None,
            format!(
                "the attempts must be 1 to {MAX_ATTEMPTS}, not {}",
                budget.attempts
            ),
        ));
    }
    let area = sheet.area;
    if !area.is_valid() || far(area.min) || far(area.max) {
        return Err(invalid(
            None,
            format!("the sheet must be a finite rectangle within {MAX_COORD} mm of the origin"),
        ));
    }
    if sheet.holes.len() > MAX_HOLES {
        return Err(too_large(
            None,
            format!("{} holes; at most {MAX_HOLES}", sheet.holes.len()),
        ));
    }
    // The packer's frame: the sheet's centre at the origin.
    let origin = (area.min + area.max) * 0.5;
    let container = container(sheet, origin)?;
    let cfg = DEFAULT_SPARROW_CONFIG.cde_config.item_surrogate_config;

    let mut prepared = Vec::with_capacity(items.len());
    let mut larger = Vec::new();
    for (k, it) in items.iter().enumerate() {
        cancel.check().map_err(|_| NestError::Cancelled)?;
        let p = prepare(k, it, cfg)?;
        let size = area.max - area.min;
        let fits_some_turn = p.turns.iter().any(|&(_, deg)| {
            let (lo, hi) = turned_bounds(&it.points, deg);
            hi.x - lo.x <= size.x && hi.y - lo.y <= size.y
        });
        if !fits_some_turn {
            larger.push(k);
        }
        prepared.push(p);
    }
    if !larger.is_empty() {
        return Err(PackError::DoesNotFit {
            larger,
            unplaced: Vec::new(),
            attempts: 0,
        });
    }

    // sparrow's construction order: the largest first (stable, so equal items keep theirs).
    let mut base: Vec<usize> = (0..prepared.len()).collect();
    base.sort_by(|&a, &b| {
        let ka = prepared.get(a).map_or(0.0, |p| p.key);
        let kb = prepared.get(b).map_or(0.0, |p| p.key);
        kb.total_cmp(&ka)
    });

    let mut best: Option<Vec<usize>> = None;
    for attempt in 0..budget.attempts {
        cancel.check().map_err(|_| NestError::Cancelled)?;
        let mut rng = Xoshiro256PlusPlus::seed_from_u64(mix(budget.seed, attempt));
        let order = if attempt == 0 {
            base.clone()
        } else {
            let mut keyed: Vec<(f64, usize)> = base
                .iter()
                .map(|&i| {
                    let f = 0.5 + unit(rng.next_u64());
                    (prepared.get(i).map_or(0.0, |p| p.key) * f, i)
                })
                .collect();
            keyed.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            keyed.into_iter().map(|(_, i)| i).collect()
        };
        let mut layout = Layout::new(container.clone());
        let mut placed: Vec<Option<DTransformation>> = vec![None; prepared.len()];
        let mut unplaced = Vec::new();
        for &i in &order {
            cancel.check().map_err(|_| NestError::Cancelled)?;
            let Some(p) = prepared.get(i) else { continue };
            let evaluator = LBFEvaluator::new(&layout, &p.item);
            let (sample, _) = search_placement(
                &layout,
                &p.item,
                None,
                evaluator,
                LBF_SAMPLE_CONFIG,
                &mut rng,
            );
            match sample {
                Some((dt, SampleEval::Clear { .. })) => {
                    layout.place_item(&p.item, dt);
                    if let Some(slot) = placed.get_mut(i) {
                        *slot = Some(dt);
                    }
                }
                _ => unplaced.push(i),
            }
        }
        if unplaced.is_empty() {
            let mut placements = Vec::with_capacity(prepared.len());
            for (i, (p, dt)) in prepared.iter().zip(&placed).enumerate() {
                let Some(dt) = dt else {
                    return Err(invalid(Some(i), "an item was left without a placement"));
                };
                placements.push(placement(i, p, dt, origin)?);
            }
            return Ok(Packed {
                placements,
                attempts: attempt + 1,
            });
        }
        unplaced.sort_unstable();
        if best.as_ref().is_none_or(|b| unplaced.len() < b.len()) {
            best = Some(unplaced);
        }
    }
    Err(PackError::DoesNotFit {
        larger: Vec::new(),
        unplaced: best.unwrap_or_default(),
        attempts: budget.attempts,
    })
}

fn far(p: Vec2) -> bool {
    !(p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD)
}

/// The seed of attempt `k`: SplitMix64's finaliser of the seed and the attempt (S. Vigna,
/// <https://prng.di.unimi.it/splitmix64.c>), so neighbouring seeds give unrelated streams.
fn mix(seed: u64, k: u32) -> u64 {
    let mut z = seed ^ u64::from(k).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A number in [0, 1) from 53 random bits.
fn unit(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

/// `points` turned by `deg` about the origin: their box.
fn turned_bounds(points: &[Vec2], deg: f64) -> (Vec2, Vec2) {
    let pl = Placement {
        angle_deg: deg,
        offset: Vec2::new(0.0, 0.0),
    };
    let turned: Vec<Vec2> = points.iter().map(|&p| pl.apply(p)).collect();
    bounds(&turned)
}

fn to_f32(p: Vec2) -> Point {
    Point(p.x as f32, p.y as f32)
}

/// The sheet's rectangle with its holes, in the packer's frame.
fn container(sheet: &Sheet, origin: Vec2) -> Result<Container, PackError> {
    let area = sheet.area;
    let cfg = DEFAULT_SPARROW_CONFIG.cde_config;
    let none = ShapeModifyConfig::default();
    let rect = |r: &Rect| -> Result<SPolygon, PackError> {
        let (a, b) = (to_f32(r.min - origin), to_f32(r.max - origin));
        let rect = jagua_rs::geometry::primitives::Rect::try_new(a.0, a.1, b.0, b.1)
            .map_err(|e| invalid(None, format!("a rectangle of the sheet: {e}")))?;
        SPolygon::try_from(rect)
            .map_err(|e| invalid(None, format!("a rectangle of the sheet: {e}")))
    };
    let outer = OriginalShape {
        shape: rect(&area)?,
        pre_transform: DTransformation::empty(),
        modify_mode: ShapeModifyMode::Deflate,
        modify_config: none,
    };
    let mut holes = Vec::new();
    for (h, r) in sheet.holes.iter().enumerate() {
        if !r.min.is_finite() || !r.max.is_finite() {
            return Err(invalid(
                None,
                format!("hole {h} of the sheet is not finite"),
            ));
        }
        // Only what lies on the sheet matters; a hole beyond it holds no item anyway.
        let Some(on) = r.intersection(&area) else {
            continue;
        };
        if on.max.x - on.min.x < MIN_SIZE || on.max.y - on.min.y < MIN_SIZE {
            // Thinner than the packer resolves: widen it, which only keeps items farther away.
            let c = (on.min + on.max) * 0.5;
            let h2 = MIN_SIZE;
            let w = Rect {
                min: Vec2::new(
                    if on.max.x - on.min.x < MIN_SIZE {
                        c.x - h2
                    } else {
                        on.min.x
                    },
                    if on.max.y - on.min.y < MIN_SIZE {
                        c.y - h2
                    } else {
                        on.min.y
                    },
                ),
                max: Vec2::new(
                    if on.max.x - on.min.x < MIN_SIZE {
                        c.x + h2
                    } else {
                        on.max.x
                    },
                    if on.max.y - on.min.y < MIN_SIZE {
                        c.y + h2
                    } else {
                        on.max.y
                    },
                ),
            };
            holes.push(w);
            continue;
        }
        holes.push(on);
    }
    let mut zones = Vec::new();
    if !holes.is_empty() {
        let shapes = holes
            .iter()
            .map(|r| {
                Ok(OriginalShape {
                    shape: rect(r)?,
                    pre_transform: DTransformation::empty(),
                    modify_mode: ShapeModifyMode::Inflate,
                    modify_config: none,
                })
            })
            .collect::<Result<Vec<_>, PackError>>()?;
        zones.push(
            InferiorQualityZone::new(0, shapes, cfg.item_surrogate_config)
                .map_err(|e| invalid(None, format!("the sheet's holes: {e}")))?,
        );
    }
    Container::new(outer, zones, cfg).map_err(|e| invalid(None, format!("the sheet: {e}")))
}

/// Item `k` for jagua-rs: its polygon about its box centre (or its convex hull when jagua-rs
/// does not take the polygon as simple), and its turns.
fn prepare(
    k: usize,
    it: &PackItem,
    cfg: jagua_rs::geometry::fail_fast::SPSurrogateConfig,
) -> Result<Prepared, PackError> {
    if it.points.len() < 3 || it.points.len() > MAX_VERTICES {
        return Err(invalid(
            Some(k),
            format!(
                "the polygon has {} vertices; it needs 3 to {MAX_VERTICES}",
                it.points.len()
            ),
        ));
    }
    if it.points.iter().any(|&p| far(p)) {
        return Err(invalid(
            Some(k),
            format!("a vertex is not finite or lies beyond {MAX_COORD} mm"),
        ));
    }
    let (lo, hi) = bounds(&it.points);
    if hi.x - lo.x < MIN_SIZE || hi.y - lo.y < MIN_SIZE {
        return Err(invalid(
            Some(k),
            format!("the polygon is smaller than {MIN_SIZE} mm across"),
        ));
    }
    if it.rotations_deg.is_empty() || it.rotations_deg.len() > MAX_ROTATIONS {
        return Err(invalid(
            Some(k),
            format!(
                "an item takes 1 to {MAX_ROTATIONS} turns, not {}",
                it.rotations_deg.len()
            ),
        ));
    }
    let mut turns: Vec<(f32, f64)> = Vec::new();
    for &deg in &it.rotations_deg {
        if !deg.is_finite() {
            return Err(invalid(Some(k), format!("the turn {deg}° is not finite")));
        }
        let r = normalize_rotation(m::deg_to_rad(deg.rem_euclid(360.0)) as f32);
        if !turns.iter().any(|t| t.0 == r) {
            turns.push((r, deg));
        }
    }
    let reference = (lo + hi) * 0.5;
    let local = |pts: &[Vec2]| {
        pts.iter()
            .map(|&p| to_f32(p - reference))
            .collect::<Vec<_>>()
    };
    let orientations = AllowedOrientations::new(
        RotationRange::Discrete(turns.iter().map(|t| t.0).collect()),
        Vec::new(),
    )
    .map_err(|e| invalid(Some(k), format!("the turns: {e}")))?;
    let make = |pts: Vec<Point>| -> Result<Arc<Item>, String> {
        let shape = SPolygon::new(pts).map_err(|e| e.to_string())?;
        Item::new(
            k,
            k as u64,
            OriginalShape {
                shape,
                pre_transform: DTransformation::empty(),
                modify_mode: ShapeModifyMode::Inflate,
                modify_config: ShapeModifyConfig::default(),
            },
            orientations.clone(),
            None,
            cfg,
        )
        .map(Arc::new)
        .map_err(|e| e.to_string())
    };
    let item = match make(local(&it.points)) {
        Ok(item) => item,
        Err(_) => make(local(&convex_hull(&it.points))).map_err(|e| {
            invalid(
                Some(k),
                format!("the polygon, and its convex hull, are not simple in f32: {e}"),
            )
        })?,
    };
    let key = f64::from(item.shape_cd().surrogate().convex_hull_area)
        * f64::from(item.shape_cd().diameter());
    Ok(Prepared {
        item,
        reference,
        turns,
        key,
    })
}

/// The job placement of item `i` that jagua-rs placed by `dt` in the frame at `origin`: the
/// item's local point q = p − reference lies at R(r)·q + t + origin, so the turn is the item's
/// angle for r (exactly, in degrees) and the move t + origin − R·reference, in `f64`.
fn placement(
    i: usize,
    p: &Prepared,
    dt: &DTransformation,
    origin: Vec2,
) -> Result<Placement, PackError> {
    if dt.reflected {
        return Err(invalid(
            Some(i),
            "the packer mirrored an item, which no item allows",
        ));
    }
    let r = dt.rotation();
    let Some(&(_, deg)) = p.turns.iter().find(|t| t.0 == r) else {
        return Err(invalid(
            Some(i),
            format!("the packer turned an item by {r} rad, none of its turns"),
        ));
    };
    let (tx, ty) = dt.translation();
    let turn = Placement {
        angle_deg: deg,
        offset: Vec2::new(0.0, 0.0),
    };
    let offset = Vec2::new(f64::from(tx), f64::from(ty)) + origin - turn.apply(p.reference);
    if !offset.is_finite() {
        return Err(invalid(Some(i), "the packer's placement is not finite"));
    }
    Ok(Placement {
        angle_deg: deg,
        offset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_pts(w: f64, h: f64) -> Vec<Vec2> {
        vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(w, 0.0),
            Vec2::new(w, h),
            Vec2::new(0.0, h),
        ]
    }

    fn sheet(w: f64, h: f64) -> Sheet {
        Sheet {
            area: Rect {
                min: Vec2::new(0.0, 0.0),
                max: Vec2::new(w, h),
            },
            holes: vec![],
        }
    }

    fn item(w: f64, h: f64, turns: &[f64]) -> PackItem {
        PackItem {
            points: rect_pts(w, h),
            rotations_deg: turns.to_vec(),
        }
    }

    /// The placed rectangle's corners.
    fn corners(it: &PackItem, p: &Placement) -> Vec<Vec2> {
        it.points.iter().map(|&q| p.apply(q)).collect()
    }

    fn within(points: &[Vec2], r: &Rect) -> bool {
        points.iter().all(|p| {
            p.x >= r.min.x - 1e-3
                && p.x <= r.max.x + 1e-3
                && p.y >= r.min.y - 1e-3
                && p.y <= r.max.y + 1e-3
        })
    }

    fn budget(seed: u64) -> Budget {
        Budget { seed, attempts: 8 }
    }

    #[test]
    fn rectangles_that_fit_are_placed_on_the_sheet() {
        let items = vec![
            item(30.0, 10.0, &[0.0]),
            item(20.0, 10.0, &[0.0]),
            item(40.0, 15.0, &[0.0]),
        ];
        let s = sheet(100.0, 50.0);
        let p = pack(&items, &s, budget(7), &Cancel::never()).unwrap();
        assert_eq!(p.placements.len(), 3);
        for (it, pl) in items.iter().zip(&p.placements) {
            assert_eq!(pl.angle_deg, 0.0);
            assert!(within(&corners(it, pl), &s.area), "{pl:?}");
        }
    }

    /// A 60 × 10 strip fits a 20 × 70 sheet only turned a quarter.
    #[test]
    fn a_turn_makes_it_fit() {
        let items = vec![item(60.0, 10.0, &[0.0, 90.0])];
        let s = sheet(20.0, 70.0);
        let p = pack(&items, &s, budget(1), &Cancel::never()).unwrap();
        assert_eq!(p.placements[0].angle_deg, 90.0);
        assert!(within(&corners(&items[0], &p.placements[0]), &s.area));
        // Without the turn it is larger than the sheet.
        let fixed = vec![item(60.0, 10.0, &[0.0])];
        assert_eq!(
            pack(&fixed, &s, budget(1), &Cancel::never()),
            Err(PackError::DoesNotFit {
                larger: vec![0],
                unplaced: vec![],
                attempts: 0
            })
        );
    }

    #[test]
    fn too_many_items_are_named() {
        let items: Vec<PackItem> = (0..5).map(|_| item(30.0, 30.0, &[0.0])).collect();
        let r = pack(
            &items,
            &sheet(65.0, 65.0),
            Budget {
                seed: 3,
                attempts: 2,
            },
            &Cancel::never(),
        );
        match r {
            Err(PackError::DoesNotFit {
                larger,
                unplaced,
                attempts,
            }) => {
                assert!(larger.is_empty());
                assert_eq!(unplaced.len(), 1, "{unplaced:?}");
                assert_eq!(attempts, 2);
            }
            other => panic!("{other:?}"),
        }
    }

    /// A hole in the middle of the sheet keeps every item out of it.
    #[test]
    fn holes_are_kept_free() {
        let hole = Rect {
            min: Vec2::new(30.0, 0.0),
            max: Vec2::new(70.0, 50.0),
        };
        let mut s = sheet(100.0, 50.0);
        s.holes.push(hole);
        let items = vec![
            item(25.0, 20.0, &[0.0]),
            item(25.0, 20.0, &[0.0]),
            item(25.0, 20.0, &[0.0]),
        ];
        let p = pack(&items, &s, budget(11), &Cancel::never()).unwrap();
        for (it, pl) in items.iter().zip(&p.placements) {
            let c = corners(it, pl);
            let (lo, hi) = bounds(&c);
            assert!(hi.x <= 30.0 + 1e-3 || lo.x >= 70.0 - 1e-3, "{lo} {hi}");
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_bits() {
        let items = vec![
            item(30.0, 10.0, &[0.0, 90.0, 180.0, 270.0]),
            item(20.0, 12.0, &[0.0, 90.0]),
            item(14.0, 14.0, &[0.0]),
            item(25.0, 7.0, &[0.0, 180.0]),
        ];
        let s = sheet(60.0, 40.0);
        let a = pack(&items, &s, budget(42), &Cancel::never()).unwrap();
        let b = pack(&items, &s, budget(42), &Cancel::never()).unwrap();
        let bits = |p: &Packed| {
            p.placements
                .iter()
                .map(|q| {
                    (
                        q.angle_deg.to_bits(),
                        q.offset.x.to_bits(),
                        q.offset.y.to_bits(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(bits(&a), bits(&b));
    }

    #[test]
    fn hostile_inputs_are_errors_not_panics() {
        let s = sheet(100.0, 50.0);
        let c = Cancel::never();
        let err = |items: &[PackItem], s: &Sheet, b: Budget| pack(items, s, b, &c).unwrap_err();
        assert!(matches!(
            err(&[], &s, budget(0)),
            PackError::Nest(NestError::Invalid { .. })
        ));
        let good = [item(10.0, 10.0, &[0.0])];
        assert!(matches!(
            err(
                &good,
                &s,
                Budget {
                    seed: 0,
                    attempts: 0
                }
            ),
            PackError::Nest(_)
        ));
        assert!(matches!(
            err(
                &good,
                &s,
                Budget {
                    seed: 0,
                    attempts: MAX_ATTEMPTS + 1
                }
            ),
            PackError::Nest(_)
        ));
        let mut nan = item(10.0, 10.0, &[0.0]);
        nan.points[1].x = f64::NAN;
        assert!(matches!(
            err(&[nan], &s, budget(0)),
            PackError::Nest(NestError::Invalid { item: Some(0), .. })
        ));
        assert!(matches!(
            err(&[item(10.0, 10.0, &[])], &s, budget(0)),
            PackError::Nest(_)
        ));
        assert!(matches!(
            err(&[item(10.0, 10.0, &[f64::INFINITY])], &s, budget(0)),
            PackError::Nest(_)
        ));
        assert!(matches!(
            err(&[item(10.0, 0.001, &[0.0])], &s, budget(0)),
            PackError::Nest(_)
        ));
        // A self-crossing bow tie falls back to its convex hull.
        let bow = PackItem {
            points: vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(10.0, 10.0),
                Vec2::new(10.0, 0.0),
                Vec2::new(0.0, 10.0),
            ],
            rotations_deg: vec![0.0],
        };
        assert!(pack(&[bow], &s, budget(0), &c).is_ok());
        let mut bad = sheet(100.0, 50.0);
        bad.area.max.x = f64::NAN;
        assert!(matches!(err(&good, &bad, budget(0)), PackError::Nest(_)));
        let mut far_sheet = sheet(100.0, 50.0);
        far_sheet.area.max.x = 1e9;
        assert!(matches!(
            err(&good, &far_sheet, budget(0)),
            PackError::Nest(_)
        ));
        let mut nan_hole = sheet(100.0, 50.0);
        nan_hole.holes.push(Rect {
            min: Vec2::new(f64::NAN, 0.0),
            max: Vec2::new(1.0, 1.0),
        });
        assert!(matches!(
            err(&good, &nan_hole, budget(0)),
            PackError::Nest(_)
        ));
        assert_eq!(
            pack(&good, &s, budget(0), &Cancel::after(0)),
            Err(PackError::Nest(NestError::Cancelled))
        );
    }

    /// A part of two bars joined by a bridge leaves the room between them to another item;
    /// as the bars' convex hull it fills the sheet.
    #[test]
    fn a_bridged_part_takes_another_between_its_pieces() {
        let bars = [
            vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(10.0, 0.0),
                Vec2::new(10.0, 60.0),
                Vec2::new(0.0, 60.0),
            ],
            vec![
                Vec2::new(50.0, 0.0),
                Vec2::new(60.0, 0.0),
                Vec2::new(60.0, 60.0),
                Vec2::new(50.0, 60.0),
            ],
        ];
        let joined = crate::bridge::bridged(&bars, 0.1, MAX_VERTICES).unwrap();
        let s = sheet(61.0, 61.0);
        let items = vec![
            PackItem {
                points: joined.clone(),
                rotations_deg: vec![0.0],
            },
            item(20.0, 10.0, &[0.0, 90.0]),
        ];
        let p = pack(&items, &s, budget(5), &Cancel::never()).unwrap();
        let frame = corners(&items[0], &p.placements[0]);
        let tag = corners(&items[1], &p.placements[1]);
        assert!(within(&frame, &s.area) && within(&tag, &s.area));
        // The tag lies between the bars: right of the left one, left of the right one.
        let (lo, hi) = bounds(&tag);
        let left = frame[0].x.min(frame[1].x);
        assert!(
            lo.x >= left + 10.0 - 1e-3 && hi.x <= left + 50.0 + 1e-3,
            "{tag:?}"
        );
        // The same on every run.
        assert_eq!(pack(&items, &s, budget(5), &Cancel::never()).unwrap(), p);
        let hull = vec![
            PackItem {
                points: convex_hull(&joined),
                rotations_deg: vec![0.0],
            },
            item(20.0, 10.0, &[0.0, 90.0]),
        ];
        assert!(matches!(
            pack(&hull, &s, budget(5), &Cancel::never()),
            Err(PackError::DoesNotFit { .. })
        ));
    }
}
