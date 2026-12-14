//! The area an operation would cut, as `op.region` returns it (M2d.2), decoded, checked and cut
//! into triangles for the 3D view to shade while the operation's geometry is chosen
//! (`crate::geometry_mode`). Points that are not finite, rings too short, counts beyond the
//! command's caps and areas that do not triangulate are errors, never a panic or a partial
//! area.
//!
//! The area lies in the plane through `z` across the tool axis, which the view places only for
//! the +Z axis of v1; any other axis is an error here (rule 7: never treated as +Z).
//!
//! Source: the polygons are cut into triangles by `geom::triangulate` (ear clipping, Eberly);
//! a drilled hole's disc is a fan of [`DISC_SEGMENTS`] triangles.

use pathcraft_engine::commands::region::MAX_HOLES;
use pathcraft_engine::commands::region::MAX_POINTS;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use serde_json::Value;

/// Triangles of a drilled hole's disc.
pub const DISC_SEGMENTS: usize = 24;

/// How the area is tinted: a pocket's and drilling's cleared area and thread milling's rings,
/// or a profile's band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    /// A pocket's cleared area, drilling's holes or thread milling's rings.
    Cleared,
    /// The band a profile sweeps on its side.
    Band,
}

/// The decoded area, in the workpiece frame.
#[derive(Debug, Clone, PartialEq)]
pub struct CutRegion {
    pub kind: RegionKind,
    /// The profile's side (`outside`, `inside`, `on`), for the banner.
    pub side: Option<String>,
    /// Triangles covering the area, three points each.
    pub triangles: Vec<[[f64; 3]; 3]>,
    /// The areas' boundaries and the holes' circles, closed rings.
    pub outlines: Vec<Vec<[f64; 3]>>,
}

fn num(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{what} is not a finite number"))
}

fn ring(v: &Value) -> Result<Vec<Vec2>, String> {
    let pts = v.as_array().ok_or("a ring is not a list")?;
    if pts.len() < 3 {
        return Err("a ring has fewer than 3 points".to_owned());
    }
    pts.iter()
        .map(|p| {
            Ok(Vec2::new(
                num(&p[0], "a point's x")?,
                num(&p[1], "a point's y")?,
            ))
        })
        .collect()
}

impl CutRegion {
    /// Decodes the value of an `op.region` result.
    pub fn from_value(v: &Value) -> Result<CutRegion, String> {
        let axis = v["axis"].as_array().ok_or("no axis")?;
        let axis: Vec<f64> = axis
            .iter()
            .map(|a| num(a, "the axis"))
            .collect::<Result<_, _>>()?;
        if axis != [0.0, 0.0, 1.0] {
            return Err(format!(
                "the view shades areas seen along +Z only, not along {axis:?}"
            ));
        }
        let z = num(&v["z"], "the height")?;
        let d = num(&v["tool_diameter"], "the tool diameter")?;
        if d <= 0.0 {
            return Err("the tool diameter is not positive".to_owned());
        }
        let kind = match v["kind"].as_str() {
            Some("profile") => RegionKind::Band,
            Some("pocket" | "adaptive" | "drill" | "thread") => RegionKind::Cleared,
            other => return Err(format!("no area of the kind {other:?}")),
        };
        let at = |p: Vec2| [p.x, p.y, z];
        let mut out = CutRegion {
            kind,
            side: v["side"].as_str().map(str::to_owned),
            triangles: Vec::new(),
            outlines: Vec::new(),
        };
        let areas = v["areas"].as_array().map_or(&[][..], Vec::as_slice);
        let mut count = 0usize;
        for a in areas {
            let outer = ring(&a["outer"])?;
            let holes = a["holes"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(ring)
                .collect::<Result<Vec<_>, _>>()?;
            let mut pts: Vec<Vec2> = Vec::new();
            let mut index = |r: &[Vec2], pts: &mut Vec<Vec2>| -> Result<Vec<u32>, String> {
                count = count.saturating_add(r.len());
                if count > MAX_POINTS {
                    return Err(format!("more than {MAX_POINTS} points"));
                }
                let first = pts.len();
                pts.extend_from_slice(r);
                (first..pts.len())
                    .map(|i| u32::try_from(i).map_err(|_| "too many points".to_owned()))
                    .collect()
            };
            let outer_i = index(&outer, &mut pts)?;
            let holes_i = holes
                .iter()
                .map(|h| index(h, &mut pts))
                .collect::<Result<Vec<_>, _>>()?;
            let tris = pathcraft_geom::triangulate(&pts, &outer_i, &holes_i)
                .map_err(|e| format!("an area does not triangulate: {e}"))?;
            for t in tris {
                let p = |i: u32| pts.get(i as usize).copied().map(at);
                if let (Some(a), Some(b), Some(c)) = (p(t[0]), p(t[1]), p(t[2])) {
                    out.triangles.push([a, b, c]);
                }
            }
            out.outlines.push(outer.into_iter().map(at).collect());
            out.outlines
                .extend(holes.into_iter().map(|h| h.into_iter().map(at).collect()));
        }
        let holes = v["holes"].as_array().map_or(&[][..], Vec::as_slice);
        if holes.len() > MAX_HOLES {
            return Err(format!("more than {MAX_HOLES} holes"));
        }
        let r = d / 2.0;
        for h in holes {
            let c = Vec2::new(
                num(&h["at"][0], "a hole's x")?,
                num(&h["at"][1], "a hole's y")?,
            );
            let rim: Vec<[f64; 3]> = (0..DISC_SEGMENTS)
                .map(|k| {
                    let t = std::f64::consts::TAU * k as f64 / DISC_SEGMENTS as f64;
                    at(c + Vec2::new(r * m::cos(t), r * m::sin(t)))
                })
                .collect();
            for k in 0..DISC_SEGMENTS {
                if let (Some(&a), Some(&b)) = (rim.get(k), rim.get((k + 1) % DISC_SEGMENTS)) {
                    out.triangles.push([at(c), a, b]);
                }
            }
            out.outlines.push(rim);
        }
        Ok(out)
    }
}
