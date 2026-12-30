//! The links between operations (D79): an inlay's plug to its pocket (`vcarve.inlay.of`) and a
//! clearing pocket to the V-carving whose floor it clears (`pocket.clears`). What a link derives
//! (regions, bit, depths, allowance) may not be set on the linked operation as well: a value set
//! twice would drift from the one it is derived from, so it is an error at the field that sets it.
//! (`geometry.overlaps: join` is refused for every operation until the strategies read it, D97.)
//! The numeric bounds that need the stock (the pocket's floor depth `Df`) are checked where the
//! engine resolves the link.

use super::Errors;
use crate::error::code;
use crate::error::ptr;
use crate::job::*;

/// Where an operation lies in the job: its setup's index, its own index and the operation.
pub struct OpAt<'a> {
    pub setup: usize,
    pub index: usize,
    pub op: &'a Operation,
}

impl OpAt<'_> {
    /// The operation's JSON pointer.
    pub fn pointer(&self) -> String {
        format!("/setups/{}/operations/{}", self.setup, self.index)
    }
}

impl Job {
    /// The operation with id `id`, wherever it is (operation ids are unique in the job).
    pub fn find_op(&self, id: &str) -> Option<OpAt<'_>> {
        self.setups.iter().enumerate().find_map(|(setup, s)| {
            s.operations
                .iter()
                .enumerate()
                .find(|(_, o)| o.id == id)
                .map(|(index, op)| OpAt { setup, index, op })
        })
    }

    /// The part an operation works on: its own `geometry.part`, or the job's only part.
    pub fn op_part<'a>(&'a self, op: &'a Operation) -> Option<&'a Part> {
        match (&op.geometry.part, self.parts.as_slice()) {
            (Some(id), _) => self.parts.iter().find(|p| &p.id == id),
            (None, [only]) => Some(only),
            _ => None,
        }
    }

    pub(super) fn check_links(&self, e: &mut Errors) {
        for (i, s) in self.setups.iter().enumerate() {
            for (j, op) in s.operations.iter().enumerate() {
                let at = format!("/setups/{i}/operations/{j}");
                match &op.kind {
                    OpKind::Vcarve(v) => {
                        if let Some(l) = &v.inlay {
                            self.check_plug(e, &at, i, op, v, l);
                        }
                    }
                    OpKind::Pocket(p) => {
                        if let Some(id) = &p.clears {
                            self.check_clears(e, &at, i, j, op, id);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn check_plug(
        &self,
        e: &mut Errors,
        at: &str,
        setup: usize,
        op: &Operation,
        v: &Vcarve,
        l: &Inlay,
    ) {
        let va = ptr(&ptr(at, "kind"), "vcarve");
        let ia = ptr(&va, "inlay");
        e.positive(ptr(&ia, "glue_gap"), l.glue_gap);
        e.positive(ptr(&ia, "depth"), l.depth);
        e.positive(ptr(&ia, "margin"), l.margin);
        let of = ptr(&ia, "of");
        let Some(pocket) = self.find_op(&l.of) else {
            e.push(
                code::UNKNOWN_REFERENCE,
                of,
                format!("no operation `{}` to be the inlay's pocket", l.of),
            );
            return;
        };
        let pid = &pocket.op.id;
        // What the plug derives from its pocket, set on the plug as well.
        let derived = |what: &str| {
            format!(
                "an inlay's plug takes {what} from its pocket `{pid}`: set it on the \
                 pocket, or remove it here"
            )
        };
        if v.start_depth != 0.0 {
            e.invalid(
                ptr(&va, "start_depth"),
                format!(
                    "{}; the plug carves with `S = Df − glue_gap`, the pocket's floor depth \
                     less the glue gap",
                    derived("its start depth")
                ),
            );
        }
        if v.flat_bottom {
            e.invalid(
                ptr(&va, "flat_bottom"),
                "a plug is always carved flat-bottom, its floor `inlay.depth` below its stock \
                 top: remove `flat_bottom`",
            );
        }
        let ha = ptr(at, "heights");
        if op.heights.bottom.is_some() {
            e.invalid(
                ptr(&ha, "bottom"),
                "a plug's floor is `inlay.depth` below its stock top: remove `heights.bottom`",
            );
        }
        let ga = ptr(at, "geometry");
        if op.geometry.select != Selection::All {
            e.invalid(ptr(&ga, "select"), derived("its regions"));
        }
        let OpKind::Vcarve(pv) = &pocket.op.kind else {
            e.invalid(
                of,
                format!(
                    "`{pid}` is a `{}`; an inlay's pocket is a flat-bottom `vcarve`",
                    pocket.op.kind.name()
                ),
            );
            return;
        };
        if op.tool != pocket.op.tool {
            e.invalid(
                ptr(at, "tool"),
                format!(
                    "an inlay's plug carves with its pocket's V-bit `{}`, not `{}`: the \
                     walls meet only when both have the same angle",
                    pocket.op.tool, op.tool
                ),
            );
        }
        let problem = if pocket.setup == setup {
            Some(format!(
                "`{pid}` is in the plug's own setup; the pocket and the plug are carved in two \
                 setups, one board each"
            ))
        } else if pv.inlay.is_some() {
            Some(format!("`{pid}` is itself a plug; name the pocket"))
        } else if !pv.flat_bottom {
            Some(format!(
                "`{pid}` is not flat-bottom; an inlay's pocket is a flat-bottom `vcarve`, whose \
                 floor the plug's face sits above"
            ))
        } else if pv.start_depth != 0.0 {
            Some(format!(
                "`{pid}` has a start depth; an inlay's pocket is carved from its stock top, so \
                 that the plug's start depth `Df − glue_gap` meets its walls"
            ))
        } else if !pocket.op.enabled {
            Some(format!(
                "`{pid}` is disabled; the plug takes its values from it"
            ))
        } else {
            self.mirror_problem(op, pocket.op, pocket.setup, setup)
        };
        if let Some(m) = problem {
            e.invalid(of, m);
        }
    }

    /// Whether the plug works on the pocket's drawing placed mirrored: a part of its own with the
    /// same source and a transform of the other handedness, each placed once.
    fn mirror_problem(
        &self,
        plug: &Operation,
        pocket: &Operation,
        pocket_setup: usize,
        plug_setup: usize,
    ) -> Option<String> {
        let (Some(a), Some(b)) = (self.op_part(pocket), self.op_part(plug)) else {
            // An unknown or missing part is reported at the operation's geometry.
            return None;
        };
        if a.id == b.id {
            return Some(format!(
                "the plug works on the pocket's own part `{}`; it carves the design mirrored: \
                 give it a part with the same source and a mirroring transform",
                a.id
            ));
        }
        if a.source != b.source {
            return Some(format!(
                "the plug's part `{}` and the pocket's part `{}` come from different files; the \
                 plug carves the pocket's design mirrored",
                b.id, a.id
            ));
        }
        // In the drawing's plane: a drawing is read along +Z, so its handedness is the sign of
        // the upper-left 2×2 determinant. The 3×3 one calls a drawing turned face down (half a
        // turn about X) unmirrored, though it is carved mirrored.
        let det = |p: &Part| {
            let [[a, b, ..], [c, d, ..], _] = p.transform;
            a * d - b * c
        };
        if (det(a) > 0.0) == (det(b) > 0.0) {
            return Some(format!(
                "the plug's part `{}` is placed with the same handedness as the pocket's `{}`; \
                 the plug carves the design mirrored (a transform that mirrors the drawing in \
                 its plane)",
                b.id, a.id
            ));
        }
        let nested = |s: usize, part: &str| {
            self.setups
                .get(s)
                .is_some_and(|s| s.instances_of(part).next().is_some())
        };
        if nested(pocket_setup, &a.id) || nested(plug_setup, &b.id) {
            return Some(
                "the pocket's or the plug's part has nested instances; an inlay pairs one \
                 placement of each"
                    .to_owned(),
            );
        }
        None
    }

    fn check_clears(
        &self,
        e: &mut Errors,
        at: &str,
        setup: usize,
        index: usize,
        op: &Operation,
        id: &str,
    ) {
        let ca = ptr(&ptr(&ptr(at, "kind"), "pocket"), "clears");
        let Some(carving) = self.find_op(id) else {
            e.push(
                code::UNKNOWN_REFERENCE,
                ca,
                format!("no operation `{id}` whose floor the pocket clears"),
            );
            return;
        };
        let problem = match &carving.op.kind {
            _ if carving.setup != setup => Some(format!(
                "`{id}` is in another setup; a clearing pocket clears the floor of a V-carving \
                 in its own setup"
            )),
            _ if carving.index <= index => Some(format!(
                "`{id}` comes before the pocket; the floor is cleared first and the V-carving, \
                 which reads what the pocket left, comes after it"
            )),
            OpKind::Vcarve(v) if v.flat_bottom || v.inlay.is_some() => {
                (!carving.op.enabled).then(|| format!("`{id}` is disabled"))
            }
            OpKind::Vcarve(_) => Some(format!(
                "`{id}` is not flat-bottom; it has no floor to clear"
            )),
            k => Some(format!(
                "`{id}` is a `{}`; a pocket clears the floor of a flat-bottom `vcarve`",
                k.name()
            )),
        };
        if let Some(m) = problem {
            e.invalid(ca, m);
        }
        let derived = |what: &str| {
            format!(
                "a clearing pocket takes {what} from the V-carving `{id}`: set it there, or \
                 remove it here"
            )
        };
        let ga = ptr(at, "geometry");
        if op.geometry.part.is_some() {
            e.invalid(ptr(&ga, "part"), derived("its part"));
        }
        if op.geometry.select != Selection::All {
            e.invalid(ptr(&ga, "select"), derived("its regions"));
        }
        let ha = ptr(at, "heights");
        if op.heights.bottom.is_some() {
            e.invalid(ptr(&ha, "bottom"), derived("its floor"));
        }
        if op.heights.allowance_xy.is_some() {
            e.invalid(
                ptr(&ha, "allowance_xy"),
                derived("its wall allowance `(F − S) · tan(angle / 2)`"),
            );
        }
    }
}
