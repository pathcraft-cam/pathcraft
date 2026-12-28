//! Choosing an operation's geometry in the 3D view (M2d.1, architecture §9.1): the selection
//! mode that *Select geometry* in a profile's, pocket's or drill's editor starts. Contours are
//! never typed into the editor; it shows what is chosen ("3 contours: 1, 2, 5").
//!
//! While the mode is on ([`GeometryMode`], shell state), the 3D view draws every contour of the
//! operation's drawing, the chosen ones in the accent and the hovered one highlighted
//! ([`crate::view3d::Choosing`]), and a banner over the canvas names the mode and the
//! operation, with *Done* and *Cancel*. A click on a contour of the drawing adds it, a click on
//! a chosen one removes it; a click on anything else (a part, a toolpath segment, another
//! drawing, empty space) does nothing: it neither selects nor deselects (M2c.11's click into
//! empty space does not end the mode). What can be picked is decided in one place,
//! [`crate::view3d::Choosing::pick`].
//!
//! The selection filter (M2c.12): between the banner's title and *Done* / *Cancel*, what a
//! click adds ("Click circles and contours to add or remove them"), then *Pickable:* and one
//! check box ("chip") per kind the operation can use ([`crate::view3d::filter::usable_by`]: a
//! drill's or a thread milling's circles and contours), all on when the mode starts and
//! forgotten when it ends. They are check boxes so that they read as a filter, not as actions
//! (M2l.15). A chip switched off leaves its kind out of the click and the hover: the view greys
//! its contours and a click passes through them to the nearest contour of a kind still on.
//! With one usable kind there is no chip. The chips are the mode's own state: they run no
//! command (`crate::actions::LOCAL`).
//!
//! Every circle of one diameter (M2l.15): while the current contour (the last one clicked or
//! reached by the keyboard) is a full circle of the drawing, the banner offers *Every Ø d
//! circle (n)*, which adds every circle of the drawing whose diameter agrees with it as closely
//! as the import takes two values of a drawing for one (the engine's `CIRCLE_DIAMETER_TOL`) and
//! that a click could pick; none is removed. `n` is how many circles that is, chosen or not: the
//! number chosen of that diameter once the button is clicked, so a circle that reads as the
//! same size and is not counted is seen before it is missed. The diameters are `view.scene`'s
//! `curve_circle_diameters`.
//!
//! The keyboard (the banner's tooltip says so): Up and Down move a current contour, drawn with
//! a halo, through the drawing's contours a click can choose (greyed ones are skipped); Space or Enter adds or removes it; Escape cancels.
//! These keys go to the mode before any shortcut while no text field has the focus (Space and
//! Enter while no widget has it, so a focused button keeps them).
//!
//! The cut region (M2d.2): while the mode is on, the view shades the area the operation would
//! cut with the contours chosen, under them: a pocket's cleared area (islands left standing,
//! corners the round tool cannot reach left out) and drilling's discs of the tool's diameter
//! in the accent, a profile's band as wide as the tool on its side in the info blue. It comes
//! from `op.region` (`crate::actions::CUT_REGION`), a read that changes nothing, given the
//! operation as the editor would apply it with the choice in place (its other values not
//! applied yet too). It runs when the mode starts and once after each change of the choice or
//! the form (and after the job changed), never every frame: the request is kept and only a
//! different one runs. Nothing chosen asks for nothing. Why there is no area (an open contour
//! in a pocket's choice, crossing contours) and what is left uncut (a region narrower than the
//! tool) is a short note in the banner; the mode goes on.
//!
//! The mode changes nothing. *Done* writes the choice into the editor's form as a change not
//! applied yet (its heading is marked, M2b.20): the Selection becomes *Contours* with the
//! chosen ones (it stays *All of the part* when the mode started from it and every contour is
//! still chosen); a choice equal to the one the mode started with changes nothing. The editor's *Apply* sends it, one `op.update` (or
//! the new operation's `op.add`), one undo step. *Cancel* and Escape keep the form as it was.
//! Leaving the operation (another node selected, the editor's *Reset all* or *Close*, its
//! values loaded again after an apply or an undo, another geometry part chosen) ends the mode
//! as *Cancel*.
//!
//! What the mode starts with: the contours of a *Contours* selection; every contour for *All of
//! the part*; none for a job file's regions, which the editor does not map to contours (the
//! banner says that the contours chosen replace them).
//!
//! **Faces (M2h.11).** An operation that reads faces (a waterline,
//! `view3d::filter::usable_by`) chooses faces of its 3D part the same way: the mode's part is
//! the solid, its faces are the solid's faces as `view.scene` gives them (a STEP part's
//! B-rep faces; a mesh's planar faces, without the facets of curved surfaces, and a mesh with
//! none makes *Select geometry* say so), a click on a face adds or removes it, and the chosen faces are filled in the view where they face the eye. A face is
//! picked where the ray through the pointer meets the solid first, so the faces behind are
//! reached by orbiting, never through the part or another part. *All of the part* starts with
//! no face chosen (faces are added, not taken away from all of them). *Done* writes the
//! Selection *Faces* with the chosen ones (a STEP face by its index, a mesh face by its first
//! triangle, the entries `geometry.select.faces` takes) and, kept with them and never shown,
//! the part file
//! they count in (`geometry.faces_sha256`, the scene's `faces_sha256`); faces the form holds
//! from another file are not started with, and the banner says the choice replaces them. No
//! cut region is shaded: no operation cuts by its faces yet.
//!
//! **A pocket's floor and walls (M2j.9).** A pocket whose geometry part is a 3D part picks
//! faces the same way (`view3d::filter::usable_on`), read against +Z as `view.scene` gives
//! them (`face_kinds`, M2j.8, for a setup on the table, and on a rotary setup in the operation's
//! frame at its index angle, M6.16). A click on a floor takes it with the
//! walls bounding it (its neighbours that are walls rising from it, not the walls going down
//! from it), and a click on a chosen floor lets them all go; a wall is added or removed alone.
//! A face a pocket cannot use (a slope, a face turned away, a curved one) adds nothing: the
//! banner says why ([`GeometryMode::refused`]) until the next click that picks. *Done* also
//! fills in the depth (`heights.bottom`) from the floor chosen, in the workpiece frame, as a
//! change not applied yet that stays editable: a value given instead runs with the engine's
//! `faces_differ` warning, or is refused below the floor (D132).
//!
//! **A profile's loops of walls (M2j.10).** A profile on a 3D part picks faces too: a click on
//! a wall takes its whole loop (`view3d::groups::wall_loop`), a click on a chosen wall lets the
//! loop go, and the hover shows the faces a click takes (a pocket's floor with its walls too).
//! A face that is no wall is refused as for a pocket. *Done* fills in the side from the
//! outermost loop chosen (`outside` round material, `inside` round a cavity, as the strategy
//! reads the loops' nesting) and the bottom at the walls' lowest point, in the workpiece frame,
//! editable as a pocket's depth, or says in the banner that the walls do not tell the side.
//! For a pocket or a profile *Done* fills these in where the faces changed, or where the form
//! has none (the same faces fill in what a job left out); a value the user gave for the same
//! faces stays, so the engine can warn that it differs.
//!
//! **A chamfer's band of slopes (M2j.11).** A chamfer on a 3D part picks faces too: a click on
//! a slope takes its whole band (`view3d::groups::band`: the slopes reached through slopes at
//! its angle), as a profile's loop. *Done* fills in the side of the outermost band and the
//! width across the axis (the slopes' mean, `groups::band_width`), by the same rule. While
//! slopes are chosen, the banner says when the operation's tool (a job tool) does not fit their
//! angle, which the engine warns of, or is no chamfer mill or V-bit at all.
//!
//! **Edges (M2j.17).** A chamfer on a STEP part (`usable_on`: its bands of slopes or its
//! edges) chooses the part's B-rep edges, unless its form selects faces, which stay faces
//! (`usable_at`); on a mesh, which has no edges, it picks the bands. It chooses the edges as
//! `view.scene` gives them: every edge is drawn thin, the chosen ones in the accent, and the
//! hovered edge's whole chain in the warning colour. A click on an edge picks its chain round
//! the flat face above it (`PickScene::edge_chain`: the edges of that floor face joined end to
//! end, the outline a chamfer bevels), or removes the chain when all of it is chosen; an edge
//! that is no wall's top below a flat face (a vertical edge, a wall's foot) picks nothing and
//! the banner says why (a chosen one, from a job file, is removed alone). An edge is picked
//! where it is in front, within the pick radius on screen, and not behind the part's faces.
//! *Done* writes the Selection *Edges* by index with the part file they count in
//! (`geometry.faces_sha256`). The chamfer's width stays the editor's required field.
//!
//! Rule 7: picking casts along the view direction in the workpiece frame
//! (`view3d::pick`); nothing here assumes a tool axis.

