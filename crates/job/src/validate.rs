//! Job validation: every problem, each with a JSON pointer.

use crate::DataError;
use crate::Machine;
use crate::error::code;
use crate::error::ptr;
use crate::job::*;
use crate::machine::check_id;
use pathcraft_geom::m;
use pathcraft_tool::Laser;
use pathcraft_tool::Tool;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

mod links;
mod region;
mod turning;
pub use links::OpAt;

/// The most characters of an engraved text (`geometry.text.content`).
pub const MAX_TEXT_CHARS: usize = 4_096;
/// The largest cap height and letter spacing of an engraved text (mm).
pub const MAX_TEXT_MM: f64 = 1_000.0;

/// The most characters of a library's name, a tool's group and a job's library reference
/// (D119).
pub const MAX_NAME_CHARS: usize = 128;
/// The most tool libraries a job lists (D119).
pub const MAX_JOB_LIBRARIES: usize = 64;

/// A library's name or a tool's group (`what`) that is blank, starts or ends with white space,
/// is longer than [`MAX_NAME_CHARS`] or holds a control character (a name is one line of a
/// list). Names are compared as they are written: `Shop` and `shop` are two names.
pub(crate) fn name_problem(at: String, name: &str, what: &str) -> Option<DataError> {
    let chars = name.chars().count();
    let msg = if name.trim().is_empty() {
        format!("an empty {what}; leave the field out instead")
    } else if name.trim() != name {
        format!("a {what} does not start or end with a space")
    } else if chars > MAX_NAME_CHARS {
        format!("{chars} characters; a {what} has at most {MAX_NAME_CHARS}")
    } else {
        let c = name.chars().find(|c| c.is_control())?;
        format!("the control character {c:?}: a {what} is one line")
    };
    Some(DataError::at(code::INVALID_VALUE, at, msg))
}

struct Errors(Vec<DataError>);

impl Errors {
    fn push(&mut self, code: &'static str, at: String, msg: impl Into<String>) {
        self.0.push(DataError::at(code, at, msg));
    }

    fn invalid(&mut self, at: String, msg: impl Into<String>) {
        self.push(code::INVALID_VALUE, at, msg);
    }

    fn id(&mut self, at: String, id: &str, seen: &mut BTreeSet<String>, what: &str) {
        if let Err(m) = check_id(id) {
            self.invalid(at, m);
        } else if !seen.insert(id.to_owned()) {
            self.push(
                code::DUPLICATE_ID,
                at,
                format!("{what} id `{id}` is used twice"),
            );
        }
    }

    fn positive(&mut self, at: String, v: f64) {
        if !(v.is_finite() && v > 0.0) {
            self.invalid(at, format!("must be above 0, is {v}"));
        }
    }

    fn non_negative(&mut self, at: String, v: f64) {
        if !(v.is_finite() && v >= 0.0) {
            self.invalid(at, format!("must not be negative, is {v}"));
        }
    }

    fn angle(&mut self, at: String, v: f64) {
        if !(v > 0.0 && v <= 90.0) {
            self.invalid(
                at,
                format!("must be above 0 and at most 90 degrees, is {v}"),
            );
        }
    }

    fn box_(&mut self, at: &str, min: [f64; 3], max: [f64; 3]) {
        if (0..3).any(|i| min.get(i) >= max.get(i)) {
            self.invalid(
                ptr(at, "max"),
                format!("{max:?} is not above min {min:?} on every axis"),
            );
        }
    }
}

/// Whether two turns in degrees are the same up to full turns (within 1e-9°).
/// The largest index angle (degrees, either sign): a thousand turns, far beyond any program and
/// well inside the kinematics' own bound.
pub const MAX_INDEX_DEG: f64 = 360_000.0;

fn same_turn(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    d <= 1e-9 || 360.0 - d <= 1e-9
}

fn det3(m: [[f64; 3]; 3]) -> f64 {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
}

/// `holder[1].z0` -> `holder/1/z0`, `cutter.d` -> `cutter/d`.
fn field_pointer(base: &str, field: &str) -> String {
    let tokens = field.replace(']', "").replace(['[', '.'], "/");
    tokens.split('/').fold(base.to_owned(), |p, t| ptr(&p, t))
}

/// The problems of one tool entry at `at` (in a job or a tool library): its physical data, its
/// T number and its feed presets. Ids and the uniqueness of T numbers are the caller's: a
/// job's T numbers are unique ([`Job::validate`], `duplicate_id`), a library's need not be.
pub(crate) fn tool_problems(at: &str, tool: &Tool, presets: &[FeedPreset]) -> Vec<DataError> {
    let mut e = Errors(Vec::new());
    let tool_at = ptr(at, "tool");
    if let Err(te) = tool.validate() {
        e.invalid(field_pointer(&tool_at, &te.field), te.message);
    }
    if tool.number == 0 {
        e.invalid(ptr(&tool_at, "number"), "T numbers start at 1");
    }
    // The tool's default preset, the one without a material (M2h.1): at most one.
    let mut default_at: Option<usize> = None;
    for (j, p) in presets.iter().enumerate() {
        let pa = ptr(&ptr(at, "presets"), j);
        if p.material.is_none() {
            match default_at {
                Some(first) => e.push(
                    code::INVALID_VALUE,
                    ptr(&pa, "material"),
                    format!(
                        "preset {first} is already the tool's default (a preset without a \
                         material); a tool has at most one, so give this one a material"
                    ),
                ),
                None => default_at = Some(j),
            }
        }
        for (f, v) in [
            ("rpm", p.rpm),
            ("cut", p.cut),
            ("plunge", p.plunge),
            ("step_down", p.step_down),
            ("step_over", p.step_over),
        ] {
            e.positive(ptr(&pa, f), v);
        }
    }
    e.0
}

/// The problem of a laser's data, if any, located below `at` (the entry holding `laser`).
pub(crate) fn laser_problem(at: &str, laser: &Laser) -> Option<DataError> {
    let le = laser.validate().err()?;
    Some(DataError::at(
        code::INVALID_VALUE,
        ptr(&ptr(at, "laser"), &le.field),
        le.message,
    ))
}

/// Checks an id at `at`: its form, and that `seen` does not hold it yet.
pub(crate) fn id_problem(
    at: String,
    id: &str,
    seen: &mut BTreeSet<String>,
    what: &str,
) -> Option<DataError> {
    let mut e = Errors(Vec::new());
    e.id(at, id, seen, what);
    e.0.pop()
}

impl Job {
    pub fn validate(&self, machines: &BTreeMap<String, Machine>) -> Vec<DataError> {
        let mut e = Errors(Vec::new());
        if self.schema != JOB_SCHEMA {
            e.push(
                code::SCHEMA_VERSION,
                "/schema".into(),
                format!("expected `{JOB_SCHEMA}`, found `{}`", self.schema),
            );
        }
        let machine = match &self.machine {
            MachineSel::Inline(m) => {
                e.0.extend(m.validate("/machine/inline"));
                Some(m.as_ref())
            }
            MachineSel::Ref { id } => {
                let m = machines.get(id);
                if m.is_none() {
                    e.push(
                        code::UNKNOWN_REFERENCE,
                        "/machine/ref/id".into(),
                        format!("no machine `{id}` in the machine library"),
                    );
                }
                m
            }
        };

        if self.libraries.len() > MAX_JOB_LIBRARIES {
            e.push(
                code::TOO_LARGE,
                "/libraries".into(),
                format!(
                    "{} libraries; a job uses at most {MAX_JOB_LIBRARIES}",
                    self.libraries.len()
                ),
            );
        } else {
            let mut names = BTreeSet::new();
            for (i, name) in self.libraries.iter().enumerate() {
                let at = ptr("/libraries", i);
                if let Some(p) = name_problem(at.clone(), name, "library name") {
                    e.0.push(p);
                } else if !names.insert(name.as_str()) {
                    e.push(
                        code::DUPLICATE_ID,
                        at,
                        format!("the library `{name}` is listed twice"),
                    );
                }
            }
        }

        let mut tool_ids = BTreeSet::new();
        let mut numbers = BTreeSet::new();
        for (i, t) in self.tools.iter().enumerate() {
            let at = ptr("/tools", i);
            e.id(ptr(&at, "id"), &t.id, &mut tool_ids, "tool");
            e.0.extend(tool_problems(&at, &t.tool, &t.presets));
            // A library the job does not list is allowed: it may be missing here (D119).
            if let Some(name) = &t.library {
                e.0.extend(name_problem(ptr(&at, "library"), name, "library name"));
            }
            if let Some(id) = &t.library_id {
                let id_at = ptr(&at, "library_id");
                if let Err(m) = check_id(id) {
                    e.invalid(id_at, m);
                } else if t.library.is_none() {
                    e.invalid(id_at, "a library tool id needs the `library` it is in");
                } else if *id == t.id {
                    e.invalid(
                        id_at,
                        "the library tool's id is the tool's own; leave the field out instead",
                    );
                }
            }
            let tool_at = ptr(&at, "tool");
            if t.tool.number != 0 && !numbers.insert(t.tool.number) {
                e.push(
                    code::DUPLICATE_ID,
                    ptr(&tool_at, "number"),
                    format!("T{} is used twice", t.tool.number),
                );
            }
        }

        // Lasers share the tools' id space: an operation's `tool` names either.
        for (i, l) in self.lasers.iter().enumerate() {
            let at = ptr("/lasers", i);
            e.id(ptr(&at, "id"), &l.id, &mut tool_ids, "tool");
            e.0.extend(laser_problem(&at, &l.laser));
        }

        let mut part_ids = BTreeSet::new();
        for (i, p) in self.parts.iter().enumerate() {
            let at = ptr("/parts", i);
            e.id(ptr(&at, "id"), &p.id, &mut part_ids, "part");
            self.check_source(&mut e, &ptr(&at, "source"), &p.source);
            let lin = p.transform.map(|r| [r[0], r[1], r[2]]);
            // A negative determinant mirrors the part (D43); the engine then reverses triangle
            // winding and arc direction, so the placed part stays a valid solid or drawing.
            if !(det3(lin).is_finite() && det3(lin) != 0.0) {
                e.invalid(
                    ptr(&at, "transform"),
                    "the linear part must be invertible (its determinant is zero, so the part would collapse)",
                );
            }
            // A page is a drawing's (M2m.13); a solid has none.
            if p.anchor.is_page() && !matches!(p.source.format, PartFormat::Dxf | PartFormat::Svg) {
                e.invalid(
                    ptr(&at, "anchor"),
                    "only a drawing (DXF or SVG) has a page; anchor a solid at a point of its box",
                );
            }
            if let Some(turns) = &p.nest_rotations {
                let ra = ptr(&at, "nest_rotations");
                if turns.is_empty() {
                    e.invalid(
                        ra.clone(),
                        "give at least one turn (`[0]` keeps the part as it lies), or leave the field out to allow any",
                    );
                }
                for (k, v) in turns.iter().enumerate() {
                    if !v.is_finite() {
                        e.invalid(ptr(&ra, k), "must be finite");
                    }
                }
            }
        }

        let mut setup_ids = BTreeSet::new();
        let mut op_ids = BTreeSet::new();
        let mut instance_ids = BTreeSet::new();
        for (i, s) in self.setups.iter().enumerate() {
            let at = ptr("/setups", i);
            e.id(ptr(&at, "id"), &s.id, &mut setup_ids, "setup");
            self.check_setup(&mut e, &at, s);
            self.check_rotary(&mut e, i, s, machine);
            if let Some(n) = &s.nesting {
                self.check_nesting(&mut e, &at, s, n, &mut instance_ids);
            }
            for (j, op) in s.operations.iter().enumerate() {
                let oa = ptr(&ptr(&at, "operations"), j);
                e.id(ptr(&oa, "id"), &op.id, &mut op_ids, "operation");
                self.check_operation(&mut e, &oa, op, machine);
                self.check_indexed(&mut e, &oa, s, op, machine);
                self.check_turning(&mut e, &oa, s, op, machine);
                self.isolation_top(&mut e, &oa, s, op);
            }
            self.check_setup_heads(&mut e, &at, s);
        }
        self.check_links(&mut e);
        e.0
    }

