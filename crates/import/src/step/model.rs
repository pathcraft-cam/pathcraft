//! PathCraft's reading of the parsed exchange structure: the solids
//! and their faces, the length unit, the reference checks, and the bounds the mesh is checked
//! against (see the module documentation of `step`).

use super::Limits;
use super::StepError;
use super::part21::EntityInstance;
use super::part21::Name;
use super::part21::Parameter;
use super::part21::Record;
use super::part21::Unread;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_mesh::stl::Units;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Deepest chain of curve references followed when bounding a curve (a surface curve of a
/// trimmed curve of …).
const MAX_CURVE_DEPTH: usize = 8;
/// Deepest chain of units (a conversion-based unit defined by another one).
const MAX_UNIT_DEPTH: usize = 4;

/// An entity instance: one record, or the partial records of a complex instance.
#[derive(Clone, Copy)]
pub(super) enum Inst<'a> {
    Simple(&'a Record),
    Complex(&'a [Record]),
}

impl<'a> Inst<'a> {
    /// The record named `name`: the instance itself or one of its partial records.
    pub(super) fn part(&self, name: &str) -> Option<&'a Record> {
        match self {
            Inst::Simple(r) => (r.name == name).then_some(*r),
            Inst::Complex(rs) => rs.iter().find(|r| r.name == name),
        }
    }

    /// The record of a simple instance named `name`.
    pub(super) fn simple(&self, name: &str) -> Option<&'a Record> {
        match self {
            Inst::Simple(r) if r.name == name => Some(*r),
            _ => None,
        }
    }

    /// The entity name (a complex instance's partial names in parentheses).
    pub(super) fn name(&self) -> String {
        match self {
            Inst::Simple(r) => r.name.clone(),
            Inst::Complex(rs) => {
                let names: Vec<&str> = rs.iter().map(|r| r.name.as_str()).collect();
                format!("({})", names.join(" "))
            }
        }
    }

    pub(super) fn records(&self) -> &'a [Record] {
        match self {
            Inst::Simple(r) => std::slice::from_ref(*r),
            Inst::Complex(rs) => rs,
        }
    }
}

/// The instances of the DATA section by id, in id order.
pub(super) struct Index<'a> {
    map: BTreeMap<u64, Inst<'a>>,
    unread: &'a BTreeMap<u64, Unread>,
}

impl<'a> Index<'a> {
    pub(super) fn new(
        entities: &'a [EntityInstance],
        unread: &'a BTreeMap<u64, Unread>,
    ) -> Result<Self, StepError> {
        let mut map = BTreeMap::new();
        for e in entities {
            let (id, inst) = match e {
                EntityInstance::Simple { id, record } => (*id, Inst::Simple(record)),
                EntityInstance::Complex { id, records } => (*id, Inst::Complex(records)),
            };
            if map.insert(id, inst).is_some() {
                return Err(StepError::Malformed {
                    id: Some(id),
                    message: "the instance name is used twice".into(),
                });
            }
        }
        Ok(Index { map, unread })
    }

    pub(super) fn get(&self, id: u64) -> Result<Inst<'a>, StepError> {
        if let Some(inst) = self.map.get(&id) {
            return Ok(*inst);
        }
        Err(match self.unread.get(&id) {
            Some(u) => StepError::Unsupported {
                id: Some(id),
                what: format!(
                    "{} (line {}), which breaks the grammar of ISO 10303-21 ({}),",
                    u.name, u.line, u.reason
                ),
            },
            None => StepError::Malformed {
                id: None,
                message: format!("a reference to #{id}, which the file does not define"),
            },
        })
    }

    fn iter(&self) -> impl Iterator<Item = (u64, Inst<'a>)> + '_ {
        self.map.iter().map(|(&id, &inst)| (id, inst))
    }
}

/// The length unit: the family it agrees with and millimetres per unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Unit {
    pub family: Units,
    pub scale: f64,
}

/// A solid: its outer shell and that shell's faces, in the shell's order.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Solid {
    pub id: u64,
    pub shell: u64,
    pub faces: Vec<u64>,
    /// The solid uses its shell reversed (`ORIENTED_CLOSED_SHELL` with orientation `.F.`).
    pub reversed: bool,
}

/// What the import takes from the file: the solids (in entity order) and their unit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Part {
    pub solids: Vec<Solid>,
    pub unit: Unit,
    /// Radians per plane angle unit of the file, when it states one (conical surfaces give
    /// their semi-angle in it).
    pub angle: Option<f64>,
    /// `ADVANCED_FACE`s that belong to no solid.
    pub other_faces: usize,
}