use crate::Shell;
use crate::form::Form;
use crate::theme;
use crate::theme::ActionButton;
use crate::view3d::Choosing;
use crate::view3d::filter::PickKind;
use crate::view3d::filter::PickKinds;
use crate::view3d::groups;
use crate::view3d::groups::Picking;
use crate::view3d::pick::PickScene;
use crate::view3d::pick::Picked;
use crate::view3d::region::CutRegion;
use crate::view3d::scene::FaceKindName;
use crate::workspace::Selection;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;

/// The operation editor's button that starts the mode.
pub const SELECT_GEOMETRY: &str = "Select geometry";
/// The banner's buttons, as the accessibility tree names them; they show "Done" and "Cancel".
pub const DONE: &str = "Done choosing geometry";
pub const CANCEL: &str = "Cancel choosing geometry";
/// The banner's *All faces like this* (M2m.15): the faces like the current one.
pub const LIKE_THIS: &str = "All faces like this";

/// The banner's button that adds every circle of the current circle's diameter (M2l.15).
pub const SAME_DIAMETER: &str = "Pick every circle of this diameter";

/// The words before the banner's filter (M2l.15: the chips read as actions after "Click to add
/// or remove:").
pub const FILTER: &str = "Pickable:";

/// The form keys the mode writes: the Selection's choice and its contour list (as the editor
/// shows them, from 1).
const SELECT_CHOICE: &str = "/geometry/select#";
const SELECT_CURVES: &str = "/geometry/select/curves";
/// The face list (shown from 1, as the contours) and, kept with it, the part file the faces
/// count in (`geometry.faces_sha256`, the form's `Kind::Kept`).
const SELECT_FACES: &str = "/geometry/select/faces";
pub(crate) const FACES_FILE: &str = "/geometry/select/faces#file";
/// The edge list (shown from 1) and the part file the edges count in (M2j.17).
const SELECT_EDGES: &str = "/geometry/select/edges";
pub(crate) const EDGES_FILE: &str = "/geometry/select/edges#file";
const PART: &str = "/geometry/part";
/// A pocket's depth, which its picked floor fills in (M2j.9), and a profile's, from its walls
/// with its side (M2j.10).
const BOTTOM: &str = "/heights/bottom";
const SIDE: &str = "/kind/profile/side";
/// A chamfer's width and side, which its band fills in (M2j.11).
const WIDTH: &str = "/kind/chamfer/width";
const CHAMFER_SIDE: &str = "/kind/chamfer/side";

/// What the mode chooses on its part: a drawing's contours, a solid's faces (an operation that
/// reads faces, M2h.11) or a STEP solid's edges (a chamfer on a 3D part, M2j.17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Contours,
    Faces,
    Edges,
}

/// An operation's contours being chosen in the 3D view.
#[derive(Debug, Clone, PartialEq)]
pub struct GeometryMode {
    /// The editor's form (`op:<id>`, `new-op`).
    pub form: String,
    /// The operation as the banner names it: `pocket`, `the new drill`.
    pub op: String,
    /// The form's source when the mode started: a new one ends the mode.
    pub source: Value,
    /// The drawing whose contours are chosen, and how many it has; for an operation that
    /// reads faces (M2h.11) the solid whose faces are chosen, and how many it has.
    pub part: String,
    pub count: usize,
    /// Faces are chosen, not contours: the SHA-256 of the part file they count in, as the 3D
    /// view's scene gave it. *Done* writes it with the faces (`geometry.faces_sha256`).
    pub faces: Option<String>,
    /// What the mode started with, and what is chosen now, ascending.
    pub start: Vec<usize>,
    pub chosen: Vec<usize>,
    /// The contour the keyboard is on.
    pub current: Option<usize>,
    /// The regions the contours chosen replace (from a job file), in the editor's words.
    pub replaces: Option<String>,
    /// The mode started from *All of the part*.
    pub from_all: bool,
    /// What the operation can use.
    pub usable: PickKinds,
    /// The kinds whose chips are on (M2c.12): all of `usable` when the mode starts.
    pub kinds: PickKinds,
    /// Edges are chosen (M2j.17): `faces` then holds the file they count in.
    pub edges: bool,
    /// Where the banner was drawn last frame.
    pub banner: Option<egui::Rect>,
    /// The params of the last `op.region` run for the cut region (M2d.2); a different
    /// request runs it again.
    pub asked: Option<Value>,
    /// Why the cut region is not shown, or what it leaves uncut: the banner's note.
    pub region_note: Option<String>,
    /// How faces are picked (`view3d::groups`): one at a time, a pocket's floor with its
    /// walls (M2j.9), or a profile's loop of walls (M2j.10).
    pub picking: Picking,
    /// Why the last click was refused (a pocket's face it cannot use, an edge with no flat face
    /// above it): the banner says it until the next click that picks.
    pub refused: Option<String>,
    /// The job's edges past the part's, kept as they are ([`past_note`]): the banner says so
    /// while the mode is on.
    pub past: Option<String>,
}

impl GeometryMode {
    /// Adds contour `curve` to the choice, or removes it when it is chosen.
    pub fn toggle(&mut self, curve: usize) {
        if curve >= self.count {
            return;
        }
        match self.chosen.binary_search(&curve) {
            Ok(i) => {
                self.chosen.remove(i);
            }
            Err(i) => self.chosen.insert(i, curve),
        }
    }

    /// A click (or Space) on contour or face `index`: [`Self::toggle`] for a contour; for a
    /// face, the faces [`Picking::group`] takes with it (a pocket's floor with its walls, a
    /// profile's loop of walls) are added together, or removed together when the face is
    /// chosen. A face the operation cannot use adds nothing, and [`Self::refused`] says why.
    pub fn choose(&mut self, index: usize, scene: &PickScene) {
        if self.edges {
            self.choose_edges(scene, index);
            return;
        }
        if self.faces.is_none() {
            self.toggle(index);
            return;
        }
        match self.picking.group(scene, &self.part, index) {
            Ok(group) => {
                let on = self.chosen.binary_search(&index).is_err();
                for f in group {
                    if self.chosen.binary_search(&f).is_err() == on {
                        self.toggle(f);
                    }
                }
                self.refused = None;
            }
            Err(why) => self.refused = Some(why),
        }
    }

    /// *All faces like this* (M2m.15): adds every face like the current one
    /// ([`crate::view3d::groups::like`]) that the chips let a click pick, and returns how many
    /// it added. Nothing without a current face, or for contours.
    pub fn choose_like(&mut self, scene: &PickScene) -> usize {
        let Some(face) = self.current.filter(|_| self.faces.is_some()) else {
            return 0;
        };
        let choosing = self.choosing();
        let mut added = 0;
        for f in crate::view3d::groups::like(scene, &self.part, face) {
            if self.chosen.binary_search(&f).is_err()
                && choosing.pickable(scene, &choosing.picked(f))
            {
                self.toggle(f);
                added += 1;
            }
        }
        self.refused = None;
        added
    }

