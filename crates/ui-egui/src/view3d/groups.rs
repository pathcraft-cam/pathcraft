//! What a click on a face of a 3D part takes while an operation picks its faces in the 3D view
//! (`crate::geometry_mode`), read against the tool axis +Z as `view.scene` gives the faces
//! (`face_kinds`, M2j.8): one face for a waterline; a pocket's floor with the walls bounding it
//! (M2j.9); a profile's whole loop of walls (M2j.10). The click and the hover take the same
//! faces, so what is highlighted under the pointer is what a click adds or removes.
//!
//! A face the operation cannot use is refused with the reason, which the banner shows; a part
//! the scene reads no kinds of (a rotary setup, whose operations each have their own axis) has
//! every face refused, never read as if its tool axis were +Z (rule 7).
//!
//! A profile's loop is the wall the click is on and every wall reached from it through walls
//! that share an edge: the walls round the part's outline, or round one cavity, which floors
//! and slopes part from the others. Whether the walls close is the strategy's to say
//! (`pathcraft_strategy::picked`), naming their ends. Which side of a loop the material is on
//! ([`round_material`]) is read from the walls' normals, which point out of the part.

use super::pick::PickScene;
use super::scene::FaceKindName;

/// How an operation picks faces of its 3D part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picking {
    /// A face at a time (a waterline).
    Faces,
    /// A pocket's floor with the walls bounding it, or a wall alone (M2j.9).
    Pocket,
    /// A profile's whole loop of walls (M2j.10).
    Profile,
}

impl Picking {
    /// How an operation of `kind` that picks faces picks them.
    pub fn of(kind: &str) -> Picking {
        match kind {
            "pocket" => Picking::Pocket,
            "profile" => Picking::Profile,
            _ => Picking::Faces,
        }
    }

    /// The faces a click on face `face` of solid `part` takes, ascending, `face` among them; why
    /// the operation cannot use it otherwise (`Err`, for the banner).
    pub fn group(self, scene: &PickScene, part: &str, face: usize) -> Result<Vec<usize>, String> {
        if self == Picking::Faces {
            return Ok(vec![face]);
        }
        let shown = face.saturating_add(1);
        let Some(k) = scene.face_kind(part, face) else {
            return Err(format!(
                "Face {shown} cannot be read against the tool axis here: {} picks its faces \
                 where the 3D view reads them along the tool axis, in a setup on the table or, \
                 on a rotary setup, with the operation's part turned to its index angle",
                self.article()
            ));
        };
        match (self, k.kind) {
            (Picking::Pocket, FaceKindName::Floor) => {
                let mut g = vec![face];
                g.extend(k.neighbours.iter().copied().filter(|&n| {
                    scene.face_kind(part, n).is_some_and(|w| {
                        w.kind == FaceKindName::Wall
                            && matches!((w.low, w.high, k.height),
                                (Some(l), Some(h), Some(f)) if (l + h) / 2.0 > f)
                    })
                }));
                g.sort_unstable();
                Ok(g)
            }
            (Picking::Pocket, FaceKindName::Wall) => Ok(vec![face]),
            (Picking::Profile, FaceKindName::Wall) => Ok(wall_loop(scene, part, face)),
            (_, kind) => Err(self.refusal(shown, kind, k.angle_deg)),
        }
    }

    /// "a pocket", "a profile": the operation as a refusal names it.
    fn article(self) -> &'static str {
        match self {
            Picking::Faces => "the operation",
            Picking::Pocket => "a pocket",
            Picking::Profile => "a profile",
        }
    }

    /// Why the operation cannot use face `shown` (numbered from 1) of `kind`.
    fn refusal(self, shown: usize, kind: FaceKindName, angle: Option<f64>) -> String {
        let why = match kind {
            FaceKindName::Slope => match angle {
                Some(a) => format!(
                    "is a slope at {}° to the tool axis",
                    (a * 10.0).round() / 10.0
                ),
                None => "is a slope".to_owned(),
            },
            FaceKindName::TurnedAway => {
                "faces away from the tool: a tool along +Z cannot reach it".to_owned()
            }
            FaceKindName::Curved => "is curved".to_owned(),
            FaceKindName::Empty => "has no area".to_owned(),
            FaceKindName::Floor => "is a floor".to_owned(),
            FaceKindName::Wall => "is a wall".to_owned(),
        };
        let takes = match self {
            Picking::Faces => "any face",
            Picking::Pocket => "a floor and the walls round it",
            Picking::Profile => "the walls round the part or round a cavity",
        };
        format!(
            "Face {shown} {why}; {} takes {takes}, so it was not added",
            self.article()
        )
    }
}

/// The loop of walls of solid `part` that wall `wall` is in: every wall reached from it
/// through walls sharing an edge, ascending. Bounded by the part's faces, each visited once.
pub fn wall_loop(scene: &PickScene, part: &str, wall: usize) -> Vec<usize> {
    let n = scene.face_count(part);
    let mut seen = vec![false; n];
    let mut todo = vec![wall];
    let mut out = Vec::new();
    while let Some(f) = todo.pop() {
        match seen.get_mut(f) {
            Some(s) if !*s => *s = true,
            _ => continue,
        }
        let Some(k) = scene.face_kind(part, f) else {
            continue;
        };
        if k.kind != FaceKindName::Wall {
            continue;
        }
        out.push(f);
        todo.extend(k.neighbours.iter().copied());
    }
    out.sort_unstable();
    out
}

/// Whether the walls `walls` of solid `part` stand round material (their normals point away
/// from the loop's middle, as round the part's outline) rather than round a cavity; `None`
/// without normals or triangles to tell.
pub fn round_material(scene: &PickScene, part: &str, walls: &[usize]) -> Option<bool> {
    // Each wall's middle (the mean of its triangles' corners) and the loop's.
    let middles: Vec<([f64; 3], [f64; 3])> = walls
        .iter()
        .filter_map(|&w| {
            let normal = scene.face_kind(part, w)?.normal?;
            let (mut sum, mut count) = ([0.0; 3], 0.0);
            for t in scene.face_triangles(part, w) {
                for p in t {
                    for (s, c) in sum.iter_mut().zip(p) {
                        *s += c;
                    }
                    count += 1.0;
                }
            }
            (count > 0.0).then(|| (sum.map(|s| s / count), normal))
        })
        .collect();
    if middles.is_empty() {
        return None;
    }
    let k = middles.len() as f64;
    let centre = middles.iter().fold([0.0; 3], |a, (m, _)| {
        [a[0] + m[0] / k, a[1] + m[1] / k, a[2] + m[2] / k]
    });
    let outward: f64 = middles
        .iter()
        .map(|(m, n)| (m[0] - centre[0]) * n[0] + (m[1] - centre[1]) * n[1])
        .sum();
    (outward != 0.0).then_some(outward > 0.0)
}

/// The extent across the tool axis of the walls `walls` of solid `part` (the area of their
/// box in x and y): the outermost of several loops is the widest.
pub fn extent(scene: &PickScene, part: &str, walls: &[usize]) -> f64 {
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &w in walls {
        for t in scene.face_triangles(part, w) {
            for [x, y, _] in t {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    ((x1 - x0) * (y1 - y0)).max(0.0)
}