impl Part {
    pub(super) fn read(index: &Index<'_>, limits: &Limits) -> Result<Part, StepError> {
        let mut solid_ids = Vec::new();
        let mut all_faces = BTreeSet::new();
        for (id, inst) in index.iter() {
            for r in inst.records() {
                let unsupported = match r.name.as_str() {
                    "BREP_WITH_VOIDS" => Some("a solid with voids (BREP_WITH_VOIDS)"),
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE" => Some(
                        "an assembly (NEXT_ASSEMBLY_USAGE_OCCURRENCE); export the part on its own,",
                    ),
                    _ => None,
                };
                if let Some(what) = unsupported {
                    return Err(StepError::Unsupported {
                        id: Some(id),
                        what: what.into(),
                    });
                }
            }
            match inst {
                Inst::Simple(r) if r.name == "MANIFOLD_SOLID_BREP" => solid_ids.push(id),
                Inst::Simple(r) if r.name == "ADVANCED_FACE" => {
                    all_faces.insert(id);
                }
                Inst::Complex(_) if inst.part("MANIFOLD_SOLID_BREP").is_some() => {
                    return Err(StepError::Unsupported {
                        id: Some(id),
                        what: format!("the solid {}", inst.name()),
                    });
                }
                _ => {}
            }
        }
        // The instances above are found by keyword, so one that breaks the grammar must not
        // hide: an unread solid, solid with voids or assembly is an error naming it.
        for (&id, u) in index.unread {
            let root = u
                .keywords
                .iter()
                .find_map(|k| ROOTS.iter().find(|(r, _, _)| r == k));
            if let Some((k, what, advice)) = root {
                return Err(StepError::Unsupported {
                    id: Some(id),
                    what: format!(
                        "{what} ({k} on line {}, which breaks the grammar of ISO 10303-21: {}){advice}",
                        u.line, u.reason
                    ),
                });
            }
        }
        if solid_ids.is_empty() {
            return Err(match tessellated_model(index) {
                Some((id, name)) => StepError::Unsupported {
                    id: Some(id),
                    what: format!(
                        "a tessellated model ({name}: triangles of no stated accuracy in place of the exact surfaces) in a file without a B-rep solid (MANIFOLD_SOLID_BREP)"
                    ),
                },
                None => StepError::NoSolid,
            });
        }
        check_references(index, &solid_ids, limits.max_reference_depth)?;

        let mut solids = Vec::new();
        let mut face_count = 0usize;
        for &id in &solid_ids {
            let solid = read_solid(index, id)?;
            face_count = face_count.saturating_add(solid.faces.len());
            if face_count > limits.max_faces {
                return Err(StepError::TooLarge {
                    what: "faces",
                    limit: limits.max_faces,
                });
            }
            solids.push(solid);
        }
        let (unit, angle) = solid_unit(index, &solid_ids)?;
        let in_solids: BTreeSet<u64> = solids
            .iter()
            .flat_map(|s| s.faces.iter().copied())
            .collect();
        let other_faces = all_faces.difference(&in_solids).count();
        Ok(Part {
            solids,
            unit,
            angle,
            other_faces,
        })
    }

    pub(super) fn face_count(&self) -> usize {
        self.solids.iter().map(|s| s.faces.len()).sum()
    }
}

/// The keywords the import looks for over the whole file, what each instance is and the advice
/// its error adds: an unread one is an error naming it (`Part::read`).
const ROOTS: [(&str, &str, &str); 3] = [
    ("MANIFOLD_SOLID_BREP", "the solid", ""),
    ("BREP_WITH_VOIDS", "a solid with voids", ""),
    (
        "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
        "an assembly",
        "; export the part on its own,",
    ),
];

/// The tessellated model of a file (AP242's `TESSELLATED_SOLID`, or else its
/// `TESSELLATED_SHELL`) with the lowest instance name, whether or not the parser reads it.
fn tessellated_model(index: &Index<'_>) -> Option<(u64, &'static str)> {
    ["TESSELLATED_SOLID", "TESSELLATED_SHELL"]
        .into_iter()
        .find_map(|name| {
            let read = index
                .iter()
                .find(|(_, inst)| inst.records().iter().any(|r| r.name == name))
                .map(|(id, _)| id);
            let unread = index
                .unread
                .iter()
                .find(|(_, u)| u.keywords.iter().any(|k| k == name))
                .map(|(&id, _)| id);
            let id = match (read, unread) {
                (Some(a), Some(b)) => a.min(b),
                (a, b) => a.or(b)?,
            };
            Some((id, name))
        })
}

// ---- record access ----

pub(super) fn args(r: &Record) -> &[Parameter] {
    &r.args
}

pub(super) fn arg(id: u64, r: &Record, i: usize) -> Result<&Parameter, StepError> {
    args(r).get(i).ok_or_else(|| StepError::Malformed {
        id: Some(id),
        message: format!("{} has fewer than {} attributes", r.name, i + 1),
    })
}

pub(super) fn malformed(id: u64, r: &Record, i: usize, what: &str) -> StepError {
    StepError::Malformed {
        id: Some(id),
        message: format!("attribute {} of {} is not {what}", i + 1, r.name),
    }
}