    /// The diameter of the current contour (the last one clicked or reached by the keyboard)
    /// when it is a full circle of the drawing, mm (M2l.15).
    pub fn current_diameter(&self, scene: &PickScene) -> Option<f64> {
        if self.faces.is_some() {
            return None;
        }
        scene.drawing(&self.part)?.diameter(self.current?)
    }

    /// The circles of the drawing of diameter `d` that a click could pick (its chip on),
    /// chosen or not, ascending: what *Every Ø d circle* counts and leaves chosen (M2l.15).
    pub fn circles_of_diameter(&self, scene: &PickScene, d: f64) -> Vec<usize> {
        let Some(drawing) = scene.drawing(&self.part) else {
            return Vec::new();
        };
        let choosing = self.choosing();
        drawing
            .circles_of_diameter(d)
            .into_iter()
            .filter(|&c| c < self.count && choosing.pickable(scene, &choosing.picked(c)))
            .collect()
    }

    /// Adds every circle of [`Self::circles_of_diameter`] not chosen yet; how many it added
    /// (M2l.15). One chosen stays chosen.
    pub fn choose_diameter(&mut self, scene: &PickScene, d: f64) -> usize {
        let mut added = 0usize;
        for c in self.circles_of_diameter(scene, d) {
            if self.chosen.binary_search(&c).is_err() {
                self.toggle(c);
                added = added.saturating_add(1);
            }
        }
        added
    }

    /// The height of the floor among the faces chosen (M2j.9), in the scene's frame: `Ok(None)`
    /// without one; `Err` with two of them when floors lie at heights further apart than a
    /// floor's flatness (`pathcraft_strategy::picked::FLAT_TOL`), which the pocket refuses.
    pub fn floor_height(&self, scene: &PickScene) -> Result<Option<f64>, (f64, f64)> {
        let mut heights = self.chosen.iter().filter_map(|&f| {
            scene
                .face_kind(&self.part, f)
                .filter(|k| k.kind == FaceKindName::Floor)
                .and_then(|k| k.height)
        });
        let Some(first) = heights.next() else {
            return Ok(None);
        };
        match heights.find(|h| (h - first).abs() > pathcraft_strategy::picked::FLAT_TOL) {
            Some(other) => Err((first, other)),
            None => Ok(Some(first)),
        }
    }

    /// The banner's note while floors at different heights are chosen (M2j.9): the pocket
    /// takes one, and *Done* leaves the depth as it is.
    pub fn floors_note(&self, scene: &PickScene) -> Option<String> {
        if self.picking != Picking::Pocket {
            return None;
        }
        let (a, b) = self.floor_height(scene).err()?;
        let mm = |v: f64| {
            crate::form::number_text(&serde_json::json!((v * 1000.0).round() / 1000.0 + 0.0))
        };
        Some(format!(
            "The floors chosen lie at different heights ({} and {} in the view): a pocket takes \
             one floor, so Done leaves the depth as it is and the pocket is refused until one \
             height is left",
            mm(a),
            mm(b)
        ))
    }

    /// A chamfer's side and width from the slopes chosen (M2j.11): the side of the outermost
    /// band (the widest), `outside` round material and `inside` round a cavity, as for a
    /// profile's walls; the width the mean of the chosen slopes' widths across the axis
    /// (`groups::band_width`). `None` without slopes, or where the side cannot be told.
    pub fn chamfer_values(&self, scene: &PickScene) -> Option<(&'static str, f64)> {
        let mut bands: Vec<Vec<usize>> = Vec::new();
        for &f in &self.chosen {
            if bands.iter().any(|b| b.contains(&f)) {
                continue;
            }
            let b: Vec<usize> = groups::band(scene, &self.part, f)
                .into_iter()
                .filter(|w| self.chosen.binary_search(w).is_ok())
                .collect();
            if !b.is_empty() {
                bands.push(b);
            }
        }
        let outer = bands.iter().max_by(|a, b| {
            groups::extent(scene, &self.part, a).total_cmp(&groups::extent(scene, &self.part, b))
        })?;
        let side = match groups::round_material(scene, &self.part, outer)? {
            true => "outside",
            false => "inside",
        };
        Some((side, groups::band_width(scene, &self.part, &self.chosen)?))
    }

    /// The banner's note while a chamfer's slopes are chosen whose angle the tool's half angle
    /// `tool_half_deg` does not fit (M2j.11): the bevel's angle to the axis is 90° less the
    /// slopes' normal's, and a tool further from it than the chamfer's
    /// `pathcraft_strategy::chamfer::ANGLE_TOL_DEG` leaves material, which the engine warns of
    /// (`faces_differ`). `None` while edges are chosen.
    pub fn angle_note(&self, scene: &PickScene, tool_half_deg: Option<f64>) -> Option<String> {
        // Edges are no slopes: `chosen` holds edge indices then (M2j.17).
        if self.picking != Picking::Chamfer || self.edges || self.chosen.is_empty() {
            return None;
        }
        let angles: Vec<f64> = self
            .chosen
            .iter()
            .filter_map(|&f| scene.face_kind(&self.part, f)?.angle_deg)
            .collect();
        if angles.is_empty() {
            return None;
        }
        let bevel = 90.0 - angles.iter().sum::<f64>() / angles.len() as f64;
        let deg = |v: f64| (v * 10.0).round() / 10.0;
        match tool_half_deg {
            Some(t) if (t - bevel).abs() > pathcraft_strategy::chamfer::ANGLE_TOL_DEG => {
                Some(format!(
                    "The slopes lie {}° from the tool axis, the tool's flank {}° (a {}° tool): \
                     it leaves material on them, and Calculate warns that the angles differ",
                    deg(bevel),
                    deg(t),
                    deg(2.0 * t)
                ))
            }
            Some(_) => None,
            None => Some(format!(
                "The slopes lie {}° from the tool axis: choose a chamfer mill or a V-bit of {}° \
                 for them",
                deg(bevel),
                deg(2.0 * bevel)
            )),
        }
    }

    /// The banner's note while a profile's walls are chosen whose side cannot be told (M2j.10):
    /// *Done* then leaves the side and the bottom as they are.
    pub fn walls_note(&self, scene: &PickScene) -> Option<String> {
        (self.picking == Picking::Profile
            && !self.chosen.is_empty()
            && self.profile_values(scene).is_none())
        .then(|| {
            "The walls chosen do not tell which side the material is on (the view gives no \
             normals for them), so Done leaves the side and the bottom as they are"
                .to_owned()
        })
    }

    /// A profile's side and bottom from the walls chosen (M2j.10), in the scene's frame: the
    /// side of the outermost loop (the widest), `outside` round material and `inside` round a
    /// cavity, as the strategy reads the loops' nesting (`pathcraft_strategy::profile`); the
    /// bottom at the walls' lowest point. `None` without walls, or where the side cannot be
    /// told.
    pub fn profile_values(&self, scene: &PickScene) -> Option<(&'static str, f64)> {
        // Each loop is walked once from its first chosen wall (`wall_loop` visits each face
        // of the part once), so this costs the chosen loops times the part's faces at most.
        let mut loops: Vec<Vec<usize>> = Vec::new();
        for &f in &self.chosen {
            if loops.iter().any(|l| l.contains(&f)) {
                continue;
            }
            let l: Vec<usize> = groups::wall_loop(scene, &self.part, f)
                .into_iter()
                .filter(|w| self.chosen.binary_search(w).is_ok())
                .collect();
            if !l.is_empty() {
                loops.push(l);
            }
        }
        let outer = loops.iter().max_by(|a, b| {
            groups::extent(scene, &self.part, a).total_cmp(&groups::extent(scene, &self.part, b))
        })?;
        let side = match groups::round_material(scene, &self.part, outer)? {
            true => "outside",
            false => "inside",
        };
        let low = self
            .chosen
            .iter()
            .filter_map(|&f| scene.face_kind(&self.part, f)?.low)
            .reduce(f64::min)?;
        Some((side, low))
    }