    fn check_source(&self, e: &mut Errors, at: &str, s: &PartSource) {
        if s.path.is_empty() {
            e.invalid(ptr(at, "path"), "empty");
        }
        if s.sha256.len() != 64
            || !s
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            e.invalid(ptr(at, "sha256"), "must be 64 lower-case hex digits");
        }
    }

    /// The nesting `n` of setup `s` at `at`: its parameters and regions, and every instance's
    /// id, part and placement. Whether an instance lies on the stock needs the part's
    /// geometry, so the engine checks it when it places the instances (`job.run`).
    fn check_nesting(
        &self,
        e: &mut Errors,
        at: &str,
        s: &Setup,
        n: &Nesting,
        ids: &mut BTreeSet<String>,
    ) {
        let na = ptr(at, "nesting");
        e.non_negative(ptr(&na, "gap"), n.gap);
        for (field, regions) in [("keep_outs", &n.keep_outs), ("flaws", &n.flaws)] {
            for (k, r) in regions.iter().enumerate() {
                let ba = ptr(&ptr(&ptr(&ptr(&na, field), k), "shape"), "box");
                match r.shape {
                    FixtureShape::Box { min, max } => {
                        for (name, v) in [("min", min), ("max", max)] {
                            if !v.iter().all(|x| x.is_finite()) {
                                e.invalid(ptr(&ba, name), format!("{v:?} is not finite"));
                            }
                        }
                        e.box_(&ba, min, max);
                    }
                }
            }
        }
        let ia = ptr(&na, "instances");
        if n.instances.len() > MAX_INSTANCES {
            e.push(
                code::TOO_LARGE,
                ia.clone(),
                format!(
                    "{} instances; a setup holds at most {MAX_INSTANCES}",
                    n.instances.len()
                ),
            );
        }
        if !n.instances.is_empty()
            && let StockShape::FromPart { .. } = s.stock.shape
        {
            e.push(
                code::UNSUPPORTED,
                ptr(&ptr(&ptr(at, "stock"), "shape"), "from_part"),
                "instances are placed on a stock of a given size; give the stock as a `box`",
            );
        }
        for (k, inst) in n.instances.iter().enumerate() {
            let at = ptr(&ia, k);
            e.id(ptr(&at, "id"), &inst.id, ids, "instance");
            let part = self.part(&inst.part);
            if part.is_none() {
                e.push(
                    code::UNKNOWN_REFERENCE,
                    ptr(&at, "part"),
                    format!("no part `{}`", inst.part),
                );
            }
            let pa = ptr(&at, "placement");
            let p = &inst.placement;
            let offset_ok = p.offset.iter().all(|x| x.is_finite());
            if !offset_ok {
                e.invalid(ptr(&pa, "offset"), format!("{:?} is not finite", p.offset));
            }
            let len2: f64 = p.axis.iter().map(|x| x * x).sum();
            // NaN fails the comparison's negation, so it is refused too.
            let unit = (len2 - 1.0).abs() <= 1e-9;
            if !unit {
                e.invalid(
                    ptr(&pa, "axis"),
                    format!("{:?} is not a unit vector", p.axis),
                );
            } else if p.axis != [0.0, 0.0, 1.0] {
                e.push(
                    code::UNSUPPORTED_AXIS_MODE,
                    ptr(&pa, "axis"),
                    "this build places instances about +Z only",
                );
            } else if offset_ok {
                let along: f64 = p.offset.iter().zip(&p.axis).map(|(o, a)| o * a).sum();
                if along != 0.0 {
                    e.invalid(
                        ptr(&pa, "offset"),
                        format!(
                            "{:?} moves the instance {along} mm along the axis; a placement \
                             moves a part in the plane of the stock only",
                            p.offset
                        ),
                    );
                }
            }
            if !p.rotation_deg.is_finite() {
                e.invalid(ptr(&pa, "rotation_deg"), "must be finite");
            } else if let Some(turns) = part.and_then(|q| q.nest_rotations.as_ref())
                && !turns.iter().any(|t| same_turn(*t, p.rotation_deg))
            {
                e.invalid(
                    ptr(&pa, "rotation_deg"),
                    format!(
                        "{} is not one of the turns part `{}` allows ({turns:?}, `nest_rotations`)",
                        p.rotation_deg, inst.part
                    ),
                );
            }
        }
        // An index names a curve or region of the part's file; which instance's it means
        // with several instances is not defined, so it is refused, never guessed (rule 2).
        for (j, op) in s.operations.iter().enumerate() {
            let Some(part) = self.operation_part(op) else {
                continue;
            };
            if op.geometry.select != Selection::All && s.instances_of(part).nth(1).is_some() {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&ptr(&ptr(&ptr(at, "operations"), j), "geometry"), "select"),
                    format!(
                        "part `{part}` has several instances in this setup; a selection by \
                         index over several instances is not implemented, use `all`"
                    ),
                );
            }
        }
    }

    /// A setup's operations work with one head, and a laser setup with one laser: its program
    /// runs on the controller in one mode (GRBL's laser mode for a laser, off for a spindle),
    /// and the oracle judges it as one laser's (oracle.md §2b) or as a cutter's. Mixing them in
    /// a setup is not implemented; the first operation that differs is `unsupported`.
    fn check_setup_heads(&self, e: &mut Errors, at: &str, s: &Setup) {
        let Some(first) = s.operations.first() else {
            return;
        };
        let head = first.kind.head();
        for (j, op) in s.operations.iter().enumerate().skip(1) {
            let oa = ptr(&ptr(at, "operations"), j);
            if op.kind.head() != head {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&oa, "kind"),
                    format!(
                        "operation `{}` is a {} and operation `{}` a {}; spindle and laser \
                         operations in one setup are not implemented, put them in setups of \
                         their own",
                        op.id,
                        op.kind.head().operation_name(),
                        first.id,
                        head.operation_name()
                    ),
                );
                return;
            }
            if head == crate::Head::Laser && op.tool != first.tool {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&oa, "tool"),
                    format!(
                        "operation `{}` burns with laser `{}` and operation `{}` with `{}`; one \
                         laser per setup is implemented, put them in setups of their own",
                        op.id, op.tool, first.id, first.tool
                    ),
                );
                return;
            }
        }
    }

    /// An operation's `geometry.text` (D78): engraving only, into the stock top, without a part
    /// or a selection, and its fields in range.
    fn check_text(&self, e: &mut Errors, geo: &str, op: &Operation, t: &crate::Text) {
        let ta = ptr(geo, "text");
        match &op.kind {
            OpKind::Engrave(g) if g.onto.is_some() => e.push(
                code::UNSUPPORTED,
                ptr(&ta, "content"),
                "engraved text is engraved into the stock top; projecting it onto a part \
                 (`kind.engrave.onto`) is not implemented",
            ),
            OpKind::Engrave(_) => {}
            other => e.push(
                code::UNSUPPORTED,
                ta.clone(),
                format!("only `engrave` engraves text, not `{}`", other.name()),
            ),
        }
        if op.geometry.part.is_some() {
            e.invalid(
                ptr(geo, "part"),
                "engraved text reads no part; remove `part` or `text`",
            );
        }
        if op.geometry.select != Selection::All {
            e.invalid(
                ptr(geo, "select"),
                "engraved text is engraved whole; remove `select` or `text`",
            );
        }
        // `overlaps` beside it: an engraving reads no regions, which the overlaps check says.
        let chars = t.content.chars().count();
        if t.content.chars().all(char::is_whitespace) {
            e.invalid(ptr(&ta, "content"), "no character to engrave");
        } else if chars > MAX_TEXT_CHARS {
            e.invalid(
                ptr(&ta, "content"),
                format!("{chars} characters; at most {MAX_TEXT_CHARS}"),
            );
        } else if let Some(c) = t.content.chars().find(|c| c.is_control()) {
            e.invalid(
                ptr(&ta, "content"),
                format!("the control character {c:?}: the text is one line"),
            );
        }
        if t.font.is_empty()
            || t.font.len() > 64
            || !t
                .font
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            e.invalid(
                ptr(&ta, "font"),
                format!(
                    "`{}` is not a font file's stem: ASCII letters, digits, `-` and `_`, at \
                     most 64, without its extension",
                    t.font
                ),
            );
        }
        if !(t.size.is_finite() && t.size > 0.0 && t.size <= MAX_TEXT_MM) {
            e.invalid(
                ptr(&ta, "size"),
                format!(
                    "must be above 0 and at most {MAX_TEXT_MM} mm, is {}",
                    t.size
                ),
            );
        }
        if !(t.spacing.is_finite() && t.spacing.abs() <= MAX_TEXT_MM) {
            e.invalid(
                ptr(&ta, "spacing"),
                format!("must be within ±{MAX_TEXT_MM} mm, is {}", t.spacing),
            );
        }
        for (k, v) in t.at.iter().enumerate() {
            if !v.is_finite() {
                e.invalid(ptr(&ptr(&ta, "at"), k.to_string()), format!("is {v}"));
            }
        }
    }

    /// The id of the part an operation reads: its `geometry.part`, or the job's only part;
    /// none for engraved text (`geometry.text`, D78), which reads no part.
    pub fn operation_part<'a>(&'a self, op: &'a Operation) -> Option<&'a str> {
        if op.geometry.text.is_some() {
            return None;
        }
        match (&op.geometry.part, self.parts.as_slice()) {
            (Some(id), _) => Some(id.as_str()),
            (None, [only]) => Some(only.id.as_str()),
            _ => None,
        }
    }

    fn check_setup(&self, e: &mut Errors, at: &str, s: &Setup) {
        let shape = ptr(&ptr(at, "stock"), "shape");
        match &s.stock.shape {
            StockShape::Box { min, max } => e.box_(&ptr(&shape, "box"), *min, *max),
            // Cylinder stock goes with rotary workholding (`check_rotary`).
            StockShape::Cylinder { .. } => {}
            StockShape::FromPart { part, offset } => {
                let pa = ptr(&shape, "from_part");
                if self.part(part).is_none() {
                    e.push(
                        code::UNKNOWN_REFERENCE,
                        ptr(&pa, "part"),
                        format!("no part `{part}`"),
                    );
                }
                e.non_negative(ptr(&pa, "offset"), *offset);
            }
            StockShape::FromMesh { .. } => e.push(
                code::UNSUPPORTED,
                ptr(&shape, "from_mesh"),
                "stock from a mesh is not implemented yet (roadmap M4)",
            ),
        }

        let wcs = ptr(at, "wcs");
        let r = s.wcs.orientation;
        let orthonormal = (0..3).all(|i| {
            (0..3).all(|j| {
                let dot: f64 = (0..3).map(|k| r[i][k] * r[j][k]).sum();
                (dot - if i == j { 1.0 } else { 0.0 }).abs() <= 1e-9
            })
        }) && det3(r) > 0.0;
        if !orthonormal {
            e.invalid(
                ptr(&wcs, "orientation"),
                "must be a rotation (orthonormal, determinant +1)",
            );
        } else if r != crate::job::ROT_IDENTITY {
            // A turn about +Z keeps the tool axis; any other turn tilts it.
            if r[2] == [0.0, 0.0, 1.0] {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&wcs, "orientation"),
                    "a rotated workpiece frame is not implemented yet",
                );
            } else {
                e.push(
                    code::UNSUPPORTED_AXIS_MODE,
                    ptr(&wcs, "orientation"),
                    "a tilted workpiece frame needs a rotary axis (roadmap M6)",
                );
            }
        }
        if let WcsOrigin::PartPoint { part, .. } = &s.wcs.origin
            && self.part(part).is_none()
        {
            e.push(
                code::UNKNOWN_REFERENCE,
                ptr(&ptr(&ptr(&wcs, "origin"), "part_point"), "part"),
                format!("no part `{part}`"),
            );
        }

        if let Some(id) = &s.verify_part {
            let at = ptr(at, "verify_part");
            match self.part(id) {
                None => e.push(code::UNKNOWN_REFERENCE, at, format!("no part `{id}`")),
                Some(p)
                    if !matches!(
                        p.source.format,
                        PartFormat::Stl | PartFormat::Step | PartFormat::ThreeMf
                    ) =>
                {
                    e.push(
                        code::UNSUPPORTED,
                        at,
                        format!("part `{id}` is not a 3D part; verify_part names an STL, STEP or 3MF of the finished shape"),
                    )
                }
                Some(_) => {}
            }
        }
        let plain_z = matches!(s.workholding, Workholding::Table)
            && s.operations
                .iter()
                .all(|o| matches!(o.tool_axis, ToolAxis::Fixed(a) if a == [0.0, 0.0, 1.0]));
        if !s.verify_ignore.is_empty() && !plain_z {
            e.push(
                code::UNSUPPORTED_AXIS_MODE,
                ptr(at, "verify_ignore"),
                "declared regions lie in the workpiece XY plane and need a setup cut along +Z (roadmap M6)",
            );
        }
        for (i, r) in s.verify_ignore.iter().enumerate() {
            let ra = ptr(&ptr(at, "verify_ignore"), i);
            if let Some(top) = r.top
                && !top.is_finite()
            {
                e.invalid(
                    ptr(&ra, "top"),
                    format!("must be a finite height, is {top}"),
                );
            }
            let pa = ptr(&ra, "polygon");
            if let Some((j, p)) = r
                .polygon
                .iter()
                .enumerate()
                .find(|(_, p)| !(p[0].is_finite() && p[1].is_finite()))
            {
                e.invalid(ptr(&pa, j), format!("{p:?} is not a finite point"));
            } else if r.polygon.len() < 3 {
                e.invalid(
                    pa,
                    format!("{} point(s); a region has at least 3", r.polygon.len()),
                );
            } else if let Some(why) = region::problem(&r.polygon) {
                e.invalid(pa, why);
            }
        }
        for (i, f) in s.fixtures.iter().enumerate() {
            let fa = ptr(&ptr(at, "fixtures"), i);
            match f.shape {
                FixtureShape::Box { min, max } => e.box_(&ptr(&ptr(&fa, "shape"), "box"), min, max),
            }
        }
    }

    /// A profile's isolation passes (roadmap M5.9) at `ia`: 1 to [`MAX_ISOLATION_PASSES`]
    /// passes, an overlap in [0, 1), on the outside only (an inside or on profile has no
    /// copper around which to isolate), without tabs (the copper stays on the board, so a tab
    /// would hold nothing) and, with a cone cutter, without a lead-out (a cone leaves its cut
    /// straight up at feed: it cannot leave it by a rapid). Its `heights.top` is
    /// checked by `isolation_top`.
    fn isolation_fields(
        &self,
        e: &mut Errors,
        at: &str,
        ia: &str,
        p: &Profile,
        iso: &Isolation,
        op: &Operation,
    ) {
        if iso.passes == 0 || iso.passes > MAX_ISOLATION_PASSES {
            e.invalid(
                ptr(ia, "passes"),
                format!("from 1 to {MAX_ISOLATION_PASSES}, is {}", iso.passes),
            );
        }
        if !(iso.overlap.is_finite() && (0.0..1.0).contains(&iso.overlap)) {
            e.invalid(
                ptr(ia, "overlap"),
                format!("at least 0 and below 1, is {}", iso.overlap),
            );
        }
        if p.side != ProfileSide::Outside {
            e.invalid(
                ia.to_owned(),
                "isolation runs around the regions: it needs `side: outside`",
            );
        }
        if p.tabs.is_some() {
            e.invalid(
                ptr(&ptr(&ptr(at, "kind"), "profile"), "tabs"),
                "isolation leaves the copper on the board, so a tab holds nothing: remove \
                 `tabs`",
            );
        }
        let cone = self.tool(&op.tool).is_some_and(|t| {
            matches!(
                t.tool.cutter,
                pathcraft_tool::Cutter::Vbit { .. }
                    | pathcraft_tool::Cutter::Chamfer { .. }
                    | pathcraft_tool::Cutter::Engraver { .. }
            )
        });
        if cone && op.linking.lead_out.is_some() {
            e.push(
                code::UNSUPPORTED,
                ptr(&ptr(at, "linking"), "lead_out"),
                "isolation with a V-bit or an engraver leaves its cut straight up along the tool \
                 axis, at feed (a cone cannot leave it by a rapid); remove `lead_out`",
            );
        }
    }

    /// The `heights.top` of operation `op` at `at` in setup `s`, when it isolates with a V-bit
    /// or an engraver: such a cone meets the copper at the stock top, where it is widest, and
    /// its width is taken there, so a top is allowed only where it is the stock top (the
    /// strategy says the same). Where the stock top cannot be worked out from the job alone
    /// ([`Setup::stock_top_in_workpiece`]) a top is refused, the stricter rule, and the
    /// message says why.
    fn isolation_top(&self, e: &mut Errors, at: &str, s: &Setup, op: &Operation) {
        let (
            OpKind::Profile(Profile {
                isolation: Some(_), ..
            }),
            Some(top),
        ) = (&op.kind, op.heights.top)
        else {
            return;
        };
        let cone = self.tool(&op.tool).is_some_and(|t| {
            matches!(
                t.tool.cutter,
                pathcraft_tool::Cutter::Vbit { .. }
                    | pathcraft_tool::Cutter::Chamfer { .. }
                    | pathcraft_tool::Cutter::Engraver { .. }
            )
        });
        if !cone {
            return;
        }
        let at = ptr(&ptr(at, "heights"), "top");
        match s.stock_top_in_workpiece() {
            Some(st) if (top - st).abs() <= 1e-9 => {}
            Some(st) => e.push(
                code::UNSUPPORTED,
                at,
                format!(
                    "isolation with a V-bit or an engraver cuts into the stock top ({st}), where \
                     it meets the copper at its widest: a top of {top} is not supported; remove \
                     `heights.top`"
                ),
            ),
            None => e.push(
                code::UNSUPPORTED,
                at,
                "isolation with a V-bit or an engraver cuts into the stock top, which cannot be \
                 worked out from this setup's stock and origin alone (a stock from a part or a \
                 mesh, or a cylinder), so no `heights.top` is accepted: remove it",
            ),
        }
    }

    /// The shared fields V-carving at the operation `at` does not read: each would be dropped,
    /// so it is an error (rule 2). The path follows the medial axis at a depth that changes
    /// along it: a ramp or a helix has no level to end on, there is no waste side for a lead,
    /// and the walls are the bit's flanks, which an allowance cannot move apart.
    fn vcarve_fields(&self, e: &mut Errors, at: &str, op: &Operation) {
        let la = ptr(at, "linking");
        match op.linking.entry {
            Entry::Plunge => {}
            Entry::Ramp { .. } | Entry::Helix { .. } => e.push(
                code::UNSUPPORTED,
                ptr(&la, "entry"),
                "V-carving enters by plunging onto the centre line, at the depth the bit fits \
                 there (none at a sharp corner); `entry` does not apply to it: remove it",
            ),
        }
        for (name, lead) in [
            ("lead_in", &op.linking.lead_in),
            ("lead_out", &op.linking.lead_out),
        ] {
            if lead.is_some() {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&la, name),
                    format!(
                        "V-carving has no leads: the bit cuts both walls at once, with no waste \
                         side to lead from; remove `{name}`"
                    ),
                );
            }
        }
        let ha = ptr(at, "heights");
        for (name, v) in [
            ("allowance_xy", op.heights.allowance_xy),
            ("allowance_z", op.heights.allowance_z),
        ] {
            if v.is_some_and(|v| v != 0.0) {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&ha, name),
                    format!(
                        "V-carving cuts the drawn outline with the bit's flanks; leaving an \
                         allowance is not implemented: remove `{name}`"
                    ),
                );
            }
        }
    }

    /// Adaptive passes enter on their own (two vertical plunges, or a place free of
    /// material): a ramp or a helix at the operation `at` would be dropped, so it is an error
    /// (rule 2).
    fn adaptive_entry(&self, e: &mut Errors, at: &str, op: &Operation) {
        let why = "adaptive clearing enters closed material with two vertical plunges \
                   of its own, or where the tool is free of material, since a level move \
                   after a ramp or a helix cuts at full width";
        match op.linking.entry {
            Entry::Plunge => {}
            Entry::Ramp { .. } | Entry::Helix { .. } => e.push(
                code::UNSUPPORTED,
                ptr(&ptr(at, "linking"), "entry"),
                format!("{why}; `entry` does not apply to it: remove it"),
            ),
        }
    }

    /// Adaptive clearing's parameters at `aa` (`.../kind/adaptive`): the ranges the strategy
    /// plans within, the radii against the operation's tool when it has one.
    fn validate_adaptive(&self, e: &mut Errors, aa: &str, a: &Adaptive, op: &Operation) {
        let target = a.target_engagement_deg;
        let (lo, hi) = (ADAPTIVE_MIN_TARGET_DEG, ADAPTIVE_MAX_TARGET_DEG);
        let target_ok = target.is_finite() && (lo..=hi).contains(&target);
        if !target_ok {
            e.invalid(
                ptr(aa, "target_engagement_deg"),
                format!("must be from {lo} to {hi} degrees (180: a full slot), is {target}"),
            );
        }
        let s = a.stepover;
        if !(s.is_finite() && s > 0.0 && s <= ADAPTIVE_MAX_STEPOVER) {
            e.invalid(
                ptr(aa, "stepover"),
                format!(
                    "must be above 0 and at most {ADAPTIVE_MAX_STEPOVER} (a fraction of the \
                     diameter), is {s}"
                ),
            );
        } else if target_ok {
            // A straight pass at stepover s engages acos(1 - 2s); it must stay the headroom
            // below the target, or the passes alone would pass the plan's limit.
            let room = target - ADAPTIVE_STEPOVER_HEADROOM_DEG;
            let most = 0.5 * (1.0 - m::cos(m::deg_to_rad(room)));
            if s > most {
                let engages = m::acos((1.0 - 2.0 * s).max(-1.0)).to_degrees();
                e.invalid(
                    ptr(aa, "stepover"),
                    format!(
                        "a straight pass at a stepover of {s} engages {engages:.1}°, which \
                         leaves less than {ADAPTIVE_STEPOVER_HEADROOM_DEG}° below the target of \
                         {target}°; use a stepover of at most {:.3} or a larger target",
                        (most * 1000.0).floor() / 1000.0
                    ),
                );
            }
        }
        if let Some(v) = a.smoothing_radius {
            e.non_negative(ptr(aa, "smoothing_radius"), v);
        }
        let radius = self
            .tool(&op.tool)
            .map(|t| t.tool.effective_diameter() / 2.0)
            .filter(|r| r.is_finite() && *r > 0.0);
        for (name, v) in [
            ("corner_radius", a.corner_radius),
            ("loop_radius", a.loop_radius),
        ] {
            let Some(v) = v else { continue };
            let least = ADAPTIVE_MIN_RADIUS;
            if !(v.is_finite() && v >= least) {
                e.invalid(
                    ptr(aa, name),
                    format!("must be at least {least} mm, is {v}"),
                );
            } else if let Some(r) = radius
                && v > r
            {
                e.invalid(
                    ptr(aa, name),
                    format!("{v} mm is more than the tool radius {r} mm"),
                );
            }
        }
    }

    /// The fields of a laser operation (`laser_line`, `laser_fill`): the power within the
    /// laser's and the machine's range, the kind's own fields, and no field of a cutter's (a
    /// spindle speed, a depth, an allowance, a lead, a ramp or a keep-down link), which would
    /// be dropped (rule 2).
    fn check_laser_operation(
        &self,
        e: &mut Errors,
        at: &str,
        op: &Operation,
        machine: Option<&Machine>,
    ) {
        let kind = ptr(at, "kind");
        let power = match &op.kind {
            OpKind::LaserLine(l) => {
                let la = ptr(&kind, "laser_line");
                if l.passes == 0 {
                    e.invalid(ptr(&la, "passes"), "at least 1");
                }
                e.non_negative(ptr(&la, "focus_step"), l.focus_step);
                // Projected onto a 3D part (M5.15): that part, a focus tolerance, and no top
                // (the focus follows the part's surface).
                if let Some(onto) = &l.onto {
                    let oa = ptr(&la, "onto");
                    match self.part(&onto.part) {
                        None => e.push(
                            code::UNKNOWN_REFERENCE,
                            ptr(&oa, "part"),
                            format!("no part `{}`", onto.part),
                        ),
                        Some(p) if matches!(p.source.format, PartFormat::Dxf | PartFormat::Svg) => {
                            e.push(
                                code::UNSUPPORTED,
                                ptr(&oa, "part"),
                                format!(
                                    "part `{}` is a 2D drawing; a laser line is projected onto \
                                     a 3D part (STL, STEP or 3MF)",
                                    p.id
                                ),
                            );
                        }
                        Some(_) => {}
                    }
                    e.positive(ptr(&oa, "focus_tolerance"), onto.focus_tolerance);
                    if op.heights.top.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&ptr(at, "heights"), "top"),
                            "a laser line projected onto a part keeps its focus on the part's \
                             surface; `top` does not apply, remove it",
                        );
                    }
                }
                Some((ptr(&la, "power"), l.power))
            }
            OpKind::LaserFill(f) => {
                let la = ptr(&kind, "laser_fill");
                if let Some(v) = f.spacing {
                    e.positive(ptr(&la, "spacing"), v);
                }
                if !f.angle.is_finite() {
                    e.invalid(ptr(&la, "angle"), "must be finite");
                }
                e.non_negative(ptr(&la, "overscan"), f.overscan);
                Some((ptr(&la, "power"), f.power))
            }
            _ => None,
        };
        if let Some((pa, p)) = power {
            if !(p.is_finite() && p > 0.0 && p <= 1.0) {
                e.invalid(
                    pa,
                    format!("must be above 0 and at most 1 (a fraction of full power), is {p}"),
                );
            } else {
                if let Some(l) = self.laser(&op.tool)
                    && l.laser.check_power(p).is_err()
                {
                    e.invalid(
                        pa.clone(),
                        format!(
                            "{p} is outside laser `{}`'s power range {} to {}",
                            l.id, l.laser.power_min, l.laser.power_max
                        ),
                    );
                }
                if let Some(ml) = machine.and_then(|m| m.laser.as_ref())
                    && !ml.allows(p)
                {
                    e.invalid(
                        pa,
                        format!(
                            "{p} is outside the machine's laser power range {} to {}",
                            ml.power_min, ml.power_max
                        ),
                    );
                }
            }
        }
        if let Some(m) = machine
            && m.laser.is_none()
        {
            e.push(
                code::UNSUPPORTED,
                ptr(at, "tool"),
                format!(
                    "machine `{}` has no laser (its definition has no `laser`), so it cannot \
                     run a laser operation",
                    m.id
                ),
            );
        }
        let fa = ptr(at, "feeds");
        if op.feeds.rpm != 0.0 {
            e.push(
                code::UNSUPPORTED,
                ptr(&fa, "rpm"),
                "a laser has no spindle speed; set `rpm` to 0",
            );
        }
        for (name, v) in [("ramp", op.feeds.ramp), ("lead", op.feeds.lead)] {
            if v.is_some() {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&fa, name),
                    format!("a laser operation has no ramps or leads; remove `{name}`"),
                );
            }
        }
        let ha = ptr(at, "heights");
        for (name, v) in [
            ("bottom", op.heights.bottom),
            ("step_down", op.heights.step_down),
            ("allowance_xy", op.heights.allowance_xy),
            ("allowance_z", op.heights.allowance_z),
        ] {
            if v.is_some() {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&ha, name),
                    format!(
                        "a laser burns at its focus height (`top`, default the stock top); \
                         `{name}` does not apply, remove it"
                    ),
                );
            }
        }
        let la = ptr(at, "linking");
        for (name, lead) in [
            ("lead_in", &op.linking.lead_in),
            ("lead_out", &op.linking.lead_out),
        ] {
            if lead.is_some() {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&la, name),
                    format!("a laser operation has no leads; remove `{name}`"),
                );
            }
        }
        if op.linking.entry != Entry::Plunge {
            e.push(
                code::UNSUPPORTED,
                ptr(&la, "entry"),
                "a laser comes down to its focus height with the beam off; only `plunge` applies",
            );
        }
        if op.linking.retract != crate::Retract::Full {
            e.push(
                code::UNSUPPORTED,
                ptr(&la, "retract"),
                "a laser goes up to the clearance height between its curves; only `full` applies",
            );
        }
    }

    /// An indexed tool axis (architecture §12.1, M6.11): the operation is cut at one angle of
    /// the setup's rotary joint, the part turned under a +Z tool. It needs rotary workholding
    /// on a machine with one rotary axis, and names that joint, and only it, at a finite angle
    /// inside its range. A table setup, or a machine with more rotary axes, is
    /// `unsupported_axis_mode` (rule 7): never planned as +Z.
    fn check_indexed(
        &self,
        e: &mut Errors,
        at: &str,
        s: &Setup,
        op: &Operation,
        machine: Option<&Machine>,
    ) {
        let ToolAxis::Indexed { joints } = &op.tool_axis else {
            return;
        };
        let ia = ptr(&ptr(at, "tool_axis"), "indexed");
        let Workholding::Rotary { joint, .. } = &s.workholding else {
            e.push(
                code::UNSUPPORTED_AXIS_MODE,
                ia,
                "an indexed tool axis turns the part on the setup's rotary axis: it needs rotary \
                 workholding (`workholding.rotary`); a table setup machines with +Z only",
            );
            return;
        };
        let ja = ptr(&ia, "joints");
        if joints.is_empty() {
            e.invalid(ja, format!("names no joint; give the angle of `{joint}`"));
            return;
        }
        for name in joints.keys().filter(|n| *n != joint) {
            e.push(
                code::UNSUPPORTED_AXIS_MODE,
                ptr(&ja, name),
                format!(
                    "only the setup's rotary joint `{joint}` is indexed in this build: `{name}` \
                     is not it"
                ),
            );
        }
        let Some(&deg) = joints.get(joint) else {
            e.invalid(
                ja,
                format!("gives no angle for the setup's rotary joint `{joint}`"),
            );
            return;
        };
        let at_joint = ptr(&ja, joint);
        if !(deg.is_finite() && deg.abs() <= MAX_INDEX_DEG) {
            e.invalid(
                at_joint,
                format!("{deg} is not a finite angle within ±{MAX_INDEX_DEG}°"),
            );
            return;
        }
        // The machine's absence, or a joint that is not its rotary axis, is reported where the
        // setup names it (`check_rotary`).
        let Some(m) = machine else {
            return;
        };
        let rotary = m
            .axes
            .iter()
            .filter(|a| matches!(a, crate::machine::Axis::Rotary { .. }))
            .count();
        if rotary > 1 {
            e.push(
                code::UNSUPPORTED_AXIS_MODE,
                ia,
                format!(
                    "the machine has {rotary} rotary axes; indexed work is planned on a machine \
                     with one rotary axis in this build"
                ),
            );
            return;
        }
        if let Some(crate::machine::Axis::Rotary {
            range: crate::machine::RotaryRange::Limited { min, max },
            ..
        }) = m.axis(joint)
            && !(*min..=*max).contains(&deg)
        {
            e.invalid(
                at_joint,
                format!("{deg}° is outside the range of `{joint}`, {min}° to {max}°"),
            );
        }
    }

    /// A finishing stepover in mm at `field`, of `what`: above 0 and at most the tool's
    /// effective diameter.
    fn surface_stepover(
        &self,
        e: &mut Errors,
        op: &Operation,
        field: &str,
        stepover: f64,
        what: &str,
    ) {
        let dia = self.tool(&op.tool).map(|t| t.tool.effective_diameter());
        if !(stepover.is_finite() && stepover > 0.0) {
            e.invalid(
                field.to_owned(),
                format!("must be above 0 mm, is {stepover}"),
            );
        } else if let Some(dia) = dia
            && stepover > dia
        {
            e.invalid(
                field.to_owned(),
                format!(
                    "{stepover} mm is more than the tool diameter {dia} mm (the stepover of \
                     {what} is in mm, not a fraction); wider passes leave strips the cutter \
                     never touches"
                ),
            );
        }
    }

    /// A finish that follows the part in one pass (`dropcutter`, `rotary_finish`), described
    /// as `what`: its `stepover` at `field` is in mm, above 0 and at most the tool's diameter,
    /// and it takes no `top` or `step_down`.
    fn one_pass_finish(
        &self,
        e: &mut Errors,
        at: &str,
        op: &Operation,
        field: &str,
        stepover: f64,
        what: &str,
    ) {
        self.surface_stepover(e, op, field, stepover, what);
        let ha = ptr(at, "heights");
        for (name, v) in [("top", op.heights.top), ("step_down", op.heights.step_down)] {
            if v.is_some() {
                e.invalid(
                    ptr(&ha, name),
                    format!("{what} follows the part in one pass; `{name}` does not apply"),
                );
            }
        }
    }

    fn check_operation(&self, e: &mut Errors, at: &str, op: &Operation, machine: Option<&Machine>) {
        if self.tool_ref(&op.tool).is_none() {
            e.push(
                code::UNKNOWN_REFERENCE,
                ptr(at, "tool"),
                format!("no tool `{}`", op.tool),
            );
        }
        // A spindle operation given a laser, or a laser operation given a cutter (`head`).
        if let Some(m) = self.operation_head_problem(op) {
            e.push(code::UNSUPPORTED, ptr(at, "tool"), m);
        }
        // A cutter the operation's kind does not cut with (`cutter`).
        if let Some(m) = self.operation_cutter_problem(op) {
            e.push(code::UNSUPPORTED, ptr(at, "tool"), m);
        }
        // `overlaps: join` changes how regions are read (D97); an operation that follows curves
        // or reads no drawing cannot take it, and says so rather than ignoring it.
        if op.geometry.overlaps == Overlaps::Join {
            let reads_regions = match &op.kind {
                OpKind::Profile(p) => p.side != ProfileSide::On,
                OpKind::Pocket(_)
                | OpKind::Adaptive(_)
                | OpKind::Chamfer(_)
                | OpKind::LaserFill(_) => true,
                _ => false,
            };
            // The strategies do not read `join` yet: refused everywhere until they do, so a job
            // never asks for a reading the program silently does not make (golden rule 2).
            if reads_regions {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&ptr(at, "geometry"), "overlaps"),
                    "`join` is not implemented yet",
                );
            } else {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&ptr(at, "geometry"), "overlaps"),
                    format!(
                        "`join` applies where regions are read (profile inside or outside, pocket, adaptive, chamfer, laser_fill), not to {}",
                        match &op.kind {
                            OpKind::Profile(_) => "profile `on`",
                            k => k.name(),
                        }
                    ),
                );
            }
        }

        let axis = ptr(at, "tool_axis");
        match &op.tool_axis {
            ToolAxis::Fixed(v) => {
                let len2: f64 = v.iter().map(|x| x * x).sum();
                if (len2 - 1.0).abs() > 1e-9 {
                    e.invalid(ptr(&axis, "fixed"), format!("{v:?} is not a unit vector"));
                } else if *v != [0.0, 0.0, 1.0] {
                    e.push(
                        code::UNSUPPORTED_AXIS_MODE,
                        ptr(&axis, "fixed"),
                        "this build machines with the tool axis +Z only",
                    );
                }
            }
            // Checked with the setup they turn (`check_indexed`, `check_turning`).
            ToolAxis::Indexed { .. } | ToolAxis::Wrapped { .. } | ToolAxis::Simultaneous { .. } => {
            }
        }

        let kind = ptr(at, "kind");
        let stepover = |e: &mut Errors, at: String, v: f64| {
            if !(v > 0.0 && v <= 1.0) {
                e.invalid(at, format!("must be above 0 and at most 1, is {v}"));
            }
        };
        let finite = |e: &mut Errors, at: String, v: f64| {
            if !v.is_finite() {
                e.invalid(at, "must be finite");
            }
        };
        let slope = |e: &mut Errors, at: String, s: &Option<Slope>| {
            let Some(s) = s else { return };
            if s.min_deg.is_none() && s.max_deg.is_none() {
                e.invalid(at.clone(), "give `min_deg`, `max_deg` or both");
            }
            for (name, v) in [("min_deg", s.min_deg), ("max_deg", s.max_deg)] {
                if let Some(v) = v
                    && !(0.0..=90.0).contains(&v)
                {
                    e.invalid(
                        ptr(&at, name),
                        format!("must be from 0 to 90 degrees, is {v}"),
                    );
                }
            }
            if let (Some(lo), Some(hi)) = (s.min_deg, s.max_deg)
                && lo > hi
            {
                e.invalid(ptr(&at, "max_deg"), format!("{hi} is below min_deg {lo}"));
            }
        };
        let needs_solid = op.kind.needs_solid();
        let planar = match &op.kind {
            OpKind::Dropcutter(d) => {
                let da = ptr(&kind, "dropcutter");
                self.one_pass_finish(e, at, op, &ptr(&da, "stepover"), d.stepover, "a raster");
                finite(e, ptr(&da, "angle"), d.angle);
                slope(e, ptr(&da, "slope"), &d.slope);
                false
            }
            OpKind::Waterline(w) => {
                let wa = ptr(&kind, "waterline");
                slope(e, ptr(&wa, "slope"), &w.slope);
                if let Some(s) = w.stepover {
                    self.surface_stepover(e, op, &ptr(&wa, "stepover"), s, "a waterline");
                }
                false
            }
            OpKind::RotaryRough(r) => {
                stepover(e, ptr(&ptr(&kind, "rotary_rough"), "stepover"), r.stepover);
                false
            }
            OpKind::RotaryFinish(r) => {
                let ra = ptr(&kind, "rotary_finish");
                self.one_pass_finish(
                    e,
                    at,
                    op,
                    &ptr(&ra, "stepover"),
                    r.stepover,
                    "a rotary finish",
                );
                false
            }
            OpKind::Zlevel(z) => {
                let za = ptr(&kind, "zlevel");
                if !(z.stepover > 0.0 && z.stepover <= ZLEVEL_MAX_STEPOVER) {
                    e.invalid(
                        ptr(&za, "stepover"),
                        format!(
                            "must be above 0 and at most {ZLEVEL_MAX_STEPOVER} (a fraction of \
                             the diameter), is {}",
                            z.stepover
                        ),
                    );
                }
                finite(e, ptr(&za, "angle"), z.angle);
                if let Some(a) = &z.adaptive {
                    let aa = ptr(&za, "adaptive");
                    self.validate_adaptive(e, &aa, a, op);
                    self.adaptive_entry(e, at, op);
                    // The offset and zigzag passes' parameters would be dropped (rule 2).
                    let plain = Zlevel::default();
                    for (name, differs) in [
                        ("stepover", z.stepover != plain.stepover),
                        ("pattern", z.pattern != plain.pattern),
                        ("angle", z.angle != plain.angle),
                        ("direction", z.direction != plain.direction),
                    ] {
                        if differs {
                            e.push(
                                code::UNSUPPORTED,
                                ptr(&za, name),
                                format!(
                                    "`{name}` belongs to the offset and zigzag passes, which \
                                     `adaptive` replaces (its passes take `adaptive.stepover` \
                                     and `adaptive.direction`); remove `{name}` or `adaptive`"
                                ),
                            );
                        }
                    }
                    if z.rest {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&za, "rest"),
                            "adaptive passes already clear only the material the earlier \
                             operations left on each level; remove `rest` or `adaptive`",
                        );
                    }
                }
                false
            }
            OpKind::Facing(f) => {
                let fa = ptr(&kind, "facing");
                stepover(e, ptr(&fa, "stepover"), f.stepover);
                if let Some(o) = f.overrun {
                    e.non_negative(ptr(&fa, "overrun"), o);
                }
                false
            }
            OpKind::Profile(p) => {
                if let Some(iso) = &p.isolation {
                    self.isolation_fields(
                        e,
                        at,
                        &ptr(&ptr(&kind, "profile"), "isolation"),
                        p,
                        iso,
                        op,
                    );
                }
                if let Some(t) = &p.tabs {
                    let ta = ptr(&ptr(&kind, "profile"), "tabs");
                    if t.count == 0 {
                        e.invalid(ptr(&ta, "count"), "at least 1");
                    }
                    e.positive(ptr(&ta, "width"), t.width);
                    e.positive(ptr(&ta, "height"), t.height);
                }
                true
            }
            OpKind::Pocket(p) => {
                let pa = ptr(&kind, "pocket");
                stepover(e, ptr(&pa, "stepover"), p.stepover);
                if !p.angle.is_finite() {
                    e.invalid(ptr(&pa, "angle"), "must be finite");
                }
                true
            }
            OpKind::Adaptive(a) => {
                self.validate_adaptive(e, &ptr(&kind, "adaptive"), a, op);
                self.adaptive_entry(e, at, op);
                let la = ptr(at, "linking");
                for (name, lead) in [
                    ("lead_in", &op.linking.lead_in),
                    ("lead_out", &op.linking.lead_out),
                ] {
                    if lead.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&la, name),
                            format!(
                                "adaptive clearing has no leads: its passes run inside the \
                                 pocket, with no waste side to lead from; remove `{name}`"
                            ),
                        );
                    }
                }
                true
            }
            OpKind::Vcarve(v) => {
                self.vcarve_fields(e, at, op);
                e.non_negative(ptr(&ptr(&kind, "vcarve"), "start_depth"), v.start_depth);
                // A plug's floor is its `inlay.depth` (`validate/links.rs`).
                if v.flat_bottom && op.heights.bottom.is_none() && v.inlay.is_none() {
                    e.invalid(
                        ptr(&ptr(at, "heights"), "bottom"),
                        "required with `flat_bottom`: the height of the carving's flat floor",
                    );
                }
                true
            }
            OpKind::Chamfer(c) => {
                let ca = ptr(&kind, "chamfer");
                e.positive(ptr(&ca, "width"), c.width);
                e.non_negative(ptr(&ca, "tip_offset"), c.tip_offset);
                if op.linking.lead_out.is_some() {
                    e.push(
                        code::UNSUPPORTED,
                        ptr(&ptr(at, "linking"), "lead_out"),
                        "a chamfer leaves its cut straight up along the tool axis, at feed (a \
                         cone cannot leave it by a rapid); remove `lead_out`",
                    );
                }
                true
            }
            OpKind::Thread(t) => {
                let ta = ptr(&kind, "thread");
                e.positive(ptr(&ta, "major_d"), t.major_d);
                e.positive(ptr(&ta, "pitch"), t.pitch);
                if t.pitch.is_finite() && t.major_d.is_finite() && t.pitch >= t.major_d {
                    e.invalid(
                        ptr(&ta, "pitch"),
                        format!(
                            "{} is not below the major diameter {}: no thread of that shape",
                            t.pitch, t.major_d
                        ),
                    );
                }
                if !(1..=crate::job::MAX_THREAD_PASSES).contains(&t.passes) {
                    e.invalid(
                        ptr(&ta, "passes"),
                        format!(
                            "must be 1 to {}, is {}",
                            crate::job::MAX_THREAD_PASSES,
                            t.passes
                        ),
                    );
                }
                if let Some([lo, hi]) = t.diameters {
                    let dd = ptr(&ta, "diameters");
                    e.non_negative(ptr(&dd, 0), lo);
                    e.positive(ptr(&dd, 1), hi);
                    if lo > hi {
                        e.invalid(dd, format!("min {lo} is above max {hi}"));
                    }
                }
                // The thread mill's own arcs lead in and out, and it enters through the open
                // hole or beside the boss.
                let la = ptr(at, "linking");
                for (name, set) in [
                    ("lead_in", op.linking.lead_in.is_some()),
                    ("lead_out", op.linking.lead_out.is_some()),
                    ("entry", op.linking.entry != crate::job::Entry::Plunge),
                ] {
                    if set {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&la, name),
                            format!(
                                "thread milling leads in and out on its own arcs and enters \
                                 through the hole or beside the boss; remove `{name}`"
                            ),
                        );
                    }
                }
                // Nothing may be dropped silently (rule 2): the tooth cuts the thread's profile
                // to full depth in one helix per pass, so there is no wall or floor to leave an
                // allowance on, no levels to step down, and its leads and entry run at the cut
                // feed with no ramp.
                let ha = ptr(at, "heights");
                for (name, v) in [
                    ("allowance_xy", op.heights.allowance_xy),
                    ("allowance_z", op.heights.allowance_z),
                    ("step_down", op.heights.step_down),
                ] {
                    if v.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&ha, name),
                            format!(
                                "thread milling cuts the thread's profile to full depth on one \
                                 helix per radial pass (`passes`); `{name}` does not apply, \
                                 remove it"
                            ),
                        );
                    }
                }
                let fa = ptr(at, "feeds");
                for (name, v) in [("ramp", op.feeds.ramp), ("lead", op.feeds.lead)] {
                    if v.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&fa, name),
                            format!(
                                "thread milling runs its helix and its own leads at the cut \
                                 feed (scaled to the tooth's edge) and has no ramp; `{name}` \
                                 does not apply, remove it"
                            ),
                        );
                    }
                }
                true
            }
            OpKind::LaserLine(_) | OpKind::LaserFill(_) => {
                self.check_laser_operation(e, at, op, machine);
                true
            }
            OpKind::Drill(d) => {
                let da = ptr(&kind, "drill");
                match d.cycle {
                    DrillKind::Simple => {}
                    DrillKind::Dwell { seconds } => {
                        e.positive(ptr(&ptr(&ptr(&da, "cycle"), "dwell"), "seconds"), seconds)
                    }
                    DrillKind::Peck { depth } => {
                        e.positive(ptr(&ptr(&ptr(&da, "cycle"), "peck"), "depth"), depth)
                    }
                }
                if let Some([lo, hi]) = d.diameters {
                    let dd = ptr(&da, "diameters");
                    e.non_negative(ptr(&dd, 0), lo);
                    e.positive(ptr(&dd, 1), hi);
                    if lo > hi {
                        e.invalid(dd, format!("min {lo} is above max {hi}"));
                    }
                }
                if let Some(c) = d.clearance {
                    e.positive(ptr(&da, "clearance"), c);
                }
                true
            }
            OpKind::Engrave(g) => {
                // Projected onto a 3D part (M5.14): that part, its depth, and no top (the depth
                // counts from the part's surface).
                if let Some(onto) = &g.onto {
                    let oa = ptr(&ptr(&ptr(at, "kind"), "engrave"), "onto");
                    match self.part(&onto.part) {
                        None => e.push(
                            code::UNKNOWN_REFERENCE,
                            ptr(&oa, "part"),
                            format!("no part `{}`", onto.part),
                        ),
                        Some(p) if matches!(p.source.format, PartFormat::Dxf | PartFormat::Svg) => {
                            e.push(
                                code::UNSUPPORTED,
                                ptr(&oa, "part"),
                                format!(
                                    "part `{}` is a 2D drawing; an engraving is projected onto \
                                     a 3D part (STL, STEP or 3MF)",
                                    p.id
                                ),
                            );
                        }
                        Some(_) => {}
                    }
                    e.positive(ptr(&oa, "depth"), onto.depth);
                    if op.heights.top.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&ptr(at, "heights"), "top"),
                            "an engraving projected onto a part cuts `onto.depth` below the \
                             part's surface; `top` does not apply, remove it",
                        );
                    }
                }
                // Nothing may be dropped silently (rule 2): the tip runs on the curves at the
                // bottom, so there is no wall or floor to leave an allowance on, and no waste
                // side to lead from.
                let ha = ptr(at, "heights");
                for (name, v) in [
                    ("allowance_xy", op.heights.allowance_xy),
                    ("allowance_z", op.heights.allowance_z),
                ] {
                    if v.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&ha, name),
                            format!(
                                "an engraving follows its curves on centre at `bottom`; \
                                 `{name}` does not apply, remove it"
                            ),
                        );
                    }
                }
                let la = ptr(at, "linking");
                for (name, lead) in [
                    ("lead_in", &op.linking.lead_in),
                    ("lead_out", &op.linking.lead_out),
                ] {
                    if lead.is_some() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&la, name),
                            format!(
                                "an engraving has no leads: the line it cuts is the drawing, \
                                 with no waste side to lead from; remove `{name}`"
                            ),
                        );
                    }
                }
                if matches!(op.linking.entry, Entry::Helix { .. }) {
                    e.push(
                        code::UNSUPPORTED,
                        ptr(&ptr(&la, "entry"), "helix"),
                        "an engraving has no room for a helix beside its line; enter with \
                         `plunge`, or `ramp` along the curve",
                    );
                }
                true
            }
        };

        // A shared field the kind does not read (D165), where its own check above has not
        // already said why.
        for &field in op.kind.ignored_fields() {
            let pointer = format!("{at}{}", field.pointer());
            let reported = e.0.iter().any(
                |d| matches!(&d.location, crate::Location::Pointer(p) if p.starts_with(&pointer)),
            );
            if field.is_set(op) && !reported {
                e.push(
                    code::IGNORED_FIELD,
                    pointer,
                    crate::ignored_message(op.kind.name(), field),
                );
            }
        }

        let geo = ptr(at, "geometry");
        if let Some(t) = &op.geometry.text {
            self.check_text(e, &geo, op, t);
        }
        // A clearing pocket takes its part and floor from the V-carving it serves (D79,
        // `validate/links.rs`).
        let clears = matches!(&op.kind, OpKind::Pocket(p) if p.clears.is_some());
        let part = match &op.geometry.part {
            // Engraved text reads no part (`check_text` refuses one named).
            _ if op.geometry.text.is_some() => None,
            None if clears => None,
            Some(p) => {
                let found = self.part(p);
                if found.is_none() {
                    e.push(
                        code::UNKNOWN_REFERENCE,
                        ptr(&geo, "part"),
                        format!("no part `{p}`"),
                    );
                }
                found
            }
            None => match self.parts.as_slice() {
                [only] => Some(only),
                _ if planar || needs_solid => {
                    e.invalid(
                        ptr(&geo, "part"),
                        format!("required: the job has {} parts", self.parts.len()),
                    );
                    None
                }
                _ => None,
            },
        };
        // A thread on a 3D part's faces (D139): the faces of a 3D part, in place of a
        // drawing's circles; its heights default to the faces' extent (checked with the part).
        let thread_faces = matches!(op.kind, OpKind::Thread(_))
            && matches!(op.geometry.select, Selection::Faces(_));
        if thread_faces {
            if let Some(p) = part
                && matches!(p.source.format, PartFormat::Dxf | PartFormat::Svg)
            {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&geo, "part"),
                    format!(
                        "part `{}` is a 2D drawing; a thread selects the faces of a 3D part \
                         (STL, STEP or 3MF), or a drawing's circles by `curves` or `all`",
                        p.id
                    ),
                );
            }
            if let Selection::Faces(faces) = &op.geometry.select {
                check_faces(
                    e,
                    &geo,
                    faces,
                    op.geometry.faces_sha256.as_deref(),
                    in_file(op, part),
                );
            }
        } else if planar {
            // Profile, pocket, drill, adaptive, engrave, vcarve and chamfer read the curves of a
            // 2D drawing; profile, pocket and chamfer also the picked faces of a 3D part (M2j,
            // `OpKind::reads_faces`), which give them their contours and depth.
            let solid_part =
                part.filter(|p| !matches!(p.source.format, PartFormat::Dxf | PartFormat::Svg));
            let faces = match &op.geometry.select {
                Selection::Faces(f) if op.kind.reads_faces() => Some(f),
                _ => None,
            };
            // `select: all` on a 3D part is its silhouette for a profile (M2j.5, D134).
            let silhouette = solid_part.is_some()
                && matches!(op.kind, OpKind::Profile(_))
                && matches!(op.geometry.select, Selection::All);
            // Picked edges of a STEP part (D137, M2j.14): only an operation that reads edges.
            let edges = match &op.geometry.select {
                Selection::Edges(x) => Some(x),
                _ => None,
            };
            match (solid_part, faces) {
                (Some(p), Some(f)) => {
                    check_faces(
                        e,
                        &geo,
                        f,
                        op.geometry.faces_sha256.as_deref(),
                        in_file(op, Some(p)),
                    );
                }
                (Some(_), None) if silhouette => {}
                (Some(p), None) if edges.is_some() => {
                    if !op.kind.reads_edges() {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&geo, "select"),
                            format!(
                                "{} does not read edges; only a chamfer bevels picked edges",
                                op.kind.name()
                            ),
                        );
                    } else if p.source.format != PartFormat::Step {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&geo, "select"),
                            format!(
                                "part `{}` is a mesh (STL or 3MF), which has no edges to pick; \
                                 pick its faces, or read the part from a STEP file",
                                p.id
                            ),
                        );
                    } else if let Some(x) = edges {
                        check_edges(
                            e,
                            &geo,
                            x,
                            op.geometry.faces_sha256.as_deref(),
                            in_file(op, Some(p)),
                        );
                    }
                }
                (Some(p), None) => e.push(
                    code::UNSUPPORTED,
                    ptr(&geo, "part"),
                    if op.kind.reads_faces() {
                        format!(
                            "part `{}` is not a 2D drawing; {} reads DXF or SVG curves, or \
                             faces of a 3D part (`faces`){}",
                            p.id,
                            op.kind.name(),
                            if matches!(op.kind, OpKind::Profile(_)) {
                                ", or the whole 3D part's silhouette (`all`)"
                            } else {
                                ""
                            }
                        )
                    } else {
                        format!(
                            "part `{}` is not a 2D drawing; {} reads DXF or SVG curves",
                            p.id,
                            op.kind.name()
                        )
                    },
                ),
                (None, _) => {
                    if matches!(
                        op.geometry.select,
                        Selection::Faces(_) | Selection::Edges(_)
                    ) {
                        e.push(
                            code::UNSUPPORTED,
                            ptr(&geo, "select"),
                            "faces and edges select 3D parts; a 2D drawing has curves and regions",
                        );
                    }
                }
            }
            // V-carving's depth comes from the bit and the region's width, a chamfer's from its
            // width and the tool's angle; their bottom is a limit.
            // A projected engraving's depth is `onto.depth`, below the part's surface.
            let projected = matches!(&op.kind, OpKind::Engrave(g) if g.onto.is_some());
            // A laser burns at its focus height (`heights.top` or the stock top).
            let laser = op.kind.head() == crate::Head::Laser;
            // Picked faces and a 3D part's silhouette give the depth (M2j).
            if op.heights.bottom.is_none()
                && !projected
                && !laser
                && !clears
                && faces.is_none()
                && !silhouette
                && !matches!(op.kind, OpKind::Vcarve(_) | OpKind::Chamfer(_))
            {
                e.invalid(
                    ptr(&ptr(at, "heights"), "bottom"),
                    "required: a 2D drawing has no depth of its own",
                );
            }
        } else if needs_solid {
            // Raster, waterline and Z-level machine a closed mesh.
            if let Some(p) = part
                && matches!(p.source.format, PartFormat::Dxf | PartFormat::Svg)
            {
                e.push(
                    code::UNSUPPORTED,
                    ptr(&geo, "part"),
                    format!(
                        "part `{}` is a 2D drawing; {} machines a 3D part (STL, STEP or 3MF)",
                        p.id,
                        op.kind.name()
                    ),
                );
            }
            match &op.geometry.select {
                Selection::All => {}
                Selection::Faces(faces) if op.kind.reads_faces() => {
                    check_faces(
                        e,
                        &geo,
                        faces,
                        op.geometry.faces_sha256.as_deref(),
                        in_file(op, part),
                    );
                }
                _ if op.kind.reads_faces() => e.push(
                    code::UNSUPPORTED,
                    ptr(&geo, "select"),
                    format!(
                        "{} machines the whole part (`all`) or faces of it (`faces`); a 3D \
                         part has no curves or regions, and selecting edges is not \
                         implemented yet",
                        op.kind.name()
                    ),
                ),
                _ => e.push(
                    code::UNSUPPORTED,
                    ptr(&geo, "select"),
                    format!(
                        "{} machines the whole part; selecting faces or edges of it is not \
                         implemented yet, only `all` applies",
                        op.kind.name()
                    ),
                ),
            }
        } else if op.geometry.select != Selection::All {
            e.push(
                code::UNSUPPORTED,
                ptr(&geo, "select"),
                "facing works on the whole stock; only `all` applies",
            );
        }

        // The check value belongs to a `faces` or `edges` selection; beside anything else it
        // says nothing.
        if op.geometry.faces_sha256.is_some()
            && !matches!(
                op.geometry.select,
                Selection::Faces(_) | Selection::Edges(_)
            )
        {
            e.invalid(
                ptr(&geo, "faces_sha256"),
                "only a `faces` or `edges` selection has it; remove it",
            );
        }

        let fa = ptr(at, "feeds");
        let f = op.feeds;
        // A laser has no spindle speed: `rpm` is 0 there (`check_laser_operation`).
        let spindle = op.kind.head() == crate::Head::Spindle;
        if spindle {
            e.positive(ptr(&fa, "rpm"), f.rpm);
        }
        e.positive(ptr(&fa, "cut"), f.cut);
        e.positive(ptr(&fa, "plunge"), f.plunge);
        if let Some(v) = f.ramp {
            e.positive(ptr(&fa, "ramp"), v);
        }
        if let Some(v) = f.lead {
            e.positive(ptr(&fa, "lead"), v);
        }
        if let Some(m) = machine {
            for (name, v) in [("cut", Some(f.cut)), ("ramp", f.ramp), ("lead", f.lead)] {
                if let Some(v) = v
                    && v > m.feeds.max_cut
                {
                    e.invalid(
                        ptr(&fa, name),
                        format!(
                            "{v} mm/min is above the machine's max_cut {}",
                            m.feeds.max_cut
                        ),
                    );
                }
            }
            if f.plunge > m.feeds.max_plunge {
                e.invalid(
                    ptr(&fa, "plunge"),
                    format!(
                        "{} mm/min is above the machine's max_plunge {}",
                        f.plunge, m.feeds.max_plunge
                    ),
                );
            }
            if spindle && (f.rpm < m.spindle.min_rpm || f.rpm > m.spindle.max_rpm) {
                e.invalid(
                    ptr(&fa, "rpm"),
                    format!(
                        "{} is outside the spindle range {} to {}",
                        f.rpm, m.spindle.min_rpm, m.spindle.max_rpm
                    ),
                );
            }
        }

        let ha = ptr(at, "heights");
        let h = op.heights;
        if let Some(v) = h.step_down {
            e.positive(ptr(&ha, "step_down"), v);
        }
        for (name, v) in [
            ("allowance_xy", h.allowance_xy),
            ("allowance_z", h.allowance_z),
        ] {
            if let Some(v) = v {
                e.non_negative(ptr(&ha, name), v);
            }
        }
        if let (Some(top), Some(bottom)) = (h.top, h.bottom)
            && top < bottom
        {
            e.invalid(ptr(&ha, "bottom"), format!("{bottom} is above top {top}"));
        }

        let la = ptr(at, "linking");
        match op.linking.entry {
            Entry::Plunge => {}
            Entry::Ramp { angle } => e.angle(ptr(&ptr(&ptr(&la, "entry"), "ramp"), "angle"), angle),
            Entry::Helix { r, angle, .. } => {
                let ha = ptr(&ptr(&la, "entry"), "helix");
                e.positive(ptr(&ha, "r"), r);
                e.angle(ptr(&ha, "angle"), angle);
            }
        }
        for (name, lead) in [
            ("lead_in", &op.linking.lead_in),
            ("lead_out", &op.linking.lead_out),
        ] {
            match lead {
                None => {}
                Some(Lead::Arc { r }) => e.positive(ptr(&ptr(&ptr(&la, name), "arc"), "r"), *r),
                Some(Lead::Line { length }) => {
                    e.positive(ptr(&ptr(&ptr(&la, name), "line"), "length"), *length)
                }
            }
        }
    }
}