pub(super) fn as_ref(p: &Parameter) -> Option<u64> {
    match p {
        Parameter::Ref(Name::Entity(id)) => Some(*id),
        _ => None,
    }
}

pub(super) fn as_real(p: &Parameter) -> Option<f64> {
    match p {
        Parameter::Real(x) => Some(*x),
        Parameter::Integer(i) => Some(*i as f64),
        Parameter::Typed { parameter, .. } => match parameter.as_ref() {
            Parameter::Real(x) => Some(*x),
            Parameter::Integer(i) => Some(*i as f64),
            _ => None,
        },
        _ => None,
    }
    .filter(|x| x.is_finite())
}

pub(super) fn arg_ref(id: u64, r: &Record, i: usize) -> Result<u64, StepError> {
    as_ref(arg(id, r, i)?).ok_or_else(|| malformed(id, r, i, "a reference"))
}

pub(super) fn arg_list(id: u64, r: &Record, i: usize) -> Result<&[Parameter], StepError> {
    match arg(id, r, i)? {
        Parameter::List(v) => Ok(v),
        _ => Err(malformed(id, r, i, "a list")),
    }
}

pub(super) fn arg_real(id: u64, r: &Record, i: usize) -> Result<f64, StepError> {
    as_real(arg(id, r, i)?).ok_or_else(|| malformed(id, r, i, "a finite number"))
}

pub(super) fn ref_list(id: u64, r: &Record, i: usize) -> Result<Vec<u64>, StepError> {
    arg_list(id, r, i)?
        .iter()
        .map(|p| as_ref(p).ok_or_else(|| malformed(id, r, i, "a list of references")))
        .collect()
}

/// The entity references in a parameter, in order (nesting is capped by the scan).
fn collect_refs(p: &Parameter, out: &mut Vec<u64>) {
    match p {
        Parameter::Ref(Name::Entity(id)) => out.push(*id),
        Parameter::List(v) => v.iter().for_each(|q| collect_refs(q, out)),
        Parameter::Typed { parameter, .. } => collect_refs(parameter, out),
        _ => {}
    }
}

fn refs_of(inst: Inst<'_>) -> Vec<u64> {
    let mut out = Vec::new();
    for r in inst.records() {
        r.args.iter().for_each(|p| collect_refs(p, &mut out));
    }
    out
}

/// The instance holds only finite numbers, and a `DIRECTION` is not zero (directions are
/// normalised, and a NaN or an infinity must never reach the curve and surface evaluation).
fn check_numbers(id: u64, inst: Inst<'_>) -> Result<(), StepError> {
    fn finite(p: &Parameter) -> bool {
        match p {
            Parameter::Real(x) => x.is_finite(),
            Parameter::List(v) => v.iter().all(finite),
            Parameter::Typed { parameter, .. } => finite(parameter),
            _ => true,
        }
    }
    for r in inst.records() {
        if !r.args.iter().all(finite) {
            return Err(StepError::Malformed {
                id: Some(id),
                message: format!("{} has a NaN or infinite number", r.name),
            });
        }
    }
    if let Some(r) = inst.simple("DIRECTION") {
        let zero = arg_list(id, r, 1)?
            .iter()
            .all(|p| as_real(p).is_some_and(|x| x == 0.0));
        if zero {
            return Err(StepError::Malformed {
                id: Some(id),
                message: "a DIRECTION of length zero".into(),
            });
        }
    }
    Ok(())
}

/// Every instance reachable from `roots` exists and holds finite numbers, no reference chain is
/// longer than `max_depth`, and there is no cycle (the readers follow these references).
fn check_references(index: &Index<'_>, roots: &[u64], max_depth: usize) -> Result<(), StepError> {
    const ON_PATH: u8 = 1;
    const DONE: u8 = 2;
    let mut color: BTreeMap<u64, u8> = BTreeMap::new();
    for &root in roots {
        if color.contains_key(&root) {
            continue;
        }
        let inst = index.get(root)?;
        check_numbers(root, inst)?;
        let mut stack: Vec<(u64, Vec<u64>, usize)> = vec![(root, refs_of(inst), 0)];
        color.insert(root, ON_PATH);
        while let Some((id, refs, pos)) = stack.last_mut() {
            let Some(&child) = refs.get(*pos) else {
                color.insert(*id, DONE);
                stack.pop();
                continue;
            };
            *pos += 1;
            match color.get(&child) {
                Some(&ON_PATH) => return Err(StepError::Cyclic { id: child }),
                Some(_) => continue,
                None => {}
            }
            if stack.len() >= max_depth {
                return Err(StepError::TooLarge {
                    what: "levels of references below a solid",
                    limit: max_depth,
                });
            }
            let inst = index.get(child)?;
            check_numbers(child, inst)?;
            color.insert(child, ON_PATH);
            stack.push((child, refs_of(inst), 0));
        }
    }
    Ok(())
}

// ---- topology ----