    /// Moves the keyboard's current contour to the next one (`forward`) or the previous one
    /// that `allowed` lets the mode choose, around the end; from none, to the first or the
    /// last. The contours of a chip switched off are skipped as the click skips them (M2c.12);
    /// with none allowed there is no current contour.
    pub fn step(&mut self, forward: bool, allowed: impl Fn(usize) -> bool) {
        let n = self.count;
        let start = self.current.filter(|&c| c < n);
        self.current = (1..=n)
            .map(|k| match (start, forward) {
                (None, true) => k - 1,
                (None, false) => n - k,
                (Some(c), true) => (c + k) % n,
                (Some(c), false) => (c + n - k % n) % n,
            })
            .find(|&c| allowed(c));
    }

    /// The banner's headline: "Choose the geometry of pocket".
    pub fn headline(&self) -> String {
        format!("Choose the geometry of {}", self.op)
    }

    /// The banner's chips (M2c.12): one per kind the operation can use, none when it can use
    /// one kind only.
    pub fn chips(&self) -> Vec<PickKind> {
        if self.usable.len() > 1 {
            self.usable.iter().collect()
        } else {
            Vec::new()
        }
    }

    /// Switches the chip of `kind` on or off; a kind the operation cannot use stays off.
    pub fn set_kind(&mut self, kind: PickKind, on: bool) {
        self.kinds = self.kinds.with(kind, on).and(self.usable);
    }

    /// What a click adds, the kinds whose filter is on: "Click contours to add or remove them".
    pub fn click_hint(&self) -> String {
        let on = self.usable.and(self.kinds);
        if on.is_empty() {
            format!("{FILTER} nothing: tick a kind to pick it")
        } else {
            format!("Click {} to add or remove them", on.words())
        }
    }

    /// What is chosen, one and many: a contour of a drawing, or a face of a solid.
    pub fn nouns(&self) -> (&'static str, &'static str) {
        match (self.edges, &self.faces) {
            (true, _) => ("edge", "edges"),
            (false, Some(_)) => ("face", "faces"),
            (false, None) => ("contour", "contours"),
        }
    }

    /// [`Self::choose`] for edges (M2j.17): adds the edges a click on edge `index` picks (its
    /// chain round the outline, `PickScene::edge_chain`), or removes them when all of them are
    /// chosen; an edge with no chain is removed alone when chosen, else [`Self::refused`] says
    /// why.
    fn choose_edges(&mut self, scene: &PickScene, index: usize) {
        self.refused = None;
        match scene.edge_chain(&self.part, index) {
            Ok(chain) => {
                let all = chain.iter().all(|e| self.chosen.binary_search(e).is_ok());
                for e in chain.into_iter().filter(|&e| e < self.count) {
                    match (self.chosen.binary_search(&e), all) {
                        (Ok(i), true) => {
                            self.chosen.remove(i);
                        }
                        (Err(i), false) => self.chosen.insert(i, e),
                        _ => {}
                    }
                }
            }
            // A chosen edge without a chain (from a job file) is removed alone; another says why
            // it picks nothing.
            Err(why) => match self.chosen.binary_search(&index) {
                Ok(i) => {
                    self.chosen.remove(i);
                }
                Err(_) => self.refused = Some(why),
            },
        }
    }

    /// The banner's tooltip: the pointer's and the keyboard's ways to choose.
    pub fn keys(&self) -> &'static str {
        match (self.edges, &self.faces) {
            (true, _) => KEYS_EDGES,
            (false, Some(_)) => KEYS_FACES,
            (false, None) => KEYS,
        }
    }

    /// The banner's second line: how many are chosen, and what they replace.
    pub fn status(&self) -> String {
        let mut t = format!(
            "{} of {} {} of {} chosen",
            self.chosen.len(),
            self.count,
            self.nouns().1,
            self.part
        );
        if let Some(r) = &self.replaces {
            t.push_str(&format!("; they replace {r}"));
        }
        t
    }

    /// What the view draws and picks while the mode is on.
    pub fn choosing(&self) -> Choosing {
        Choosing {
            op: self.op.clone(),
            usable: self.usable,
            kinds: self.kinds,
            part: self.part.clone(),
            chosen: self.chosen.clone(),
            current: self.current,
            picking: self.picking,
        }
    }
}

/// The banner's tooltip: the pointer's and the keyboard's ways to choose.
pub const KEYS: &str = "Click a contour to add it, a chosen one to remove it; clicks elsewhere do \
                        nothing. Keyboard: Up and Down move to the previous or next contour (drawn \
                        with a halo), Space or Enter adds or removes it, Escape cancels. Done puts \
                        the choice into the editor; its Apply sends it.";

/// [`KEYS`] while faces are chosen (M2h.11).
pub const KEYS_FACES: &str = "Click a face of the part to add it, a chosen one to remove it; \
                              clicks elsewhere do nothing. A face is picked where it is in \
                              front: orbit to reach the others. Keyboard: Up and Down move to \
                              the previous or next face (drawn with a halo), Space or Enter \
                              adds or removes it, Escape cancels. Done puts the choice into \
                              the editor; its Apply sends it.";

/// [`KEYS`] while a chamfer's edges are chosen (M2j.17).
pub const KEYS_EDGES: &str = "Click an edge of the part to add its whole chain round the flat \
                              face above it, a chosen one to remove the chain; clicks \
                              elsewhere do nothing. An edge is picked where it is in front: \
                              orbit to reach the others. Keyboard: Up and Down move to the \
                              previous or next edge (drawn with a halo), Space or Enter adds or \
                              removes its chain, Escape cancels. Done puts the choice into the \
                              editor; its Apply sends it.";

/// The contour indices (from 0) of the list `text` shows from 1; `None` when it does not read.
fn shown_curves(text: &str) -> Option<Vec<usize>> {
    text.split([',', ' '])
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<usize>().ok()?.checked_sub(1))
        .collect()
}

impl Shell {
    /// The selection mode, while an operation's contours are chosen.
    pub fn geometry_mode(&self) -> Option<&GeometryMode> {
        self.geometry_mode.as_ref()
    }

    /// The half angle (degrees) of the tool the form `key` chooses, as the job has it (M2j.11):
    /// `Some(Some(θ))` for a chamfer mill or a V-bit, `Some(None)` for a job tool of another
    /// kind; `None` for a tool the job does not have yet (one from the library), which is not
    /// judged.
    fn form_tool_half_angle(&self, key: &str) -> Option<Option<f64>> {
        let form = self.ws.forms.get(key)?;
        let id = form.values.get("/tool").map(|s| s.trim().to_owned())?;
        let job = self.ws.job.as_ref()?;
        let tools = job.job["tools"].as_array()?;
        let cutter = &tools
            .iter()
            .find(|t| t["id"].as_str() == Some(id.as_str()))?["tool"]["cutter"];
        Some(match cutter["kind"].as_str() {
            Some("chamfer" | "vbit") => cutter["angle"].as_f64().map(|a| a / 2.0),
            _ => None,
        })
    }

    /// The drawing an operation's contours come from, by the part chosen in its form (`part`,
    /// empty for the job's only part), and how many contours the 3D view shows of it; why
    /// there is none. For an operation that reads faces (M2h.11, `usable` has faces): the solid
    /// whose faces are chosen and how many the view shows of it. For a chamfer on a solid
    /// (`usable` has edges, M2j.17): its B-rep edges. Also says which of them the mode chooses.
    fn mode_part(&self, part: &str, usable: PickKinds) -> Result<(String, usize, By), String> {
        let part = self.resolve_part(part)?;
        self.part_count(part, usable)
    }