mod rotary_setup {
    //! Rotary setups (architecture §12.1, D44, D63, D64): validated in full, so that a 4-axis
    //! job reads and checks before its planning lands; planning still answers
    //! `unsupported_axis_mode` (`pathcraft_strategy::setup_frame`).
    use super::Errors;
    use crate::error::code;
    use crate::error::ptr;
    use crate::job::*;
    use crate::machine::Axis;
    use crate::machine::Machine;
    use crate::rotary::ON_AXIS_TOL;
    use crate::rotary::StockSolid;
    use crate::rotary::off_line;
    use crate::rotary::unit;

    impl Job {
        pub(super) fn check_rotary(
            &self,
            e: &mut Errors,
            i: usize,
            s: &Setup,
            machine: Option<&Machine>,
        ) {
            let at = format!("/setups/{i}");
            let wa = ptr(&at, "workholding");
            let cl = ptr(&at, "clearance");
            let cyl = ptr(&cl, "cylinder");
            if let Clearance::Cylinder {
                clearance_r,
                safe_r,
            } = s.clearance
            {
                for (name, v) in [("clearance_r", clearance_r), ("safe_r", safe_r)] {
                    if let Some(v) = v
                        && !(v.is_finite() && v > 0.0)
                    {
                        e.invalid(
                            ptr(&cyl, name),
                            format!("must be a finite radius above 0 (mm), is {v}"),
                        );
                    }
                }
            }
            let shape = ptr(&ptr(&at, "stock"), "shape");
            if let StockShape::Cylinder {
                axis,
                center,
                radius,
                length,
            } = s.stock.shape
            {
                let ca = ptr(&shape, "cylinder");
                if unit(axis).is_none_or(|u| {
                    let l2: f64 = axis.iter().map(|x| x * x).sum();
                    (l2 - 1.0).abs() > 1e-9 || u.iter().any(|x| !x.is_finite())
                }) {
                    e.invalid(ptr(&ca, "axis"), format!("{axis:?} is not a unit vector"));
                }
                if center.iter().any(|x| !x.is_finite()) {
                    e.invalid(ptr(&ca, "center"), "must be finite");
                }
                for (name, v) in [("radius", radius), ("length", length)] {
                    if !(v.is_finite() && v > 0.0) {
                        e.invalid(ptr(&ca, name), format!("must be above 0, is {v}"));
                    }
                }
            }
            // The rotary axes a machine can take off the table (D44).
            let fixed = machine.and_then(|m| {
                m.axes.iter().find_map(|a| match a {
                    Axis::Rotary {
                        name,
                        removable: false,
                        ..
                    } => Some(name.clone()),
                    _ => None,
                })
            });
            match &s.workholding {
                Workholding::Table => {
                    if let StockShape::Cylinder { .. } = s.stock.shape {
                        e.push(
                            code::UNSUPPORTED_AXIS_MODE,
                            ptr(&shape, "cylinder"),
                            "cylinder stock is held by rotary workholding (`workholding.rotary`)",
                        );
                    }
                    if let Clearance::Cylinder { .. } = s.clearance {
                        e.invalid(
                            cyl.clone(),
                            "a cylindrical clearance surface goes with rotary workholding; a \
                             table setup has a plane",
                        );
                    }
                    if !s.rotary_mounted
                        && let Some(name) = fixed
                    {
                        e.invalid(
                            ptr(&at, "rotary_mounted"),
                            format!(
                                "rotary axis {name} is not `removable` on this machine: it is \
                                 always mounted"
                            ),
                        );
                    }
                }
                Workholding::Rotary { joint, pivot } => {
                    let ra = ptr(&wa, "rotary");
                    if let Some(p) = pivot
                        && p.iter().any(|x| !x.is_finite())
                    {
                        e.invalid(ptr(&ra, "pivot"), "must be finite");
                    }
                    if !s.rotary_mounted {
                        e.invalid(
                            ptr(&at, "rotary_mounted"),
                            "rotary workholding turns the part on the rotary unit: it must be \
                             mounted",
                        );
                    }
                    if let Clearance::Plane { .. } = s.clearance {
                        e.invalid(
                            ptr(&cl, "plane"),
                            "rotary workholding needs a cylindrical clearance surface about \
                             its axis (`clearance.cylinder`), the part turning under the tool",
                        );
                    }
                    // The machine's absence is reported where it is named.
                    let Some(m) = machine else {
                        return;
                    };
                    let ja = ptr(&ra, "joint");
                    match m.axis(joint) {
                        None => {
                            e.push(
                                code::UNKNOWN_REFERENCE,
                                ja,
                                format!("the machine has no axis {joint}"),
                            );
                            return;
                        }
                        Some(Axis::Linear { .. }) => {
                            e.invalid(
                                ja,
                                format!(
                                    "{joint} is a linear axis; the part turns about a rotary one"
                                ),
                            );
                            return;
                        }
                        Some(Axis::Rotary { .. }) => {
                            if !m.kinematics.part_side.iter().any(|n| n == joint) {
                                e.invalid(
                                    ja,
                                    format!(
                                        "rotary axis {joint} turns the tool, not the part (it is \
                                         not on the chain's `part_side`)"
                                    ),
                                );
                                return;
                            }
                        }
                    }
                    // D63: the WCS origin lies on the axis. Where the machine places the origin
                    // (`wcs_hint`), it must be on the axis line in machine coordinates.
                    if let (Some(hint), Some((d, p))) = (
                        m.wcs_hint.get(&s.wcs.register),
                        crate::rotary::setup_axis(s, m),
                    ) && let Some(off) = off_line(*hint, p, d)
                        && off > ON_AXIS_TOL
                    {
                        e.invalid(
                            ptr(&ptr(&at, "wcs"), "origin"),
                            format!(
                                "the machine places this WCS origin {} mm from the axis of \
                                 {joint}; a rotary setup zeroes on the axis, or its \
                                 program turns about the wrong line",
                                (off * 1000.0).round() / 1000.0
                            ),
                        );
                    }
                    if let Some(stock) = StockSolid::of(&s.stock.shape)
                        && let Some(Err(err)) = self.cylinder_radii(i, m, &stock)
                    {
                        e.0.push(err);
                    }
                }
            }
        }
    }
}