fn read_solid(index: &Index<'_>, id: u64) -> Result<Solid, StepError> {
    let inst = index.get(id)?;
    let r = inst
        .simple("MANIFOLD_SOLID_BREP")
        .ok_or_else(|| StepError::Malformed {
            id: Some(id),
            message: "not a MANIFOLD_SOLID_BREP".into(),
        })?;
    let mut shell = arg_ref(id, r, 1)?;
    let mut si = index.get(shell)?;
    let mut reversed = false;
    if let Some(o) = si.simple("ORIENTED_CLOSED_SHELL") {
        reversed = matches!(arg(shell, o, 3)?, Parameter::Enumeration(e) if e == "F");
        let inner = arg_ref(shell, o, 2)?;
        shell = inner;
        si = index.get(inner)?;
    }
    let sr = si
        .simple("CLOSED_SHELL")
        .ok_or_else(|| StepError::Unsupported {
            id: Some(shell),
            what: format!("the shell {} of a solid", si.name()),
        })?;
    let faces = ref_list(shell, sr, 1)?;
    for &f in &faces {
        face_record(index, f)?;
    }
    Ok(Solid {
        id,
        shell,
        faces,
        reversed,
    })
}

/// The face record behind a shell's face reference (through an `ORIENTED_FACE`) and its id.
pub(super) fn face_record<'a>(index: &Index<'a>, id: u64) -> Result<(u64, &'a Record), StepError> {
    let inst = index.get(id)?;
    let (id, inst) = match inst.simple("ORIENTED_FACE") {
        Some(o) => {
            let inner = arg_ref(id, o, 2)?;
            (inner, index.get(inner)?)
        }
        None => (id, inst),
    };
    inst.simple("ADVANCED_FACE")
        .or_else(|| inst.simple("FACE_SURFACE"))
        .map(|r| (id, r))
        .ok_or_else(|| StepError::Unsupported {
            id: Some(id),
            what: format!("the face {}", inst.name()),
        })
}

// ---- units ----

/// The length unit of the representations that hold the solids; they must all hold every
/// solid (one part, not an assembly) and agree on it.
fn solid_unit(index: &Index<'_>, solids: &[u64]) -> Result<(Unit, Option<f64>), StepError> {
    let wanted: BTreeSet<u64> = solids.iter().copied().collect();
    // Representation id -> (its context, the solids among its items).
    let mut reps: BTreeMap<u64, (u64, BTreeSet<u64>)> = BTreeMap::new();
    for (id, inst) in index.iter() {
        for r in inst.records() {
            let (Some(Parameter::List(items)), Some(ctx)) =
                (args(r).get(1), args(r).get(2).and_then(as_ref))
            else {
                continue;
            };
            if args(r).len() != 3 {
                continue;
            }
            let held: BTreeSet<u64> = items
                .iter()
                .filter_map(as_ref)
                .filter(|i| wanted.contains(i))
                .collect();
            if !held.is_empty() {
                let entry = reps.entry(id).or_insert((ctx, BTreeSet::new()));
                entry.1.extend(held);
            }
        }
    }
    // Representations are found by their shape, so one that breaks the grammar and refers to
    // a solid could hold it in another unit: an error naming it.
    for (&id, u) in index.unread {
        let rep = u.keywords.iter().any(|k| k.ends_with("REPRESENTATION"));
        if let Some(solid) = u.refs.iter().find(|r| wanted.contains(r)).filter(|_| rep) {
            return Err(StepError::Unsupported {
                id: Some(id),
                what: format!(
                    "{} on line {}, which refers to the solid #{solid} and breaks the grammar of ISO 10303-21 ({}),",
                    u.name, u.line, u.reason
                ),
            });
        }
    }
    if reps.values().all(|(_, held)| held.len() < wanted.len()) && wanted.len() > 1 {
        return Err(StepError::Unsupported {
            id: None,
            what: "solids in separate representations (an assembly)".into(),
        });
    }
    let mut angle: Option<f64> = None;
    for (ctx, _) in reps.values() {
        let Some(a) = context_angle_unit(index, *ctx)? else {
            continue;
        };
        match angle {
            Some(prev) if prev != a => return Err(StepError::UnitsAmbiguous),
            _ => angle = Some(a),
        }
    }
    let mut unit: Option<Unit> = None;
    for (ctx, _) in reps.values() {
        let Some(u) = context_unit(index, *ctx)? else {
            continue;
        };
        match unit {
            Some(prev) if prev != u => return Err(StepError::UnitsAmbiguous),
            _ => unit = Some(u),
        }
    }
    Ok((unit.ok_or(StepError::UnitsMissing)?, angle))
}