    /// The part a form names (`part`, empty for the job's only part).
    fn resolve_part(&self, part: &str) -> Result<String, String> {
        Ok(match part {
            "" => {
                let parts = self
                    .ws
                    .job
                    .as_ref()
                    .map(|j| j.ids("parts"))
                    .unwrap_or_default();
                match parts.as_slice() {
                    [one] => one.clone(),
                    _ => return Err("Choose the geometry part first".to_owned()),
                }
            }
            p => p.to_owned(),
        })
    }

    /// What an operation of `kind` can use on the part a form names (`part`): its faces where
    /// it reads them, or a pocket's on a 3D part (M2j.9), else contours.
    ///
    /// A chamfer on a 3D part picks its bands of slopes or its edges: a form that selects faces
    /// (`choice`, the form's `/geometry/select#`) keeps them, so a job's faces are never turned
    /// into edges; otherwise [`Self::part_count`] takes the edges where the part has them.
    fn usable_at(&self, kind: &str, part: &str, choice: Option<&str>) -> PickKinds {
        let solid = self
            .resolve_part(part)
            .ok()
            .is_some_and(|p| self.view.pick_scene().is_some_and(|s| s.has_solid(&p)));
        let usable = crate::view3d::filter::usable_on(kind, solid);
        if choice == Some("faces") && usable.contains(PickKind::Face) {
            PickKinds::of(
                &usable
                    .iter()
                    .filter(|&k| k != PickKind::Edge)
                    .collect::<Vec<_>>(),
            )
        } else {
            usable
        }
    }

    /// The geometry choice (`faces`, `edges`, `curves`, ...) of the form `key` over `source`
    /// as it stands, like [`Self::form_part`].
    fn form_choice(&self, key: &str, source: &Value) -> Option<String> {
        match self.ws.forms.get(key).filter(|f| f.source == *source) {
            Some(f) => f.values.get(SELECT_CHOICE).map(|s| s.trim().to_owned()),
            None => source["geometry"]["select"]
                .as_object()
                .and_then(|o| o.keys().next().cloned()),
        }
    }

    /// Whether choosing what `usable` offers on the part a form names (`part`) reads the
    /// tool axis: faces always, edges on a solid (the floor above an edge is read against the
    /// axis of the operation the view shows, M2j.17), contours never.
    fn reads_the_axis(&self, usable: PickKinds, part: &str) -> bool {
        usable.contains(PickKind::Face)
            || (usable.contains(PickKind::Edge)
                && self
                    .resolve_part(part)
                    .ok()
                    .is_some_and(|p| self.view.pick_scene().is_some_and(|s| s.has_solid(&p))))
    }

    /// [`Self::mode_part`] for a part resolved.
    fn part_count(&self, part: String, usable: PickKinds) -> Result<(String, usize, By), String> {
        let scene = self.view.pick_scene();
        // Without a scene yet the part may be a solid: what the mode picks is not known.
        if usable.contains(PickKind::Edge) && scene.is_none() {
            return Err(format!(
                "The 3D view is still loading: once it shows {part}, its edges or contours can \
                 be chosen"
            ));
        }
        if usable.contains(PickKind::Edge) && scene.is_some_and(|s| s.has_solid(&part)) {
            let count = scene.map_or(0, |s| s.edge_count(&part));
            // A chamfer on a part without edges (a mesh) picks its bands of slopes (M2j.11).
            match (count, scene) {
                (0, _) if usable.contains(PickKind::Face) => {}
                (0, Some(s)) => return Err(s.no_edges_why(&part)),
                (n, _) => return Ok((part, n, By::Edges)),
            }
        }
        if usable.contains(PickKind::Face) {
            let count = scene.map_or(0, |s| s.face_count(&part));
            return match (count, scene) {
                (0, Some(s)) if s.has_solid(&part) => Err(format!(
                    "{part} has no faces to choose: it is a mesh (STL or 3MF) without a planar \
                     face, and the facets of curved surfaces are not offered. The operation \
                     works on the whole part; a STEP file of the part has its faces"
                )),
                (0, Some(s)) if s.drawing(&part).is_some() => Err(format!(
                    "{part} is a 2D drawing: faces are chosen on a 3D part (a STEP file)"
                )),
                (0, _) => Err(format!("The 3D view shows no faces of {part}")),
                (n, _) => Ok((part, n, By::Faces)),
            };
        }
        let count = scene
            .and_then(|s| s.drawing(&part))
            .map_or(0, |d| d.curves.len());
        if count == 0 {
            return Err(format!(
                "The 3D view shows no contours of {part}: the 2D operations (profile, pocket, \
                 drill, thread milling, …) read a 2D drawing (DXF or SVG)"
            ));
        }
        Ok((part, count, By::Contours))
    }

    /// The form `key` over `source`'s values as they stand (the editor's form while it is over
    /// `source`, else the values `source` loads with).
    fn form_part(&self, key: &str, source: &Value) -> String {
        match self.ws.forms.get(key).filter(|f| f.source == *source) {
            Some(f) => f.values.get(PART).map(|s| s.trim().to_owned()),
            None => source["geometry"]["part"].as_str().map(str::to_owned),
        }
        .unwrap_or_default()
    }

    /// Why *Select geometry* cannot start for the editor of form `key` over `source` (an
    /// operation); `None` when it can.
    pub(crate) fn choose_why_not(&self, key: &str, source: &Value) -> Option<String> {
        if self.geometry_mode.as_ref().is_some_and(|m| m.form == key) {
            return Some(
                "Choosing in the 3D view now: Done or Cancel over the view ends it".to_owned(),
            );
        }
        let part = self.form_part(key, source);
        let choice = self.form_choice(key, source);
        let usable = self.usable_at(&crate::editors::op_kind(source), &part, choice.as_deref());
        // On a rotary setup faces, and the floors above edges, are read at the operation's
        // index angle (M6.16).
        if self.reads_the_axis(usable, &part)
            && let Some(why) = self.rotary_pick_why_not(key)
        {
            return Some(why);
        }
        self.mode_part(&part, usable).err()
    }