/// Most faces one selection names: the STEP import reads no solid with more.
pub const MAX_SELECTED_FACES: usize = 200_000;

/// A `faces` selection of an operation that reads faces (architecture §3 "Face selections"):
/// it names at least one face, none twice and at most [`MAX_SELECTED_FACES`], and its
/// `faces_sha256` is the part's file as the job records it. Whether the part has the faces is
/// the import's to say (the engine checks the indices against the part's faces).
fn check_faces(
    e: &mut Errors,
    geo: &str,
    faces: &[u32],
    sha256: Option<&str>,
    part: Option<&Part>,
) {
    check_indexed(e, geo, Indexed::Faces, faces, sha256, part);
}

/// The part whose file a `faces` or `edges` selection of `op` must count in: `part` for an
/// operation in the program, none for one switched off (D171). A switched-off operation may
/// keep a selection chosen in the file the part read before (*Replace file…* leaves it so when
/// the new file has none of its faces, architecture §3 "Face selections"): it cuts nothing, and
/// switching it on brings the check back, so it cannot run until its faces are chosen again.
fn in_file<'a>(op: &Operation, part: Option<&'a Part>) -> Option<&'a Part> {
    part.filter(|_| op.enabled)
}

/// Whether `op`, switched off, keeps a `faces` or `edges` selection that counts in another
/// file than `part` reads (D171): the engine warns of it wherever it reads the job.
pub fn stale_selection(op: &Operation, part: &Part) -> bool {
    !op.enabled
        && matches!(
            op.geometry.select,
            Selection::Faces(_) | Selection::Edges(_)
        )
        && op
            .geometry
            .faces_sha256
            .as_deref()
            .is_some_and(|sha| sha != part.source.sha256)
}