/// Radians per plane angle unit of a representation context, if it assigns one PathCraft reads
/// (the radian, or a conversion-based unit of it such as the degree). A unit it cannot read is
/// `None`: only a conical surface needs it, and then its absence is an error.
fn context_angle_unit(index: &Index<'_>, ctx: u64) -> Result<Option<f64>, StepError> {
    let Some(r) = index.get(ctx)?.part("GLOBAL_UNIT_ASSIGNED_CONTEXT") else {
        return Ok(None);
    };
    for u in ref_list(ctx, r, 0)? {
        let inst = index.get(u)?;
        if inst.part("PLANE_ANGLE_UNIT").is_none() {
            continue;
        }
        return Ok(angle_unit(index, u, 0));
    }
    Ok(None)
}

fn angle_unit(index: &Index<'_>, id: u64, depth: usize) -> Option<f64> {
    if depth > MAX_UNIT_DEPTH {
        return None;
    }
    let inst = index.get(id).ok()?;
    if let Some(si) = inst.part("SI_UNIT") {
        let a = args(si);
        let (prefix, name) = match a {
            [.., p, n] => (p, n),
            _ => return None,
        };
        let plain = matches!(prefix, Parameter::Unset | Parameter::Derived);
        return (plain && matches!(name, Parameter::Enumeration(n) if n == "RADIAN"))
            .then_some(1.0);
    }
    let cb = inst.part("CONVERSION_BASED_UNIT")?;
    let Some(Parameter::Ref(Name::Entity(f))) = args(cb).last() else {
        return None;
    };
    let m = index.get(*f).ok()?;
    let mr = m
        .part("PLANE_ANGLE_MEASURE_WITH_UNIT")
        .filter(|r| args(r).len() == 2)
        .or_else(|| m.part("MEASURE_WITH_UNIT"))?;
    let value = as_real(args(mr).first()?)?;
    let base = angle_unit(index, as_ref(args(mr).get(1)?)?, depth + 1)?;
    let rad = value * base;
    // Files write the degree as 0.0174532925 or so; within 1e-6 it is π/180 exactly.
    let degree = pathcraft_geom::m::PI / 180.0;
    if (rad - degree).abs() <= 1e-6 * degree {
        return Some(degree);
    }
    (rad > 0.0 && rad.is_finite()).then_some(rad)
}

/// The length unit a representation context assigns, if any.
fn context_unit(index: &Index<'_>, ctx: u64) -> Result<Option<Unit>, StepError> {
    let Some(r) = index.get(ctx)?.part("GLOBAL_UNIT_ASSIGNED_CONTEXT") else {
        return Ok(None);
    };
    for u in ref_list(ctx, r, 0)? {
        if index.get(u)?.part("LENGTH_UNIT").is_some() {
            return length_unit(index, u, 0).map(Some);
        }
    }
    Ok(None)
}

fn length_unit(index: &Index<'_>, id: u64, depth: usize) -> Result<Unit, StepError> {
    if depth > MAX_UNIT_DEPTH {
        return Err(StepError::Malformed {
            id: Some(id),
            message: "the unit is defined through too many other units".into(),
        });
    }
    let inst = index.get(id)?;
    let unsupported = |what: String| StepError::UnitsUnsupported { id, what };
    if let Some(si) = inst.part("SI_UNIT") {
        // A complex instance lists (prefix, name); a simple one starts with the derived
        // dimensions (`*`).
        let a = args(si);
        let (prefix, name) = match a {
            [.., p, n] => (p, n),
            _ => return Err(malformed(id, si, 1, "a unit name")),
        };
        if !matches!(name, Parameter::Enumeration(n) if n == "METRE") {
            return Err(unsupported(format!("{name:?}")));
        }
        let mm_per_unit = match prefix {
            Parameter::Unset | Parameter::Derived => 1e3,
            Parameter::Enumeration(p) => match p.as_str() {
                "KILO" => 1e6,
                "HECTO" => 1e5,
                "DECA" => 1e4,
                "DECI" => 1e2,
                "CENTI" => 1e1,
                "MILLI" => 1.0,
                "MICRO" => 1e-3,
                "NANO" => 1e-6,
                other => return Err(unsupported(format!("{other} METRE"))),
            },
            _ => return Err(malformed(id, si, 0, "a prefix")),
        };
        return Ok(Unit {
            family: Units::Millimetres,
            scale: mm_per_unit,
        });
    }
    if let Some(cb) = inst.part("CONVERSION_BASED_UNIT") {
        let a = args(cb);
        let (name, factor) = match a {
            [.., n, Parameter::Ref(Name::Entity(f))] => (n, *f),
            _ => return Err(malformed(id, cb, 1, "a reference to the conversion factor")),
        };
        let m = index.get(factor)?;
        let mr = m
            .part("LENGTH_MEASURE_WITH_UNIT")
            .filter(|r| args(r).len() == 2)
            .or_else(|| m.part("MEASURE_WITH_UNIT"))
            .ok_or_else(|| StepError::Malformed {
                id: Some(factor),
                message: format!("{} is not a length measure with unit", m.name()),
            })?;
        let value = arg_real(factor, mr, 0)?;
        let base = length_unit(index, arg_ref(factor, mr, 1)?, depth + 1)?;
        let scale = value * base.scale;
        let near = |x: f64| (scale - x).abs() <= 1e-9 * x;
        let family = if near(25.4) || near(304.8) {
            Units::Inches
        } else if [
            1e-6, 1e-5, 1e-4, 1e-3, 1e-2, 0.1, 1.0, 10.0, 100.0, 1e3, 1e4, 1e5, 1e6,
        ]
        .into_iter()
        .any(near)
        {
            Units::Millimetres
        } else {
            return Err(unsupported(format!("{name:?} ({scale} mm)")));
        };
        if scale <= 0.0 || !scale.is_finite() {
            return Err(unsupported(format!("{name:?}")));
        }
        return Ok(Unit { family, scale });
    }
    Err(unsupported(inst.name()))
}