    /// *Select geometry* in the editor of form `key`: starts the mode on its operation's
    /// drawing with what the form chooses now. Nothing is sent.
    pub(crate) fn start_geometry_mode(&mut self, key: &str) {
        let Some(form) = self.ws.forms.get(key) else {
            return;
        };
        let source = form.source.clone();
        let part = form.values.get(PART).map(|s| s.trim().to_owned());
        let kind = crate::editors::op_kind(&source);
        let choice = form.values.get(SELECT_CHOICE).map(|s| s.trim());
        let usable = self.usable_at(&kind, part.as_deref().unwrap_or_default(), choice);
        if self.reads_the_axis(usable, part.as_deref().unwrap_or_default())
            && self.rotary_pick_why_not(key).is_some()
        {
            return;
        }
        let Ok((part, count, by)) = self.mode_part(part.as_deref().unwrap_or_default(), usable)
        else {
            return;
        };
        // What the mode picks on this part: a chamfer's edges on a solid, its contours on a
        // drawing (M2j.17), one kind either way.
        let usable = match by {
            By::Edges => PickKinds::of(&[PickKind::Edge]),
            _ => PickKinds::of(
                &usable
                    .iter()
                    .filter(|&k| k != PickKind::Edge)
                    .collect::<Vec<_>>(),
            ),
        };
        // The file the faces or edges count in, as the scene shows the part now.
        let faces = match by {
            By::Faces => match self.view.pick_scene().and_then(|s| s.faces_sha256(&part)) {
                Some(sha) => Some(sha.to_owned()),
                None => return,
            },
            By::Edges => match self.view.pick_scene().and_then(|s| s.edges_sha256(&part)) {
                Some(sha) => Some(sha.to_owned()),
                None => return,
            },
            By::Contours => None,
        };
        let (start, replaces) = match (by, &faces, self.view.pick_scene()) {
            (By::Faces, Some(sha), Some(scene)) => {
                start_of_faces(form, sha, Picks::FACES, |e| scene.face_named(&part, e))
            }
            // Edges past the part's are kept, never dropped (rule 2): Done writes them back,
            // the engine refuses them, and the banner names them.
            (By::Edges, Some(sha), Some(_)) => start_of_faces(form, sha, Picks::EDGES, Some),
            (By::Contours, _, _) => start_of(form, count),
            _ => return,
        };
        // A whole part's faces are not all chosen to start with: the faces are added.
        let from_all = faces.is_none()
            && !matches!(
                form.values.get(SELECT_CHOICE).map(|s| s.trim()),
                Some("curves" | "regions")
            );
        let op = match &self.ws.selection {
            Selection::Op(id) => id.clone(),
            Selection::NewOp(kind) => {
                format!("the new {}", crate::labels::op_kind(kind).to_lowercase())
            }
            _ => return,
        };
        let past = past_note(&start, count);
        self.geometry_mode = Some(GeometryMode {
            form: key.to_owned(),
            op,
            source,
            part,
            count,
            faces,
            chosen: start.clone(),
            start,
            current: None,
            replaces,
            from_all,
            usable,
            kinds: usable,
            edges: by == By::Edges,
            banner: None,
            asked: None,
            region_note: None,
            picking: Picking::of(&kind),
            refused: None,
            past,
        });
        self.repaint = true;
    }

    /// Ends the mode: with `done`, the choice goes into the editor's form as a change not
    /// applied yet; otherwise the form stays as it was.
    pub(crate) fn end_geometry_mode(&mut self, done: bool) {
        let Some(m) = self.geometry_mode.take() else {
            return;
        };
        self.view.set_choosing(None);
        self.view.set_cut_region(None);
        self.repaint = true;
        // The same choice changes nothing, except that a pocket's or a profile's faces fill in
        // the values they give (M2j.9, M2j.10), which the form may not have yet.
        let fills = matches!(
            m.picking,
            Picking::Pocket | Picking::Profile | Picking::Chamfer
        ) && m.faces.is_some();
        if !done || (m.chosen == m.start && !fills) || m.chosen.is_empty() {
            return;
        }
        let Some(form) = self.ws.forms.get_mut(&m.form) else {
            return;
        };
        if m.edges {
            // The edges with the file they count in (M2j.17): an edge's index is its entry.
            let Some(sha) = &m.faces else {
                return;
            };
            form.values
                .insert(SELECT_CHOICE.to_owned(), "edges".to_owned());
            form.values.insert(
                SELECT_EDGES.to_owned(),
                crate::labels::contour_list(&m.chosen),
            );
            form.values.insert(EDGES_FILE.to_owned(), sha.clone());
        } else if let Some(sha) = &m.faces {
            // The faces with the file they count in, which goes wherever they go; a mesh
            // part's face is recorded by its first triangle (M2h.11).
            let Some(scene) = self.view.pick_scene() else {
                return;
            };
            // In the workpiece frame, as the job's heights are (the scene may be in the job's).
            let floor = (m.picking == Picking::Pocket)
                .then(|| m.floor_height(scene).ok().flatten())
                .flatten()
                .and_then(|h| self.view.workpiece_z(h));
            let walls = (m.picking == Picking::Profile)
                .then(|| m.profile_values(scene))
                .flatten()
                .and_then(|(side, low)| Some((side, self.view.workpiece_z(low)?)));
            let band = (m.picking == Picking::Chamfer)
                .then(|| m.chamfer_values(scene))
                .flatten();
            let Some(mut entries) = m
                .chosen
                .iter()
                .map(|&f| scene.face_entry(&m.part, f))
                .collect::<Option<Vec<usize>>>()
            else {
                return;
            };
            entries.sort_unstable();
            let Some(form) = self.ws.forms.get_mut(&m.form) else {
                return;
            };
            form.values
                .insert(SELECT_CHOICE.to_owned(), "faces".to_owned());
            form.values.insert(
                SELECT_FACES.to_owned(),
                crate::labels::contour_list(&entries),
            );
            form.values.insert(FACES_FILE.to_owned(), sha.clone());
            // The values the faces give, as changes not applied yet that stay editable: a
            // pocket's depth from its floor (M2j.9), a profile's side and bottom from its walls
            // (M2j.10). Filled where the faces changed or the form has none: a value the user
            // gave for the same faces stays, so the engine can say it differs (`faces_differ`)
            // or refuse it where it would cut the part (D132).
            let changed = m.chosen != m.start;
            let mut fill = |key: &str, value: String| {
                if changed || form.values.get(key).is_none_or(|v| v.trim().is_empty()) {
                    form.values.insert(key.to_owned(), value);
                }
            };
            if let Some(h) = floor {
                fill(BOTTOM, crate::form::number_text(&json!(h + 0.0)));
            }
            if let Some((side, low)) = walls {
                fill(SIDE, side.to_owned());
                fill(BOTTOM, crate::form::number_text(&json!(low + 0.0)));
            }
            // A chamfer's side and width from its band (M2j.11), the same way: a width or a
            // side then given differently is the engine's warning or error (D132).
            if let Some((side, width)) = band {
                fill(CHAMFER_SIDE, side.to_owned());
                // To the scene's own precision: its vertices are `f32`.
                fill(
                    WIDTH,
                    crate::form::number_text(&json!(f64::from(width as f32) + 0.0)),
                );
            }
        } else if m.from_all && m.chosen.len() == m.count {
            form.values
                .insert(SELECT_CHOICE.to_owned(), "all".to_owned());
        } else {
            form.values
                .insert(SELECT_CHOICE.to_owned(), "curves".to_owned());
            form.values.insert(
                SELECT_CURVES.to_owned(),
                crate::labels::contour_list(&m.chosen),
            );
        }
    }

    /// Ends the mode as *Cancel* when it chooses for the form `key` (the editor's *Reset all* or *Close*).
    pub(crate) fn cancel_geometry_mode_of(&mut self, key: &str) {
        if self.geometry_mode.as_ref().is_some_and(|m| m.form == key) {
            self.end_geometry_mode(false);
        }
    }

    /// Before the 3D view is drawn: the mode ends as *Cancel* when its operation is no longer
    /// the one edited (another node selected, the form loaded again, another part chosen);
    /// otherwise the view is told what to draw and pick.
    pub(crate) fn sync_geometry_mode(&mut self) {
        let Some(m) = &self.geometry_mode else {
            self.view.set_choosing(None);
            self.view.set_cut_region(None);
            return;
        };
        let editing = match &self.ws.selection {
            Selection::Op(id) => m.form == format!("op:{id}"),
            Selection::NewOp(_) => m.form == "new-op",
            _ => false,
        };
        // The same part as when the mode started: for faces also the same file (a scene
        // loaded again from another file has other faces behind the same numbers).
        let same = self.ws.forms.get(&m.form).is_some_and(|f| {
            f.source == m.source
                && self
                    .mode_part(f.values.get(PART).map_or("", |s| s.trim()), m.usable)
                    .is_ok_and(|(p, n, _)| p == m.part && n == m.count)
                && m.faces.as_deref()
                    == self
                        .view
                        .pick_scene()
                        .and_then(|s| {
                            if m.edges {
                                s.edges_sha256(&m.part)
                            } else {
                                s.faces_sha256(&m.part)
                            }
                        })
                        .filter(|_| m.faces.is_some())
        });
        if editing && same {
            let c = m.choosing();
            self.view.set_choosing(Some(c));
            self.sync_cut_region();
        } else {
            self.end_geometry_mode(false);
        }
    }