/// What an index selection of a 3D part names: faces, or a STEP part's edges (D137, M2j.14).
#[derive(Clone, Copy)]
enum Indexed {
    Faces,
    Edges,
}

impl Indexed {
    /// The selection's key and one of its entries, for pointers and messages.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Indexed::Faces => ("faces", "face"),
            Indexed::Edges => ("edges", "edge"),
        }
    }
}

/// An `edges` selection of an operation that reads edges (D137, M2j.14): the rules of a
/// `faces` selection ([`check_faces`]), its entries edges of a STEP part by the import's index,
/// with the file they count in. Whether the part has the edges is the engine's to say.
fn check_edges(
    e: &mut Errors,
    geo: &str,
    edges: &[u32],
    sha256: Option<&str>,
    part: Option<&Part>,
) {
    check_indexed(e, geo, Indexed::Edges, edges, sha256, part);
}

/// [`check_faces`] and [`check_edges`]: at least one entry, none twice, at most
/// [`MAX_SELECTED_FACES`], and the check value of the part's file.
fn check_indexed(
    e: &mut Errors,
    geo: &str,
    what: Indexed,
    entries: &[u32],
    sha256: Option<&str>,
    part: Option<&Part>,
) {
    let (key, one) = what.words();
    let at = ptr(&ptr(geo, "select"), key);
    if entries.is_empty() {
        e.invalid(
            at.clone(),
            format!("names no {one}; `all` takes the whole part"),
        );
    } else if entries.len() > MAX_SELECTED_FACES {
        e.push(
            code::TOO_LARGE,
            at.clone(),
            format!("{} {key}, more than {MAX_SELECTED_FACES}", entries.len()),
        );
    } else {
        let mut sorted = entries.to_vec();
        sorted.sort_unstable();
        if let Some(w) = sorted.windows(2).find(|w| w.first() == w.get(1)) {
            let twice = w.first().copied().unwrap_or_default();
            e.invalid(at.clone(), format!("{one} {twice} is named twice"));
        }
    }
    let sha_at = ptr(geo, "faces_sha256");
    let Some(sha256) = sha256 else {
        e.invalid(
            sha_at,
            format!(
                "required with a `{key}` selection: the sha256 of the part file the {key} were \
                 chosen in (the part's `source.sha256` then), so that a changed file is noticed"
            ),
        );
        return;
    };
    let hex = sha256.len() == 64
        && sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !hex {
        e.invalid(sha_at, "must be 64 lower-case hex digits");
    } else if let Some(p) = part
        && p.source.sha256 != sha256
    {
        e.push(
            code::SELECTION_STALE,
            at,
            format!(
                "these {key} were chosen in another file than part `{}` reads now (the \
                 selection's file has sha256 {sha256}, the part's {}); {} is known by its \
                 index in its file, so choose the {key} again in the part as it is, or select \
                 `all`",
                p.id,
                p.source.sha256,
                if matches!(what, Indexed::Faces) {
                    "a face"
                } else {
                    "an edge"
                }
            ),
        );
    }
}