// ---- bounds ----

/// The boxes the mesh is checked against, in the file's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Bounds {
    /// Every vertex of the solids' faces.
    pub vertices: Aabb3,
    /// A box that holds every face: the edges' curves and the curved surfaces.
    pub upper: Aabb3,
}

fn grow(b: Option<Aabb3>, c: Aabb3) -> Aabb3 {
    match b {
        Some(b) => Aabb3 {
            min: b.min.min(c.min),
            max: b.max.max(c.max),
        },
        None => c,
    }
}

fn point_box(p: Vec3) -> Aabb3 {
    Aabb3 { min: p, max: p }
}

fn cube(center: Vec3, half: Vec3) -> Aabb3 {
    Aabb3 {
        min: center - half,
        max: center + half,
    }
}

pub(super) fn bounds(index: &Index<'_>, part: &Part) -> Result<Bounds, StepError> {
    let mut vertices: Option<Aabb3> = None;
    let mut upper: Option<Aabb3> = None;
    let mut seen_edges = BTreeSet::new();
    let mut seen_surfaces = BTreeSet::new();
    for solid in &part.solids {
        for &f in &solid.faces {
            let (fid, fr) = face_record(index, f)?;
            let surface = arg_ref(fid, fr, 2)?;
            if seen_surfaces.insert(surface)
                && let Some(b) = surface_bound(index, surface)?
            {
                upper = Some(grow(upper, b));
            }
            for bound in ref_list(fid, fr, 1)? {
                let bi = index.get(bound)?;
                let br = bi
                    .simple("FACE_OUTER_BOUND")
                    .or_else(|| bi.simple("FACE_BOUND"))
                    .ok_or_else(|| StepError::Unsupported {
                        id: Some(bound),
                        what: format!("the face bound {}", bi.name()),
                    })?;
                let lp = arg_ref(bound, br, 1)?;
                let li = index.get(lp)?;
                if let Some(vl) = li.simple("VERTEX_LOOP") {
                    let p = vertex_point(index, arg_ref(lp, vl, 1)?)?;
                    vertices = Some(grow(vertices, point_box(p)));
                    upper = Some(grow(upper, point_box(p)));
                    continue;
                }
                let el = li
                    .simple("EDGE_LOOP")
                    .ok_or_else(|| StepError::Unsupported {
                        id: Some(lp),
                        what: format!("the loop {}", li.name()),
                    })?;
                for oe in ref_list(lp, el, 1)? {
                    let oi = index.get(oe)?;
                    let edge = match oi.simple("ORIENTED_EDGE") {
                        Some(o) => arg_ref(oe, o, 3)?,
                        None => oe,
                    };
                    if !seen_edges.insert(edge) {
                        continue;
                    }
                    let ei = index.get(edge)?;
                    let er = ei
                        .simple("EDGE_CURVE")
                        .ok_or_else(|| StepError::Unsupported {
                            id: Some(edge),
                            what: format!("the edge {}", ei.name()),
                        })?;
                    let a = vertex_point(index, arg_ref(edge, er, 1)?)?;
                    let b = vertex_point(index, arg_ref(edge, er, 2)?)?;
                    let ends = grow(Some(point_box(a)), point_box(b));
                    vertices = Some(grow(vertices, ends));
                    let curve = curve_bound(index, arg_ref(edge, er, 3)?, 0)?;
                    upper = Some(grow(upper, curve.unwrap_or(ends)));
                    // A curve's bound need not hold the edge's vertices within rounding.
                    upper = Some(grow(upper, ends));
                }
            }
        }
    }
    match (vertices, upper) {
        (Some(vertices), Some(upper)) => Ok(Bounds { vertices, upper }),
        _ => Err(StepError::Malformed {
            id: None,
            message: "the solid has no vertices".into(),
        }),
    }
}

pub(super) fn point(index: &Index<'_>, id: u64) -> Result<Vec3, StepError> {
    let inst = index.get(id)?;
    let r = inst
        .simple("CARTESIAN_POINT")
        .ok_or_else(|| StepError::Malformed {
            id: Some(id),
            message: format!("{} is not a CARTESIAN_POINT", inst.name()),
        })?;
    match arg_list(id, r, 1)? {
        [x, y, z] => match (as_real(x), as_real(y), as_real(z)) {
            (Some(x), Some(y), Some(z)) => Ok(Vec3::new(x, y, z)),
            _ => Err(malformed(id, r, 1, "three finite coordinates")),
        },
        _ => Err(malformed(id, r, 1, "three coordinates")),
    }
}