    /// The `op.region` params for the operation of the mode as its editor would apply it with
    /// the contours chosen; `None` while nothing is chosen.
    fn cut_region_request(&self) -> Option<Value> {
        let m = self.geometry_mode.as_ref()?;
        // Faces have no cut region: `op.region` shows a 2D selection's.
        if m.chosen.is_empty() || m.faces.is_some() {
            return None;
        }
        let (mut op, setup, tools) = self.op_as_edited(&m.form)?;
        // As *Done* writes it: every contour of a mode started from *All of the part* is
        // still all of it (which leaves its open curves out of a pocket).
        let select = if m.from_all && m.chosen.len() == m.count {
            json!("all")
        } else {
            json!({ "curves": m.chosen })
        };
        let geometry = op.as_object_mut()?.entry("geometry").or_insert(json!({}));
        geometry.as_object_mut()?.insert("select".into(), select);
        geometry
            .as_object_mut()?
            .insert("part".into(), Value::String(m.part.clone()));
        let mut params = json!({ "session": true, "setup": setup, "op": op });
        if !tools.is_empty() {
            params["tools"] = Value::Array(tools);
        }
        Some(params)
    }

    /// Runs `op.region` when its request changed (M2d.2, module docs) and gives the view the
    /// area, or the banner the reason there is none.
    fn sync_cut_region(&mut self) {
        // Asked once a long command is done (M2e.8).
        if self.busy() {
            return;
        }
        let request = self.cut_region_request();
        if self.geometry_mode.as_ref().map(|m| &m.asked) == Some(&request) {
            return;
        }
        let (region, note) = match &request {
            None => (None, None),
            Some(params) => match self.call(crate::actions::CUT_REGION, params.clone()) {
                Ok(v) => match CutRegion::from_value(&v["value"]) {
                    Ok(r) => (Some(Arc::new(r)), region_warning(&v)),
                    Err(e) => (None, Some(format!("No cut region shown: {e}"))),
                },
                Err(e) => (None, Some(format!("No cut region: {}", e.message))),
            },
        };
        self.view.set_cut_region(region);
        if let Some(m) = &mut self.geometry_mode {
            m.asked = request;
            m.region_note = note;
        }
        self.repaint = true;
    }

    /// The job changed (an undo, an edit elsewhere): the cut region is asked for again.
    pub(crate) fn job_changed_while_choosing(&mut self) {
        if let Some(m) = &mut self.geometry_mode {
            m.asked = None;
        }
    }

    /// A click in the 3D view while the mode is on: a contour of its drawing is added or
    /// removed; anything else does nothing.
    pub(crate) fn geometry_mode_click(&mut self, picked: Option<&Picked>) {
        let scene = self.view.pick_scene();
        let Some(m) = &mut self.geometry_mode else {
            return;
        };
        let (Some(p), Some(index)) = (
            picked,
            match picked {
                Some(Picked::Contour { curve, .. }) => Some(*curve),
                Some(Picked::Face { face, .. }) => Some(*face),
                Some(Picked::Edge { edge, .. }) => Some(*edge),
                _ => None,
            },
        ) else {
            return;
        };
        if let Some(s) = scene.filter(|s| m.choosing().pickable(s, p)) {
            m.choose(index, s);
            m.current = Some(index);
        }
    }

    /// The mode's keys, before any shortcut (see the module docs).
    pub(crate) fn geometry_mode_keys(&mut self, ctx: &egui::Context) {
        if self.geometry_mode.is_none() || ctx.text_edit_focused() {
            return;
        }
        let unfocused = ctx.memory(|m| m.focused()).is_none();
        let none = egui::Modifiers::NONE;
        let (escape, up, down, toggle) = ctx.input_mut(|i| {
            let escape = i.consume_key(none, egui::Key::Escape);
            let up = i.consume_key(none, egui::Key::ArrowUp);
            let down = i.consume_key(none, egui::Key::ArrowDown);
            let toggle = unfocused
                && (i.consume_key(none, egui::Key::Space) | i.consume_key(none, egui::Key::Enter));
            (escape, up, down, toggle)
        });
        if escape {
            self.end_geometry_mode(false);
            return;
        }
        let scene = self.view.pick_scene();
        let Some(m) = &mut self.geometry_mode else {
            return;
        };
        let choosing = m.choosing();
        let allowed = |index| scene.is_some_and(|s| choosing.pickable(s, &choosing.picked(index)));
        if up {
            m.step(false, allowed);
        }
        if down {
            m.step(true, allowed);
        }
        // A current contour whose chip was switched off is greyed: Space leaves it alone.
        if toggle
            && let Some(c) = m.current.filter(|&c| allowed(c))
            && let Some(s) = scene
        {
            m.choose(c, s);
        }
        if up || down || toggle {
            self.repaint = true;
        }
    }