pub(super) fn vertex_point(index: &Index<'_>, id: u64) -> Result<Vec3, StepError> {
    let inst = index.get(id)?;
    let r = inst
        .simple("VERTEX_POINT")
        .ok_or_else(|| StepError::Unsupported {
            id: Some(id),
            what: format!("the vertex {}", inst.name()),
        })?;
    point(index, arg_ref(id, r, 1)?)
}

/// A unit direction, `None` when the attribute is omitted.
pub(super) fn direction(index: &Index<'_>, p: &Parameter) -> Result<Option<Vec3>, StepError> {
    let Some(id) = as_ref(p) else {
        return Ok(None);
    };
    let inst = index.get(id)?;
    let r = inst
        .simple("DIRECTION")
        .ok_or_else(|| StepError::Malformed {
            id: Some(id),
            message: format!("{} is not a DIRECTION", inst.name()),
        })?;
    let v = match arg_list(id, r, 1)? {
        [x, y, z] => match (as_real(x), as_real(y), as_real(z)) {
            (Some(x), Some(y), Some(z)) => Vec3::new(x, y, z),
            _ => return Err(malformed(id, r, 1, "three finite ratios")),
        },
        _ => return Err(malformed(id, r, 1, "three ratios")),
    };
    let len = v.dot(v).sqrt();
    if !(len > 0.0 && len.is_finite()) {
        return Err(malformed(id, r, 1, "a non-zero direction"));
    }
    Ok(Some(v * (1.0 / len)))
}

/// The location and axis of an `AXIS2_PLACEMENT_3D` or `AXIS1_PLACEMENT` (axis default +Z).
pub(super) fn placement(index: &Index<'_>, id: u64) -> Result<(Vec3, Vec3), StepError> {
    let inst = index.get(id)?;
    let r = inst
        .simple("AXIS2_PLACEMENT_3D")
        .or_else(|| inst.simple("AXIS1_PLACEMENT"))
        .ok_or_else(|| StepError::Unsupported {
            id: Some(id),
            what: format!("the placement {}", inst.name()),
        })?;
    let loc = point(index, arg_ref(id, r, 1)?)?;
    let axis = match args(r).get(2) {
        Some(p) => direction(index, p)?,
        None => None,
    };
    Ok((loc, axis.unwrap_or(Vec3::new(0.0, 0.0, 1.0))))
}

/// The box of a circle of radius `r` about `axis` (its half extent along each coordinate).
fn disc(center: Vec3, axis: Vec3, r: f64) -> Aabb3 {
    let h = |n: f64| r.abs() * (1.0 - n * n).max(0.0).sqrt();
    cube(center, Vec3::new(h(axis.x), h(axis.y), h(axis.z)))
}

fn points_box(index: &Index<'_>, ids: impl IntoIterator<Item = u64>) -> Result<Aabb3, StepError> {
    let mut b: Option<Aabb3> = None;
    for id in ids {
        b = Some(grow(b, point_box(point(index, id)?)));
    }
    b.ok_or(StepError::Malformed {
        id: None,
        message: "a curve or surface without control points".into(),
    })
}

fn positive_weights(id: u64, r: &Record) -> Result<(), StepError> {
    let mut weights = Vec::new();
    fn reals(p: &Parameter, out: &mut Vec<Option<f64>>) {
        match p {
            Parameter::List(v) => v.iter().for_each(|q| reals(q, out)),
            other => out.push(as_real(other)),
        }
    }
    reals(arg(id, r, 0)?, &mut weights);
    if weights.iter().all(|w| w.is_some_and(|w| w > 0.0)) {
        Ok(())
    } else {
        Err(StepError::Unsupported {
            id: Some(id),
            what: "a rational B-spline with a weight that is not positive".into(),
        })
    }
}