    /// The banner over the top of the 3D view's canvas while the mode is on: what is chosen
    /// for which operation, the selection filter's chips (M2c.12), and *Done* and *Cancel*. It
    /// is drawn after the canvas, so it takes the clicks over it.
    pub(crate) fn geometry_banner_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(m), Some(canvas)) = (&self.geometry_mode, self.view.canvas()) else {
            return;
        };
        let (headline, status, empty) = (m.headline(), m.status(), m.chosen.is_empty());
        let (keys, (one, many)) = (m.keys(), m.nouns());
        let note = m.region_note.clone();
        let refused: Vec<String> = m
            .refused
            .clone()
            .into_iter()
            .chain(m.past.clone())
            .collect();
        let tool = self.form_tool_half_angle(&m.form);
        let floors = self.view.pick_scene().and_then(|s| {
            m.floors_note(s)
                .or_else(|| m.walls_note(s))
                .or_else(|| tool.and_then(|t| m.angle_note(s, t)))
        });
        let (chips, kinds, hint) = (m.chips(), m.kinds, m.click_hint());
        // The current face, for *All faces like this* (M2m.15), with its kind in words.
        let like = m.faces.as_ref().and(m.current).and_then(|f| {
            let scene = self.view.pick_scene()?;
            let k = scene.face_kind(&m.part, f)?;
            Some(format!(
                "Adds every face like face {} ({}): of its kind, a floor at its height, a slope \
                 at its angle",
                crate::labels::contour_number(f),
                crate::view3d::groups::kind_words(k)
            ))
        });
        let mut like_clicked = false;
        // The current circle's diameter, and how many circles a click can pick have it.
        let diameter = self.view.pick_scene().and_then(|s| {
            let d = m.current_diameter(s)?;
            Some((d, m.circles_of_diameter(s, d).len()))
        });
        let units = crate::units::of(ui.ctx());
        // Along the top, right of the view cube (it stays in view), centred in the room left
        // there, or under the cube where that room is narrow (M2g.11).
        let builder = egui::UiBuilder::new()
            .max_rect(crate::view3d::banner_rect(canvas, 640.0))
            .layout(egui::Layout::top_down(egui::Align::Min));
        let (mut done, mut cancel) = (false, false);
        let mut switched: Option<(PickKind, bool)> = None;
        let mut same_diameter: Option<f64> = None;
        let shown = ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(canvas.intersect(ui.clip_rect()));
            let frame = theme::group_frame()
                .fill(theme::color::RIBBON)
                .stroke(egui::Stroke::new(1.0, theme::color::ACCENT_STROKE));
            frame.show(ui, |ui| {
                ui.set_width((ui.max_rect().width() - 2.0 * theme::space::L).max(0.0));
                ui.horizontal(|ui| {
                    theme::icon(
                        ui,
                        crate::icons::Icon::ViewIso,
                        theme::size::ICON,
                        theme::color::ACCENT_HIGHLIGHT,
                    );
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&headline)
                                    .color(theme::color::HEADING)
                                    .size(theme::size::BODY),
                            )
                            .wrap()
                            .sense(egui::Sense::hover()),
                        )
                        .on_hover_text(keys);
                        theme::hint(ui, &status);
                        // Why no cut region is shaded, or what it leaves uncut (M2d.2).
                        if let Some(n) = &note {
                            theme::status(ui, theme::Severity::Warning, n.as_str())
                                .on_hover_text(n.as_str());
                        }
                        // Why the last click on a pocket's face added nothing, and floors at
                        // two heights (M2j.9).
                        for n in refused.iter().chain(&floors) {
                            theme::status(ui, theme::Severity::Warning, n.as_str())
                                .on_hover_text(n.as_str());
                        }
                    });
                });
                // What a click adds, then the selection filter (M2c.12): a check box per usable
                // kind, which says what a click can pick (M2l.15: not an action).
                theme::hint(ui, &hint);
                if !chips.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        theme::hint(ui, FILTER);
                        for kind in chips {
                            if let Some(on) = chip(ui, kind, kinds.contains(kind)) {
                                switched = Some((kind, on));
                            }
                        }
                    });
                }
                // Every circle of the clicked one's diameter (M2l.15).
                if let Some((d, n)) = diameter {
                    let size = format!("Ø {}", units.len(d));
                    if ui
                        .add(
                            ActionButton::new(&format!("Every {size} circle ({n})"))
                                .named(SAME_DIAMETER)
                                .small(),
                        )
                        .on_hover_text(format!(
                            "Adds every circle of the drawing of {size}, as the one clicked last,                              that a click can pick (runs no command)"
                        ))
                        .clicked()
                    {
                        same_diameter = Some(d);
                    }
                }
                ui.horizontal(|ui| {
                    let d = ui
                        .add_enabled(
                            !empty,
                            ActionButton::new("Done")
                                .named(DONE)
                                .icon(crate::icons::Icon::Verified)
                                .primary(),
                        )
                        .on_hover_text(format!(
                            "Puts the {many} chosen into the operation's editor; its Apply \
                             sends them (runs no command)"
                        ))
                        .on_disabled_hover_text(format!("Choose at least one {one}, or Cancel"));
                    done = d.clicked();
                    let c = ui
                        .add(ActionButton::new("Cancel").named(CANCEL))
                        .on_hover_text("Keeps what the operation chose before (Escape)");
                    cancel = c.clicked();
                    if let Some(tip) = &like {
                        like_clicked = ui
                            .add(ActionButton::new(LIKE_THIS))
                            .on_hover_text(tip.as_str())
                            .clicked();
                    }
                });
            });
        });
        let scene = if like_clicked {
            self.view.pick_scene()
        } else {
            None
        };
        if let Some(m) = &mut self.geometry_mode {
            m.banner = Some(shown.response.rect);
            if let Some(s) = scene {
                m.choose_like(s);
                self.repaint = true;
            }
            if let Some((kind, on)) = switched {
                m.set_kind(kind, on);
                self.repaint = true;
            }
            if let (Some(d), Some(s)) = (same_diameter, self.view.pick_scene()) {
                m.choose_diameter(s, d);
                self.repaint = true;
            }
        }
        if done || cancel {
            self.end_geometry_mode(done);
        }
    }
}

/// The filter's check box of `kind` in the banner, on or off; what it was switched to when it
/// was clicked. The accessibility tree names it [`PickKind::name`] ("Pick circles"), a check
/// box (M2l.15: a toggled button read as an action).
fn chip(ui: &mut egui::Ui, kind: PickKind, on: bool) -> Option<bool> {
    let mut now = on;
    let r = ui.checkbox(&mut now, kind.label());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, kind.name()));
    let tip = if on {
        format!(
            "A click and the hover pick {}; untick to leave them out",
            kind.words()
        )
    } else {
        format!(
            "{} are left out of the click and the hover (greyed); tick to pick them again",
            kind.label()
        )
    };
    let r = r.on_hover_text(tip);
    r.clicked().then_some(!on)
}

/// What an `op.region` result leaves uncut, in words for the banner: its first warning, and
/// how many more there are.
fn region_warning(v: &Value) -> Option<String> {
    let warnings: Vec<&str> = v["diagnostics"]
        .as_array()?
        .iter()
        .filter(|d| d["severity"] == "warning")
        .filter_map(|d| d["message"].as_str())
        .collect();
    let first = warnings.first()?;
    Some(match warnings.len() {
        1 => (*first).to_owned(),
        n => format!("{first} (and {} more)", n - 1),
    })
}

/// What the mode starts with for a form over a solid whose file is `sha256` and whose faces
/// the selection's entries name through `named` (an index, or a mesh face's triangle): its
/// faces when they were chosen in that file; none for *All of the part* (faces are added
/// to an empty choice), and none for faces chosen in another file, which the choice then
/// replaces (named): their numbers say nothing in this file.
fn start_of_faces(
    form: &Form,
    sha256: &str,
    picks: Picks,
    named: impl Fn(usize) -> Option<usize>,
) -> (Vec<usize>, Option<String>) {
    let text = |k: &str| form.values.get(k).map_or("", |s| s.trim());
    if text(SELECT_CHOICE) != picks.choice {
        return (Vec::new(), None);
    }
    if text(picks.file) != sha256 {
        return (
            Vec::new(),
            Some(format!(
                "the {} chosen in another file of the part",
                picks.choice
            )),
        );
    }
    let mut c: Vec<usize> = shown_curves(text(picks.list))
        .unwrap_or_default()
        .into_iter()
        .filter_map(named)
        .collect();
    c.sort_unstable();
    c.dedup();
    (c, None)
}

/// The banner's note on the job's edges past the `count` the part has, in `chosen` (M2j.17):
/// they are kept, and the engine refuses them; `None` without any.
fn past_note(chosen: &[usize], count: usize) -> Option<String> {
    let past: Vec<String> = chosen
        .iter()
        .filter(|&&e| e >= count)
        .map(|e| e.saturating_add(1).to_string())
        .collect();
    (!past.is_empty()).then(|| {
        format!(
            "The job picks edge {} past the part's {count}: kept as it is, and the job is refused \
             until it is removed (choose All of the part or Contours in the editor)",
            past.join(", ")
        )
    })
}

/// The form keys of a selection of a solid's faces or edges: its choice, list and file.
#[derive(Debug, Clone, Copy)]
struct Picks {
    choice: &'static str,
    list: &'static str,
    file: &'static str,
}

impl Picks {
    const FACES: Picks = Picks {
        choice: "faces",
        list: SELECT_FACES,
        file: FACES_FILE,
    };
    const EDGES: Picks = Picks {
        choice: "edges",
        list: SELECT_EDGES,
        file: EDGES_FILE,
    };
}

/// What the mode starts with for a form over a drawing of `count` contours: its contours,
/// every contour for *All of the part*, none for regions (which they replace, named).
fn start_of(form: &Form, count: usize) -> (Vec<usize>, Option<String>) {
    let text = |k: &str| form.values.get(k).map_or("", |s| s.trim());
    match text(SELECT_CHOICE) {
        "curves" => {
            let mut c: Vec<usize> = shown_curves(text(SELECT_CURVES))
                .unwrap_or_default()
                .into_iter()
                .filter(|&i| i < count)
                .collect();
            c.sort_unstable();
            c.dedup();
            (c, None)
        }
        "regions" => {
            let list = text("/geometry/select/regions");
            (
                Vec::new(),
                Some(crate::labels::chosen_summary(list, "region", "regions").to_lowercase()),
            )
        }
        // All of the part (or nothing chosen, the format's default): every contour.
        _ => ((0..count).collect(), None),
    }
}