/// A box that holds the curve's points, or `None` for a line (whose edge is the segment
/// between its vertices).
fn curve_bound(index: &Index<'_>, id: u64, depth: usize) -> Result<Option<Aabb3>, StepError> {
    if depth > MAX_CURVE_DEPTH {
        return Err(StepError::TooLarge {
            what: "levels of curves defined by curves",
            limit: MAX_CURVE_DEPTH,
        });
    }
    let inst = index.get(id)?;
    if let Inst::Simple(r) = inst {
        match r.name.as_str() {
            "LINE" => return Ok(None),
            "CIRCLE" => {
                let (c, n) = placement(index, arg_ref(id, r, 1)?)?;
                return Ok(Some(disc(c, n, arg_real(id, r, 2)?)));
            }
            "ELLIPSE" => {
                let (c, n) = placement(index, arg_ref(id, r, 1)?)?;
                let a = arg_real(id, r, 2)?.abs().max(arg_real(id, r, 3)?.abs());
                return Ok(Some(disc(c, n, a)));
            }
            "B_SPLINE_CURVE_WITH_KNOTS"
            | "BEZIER_CURVE"
            | "UNIFORM_CURVE"
            | "QUASI_UNIFORM_CURVE" => {
                return points_box(index, ref_list(id, r, 2)?).map(Some);
            }
            "POLYLINE" => return points_box(index, ref_list(id, r, 1)?).map(Some),
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" | "TRIMMED_CURVE" => {
                let inner = arg_ref(id, r, 1)?;
                return curve_bound(index, inner, depth + 1);
            }
            _ => {}
        }
    }
    if let Some(b) = inst.part("B_SPLINE_CURVE") {
        if let Some(w) = inst.part("RATIONAL_B_SPLINE_CURVE") {
            positive_weights(id, w)?;
        }
        return points_box(index, ref_list(id, b, 1)?).map(Some);
    }
    Err(StepError::Unsupported {
        id: Some(id),
        what: format!("the curve {} (in the bounding-box check)", inst.name()),
    })
}

/// A box that holds the surface where faces on it can reach beyond their edges, or `None` for
/// a ruled surface (plane, cylinder, cone, extrusion, a line revolved), whose faces cannot.
fn surface_bound(index: &Index<'_>, id: u64) -> Result<Option<Aabb3>, StepError> {
    let inst = index.get(id)?;
    if let Inst::Simple(r) = inst {
        match r.name.as_str() {
            "PLANE" | "CYLINDRICAL_SURFACE" | "CONICAL_SURFACE" | "SURFACE_OF_LINEAR_EXTRUSION" => {
                return Ok(None);
            }
            "SPHERICAL_SURFACE" => {
                let (c, _) = placement(index, arg_ref(id, r, 1)?)?;
                let rad = arg_real(id, r, 2)?.abs();
                return Ok(Some(cube(c, Vec3::new(rad, rad, rad))));
            }
            "TOROIDAL_SURFACE" => {
                let (c, _) = placement(index, arg_ref(id, r, 1)?)?;
                let rad = arg_real(id, r, 2)?.abs() + arg_real(id, r, 3)?.abs();
                return Ok(Some(cube(c, Vec3::new(rad, rad, rad))));
            }
            "B_SPLINE_SURFACE_WITH_KNOTS"
            | "BEZIER_SURFACE"
            | "UNIFORM_SURFACE"
            | "QUASI_UNIFORM_SURFACE" => {
                return surface_points(index, id, r, 3).map(Some);
            }
            "SURFACE_OF_REVOLUTION" => {
                let Some(curve) = curve_bound(index, arg_ref(id, r, 1)?, 0)? else {
                    return Ok(None);
                };
                let (o, n) = placement(index, arg_ref(id, r, 2)?)?;
                return Ok(Some(revolved(curve, o, n)));
            }
            _ => {}
        }
    }
    if let Some(b) = inst.part("B_SPLINE_SURFACE") {
        if let Some(w) = inst.part("RATIONAL_B_SPLINE_SURFACE") {
            positive_weights(id, w)?;
        }
        return surface_points(index, id, b, 2).map(Some);
    }
    Err(StepError::Unsupported {
        id: Some(id),
        what: format!("the surface {} (in the bounding-box check)", inst.name()),
    })
}

/// The box of a B-spline surface's control points (a list of lists at attribute `i`).
fn surface_points(index: &Index<'_>, id: u64, r: &Record, i: usize) -> Result<Aabb3, StepError> {
    let mut ids = Vec::new();
    for row in arg_list(id, r, i)? {
        let Parameter::List(row) = row else {
            return Err(malformed(id, r, i, "a list of lists"));
        };
        for p in row {
            ids.push(as_ref(p).ok_or_else(|| malformed(id, r, i, "a list of references"))?);
        }
    }
    points_box(index, ids)
}

/// A box that holds `b` revolved about the axis through `o` along the unit vector `n`: the
/// cylinder of the farthest corner's radius between the corners' extremes along the axis
/// (distance from the axis is convex, so a box's farthest point is a corner).
fn revolved(b: Aabb3, o: Vec3, n: Vec3) -> Aabb3 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut radius: f64 = 0.0;
    for k in 0..8 {
        let c = Vec3::new(
            if k & 1 == 0 { b.min.x } else { b.max.x },
            if k & 2 == 0 { b.min.y } else { b.max.y },
            if k & 4 == 0 { b.min.z } else { b.max.z },
        );
        let t = (c - o).dot(n);
        let radial = c - (o + n * t);
        lo = lo.min(t);
        hi = hi.max(t);
        radius = radius.max(radial.dot(radial).sqrt());
    }
    grow(
        Some(disc(o + n * lo, n, radius)),
        disc(o + n * hi, n, radius),
    )
}
