//! The 3D view (architecture §9.1, M2.4): part, stock and the toolpath coloured by move class,
//! with an orbit, pan and zoom camera, fit-to-part and the standard views.
//!
//! Its data comes from the `view.scene` registry command only (the shell runs it, so it is in
//! the Commands tab like every action); nothing here generates or changes a toolpath. The work
//! is split so that everything but the drawing is tested without a GPU: [`scene`] decodes and
//! checks the command's result, [`buffers`] builds the vertex data and colours, [`camera`] holds
//! the camera math, and `gpu` (feature `wgpu`) draws through an egui_wgpu paint callback.
//! [`playback`] (M2.6) plays the program back on the oracle's stock model from `sim.stock`,
//! with its bar at the bottom of the canvas and the [`timeline`] split by operation (M2b.22).
//! [`pick`] (M2b.6) finds the part, contour or toolpath segment under the pointer; hovering
//! highlights it and clicking selects it ([`ViewSelection`], pure view state the shell shows).
//! The selected part's body is tinted with the accent and outlined by its silhouette
//! ([`outline`]), the hovered part's tinted lighter, and the operation selected in the shell
//! has its toolpath tinted (M2g.6); the shell's selection is the view's
//! ([`View3d::follow_selection`]).
//! [`failed`] (M2b.13) draws a program the oracle failed dimmed, with its findings marked, and
//! a toolpath an edit made stale dimmed. M2b.21 makes the preview readable: the view buttons
//! carry their names, one operation can be shown alone, the others hidden
//! ([`OperationFocus`], a mask like the move classes' eyes), and rapids are drawn dashed. The selection
//! [`filter`] (M2c.12) lives in the geometry mode: the kinds its banner's chips leave on are
//! the ones a click, the hover and the keyboard pick ([`Choosing`]).
//! While a part is laid flat (M2e.6), [`face`] picks and lights the face of it under the
//! pointer in place of [`pick`]; while one is moved and turned (M2e.7), [`handles`] draws the
//! handles and the ghost and reads their drags.

pub mod buffers;
pub mod camera;
pub mod face;
pub mod failed;
pub mod filter;
#[cfg(feature = "wgpu")]
pub mod gpu;
pub mod groups;
pub mod handles;
pub mod outline;
pub mod pick;
pub mod playback;
pub mod region;
pub mod scene;
pub mod shown;
pub mod timeline;
pub mod tridexel;
pub mod view_cube;

use filter::PickKind;
use filter::PickKinds;
use pick::PickFilter;
use pick::PickScene;
use pick::Picked;
use pick::SegmentPick;

use buffers::OpFocus;
use buffers::OpSegments;
use buffers::SceneBuffers;
use camera::Camera;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::code;
use pathcraft_engine::preview::MoveClass;
use scene::Bounds;
use scene::ClassTotal;
use scene::Frame;
use scene::Scene;
use serde_json::Value;
use std::sync::Arc;

/// The codes of `view.scene` diagnostics the view does not list above the canvas: the part's
/// size is in the status bar, and that the job has no setup (`job_frame`) or the setup no
/// toolpath (`no_toolpath`) is what the shell's empty state on the canvas says, with what to
/// do (M2b.10).
pub const SHOWN_ELSEWHERE: [&str; 3] = [code::BOUNDING_BOX, "job_frame", "no_toolpath"];

/// The opacity of the area an operation would cut, shaded while its contours are chosen
/// (M2d.2).
pub const CUT_REGION_ALPHA: f32 = 0.3;

/// How much of its colour a contour keeps while the chip of its kind is off (M2c.12).
pub const GREYED: f32 = 0.35;
/// How opaque a chosen or hovered face is filled while an operation's faces are chosen
/// (M2h.11): the part's shading stays readable under it.
pub const FACE_FILL_ALPHA: f32 = 0.45;
/// Most triangles filled in one frame for the chosen and hovered faces; a face beyond it is
/// shown by its outline alone.
pub const MAX_FACE_FILL: usize = 60_000;

/// The strokes of what is chosen in the 3D view (contours M2d.1, edges M2j.17; the halo also
/// round a face, M2h.11), in points: the keyboard's current one under a halo, the hovered one
/// wide, the chosen ones in the accent, the others thin, and both narrower while greyed.
pub const HALO_WIDTH: f32 = 9.0;
/// How much of the info blue the halo keeps.
pub const HALO_GAMMA: f32 = 0.7;
/// The hovered contour's or edge's width.
pub const HOVER_WIDTH: f32 = 6.0;
/// A chosen contour's or edge's width, and greyed.
pub const CHOSEN_WIDTH: f32 = 3.0;
pub const CHOSEN_GREYED_WIDTH: f32 = 2.0;
/// Any other contour's or edge's width, and greyed.
pub const THIN_WIDTH: f32 = 1.5;
pub const THIN_GREYED_WIDTH: f32 = 1.0;

/// The label at the pointer while something is chosen in the 3D view: its offset from the
/// pointer, its frame's margin round the text and corner radius (points), its font one point
/// over the small size.
pub const LABEL_OFFSET: egui::Vec2 = egui::vec2(14.0, 10.0);
pub const LABEL_MARGIN: f32 = 4.0;
pub const LABEL_RADIUS: f32 = 3.0;
pub const LABEL_FONT_GROW: f32 = 1.0;

/// The hovered edge's chain, which a click takes (M2j.17): the contour painter's hover.
fn edge_hover_stroke() -> egui::Stroke {
    egui::Stroke::new(HOVER_WIDTH, crate::theme::color::WARNING)
}

/// The label at the pointer over edge `h` (M2j.17): what a click on it does, its chain
/// (`chain`, [`PickScene::edge_chain`]) added, or removed when all of it is `chosen`, or why it
/// picks nothing.
fn edge_label(h: &Picked, chosen: &[usize], chain: &Result<Vec<usize>, String>) -> String {
    let what = match chain {
        Ok(list) if list.iter().all(|k| chosen.binary_search(k).is_ok()) => {
            format!("click to remove its chain of {}", list.len())
        }
        Ok(list) => format!("click to add its chain of {}", list.len()),
        Err(_) => "no wall's top below a flat face: not a chamfer's edge".to_owned(),
    };
    format!("{} · {what}", h.describe())
}

/// The halo of the keyboard's current contour, edge or face.
fn halo() -> egui::Stroke {
    egui::Stroke::new(
        HALO_WIDTH,
        crate::theme::color::INFO.gamma_multiply(HALO_GAMMA),
    )
}

/// Draws `text` at the pointer `at` on a ribbon-coloured frame: what a click on the hovered
/// contour, edge or face does.
fn pick_label(painter: &egui::Painter, at: egui::Pos2, text: String) {
    let font = egui::FontId::proportional(crate::theme::size::SMALL + LABEL_FONT_GROW);
    let galley = painter.layout_no_wrap(text, font, crate::theme::color::HEADING);
    let pos = at + LABEL_OFFSET;
    let frame = egui::Rect::from_min_size(pos, galley.size()).expand(LABEL_MARGIN);
    painter.rect_filled(frame, LABEL_RADIUS, crate::theme::color::RIBBON);
    painter.galley(pos, galley, crate::theme::color::HEADING);
}

/// How long the coordinate origin's arrows are on screen, points.
pub const ORIGIN_ARROW: f32 = 36.0;

/// The colours of the origin's X, Y and Z arrows.
pub const ORIGIN_COLORS: [egui::Color32; 3] = [
    egui::Color32::from_rgb(232, 96, 86),
    egui::Color32::from_rgb(112, 200, 104),
    egui::Color32::from_rgb(96, 150, 240),
];

/// The playback's button (M2b.22): its home is the program bar (M2g.10), the playback itself
/// the 3D view's (D62).
pub const SIMULATE: &str = "Simulate";
/// What *Simulate* does, its tooltip's first line.
pub const SIMULATE_ABOUT: &str = "Plays the program the bar shows back in the 3D view, \
    cutting the stock as the verifier does; the playback bar over the canvas holds the program \
    by operation, play, step, speed and the simulated stock";

/// The colour key's entries (M2i.2): a click on a move class's entry hides that class in the
/// view, or shows it again ("Hide moves Rapid", "Show moves Rapid"). View state only.
pub const KEY_HIDE: &str = "Hide moves ";
pub const KEY_SHOW: &str = "Show moves ";
/// The colour key folded to one chip (M2i.2), and the chip that unfolds it.
pub const KEY_FOLD: &str = "Fold the colour key";
pub const KEY_UNFOLD: &str = "Colour key";
/// The job tree's menu on an operation's row (M2b.21).
pub const SHOW_ONLY_OP: &str = "Show only this operation";
pub const SHOW_ALL_OPS: &str = "Show all operations";

/// One operation's toolpath shown alone (M2b.21), the others hidden. It is a mask in the
/// uniforms ([`OpFocus`]); no buffer is rebuilt. The preview's segments carry
/// their operation (its blocks), so it applies to the calculated toolpath; a playback and a
/// failing program are drawn whole (the playback's timeline splits them by operation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationFocus {
    pub op: String,
}

/// The label of a move class in the legend.
pub fn class_label(c: MoveClass) -> &'static str {
    match c {
        MoveClass::Rapid => "Rapid",
        MoveClass::Cut => "Cut",
        MoveClass::Plunge => "Plunge",
        MoveClass::Ramp => "Ramp",
        MoveClass::LeadIn => "Lead-in",
        MoveClass::LeadOut => "Lead-out",
        MoveClass::Link => "Link",
        MoveClass::Drill => "Drill",
        MoveClass::Reorient => "Reorient",
    }
}

/// What the view keeps of a loaded scene: the GPU-ready buffers and a summary (the decoded
/// scene itself is dropped once the buffers are built).
#[derive(Debug, Clone)]
pub struct Loaded {
    pub setup: String,
    pub frame: Frame,
    /// With frame `operation`: the operation whose index position the scene shows (M6.16).
    pub operation: Option<String>,
    /// A setup held on a rotary axis: its axis, clearance cylinder and index angles (M6.16).
    pub rotary: Option<scene::Rotary>,
    pub solids: usize,
    pub drawings: usize,
    pub has_stock: bool,
    /// The parts' and the stock's bounds in `frame`, for the status bar (M2.5).
    pub part_bounds: Option<Bounds>,
    pub stock: Option<Bounds>,
    /// Each part's bounds in `frame`, and where the workpiece frame's zero is in the job frame
    /// (placement, M2b.16).
    pub parts: Vec<scene::PartBox>,
    /// Each part's box in `frame` as the engine worked it out, in `f64` (the stock by its
    /// size, M2c.3), or why the result gives none.
    pub boxes: Result<Vec<(String, Bounds)>, String>,
    pub wcs_origin: Option<[f64; 3]>,
    pub segments: usize,
    pub totals: Vec<ClassTotal>,
    pub buffers: Arc<SceneBuffers>,
    pub generation: u64,
}

/// What is selected in the 3D view: pure view state, never sent anywhere; the shell shows it in
/// the inspector and the left panel (`crate::selection`). An operation's contours are chosen
/// apart from it, in the selection mode ([`Choosing`], M2d.1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewSelection {
    /// The selected part: a part picked here, or selected in the job tree. It is the shell's
    /// selection (M2g.6, [`View3d::follow_selection`]), one state for both.
    pub part: Option<String>,
    /// Picked contours of one drawing: its id and the curve indices, ascending.
    pub contours: Option<(String, Vec<usize>)>,
    /// A picked toolpath segment.
    pub segment: Option<SegmentPick>,
    /// A picked instance of a part (M5.20): the part's id and the instance's.
    pub instance: Option<(String, String)>,
}

impl ViewSelection {
    pub fn is_empty(&self) -> bool {
        self.part.is_none()
            && self.contours.is_none()
            && self.segment.is_none()
            && self.instance.is_none()
    }

    /// Applies a click: a plain click selects what it hit and nothing else (empty space clears
    /// the selection); with `toggle` (Ctrl or Shift held) a contour is added or removed and
    /// the rest stays (a contour of another drawing starts a new set).
    pub fn click(&mut self, picked: Option<&Picked>, toggle: bool) {
        match picked {
            None => {
                if !toggle {
                    *self = ViewSelection::default();
                }
            }
            // A face is picked only while an operation's faces are chosen (M2h.11), whose
            // clicks do not come here; it would select its part.
            Some(Picked::Part { id })
            | Some(Picked::Face { part: id, .. })
            | Some(Picked::Edge { part: id, .. }) => {
                if !toggle {
                    *self = ViewSelection::default();
                }
                self.part = Some(id.clone());
            }
            Some(Picked::Contour { part, curve }) => {
                let keep = toggle && self.contours.as_ref().is_some_and(|(p, _)| p == part);
                if !toggle {
                    *self = ViewSelection::default();
                }
                if keep {
                    if let Some((_, curves)) = &mut self.contours {
                        match curves.binary_search(curve) {
                            Ok(i) => {
                                curves.remove(i);
                            }
                            Err(i) => curves.insert(i, *curve),
                        }
                        if curves.is_empty() {
                            self.contours = None;
                        }
                    }
                } else {
                    self.contours = Some((part.clone(), vec![*curve]));
                }
            }
            Some(Picked::Segment(s)) => {
                if !toggle {
                    *self = ViewSelection::default();
                }
                self.segment = Some(s.clone());
            }
            Some(Picked::Instance { part, instance }) => {
                if !toggle {
                    *self = ViewSelection::default();
                }
                self.instance = Some((part.clone(), instance.clone()));
            }
        }
    }
}

/// An operation's contours being chosen (M2d.1, `crate::geometry_mode`): while it is set, the
/// view draws every contour of the drawing, the chosen ones in the accent and the keyboard's
/// current one with a halo (the contours of a kind whose chip is off greyed), and the pointer
/// picks only what [`Choosing::pick`] lets it pick. For an operation that reads faces
/// (M2h.11, [`Choosing::faces`]) the part is a solid and the indices are its faces: the chosen
/// faces are filled in the accent where they face the eye and outlined, the hovered one in
/// the warning colour. A
/// click there changes nothing in the view (its [`ViewSelection`] stays as it was) and is kept
/// for the shell, which adds or removes the contour. The shell sets it every frame from its
/// mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choosing {
    /// The operation as the banner names it (`pocket`, `the new drill`).
    pub op: String,
    /// What the operation can use ([`filter::usable_by`]).
    pub usable: PickKinds,
    /// The kinds whose chips are on in the banner (M2c.12): a click and the hover pick only
    /// these (within `usable`).
    pub kinds: PickKinds,
    /// The drawing whose contours are chosen, or the solid whose faces are.
    pub part: String,
    /// The chosen curves (`geometry.select.curves` indices) or faces (`geometry.select.faces`
    /// indices), ascending.
    pub chosen: Vec<usize>,
    /// The contour or face the keyboard is on (Up and Down move it, Space adds or removes it).
    pub current: Option<usize>,
    /// How faces are picked: what a click on a face takes with it, which the hover shows
    /// (`groups::Picking`, M2j.9, M2j.10).
    pub picking: groups::Picking,
}

/// What of the scene is drawn, for a pick of faces: a face is picked where the ray meets its
/// solid first, so the solids must be drawn and the hidden parts are passed through.
#[derive(Debug, Clone, Copy)]
pub struct Drawn<'a> {
    /// Solids are drawn (*Part* is on).
    pub solids: bool,
    /// The parts hidden with the eye on their row (M2g.2).
    pub hidden_parts: &'a [String],
}

impl Choosing {
    /// What lies under `ndc` that the mode can use: the nearest contour of its drawing of a
    /// kind whose chip is on, nothing else (no part, no toolpath segment, no other drawing's
    /// contour; a contour of a kind switched off is passed through). This is the one place
    /// that decides what is pickable while an operation's geometry is chosen.
    ///
    /// For an operation that reads faces: the face of its solid that the ray through the
    /// pointer meets first, while the faces' chip is on and the solid is drawn (`drawn`);
    /// nothing else, and nothing behind another part.
    pub fn pick(
        &self,
        scene: &mut PickScene,
        camera: &Camera,
        aspect: f64,
        ndc: [f64; 2],
        tol: f64,
        drawn: Drawn<'_>,
    ) -> Option<Picked> {
        if self.edges() {
            let on = self.allows(PickKind::Edge);
            return scene.pick_edge(
                camera,
                aspect,
                ndc,
                tol,
                &self.part,
                drawn.solids,
                drawn.hidden_parts,
                |_| on,
            );
        }
        if self.faces() {
            let on = self.allows(PickKind::Face);
            return scene.pick_face(
                camera,
                aspect,
                ndc,
                &self.part,
                drawn.solids,
                drawn.hidden_parts,
                |_| on,
            );
        }
        let scene = &*scene;
        let d = scene.drawing(&self.part)?;
        let p = scene.pick_contour(camera, aspect, ndc, tol, &self.part, |curve| {
            self.allows(self.kind_of(d, curve))
        })?;
        self.pickable(scene, &p).then_some(p)
    }

    /// The kind of curve `curve` of drawing `d` for this operation: a circle where it can use
    /// circles and the curve is one, a contour otherwise.
    pub fn kind_of(&self, d: &scene::Drawing, curve: usize) -> PickKind {
        if self.usable.contains(PickKind::Circle) && d.is_circle(curve) {
            PickKind::Circle
        } else {
            PickKind::Contour
        }
    }

    /// Whether a click and the hover pick `kind`: the operation can use it and its chip is on.
    pub fn allows(&self, kind: PickKind) -> bool {
        self.usable.and(self.kinds).contains(kind)
    }

    /// Whether the faces of a solid are chosen (the operation reads faces, M2h.11) instead
    /// of the contours of a drawing.
    pub fn faces(&self) -> bool {
        self.usable.contains(PickKind::Face)
    }

    /// Whether the B-rep edges of a STEP solid are chosen (a chamfer on a 3D part, M2j.17)
    /// instead of contours or faces. The shell leaves `Edge` in `usable` only for a solid with
    /// edges.
    pub fn edges(&self) -> bool {
        self.usable.contains(PickKind::Edge)
    }

    /// What index `index` of the part is as a pick: an edge or a face of the solid, or a
    /// contour of the drawing.
    pub fn picked(&self, index: usize) -> Picked {
        if self.edges() {
            Picked::Edge {
                part: self.part.clone(),
                edge: index,
            }
        } else if self.faces() {
            Picked::Face {
                part: self.part.clone(),
                face: index,
            }
        } else {
            Picked::Contour {
                part: self.part.clone(),
                curve: index,
            }
        }
    }

    /// Whether the mode can use `p` (see [`Choosing::pick`]).
    pub fn pickable(&self, scene: &PickScene, p: &Picked) -> bool {
        match p {
            Picked::Edge { part, edge } if self.edges() => {
                *part == self.part && *edge < scene.edge_count(part) && self.allows(PickKind::Edge)
            }
            Picked::Contour { part, curve } if !self.faces() && !self.edges() => {
                *part == self.part
                    && scene.drawing(part).is_some_and(|d| {
                        *curve < d.curves.len() && self.allows(self.kind_of(d, *curve))
                    })
            }
            Picked::Face { part, face } if self.faces() && !self.edges() => {
                *part == self.part && *face < scene.face_count(part) && self.allows(PickKind::Face)
            }
            _ => false,
        }
    }
}

/// A click in the view, for the shell to show (`View3d::take_click`).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewClick {
    /// What was under the pointer; `None` for empty space.
    pub picked: Option<Picked>,
    pub toggle: bool,
}

/// What the hover pick was computed for: it is computed again only when one of these changes.
#[derive(Debug, Clone, PartialEq)]
struct HoverKey {
    pos: egui::Pos2,
    rect: egui::Rect,
    camera: Camera,
    generation: u64,
    hidden: Vec<MoveClass>,
    show_part: bool,
    upto: Option<usize>,
    focus: OpFocus,
    /// The drawing whose contours are being chosen (M2d.1), and the kinds whose chips are on
    /// (M2c.12): it picks only those.
    choosing: Option<(String, PickKinds)>,
    /// The parts hidden (M2g.2).
    hidden_parts: Vec<String>,
}

/// What the view shows.
#[derive(Debug, Clone)]
pub enum ViewState {
    /// No job is open: the canvas is hidden.
    NoJob,
    /// The job has nothing to draw yet (no part, no setup): an empty canvas, which the shell's
    /// empty state fills (M2b.10).
    Empty,
    /// `view.scene` failed, or its result did not decode; the message says why.
    Failed(String),
    Ready(Box<Loaded>),
}

/// A hovered edge's chain: its part and index, and the chain or why there is none.
type EdgeChain = ((String, usize), Result<Vec<usize>, String>);

pub struct View3d {
    state: ViewState,
    camera: Camera,
    hidden: Vec<MoveClass>,
    /// The colour key folded to one chip (M2i.2).
    key_folded: bool,
    /// The move class whose entry in the colour key was clicked this frame (M2i.2), for the
    /// shell ([`View3d::take_key_click`]).
    key_click: Option<MoveClass>,
    show_part: bool,
    show_stock: bool,
    /// The diagnostics of the last `view.scene` that the shell's empty states do not say
    /// already (M2b.10): a part's import warnings, for example.
    notes: Vec<String>,
    /// The name of the coordinate origin drawn at the workpiece frame's zero (the setup's WCS
    /// register, such as `G54`).
    origin_label: Option<String>,
    generation: u64,
    /// The view's aspect ratio last frame, for fitting outside a frame.
    aspect: f64,
    /// The app installed the GPU renderer.
    gpu: bool,
    /// A point the view was moved to (a located finding, M2.5), marked on the canvas until the
    /// scene reloads.
    marker: Option<[f64; 3]>,
    /// The selected part's anchor (D87, M2g.15), in the scene's frame.
    anchor_mark: Option<[f64; 3]>,
    /// The view cube's face, edge or corner under the pointer last frame (M2g.11).
    cube_hover: Option<view_cube::Target>,
    /// The eased move of the camera under way (M2g.12).
    cube_move: Option<overlay::CubeMove>,
    /// The view cube's menu was open last frame, and its arrows and menu were shown (M2g.13).
    cube_menu_open: bool,
    cube_controls_shown: bool,
    #[cfg(feature = "wgpu")]
    status: Arc<std::sync::Mutex<gpu::GpuStatus>>,
    /// Simulation playback (M2.6), when loaded.
    playback: Option<Box<playback::Playback>>,
    /// Why the last `sim.stock` with the path did not load.
    sim_error: Option<String>,
    /// What the shell knows of the setup's last calculation for the playback's timeline: the
    /// operations' lines and the findings' (M2b.22).
    timeline_source: Option<Arc<timeline::TimelineSource>>,
    /// egui's clock at the last frame, s.
    now: f64,
    /// What can be picked in the loaded scene (M2b.6).
    pick: Option<PickScene>,
    /// The chain a click on the hovered edge takes, worked out once per hovered edge
    /// (M2j.17): (part, edge) and [`PickScene::edge_chain`]'s answer. Emptied with the scene.
    edge_chain: std::cell::RefCell<Option<EdgeChain>>,
    /// What is selected, what the pointer is over, and what that was computed for.
    selection: ViewSelection,
    hover: Option<Picked>,
    hover_key: Option<HoverKey>,
    /// The last click, until the shell takes it.
    clicked: Option<ViewClick>,
    /// The canvas last frame, in points.
    rect: Option<egui::Rect>,
    /// A program the oracle failed, drawn dimmed in place of a preview (M2b.13), and why it
    /// cannot be drawn when it cannot.
    failed: Option<failed::FailedView>,
    failed_error: Option<String>,
    /// The findings marked at their points.
    marks: Vec<failed::FindingMark>,
    /// Curves and places a message shows ([`shown`]), until the scene loads again.
    shown: Option<shown::ShownCurves>,
    /// The toolpath shown is out of date (drawn dimmed).
    out_of_date: bool,
    /// The shell's notices on the scene (M2b.16, D59), outlined on the canvas.
    notices: Vec<ViewNotice>,
    /// The fixtures of the setup shown (M2l.6), outlined with their names.
    fixtures: Vec<ViewNotice>,
    /// The stock a setup's form gives while it is edited (M2l.5), outlined dashed.
    draft_stock: Option<Bounds>,
    /// One operation's toolpath shown alone or with the others dimmed (M2b.21).
    focus: Option<OperationFocus>,
    /// The canvas's response of the last frame, which the shell's context menu opens on
    /// (M2f.5).
    canvas: Option<egui::Response>,
    /// The operations whose toolpath is hidden, by id: those hidden with the eye on their row
    /// in the job tree (M2g.2) and those not in the program (M2d.4).
    off: Vec<String>,
    /// The parts hidden with the eye on their row in the job tree (M2g.2), by id: left out of
    /// the draw calls and of picking.
    hidden_parts: Vec<String>,
    /// The parts the setup shown does not use (M2l.17), by id: drawn dimmed.
    dimmed_parts: Vec<String>,
    /// The operations' names as the job names them (`rough · pocket · flat6`), by id.
    op_labels: Vec<(String, String)>,
    /// Fit the camera to the next scene loaded (the first calculation of a setup, M2b.21).
    fit_next: bool,
    /// An operation's contours being chosen (M2d.1).
    choosing: Option<Choosing>,
    /// The area the operation being chosen for would cut, shaded under its contours (M2d.2).
    cut_region: Option<Arc<region::CutRegion>>,
    /// Which kinds a click and the hover pick (M2c.12).
    /// A part being laid flat (M2e.6, [`face`]): the pointer picks its faces.
    laying: Option<face::Laying>,
    /// A part being moved and turned (M2e.7, [`handles`]): the pointer drags its handles.
    moving: Option<handles::Moving>,
    /// The operation selected in the shell (M2g.6): its toolpath is tinted.
    selected_op: Option<String>,
    /// The part and the operation the shell selected when it last said
    /// ([`View3d::follow_selection`]).
    followed: (Option<String>, Option<String>),
    /// The selected part's outline and what it was computed for (M2g.6, [`outline`]).
    outline: Option<(OutlineKey, Vec<[[f64; 3]; 2]>)>,
}

/// What the selected part's outline was computed for: the scene, the part and the direction
/// it is seen from.
#[derive(Debug, Clone, PartialEq)]
struct OutlineKey {
    generation: u64,
    part: String,
    eye: [u64; 3],
}

impl Default for View3d {
    fn default() -> Self {
        View3d::new()
    }
}

impl View3d {
    pub fn new() -> Self {
        View3d {
            state: ViewState::NoJob,
            camera: Camera::default(),
            hidden: Vec::new(),
            key_folded: false,
            key_click: None,
            show_part: true,
            show_stock: true,
            notes: Vec::new(),
            origin_label: None,
            generation: 0,
            aspect: 1.5,
            gpu: false,
            marker: None,
            anchor_mark: None,
            cube_hover: None,
            cube_move: None,
            cube_menu_open: false,
            cube_controls_shown: false,
            #[cfg(feature = "wgpu")]
            status: Arc::default(),
            playback: None,
            sim_error: None,
            timeline_source: None,
            now: 0.0,
            pick: None,
            edge_chain: std::cell::RefCell::new(None),
            selection: ViewSelection::default(),
            hover: None,
            hover_key: None,
            clicked: None,
            rect: None,
            failed: None,
            failed_error: None,
            marks: Vec::new(),
            shown: None,
            out_of_date: false,
            notices: Vec::new(),
            fixtures: Vec::new(),
            draft_stock: None,
            focus: None,
            canvas: None,
            off: Vec::new(),
            hidden_parts: Vec::new(),
            dimmed_parts: Vec::new(),
            op_labels: Vec::new(),
            fit_next: false,
            choosing: None,
            cut_region: None,
            laying: None,
            moving: None,
            selected_op: None,
            followed: (None, None),
            outline: None,
        }
    }

    /// The front end installed the GPU renderer (`gpu::install`); without it the view says that
    /// it cannot draw.
    pub fn set_gpu(&mut self, installed: bool) {
        self.gpu = installed;
    }

    pub fn state(&self) -> &ViewState {
        &self.state
    }

    /// The view shows a toolpath, a failing program's among them: there is a program to play
    /// back (Simulate).
    pub fn has_path(&self) -> bool {
        matches!(&self.state, ViewState::Ready(l) if l.segments > 0) || self.failed.is_some()
    }

    /// No scene: no failing program, no marks.
    fn drop_failed(&mut self) {
        self.failed = None;
        self.failed_error = None;
        self.marks.clear();
        self.out_of_date = false;
    }

    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    pub fn camera_mut(&mut self) -> &mut Camera {
        &mut self.camera
    }

    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    pub fn is_hidden(&self, c: MoveClass) -> bool {
        self.hidden.contains(&c)
    }

    /// The move class whose entry in the colour key was clicked (M2i.2), once: the shell
    /// keeps which classes are hidden and hides it ([`crate::Shell::toggle_class`]).
    pub fn take_key_click(&mut self) -> Option<MoveClass> {
        self.key_click.take()
    }

    /// Whether the colour key is folded to its chip (M2i.2).
    pub fn key_folded(&self) -> bool {
        self.key_folded
    }

    pub fn set_hidden(&mut self, c: MoveClass, hidden: bool) {
        self.hidden.retain(|&h| h != c);
        if hidden {
            self.hidden.push(c);
        }
    }

    /// Takes the result of `view.scene`. `no_open_job` hides the canvas; any other error, and
    /// a result that does not decode, is shown in the view.
    pub fn load(&mut self, result: Result<Value, CommandError>) {
        self.notes.clear();
        // Asked for this scene only, whether it loads or not.
        let fit = std::mem::take(&mut self.fit_next);
        // The shell works them out again from the new scene.
        self.notices.clear();
        self.marker = None;
        self.shown = None;
        self.hover = None;
        self.hover_key = None;
        let v = match result {
            Ok(v) => v,
            Err(e) if e.code == code::NO_OPEN_JOB => {
                self.state = ViewState::NoJob;
                self.clear_playback();
                self.drop_picks();
                self.drop_failed();
                return;
            }
            Err(e) => {
                self.state = ViewState::Failed(format!("{}: {}", e.code, e.message));
                self.clear_playback();
                self.drop_picks();
                self.drop_failed();
                return;
            }
        };
        if let Some(ds) = v.get("diagnostics").and_then(Value::as_array) {
            for d in ds {
                let (Some(sev), Some(msg)) = (
                    d.get("severity").and_then(Value::as_str),
                    d.get("message").and_then(Value::as_str),
                ) else {
                    continue;
                };
                // The part size is in the status bar; that there is no setup or no toolpath yet,
                // the empty state on the canvas says with what to do (M2b.10). The rest is
                // about the view.
                let code = d.get("code").and_then(Value::as_str);
                if !SHOWN_ELSEWHERE.contains(&code.unwrap_or_default()) {
                    self.notes.push(format!("{sev}: {msg}"));
                }
            }
        }
        let value = v
            .get("value")
            .ok_or_else(|| "the result has no value".to_owned());
        let boxes = value.clone().and_then(scene::part_bboxes);
        let decoded = value.and_then(Scene::from_value);
        // A job without a part or a setup has nothing to draw yet: an empty canvas.
        if let Ok(scene) = &decoded
            && scene.bounds().is_none()
        {
            self.state = ViewState::Empty;
            self.clear_playback();
            self.drop_picks();
            self.drop_failed();
            return;
        }
        let built = decoded.and_then(|s| buffers::build(&s).map(|b| (s, b)));
        let (scene, buffers) = match built {
            Ok(x) => x,
            Err(e) => {
                self.state = ViewState::Failed(format!("the scene does not load: {e}"));
                self.clear_playback();
                self.drop_picks();
                self.drop_failed();
                return;
            }
        };
        let other_setup = match &self.state {
            ViewState::Ready(old) => old.setup != scene.setup || old.frame != scene.frame,
            _ => true,
        };
        // Another operation's frame on a rotary setup (M6.16): the part turned, the camera
        // kept where the user put it, a playback (in the frame it was read in) let go.
        let turned = match &self.state {
            ViewState::Ready(old) => old.operation != scene.operation,
            _ => false,
        };
        if other_setup || fit {
            self.camera.fit(&buffers.bounds, self.aspect);
        }
        if other_setup || turned {
            // Playback shows one setup's program.
            self.clear_playback();
            self.focus = None;
        }
        // An operation in focus that the new toolpath no longer has is let go.
        if self
            .focus
            .as_ref()
            .is_some_and(|f| scene.toolpath.is_some() && !buffers.ops.iter().any(|o| o.op == f.op))
        {
            self.focus = None;
        }
        self.camera.cover(&buffers.bounds);
        self.generation = self.generation.wrapping_add(1);
        self.state = ViewState::Ready(Box::new(Loaded {
            setup: scene.setup.clone(),
            frame: scene.frame,
            operation: scene.operation.clone(),
            rotary: scene.rotary.clone(),
            solids: scene.solids.len(),
            drawings: scene.drawings.len(),
            has_stock: scene.stock.is_some(),
            part_bounds: scene.part_bounds(),
            stock: scene.stock,
            parts: scene.part_boxes(),
            boxes,
            wcs_origin: scene.wcs_origin,
            segments: scene.toolpath.as_ref().map_or(0, |t| t.segments()),
            totals: scene
                .toolpath
                .as_ref()
                .map(|t| t.totals.clone())
                .unwrap_or_default(),
            buffers: Arc::new(buffers),
            generation: self.generation,
        }));
        self.set_pick_scene(PickScene::new(scene));
        self.follow_origin();
    }

    /// No scene: nothing to pick, nothing selected.
    fn drop_picks(&mut self) {
        self.pick = None;
        self.edge_chain.replace(None);
        self.selection = ViewSelection::default();
    }

    /// A new scene: picked contours and parts stay while the scene still has them (an edit
    /// reloads the view); a picked toolpath segment does not (the program may have changed).
    fn set_pick_scene(&mut self, mut p: PickScene) {
        // A playback that goes on over the new scene (same setup) stays pickable.
        p.set_playback(self.playback.as_deref().map(|pb| &pb.data));
        let s = &mut self.selection;
        if s.part.as_ref().is_some_and(|id| !p.has_part(id)) {
            s.part = None;
        }
        if let Some((part, curves)) = &mut s.contours {
            let n = p.drawing(part).map_or(0, |d| d.curves.len());
            curves.retain(|&c| c < n);
            if curves.is_empty() {
                s.contours = None;
            }
        }
        s.segment = None;
        self.pick = Some(p);
        self.edge_chain.replace(None);
    }

    /// What is selected in the view.
    pub fn selection(&self) -> &ViewSelection {
        &self.selection
    }

    /// Empties the view's picks (*Clear picks*): the picked contours, segment and instance. The
    /// selected part stays, since it is the shell's selection.
    pub fn clear_selection(&mut self) {
        self.selection = ViewSelection {
            part: self.selection.part.take(),
            ..ViewSelection::default()
        };
    }

    /// The shell's selection, set every frame (M2g.6): one selection state for the job tree,
    /// the inspector and the view. The selected part's body is tinted and outlined, the
    /// selected operation's toolpath tinted. When the shell's selection changes, the picks
    /// that belong to something else go: a segment of another operation, an instance of
    /// another part, contours of another part unless an operation is selected (its contours
    /// can be used for it). A part whose placed instance is picked is not tinted itself: the
    /// instance's box shows it.
    pub fn follow_selection(&mut self, part: Option<&str>, op: Option<&str>) {
        let s = &mut self.selection;
        if self.followed.0.as_deref() != part || self.followed.1.as_deref() != op {
            if s.segment
                .as_ref()
                .is_some_and(|g| op.is_none() || g.op.as_deref() != op)
            {
                s.segment = None;
            }
            if s.instance
                .as_ref()
                .is_some_and(|(p, _)| Some(p.as_str()) != part)
            {
                s.instance = None;
            }
            if op.is_none()
                && s.contours
                    .as_ref()
                    .is_some_and(|(p, _)| Some(p.as_str()) != part)
            {
                s.contours = None;
            }
            self.followed = (part.map(str::to_owned), op.map(str::to_owned));
        }
        let instanced = s
            .instance
            .as_ref()
            .is_some_and(|(p, _)| Some(p.as_str()) == part);
        let part = part.filter(|_| !instanced);
        if s.part.as_deref() != part {
            s.part = part.map(str::to_owned);
        }
        if self.selected_op.as_deref() != op {
            self.selected_op = op.map(str::to_owned);
        }
    }

    /// The operation selected in the shell (M2g.6), whose toolpath is tinted.
    pub fn selected_op(&self) -> Option<&str> {
        self.selected_op.as_deref()
    }

    /// What the shader highlights (M2g.6): the selected part's and the hovered part's mesh
    /// vertices and the selected operation's slot. Nothing while a playback or a failing
    /// program is drawn in place of the scene's toolpath, whose operations have no slots.
    pub fn highlight_ranges(&self) -> ([u32; 2], [u32; 2], u32) {
        let ViewState::Ready(l) = &self.state else {
            return ([0, 0], [0, 0], 0);
        };
        let selected = l.buffers.solid_range(self.selection.part.as_deref());
        let hovered = match &self.hover {
            Some(Picked::Part { id }) if self.selection.part.as_deref() != Some(id) => {
                l.buffers.solid_range(Some(id))
            }
            _ => [0, 0],
        };
        let op = if self.playback.is_some() || self.failed.is_some() {
            0
        } else {
            self.selected_op
                .as_deref()
                .and_then(|op| l.buffers.ops.iter().position(|o| o.op == op))
                .and_then(|i| u32::try_from(i + 1).ok())
                .unwrap_or(0)
        };
        (selected, hovered, op)
    }

    /// The selected part's outline, computed again when the part, the scene or the direction
    /// it is seen from changed.
    fn update_outline(&mut self) {
        let (Some(part), Some(scene)) = (self.selection.part.clone(), self.pick.as_mut()) else {
            self.outline = None;
            return;
        };
        let eye = self.camera.eye_dir();
        let key = OutlineKey {
            generation: self.generation,
            part,
            eye: eye.map(f64::to_bits),
        };
        if self.outline.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let edges = scene.silhouette(&key.part, eye);
        self.outline = Some((key, edges));
    }

    /// The selected part's outline as last drawn (M2g.6): its silhouette edges, workpiece
    /// frame.
    pub fn outline(&self) -> &[[[f64; 3]; 2]] {
        self.outline.as_ref().map_or(&[], |(_, e)| e.as_slice())
    }

    /// What the pointer was over last frame.
    pub fn hovered(&self) -> Option<&Picked> {
        self.hover.as_ref()
    }

    /// The canvas's response of the last frame drawn, for the shell's context menu (M2f.5);
    /// `None` before the canvas was drawn.
    pub fn canvas_response(&self) -> Option<&egui::Response> {
        self.canvas.as_ref()
    }

    /// The last click in the view, once (the shell shows it in the inspector).
    pub fn take_click(&mut self) -> Option<ViewClick> {
        self.clicked.take()
    }

    /// What can be picked in the loaded scene.
    pub fn pick_scene(&self) -> Option<&PickScene> {
        self.pick.as_ref()
    }

    /// The pick radius in mm on the view plane for a canvas `height` points high.
    fn pick_tolerance(&self, height: f32) -> f64 {
        pick::PICK_RADIUS * 2.0 * self.camera.half_height / f64::from(height.max(1.0))
    }

    /// The contours being chosen (M2d.1), set by the shell every frame from its mode; `None`
    /// ends the choosing.
    pub fn set_choosing(&mut self, choosing: Option<Choosing>) {
        let rules = |c: &Option<Choosing>| c.as_ref().map(|c| (c.part.clone(), c.kinds));
        if rules(&self.choosing) != rules(&choosing) {
            // What the pointer is over is picked again under the new rules.
            self.hover = None;
            self.hover_key = None;
        }
        self.choosing = choosing;
    }

    /// The contours being chosen, while an operation's geometry is chosen (M2d.1).
    pub fn choosing(&self) -> Option<&Choosing> {
        self.choosing.as_ref()
    }

    /// The area the operation whose contours are chosen would cut (M2d.2), set by the shell
    /// from `op.region` after each change of the choice; `None` draws none. It is drawn only
    /// while contours are chosen.
    pub fn set_cut_region(&mut self, region: Option<Arc<region::CutRegion>>) {
        self.cut_region = region;
    }

    /// The area shaded while contours are chosen (M2d.2).
    pub fn cut_region(&self) -> Option<&region::CutRegion> {
        self.cut_region.as_deref()
    }

    /// What lies under normalised device point `ndc` within `tol` mm: what is drawn of the
    /// scene (solids while *Part* is on, the toolpath classes shown, during playback the path
    /// run so far); while an operation's contours are chosen, only what [`Choosing::pick`]
    /// lets it pick.
    pub fn pick(&mut self, ndc: [f64; 2], tol: f64) -> Option<Picked> {
        if let Some(c) = &self.choosing {
            let drawn = Drawn {
                solids: self.show_part,
                hidden_parts: &self.hidden_parts,
            };
            return c.pick(
                self.pick.as_mut()?,
                &self.camera,
                self.aspect,
                ndc,
                tol,
                drawn,
            );
        }
        let focus = self.op_focus();
        let only = match (&self.focus, focus.slot != 0) {
            (Some(f), true) => Some(f.op.as_str()),
            _ => None,
        };
        let filter = PickFilter {
            solids: self.show_part,
            // No filter outside the geometry mode (M2c.12): the pick rules decide.
            kinds: PickKinds::all(),
            hidden: &self.hidden,
            only_op: only,
            off_ops: &self.off,
            hidden_parts: &self.hidden_parts,
            playback: self
                .playback
                .as_deref()
                .map(|p| (&p.data, p.segments_shown())),
        };
        self.pick
            .as_mut()?
            .pick(&self.camera, self.aspect, ndc, tol, filter)
    }

    /// What lies under `pos` (points) on the canvas as drawn last frame, within the pick
    /// radius: what hovering there shows and clicking there selects.
    pub fn pick_at(&mut self, pos: egui::Pos2) -> Option<Picked> {
        let rect = self.rect?;
        let tol = self.pick_tolerance(rect.height());
        self.pick(Self::ndc_of(rect, pos), tol)
    }

    /// The canvas last frame, in points; `None` while there is none.
    pub fn canvas(&self) -> Option<egui::Rect> {
        self.rect
    }

    /// Selects what a click hit (see [`ViewSelection::click`]) and keeps the click for the
    /// shell. A playback segment moves the playback to its step. While an operation's contours
    /// are chosen (M2d.1) the click only goes to the shell: the view's selection and the
    /// playback stay.
    pub fn click(&mut self, picked: Option<Picked>, toggle: bool) {
        if self.choosing.is_some() {
            self.clicked = Some(ViewClick { picked, toggle });
            return;
        }
        self.selection.click(picked.as_ref(), toggle);
        if let Some(Picked::Segment(s)) = &picked
            && let (Some(step), Some(p)) = (s.step, self.playback.as_deref_mut())
        {
            p.player.pause();
            p.player.seek(step);
        }
        self.clicked = Some(ViewClick { picked, toggle });
    }

    /// Normalised device coordinates of a point in `rect` (points).
    fn ndc_of(rect: egui::Rect, at: egui::Pos2) -> [f64; 2] {
        [
            f64::from((at.x - rect.center().x) / (rect.width() / 2.0).max(1.0)),
            f64::from((rect.center().y - at.y) / (rect.height() / 2.0).max(1.0)),
        ]
    }

    /// Where `p` (workpiece frame, mm) lands on the canvas as drawn last frame, in points;
    /// `None` before the first frame or for a point that does not project.
    pub fn screen_pos(&self, p: [f64; 3]) -> Option<egui::Pos2> {
        self.to_canvas(self.rect?, p)
    }

    /// Fits the camera to the scene [`View3d::load`] takes next, once: the shell asks for it
    /// after a setup's first calculation, so its toolpath is in view (M2b.21); later
    /// calculations keep the camera where the user put it.
    pub fn fit_next_load(&mut self) {
        self.fit_next = true;
    }

    /// Whether the next scene loaded will be fitted ([`View3d::fit_next_load`]).
    pub fn fits_next_load(&self) -> bool {
        self.fit_next
    }

    /// The operations of the loaded toolpath, in the order they first appear, with their
    /// segment counts (the preview's blocks).
    pub fn operations(&self) -> &[OpSegments] {
        match &self.state {
            ViewState::Ready(l) => &l.buffers.ops,
            _ => &[],
        }
    }

    /// The operation in focus, as the user chose it.
    pub fn focus(&self) -> Option<&OperationFocus> {
        self.focus.as_ref()
    }

    /// Shows one operation's toolpath alone (`only`) or with the others dimmed, or all of
    /// them (`None`). A mask: nothing is rebuilt.
    pub fn set_focus(&mut self, focus: Option<OperationFocus>) {
        self.focus = focus;
    }

    /// The names the view gives the operations, by id (the shell's, from the job); an
    /// operation without one is named by its id.
    pub fn set_op_labels(&mut self, labels: Vec<(String, String)>) {
        self.op_labels = labels;
    }

    /// The name of operation `op`.
    pub fn op_label(&self, op: &str) -> String {
        self.op_labels
            .iter()
            .find(|(id, _)| id == op)
            .map_or_else(|| op.to_owned(), |(_, l)| l.clone())
    }

    /// The operations whose toolpath is hidden, by id (the shell's, after every edit and every
    /// click on an eye): those hidden with the eye on their row in the job tree (M2g.2) and
    /// those not in the program (M2d.4). A mask like the focus: nothing is rebuilt, and nothing
    /// is calculated.
    pub fn set_ops_hidden(&mut self, off: Vec<String>) {
        self.off = off;
    }

    /// The operations whose toolpath is hidden, by id.
    pub fn ops_hidden(&self) -> &[String] {
        &self.off
    }

    /// The parts hidden with the eye on their row in the job tree (M2g.2), by id: the shell's.
    /// Their solids and drawings are left out of the draw calls and of picking; nothing is
    /// rebuilt.
    pub fn set_parts_hidden(&mut self, parts: Vec<String>) {
        self.hidden_parts = parts;
    }

    /// The parts hidden, by id.
    pub fn parts_hidden(&self) -> &[String] {
        &self.hidden_parts
    }

    /// The parts the setup shown does not use (M2l.17), by id: the shell's. They are drawn
    /// dimmed towards the background ([`failed::DIM`]), still pickable; nothing is rebuilt.
    pub fn set_parts_dimmed(&mut self, parts: Vec<String>) {
        self.dimmed_parts = parts;
    }

    /// The parts dimmed, by id.
    pub fn parts_dimmed(&self) -> &[String] {
        &self.dimmed_parts
    }

    /// Whether the parts' bodies and the stock are drawn: the eyes on the job tree's Parts
    /// group and on the active setup's stock (with the groups above it), the shell's. A mask:
    /// nothing is rebuilt.
    pub fn set_shown(&mut self, parts: bool, stock: bool) {
        self.show_part = parts;
        self.show_stock = stock;
    }

    /// Whether the parts' bodies and the stock are drawn ([`View3d::set_shown`]).
    pub fn shown(&self) -> (bool, bool) {
        (self.show_part, self.show_stock)
    }

    /// The operations hidden whose toolpath the mask cannot hide (after the first
    /// [`buffers::OFF_SLOTS`] of the toolpath): the view says so above the canvas.
    pub fn ops_hidden_drawn(&self) -> Vec<String> {
        self.operations()
            .iter()
            .skip(buffers::OFF_SLOTS)
            .filter(|o| self.off.contains(&o.op))
            .map(|o| o.op.clone())
            .collect()
    }

    /// The focus as the shader takes it, while the preview is drawn: the slot of the operation
    /// in focus, if it has one, and the slots of those hidden; otherwise none (a
    /// playback and a failing program are drawn whole, as the oracle read them).
    pub fn op_focus(&self) -> OpFocus {
        if self.playback.is_some() || self.failed.is_some() {
            return OpFocus::default();
        }
        let ops = self.operations();
        let mut focus = OpFocus::default();
        if let Some(f) = &self.focus
            && let Some(i) = ops.iter().position(|o| o.op == f.op)
        {
            focus.slot = u32::try_from(i + 1).unwrap_or(0);
        }
        for (i, o) in ops.iter().enumerate().take(buffers::OFF_SLOTS) {
            if self.off.contains(&o.op) {
                focus.set_off(u32::try_from(i + 1).unwrap_or(0));
            }
        }
        focus
    }

    /// A height `z` of the scene (its frame, `view.scene`'s `frame`) as the job's heights are
    /// given: unchanged in the workpiece frame and in an operation's frame (along its tool axis),
    /// less the WCS origin's in the job frame; `None` without a scene, or in the job frame
    /// without a WCS origin.
    pub fn workpiece_z(&self, z: f64) -> Option<f64> {
        let ViewState::Ready(l) = &self.state else {
            return None;
        };
        match l.frame {
            // An operation's frame at its index angle (M6.16): its heights are along its tool
            // axis, +Z there, from the same origin.
            Frame::Workpiece | Frame::Operation => Some(z),
            Frame::Job => l.wcs_origin.map(|o| z - o[2]),
        }
    }

    /// Fits the camera to the scene.
    pub fn fit(&mut self) {
        if let ViewState::Ready(l) = &self.state {
            self.camera.fit(&l.buffers.bounds, self.aspect);
        }
    }

    /// Centres the view on `p` (workpiece frame, mm) and marks it, zooming in to at most a
    /// quarter of the scene's size; the orientation stays. Returns false, and changes nothing,
    /// when no scene is loaded or `p` is not finite.
    pub fn look_at(&mut self, p: [f64; 3]) -> bool {
        let ViewState::Ready(l) = &self.state else {
            return false;
        };
        if !p.iter().all(|c| c.is_finite()) {
            return false;
        }
        let near = (l.buffers.bounds.radius() / 4.0).max(5.0);
        self.camera.target = p;
        self.camera.half_height = self.camera.half_height.min(near);
        self.camera.cover(&l.buffers.bounds.union(Bounds::point(p)));
        self.marker = Some(p);
        true
    }

    /// Whether the view cube's arrows and menu were drawn last frame (M2g.13: on a narrow
    /// canvas only while the pointer is over the cube).
    pub fn cube_controls_shown(&self) -> bool {
        self.cube_controls_shown
    }

    /// The point marked by [`View3d::look_at`].
    pub fn marker(&self) -> Option<[f64; 3]> {
        self.marker
    }

    /// The bit mask of drawn line classes. During playback the path drawn is the program as
    /// the oracle read it, up to the current step, instead of the preview.
    pub fn visible_mask(&self) -> u32 {
        let mask = buffers::visible_mask(&self.hidden, self.show_stock, true);
        // A failing program is drawn from the oracle's reading too (M2b.13).
        if self.playback.is_none() && self.failed.is_none() {
            return mask;
        }
        let preview = MoveClass::ALL.iter().fold(0u32, |m, c| m | 1 << c.id());
        // The oracle's path in its move classes (M2l.8), hidden with the preview's.
        let sim = MoveClass::ALL
            .into_iter()
            .filter(|&c| !self.is_hidden(c))
            .fold(1 << playback::CLASS_TOOL, |m, c| {
                m | 1 << playback::sim_class(c)
            });
        (mask & !preview) | sim
    }

    /// Draws the view into `ui`. It never asks to be reloaded: the shell runs `view.scene` again
    /// whenever the job, a calculation or the selected setup changed. The rows above the canvas
    /// (the view's heading, the playback's error, the legend, notes) get the height the canvas's least size
    /// leaves (`theme::size::canvas_min`) and scroll beyond it, so the canvas keeps its size
    /// (M2b.8).
    pub fn ui(&mut self, ui: &mut Ui) {
        let least = crate::theme::size::canvas_min(ui.ctx().content_rect().size()).y;
        let rows = match self.state {
            // An empty canvas keeps its least size too: the shell's empty state is drawn on it.
            ViewState::Ready(_) | ViewState::Empty => {
                (ui.available_height() - least - ui.spacing().item_spacing.y).max(0.0)
            }
            _ => ui.available_height(),
        };
        let loaded = egui::ScrollArea::vertical()
            .id_salt("view_rows")
            .max_height(rows)
            .auto_shrink([false, true])
            .show(ui, |ui| self.rows_ui(ui))
            .inner;
        match loaded {
            Some(l) => self.canvas_ui(ui, &l),
            None if matches!(self.state, ViewState::Empty) => self.empty_canvas_ui(ui),
            None => self.rect = None,
        }
    }

    /// The canvas without a scene, for the shell's empty state (M2b.10): the background colour
    /// over the room the rows above left.
    fn empty_canvas_ui(&mut self, ui: &mut Ui) {
        let size = ui.available_size().max(egui::vec2(32.0, 32.0));
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let [r, g, b, _] = buffers::BACKGROUND.map(|x| (x * 255.0) as u8);
        ui.painter()
            .rect_filled(rect, 0.0, egui::Color32::from_rgb(r, g, b));
        self.rect = Some(rect);
    }

    /// The rows above the canvas; the scene to draw when there is one.
    fn rows_ui(&mut self, ui: &mut Ui) -> Option<Box<Loaded>> {
        // The view's orientation and fitting are the view cube's (M2g.11, M2g.12), what is
        // shown the job tree's eyes (M2g.2), and *Simulate* the program bar's (M2g.10): the row
        // keeps its heading.
        ui.horizontal_wrapped(|ui| {
            crate::theme::heading(ui, "3D view");
        });
        // The playback's bar is drawn over the canvas (M2b.22); why it did not open is said here.
        self.playback_error_ui(ui);
        let loaded = match &self.state {
            ViewState::NoJob => {
                ui.weak("No job open");
                return None;
            }
            ViewState::Empty => {
                for n in &self.notes {
                    ui.weak(n);
                }
                // The canvas, empty, is drawn below the rows (`empty_canvas_ui`).
                return None;
            }
            ViewState::Failed(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e.clone());
                return None;
            }
            ViewState::Ready(l) => l.clone(),
        };
        self.legend_ui(ui, &loaded);
        self.failed_ui(ui);
        for n in &self.notes {
            ui.weak(n);
        }
        // Never silently: a hidden operation the mask cannot hide (M2d.4, M2g.2).
        for op in self.ops_hidden_drawn() {
            ui.weak(format!(
                "Operation {op} is hidden or not in the program, but its toolpath is drawn: the \
                 view hides at most {} operations",
                buffers::OFF_SLOTS
            ));
        }
        if !self.gpu {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The 3D view needs the GPU renderer",
            );
        }
        Some(loaded)
    }

    /// The colour key of the toolpath's move classes, the switch of what is drawn (M2i.2):
    /// each class's entry (its line sample, name and count in its colour, its length on
    /// hovering it) hides that class on a click and shows it again on the next; a hidden entry
    /// is dimmed and struck through. The shell keeps which classes are hidden
    /// ([`View3d::take_key_click`]). The key folds to one chip, [`KEY_UNFOLD`].
    fn legend_ui(&mut self, ui: &mut Ui, l: &Loaded) {
        // Without a toolpath the empty state on the canvas says why (M2b.10).
        if l.segments == 0 {
            return;
        }
        let classes: Vec<_> = l.totals.iter().filter(|t| t.segments > 0).collect();
        ui.horizontal_wrapped(|ui| {
            if self.key_folded {
                let hidden = classes.iter().filter(|t| self.is_hidden(t.class)).count();
                let mut tip = format!(
                    "Show the colour key: {} segments in {} kinds of move",
                    l.segments,
                    classes.len()
                );
                if hidden > 0 {
                    tip.push_str(&format!(", {hidden} of them hidden"));
                }
                let chip = crate::theme::ActionButton::new(KEY_UNFOLD)
                    .icon(crate::icons::Icon::ChevronRight)
                    .small();
                if ui.add(chip).on_hover_text(tip).clicked() {
                    self.key_folded = false;
                }
                return;
            }
            let fold =
                crate::theme::ActionButton::icon_only(crate::icons::Icon::ChevronLeft, KEY_FOLD)
                    .small();
            if ui
                .add(fold)
                .on_hover_text("Fold the colour key to one chip")
                .clicked()
            {
                self.key_folded = true;
            }
            ui.label(format!("{} segments", l.segments));
            for t in classes {
                let hidden = self.is_hidden(t.class);
                let [r, g, b, _] = buffers::class_color(t.class).map(|x| (x * 255.0) as u8);
                let mut color = egui::Color32::from_rgb(r, g, b);
                if hidden {
                    color = color.gamma_multiply(0.4);
                }
                // A sample of the line as drawn: rapids dashed, so they differ by more than
                // their colour (review K3).
                line_sample(ui, color, t.class == MoveClass::Rapid);
                let name = class_label(t.class);
                let mut text = egui::RichText::new(format!("{name} ({})", t.segments)).color(color);
                if hidden {
                    text = text.strikethrough();
                }
                // In the display units (M2c.5): one decimal in mm, as many as an inch takes.
                let u = crate::units::of(ui.ctx());
                let length = match u {
                    crate::units::Units::Mm => format!("{:.1} mm", t.length),
                    crate::units::Units::Inch => u.len(t.length),
                };
                let verb = if hidden { "Show" } else { "Hide" };
                let mut tip = format!("{verb} the {} moves: {length}", name.to_lowercase());
                if t.class == MoveClass::Rapid {
                    tip.push_str(", drawn dashed");
                }
                // Named by what a click does, its value what it shows ("Cut (12)").
                let action = format!("{}{name}", if hidden { KEY_SHOW } else { KEY_HIDE });
                let shown = format!("{name} ({})", t.segments);
                let r = ui.add(egui::Button::new(text).frame(false));
                r.widget_info(|| {
                    let mut info =
                        egui::WidgetInfo::labeled(egui::Role::Button, true, action.clone());
                    info.current_text_value = Some(shown.clone());
                    info
                });
                if r.on_hover_text(tip).clicked() {
                    self.key_click = Some(t.class);
                }
            }
        });
    }

    /// The canvas, and over its bottom the playback's bar (M2b.22), which returns what needs a
    /// command. The scene is painted under the bar but after it is laid out, so that what the
    /// bar changed this frame (the step) is drawn this frame.
    fn canvas_ui(&mut self, ui: &mut Ui, l: &Loaded) {
        let size = ui.available_size().max(egui::vec2(32.0, 32.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let aspect = f64::from(rect.width() / rect.height().max(1.0));
        if aspect.is_finite() && aspect > 0.0 {
            self.aspect = aspect;
        }
        self.rect = Some(rect);
        // Playback of a rotary setup turns the scene with the part (M6.17).
        self.camera.turn = self.playback().and_then(|p| p.scene_turn());
        self.step_cube_move(ui.ctx());
        // A handle held (M2e.7) takes the drag: the camera stays.
        let held = self.moving_input(ui, &response, rect);
        self.handle_input(ui, &response, rect, held);
        self.handle_picks(ui, &response, rect);
        self.update_outline();
        self.canvas = Some(response.clone());
        // The scene's place in the paint order, under everything drawn over it.
        let scene = ui.painter().add(egui::Shape::Noop);
        self.paint_origin(ui, rect);
        self.paint_marks(ui, rect);
        self.paint_shown(ui, rect);
        self.paint_marker(ui, rect);
        self.paint_anchor(ui, rect);
        self.paint_picks(ui, rect);
        self.cube_ui(ui, rect);
        self.paint_overlay(ui, rect);
        self.playback_bar(ui, rect);
        if !self.gpu {
            #[cfg(not(feature = "wgpu"))]
            let _ = (l, scene);
            return;
        }
        #[cfg(feature = "wgpu")]
        {
            let (_, _, d, _) = self.camera.view_basis();
            let lod = l.buffers.pick_lod(
                2.0 * self.camera.half_height
                    / f64::from(rect.height() * ui.ctx().pixels_per_point()).max(1.0),
            );
            let uniforms = gpu::Uniforms {
                view_proj: self.camera.view_proj(self.aspect, l.buffers.origin),
                eye: d.map(|x| x as f32),
                palette: self.line_palette(),
                part_color: buffers::PART_COLOR,
                background: buffers::BACKGROUND,
                visible: self.visible_mask(),
                show_mesh: self.show_part,
                focus: self.op_focus(),
                dashed: buffers::dashed_mask(),
                dash_px: buffers::DASH_PERIOD * ui.ctx().pixels_per_point(),
                highlight: {
                    let (selected, hovered, op) = self.highlight_ranges();
                    let a = crate::theme::color::ACCENT_HIGHLIGHT;
                    gpu::Highlight {
                        accent: [a.r(), a.g(), a.b()].map(|c| f32::from(c) / 255.0),
                        selected,
                        hovered,
                        op,
                    }
                },
                lod,
                draw: (!self.hidden_parts.is_empty() || !self.dimmed_parts.is_empty()).then(|| {
                    l.buffers.draw_ranges(
                        lod.map_or(0, |n| n + 1),
                        &self.hidden_parts,
                        &self.dimmed_parts,
                    )
                }),
            };
            ui.painter().set(
                scene,
                egui_wgpu::Callback::new_paint_callback(
                    rect,
                    gpu::ViewCallback {
                        generation: l.generation,
                        buffers: Arc::clone(&l.buffers),
                        uniforms,
                        size: [rect.width(), rect.height()],
                        status: Arc::clone(&self.status),
                        playback: self.playback_frame(),
                    },
                ),
            );
            let error = self
                .status
                .lock()
                .map(|s| s.error.clone())
                .unwrap_or_else(|p| p.into_inner().error.clone());
            if let Some(e) = error {
                ui.painter().text(
                    rect.left_top() + egui::vec2(8.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    e,
                    egui::FontId::proportional(14.0),
                    ui.visuals().error_fg_color,
                );
            }
        }
        #[cfg(not(feature = "wgpu"))]
        let _ = (l, scene);
    }

    /// Hover and click picking (M2b.6). The hover pick is computed again only when the
    /// pointer, the camera, the scene or what is drawn changed; a drag (orbit, pan) picks
    /// nothing.
    fn handle_picks(&mut self, ui: &Ui, response: &egui::Response, rect: egui::Rect) {
        // Laying a part flat (M2e.6): the pointer picks its faces alone.
        if self.laying.is_some() {
            self.laying_picks(ui, response, rect);
            return;
        }
        // Moving and turning a part (M2e.7): the pointer finds its handles; a click picks
        // nothing.
        if self.moving.is_some() {
            self.moving_picks(ui, response);
            return;
        }
        let dragging = response.dragged() || ui.input(|i| i.pointer.any_down());
        let pos = response
            .hover_pos()
            .filter(|_| response.hovered() && !dragging);
        match pos {
            None => {
                self.hover = None;
                self.hover_key = None;
            }
            Some(pos) => {
                let key = HoverKey {
                    pos,
                    rect,
                    camera: self.camera,
                    generation: self.generation,
                    hidden: self.hidden.clone(),
                    show_part: self.show_part,
                    upto: self.playback.as_deref().map(|p| p.segments_shown()),
                    focus: self.op_focus(),
                    choosing: self.choosing.as_ref().map(|c| (c.part.clone(), c.kinds)),
                    hidden_parts: self.hidden_parts.clone(),
                };
                if self.hover_key.as_ref() != Some(&key) {
                    let tol = self.pick_tolerance(rect.height());
                    self.hover = self.pick(Self::ndc_of(rect, pos), tol);
                    self.hover_key = Some(key);
                }
            }
        }
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let toggle = ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.shift);
            let tol = self.pick_tolerance(rect.height());
            let picked = self.pick(Self::ndc_of(rect, at), tol);
            self.click(picked, toggle);
        }
        // A right click selects what it is on, as a click does, and the shell's menu of that
        // node opens on it (M2f.5); not while contours are chosen, whose clicks are the mode's.
        if response.secondary_clicked()
            && self.choosing.is_none()
            && let Some(at) = response.interact_pointer_pos()
        {
            let tol = self.pick_tolerance(rect.height());
            let picked = self.pick(Self::ndc_of(rect, at), tol);
            self.click(picked, false);
        }
    }

    /// The selection and the hovered item over the scene: their outlines (a contour's chords,
    /// a segment, a part's box) and a label at the pointer.
    fn paint_picks(&self, ui: &Ui, rect: egui::Rect) {
        let Some(scene) = &self.pick else { return };
        let painter = ui.painter().with_clip_rect(rect);
        if self.laying.is_some() {
            self.paint_laying(ui, &painter, rect);
            return;
        }
        if self.moving.is_some() {
            self.paint_moving(ui, &painter, rect);
            return;
        }
        if let Some(c) = &self.choosing {
            self.paint_choosing(ui, &painter, rect, scene, c);
            return;
        }
        let mut selected: Vec<Picked> = Vec::new();
        if let Some(id) = &self.selection.part {
            selected.push(Picked::Part { id: id.clone() });
        }
        if let Some((part, curves)) = &self.selection.contours {
            selected.extend(curves.iter().map(|&curve| Picked::Contour {
                part: part.clone(),
                curve,
            }));
        }
        if let Some(s) = &self.selection.segment {
            selected.push(Picked::Segment(s.clone()));
        }
        if let Some((part, instance)) = &self.selection.instance {
            selected.push(Picked::Instance {
                part: part.clone(),
                instance: instance.clone(),
            });
        }
        let draw = |p: &Picked, stroke: egui::Stroke| {
            for [a, b] in scene.outline(p) {
                if let (Some(a), Some(b)) = (self.to_canvas(rect, a), self.to_canvas(rect, b)) {
                    painter.line_segment([a, b], stroke);
                }
            }
        };
        let sel = egui::Stroke::new(3.0, crate::theme::color::ACCENT_HIGHLIGHT);
        for p in &selected {
            match p {
                // The selected part's body is tinted on the GPU and outlined here by its
                // silhouette (M2g.6), not its box.
                Picked::Part { .. } => {
                    let edge = egui::Stroke::new(2.0, crate::theme::color::ACCENT_HIGHLIGHT);
                    for &[a, b] in self.outline() {
                        if let (Some(a), Some(b)) =
                            (self.to_canvas(rect, a), self.to_canvas(rect, b))
                        {
                            painter.line_segment([a, b], edge);
                        }
                    }
                }
                _ => draw(p, sel),
            }
        }
        let Some(h) = &self.hover else { return };
        // A hovered part is drawn lighter on the GPU (M2g.6); the rest have their outline.
        if !matches!(h, Picked::Part { .. }) {
            draw(h, egui::Stroke::new(2.0, crate::theme::color::WARNING));
        }
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()) {
            pick_label(&painter, at, h.describe());
        }
    }

    /// The contours being chosen (M2d.1): every contour of the drawing thin, the chosen ones in
    /// the accent, those of a kind whose chip is off greyed (M2c.12), the keyboard's current one with a blue halo, the hovered one with a wide
    /// edge in the warning colour and a label at the pointer that says what a click does. The view's own picks
    /// are not drawn meanwhile.
    fn paint_choosing(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: egui::Rect,
        scene: &PickScene,
        c: &Choosing,
    ) {
        if c.edges() {
            self.paint_choosing_edges(ui, painter, rect, scene, c);
            return;
        }
        if c.faces() {
            self.paint_choosing_faces(ui, painter, rect, scene, c);
            return;
        }
        // Under everything: the area the operation would cut (M2d.2).
        if let Some(r) = &self.cut_region {
            self.paint_cut_region(painter, rect, r);
        }
        let n = scene.drawing(&c.part).map_or(0, |d| d.curves.len());
        let draw = |curve: usize, stroke: egui::Stroke| {
            let p = Picked::Contour {
                part: c.part.clone(),
                curve,
            };
            for [a, b] in scene.outline(&p) {
                if let (Some(a), Some(b)) = (self.to_canvas(rect, a), self.to_canvas(rect, b)) {
                    painter.line_segment([a, b], stroke);
                }
            }
        };
        // Under the lines: the keyboard's current contour with a halo, the hovered one with a
        // wide edge; over them the chosen ones in the accent and the others thin.
        if let Some(k) = c.current.filter(|&k| k < n) {
            draw(k, halo());
        }
        let hovered = match &self.hover {
            Some(h @ Picked::Contour { curve, .. }) if *curve < n => Some((h, *curve)),
            _ => None,
        };
        if let Some((_, curve)) = hovered {
            draw(
                curve,
                egui::Stroke::new(HOVER_WIDTH, crate::theme::color::WARNING),
            );
        }
        let chosen = egui::Stroke::new(CHOSEN_WIDTH, crate::theme::color::ACCENT_HIGHLIGHT);
        let thin = egui::Stroke::new(THIN_WIDTH, crate::theme::color::LABEL);
        // A contour of a kind whose chip is off (M2c.12) is greyed: dimmer, chosen or not.
        let drawing = scene.drawing(&c.part);
        for curve in 0..n {
            let on = c.chosen.binary_search(&curve).is_ok();
            let live = drawing.is_none_or(|d| c.allows(c.kind_of(d, curve)));
            let stroke = match (on, live) {
                (true, true) => chosen,
                (false, true) => thin,
                (true, false) => {
                    egui::Stroke::new(CHOSEN_GREYED_WIDTH, chosen.color.gamma_multiply(GREYED))
                }
                (false, false) => {
                    egui::Stroke::new(THIN_GREYED_WIDTH, thin.color.gamma_multiply(GREYED))
                }
            };
            draw(curve, stroke);
        }
        let Some((h, curve)) = hovered else {
            return;
        };
        let curve = &curve;
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()) {
            let what = if c.chosen.binary_search(curve).is_ok() {
                "click to remove"
            } else {
                "click to add"
            };
            pick_label(painter, at, format!("{} · {what}", h.describe()));
        }
    }

    /// The edges being chosen (M2j.17): every B-rep edge of the solid thin, the chosen ones in
    /// the accent (greyed while the edges' chip is off), the keyboard's current one with a blue
    /// halo, and the hovered edge's whole chain, which a click takes, in the warning colour, with
    /// a label at the pointer that says what the click does (or why it picks nothing).
    fn paint_choosing_edges(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: egui::Rect,
        scene: &PickScene,
        c: &Choosing,
    ) {
        let n = scene.edge_count(&c.part);
        let draw = |edge: usize, stroke: egui::Stroke| {
            for [a, b] in scene.edge_chords(&c.part, edge) {
                if let (Some(a), Some(b)) = (self.to_canvas(rect, a), self.to_canvas(rect, b)) {
                    painter.line_segment([a, b], stroke);
                }
            }
        };
        if let Some(k) = c.current.filter(|&k| k < n) {
            draw(k, halo());
        }
        let hovered = match &self.hover {
            Some(h @ Picked::Edge { edge, .. }) if *edge < n => Some((h, *edge)),
            _ => None,
        };
        let chain = hovered.map(|(_, e)| {
            let key = (c.part.clone(), e);
            let mut cache = self.edge_chain.borrow_mut();
            match cache.as_ref() {
                Some((k, chain)) if *k == key => chain.clone(),
                _ => {
                    let chain = scene.edge_chain(&c.part, e);
                    *cache = Some((key, chain.clone()));
                    chain
                }
            }
        });
        if let Some((_, e)) = hovered {
            let warn = edge_hover_stroke();
            match &chain {
                Some(Ok(list)) => list.iter().for_each(|&k| draw(k, warn)),
                _ => draw(e, warn),
            }
        }
        let live = c.allows(PickKind::Edge);
        let accent = crate::theme::color::ACCENT_HIGHLIGHT;
        let chosen = if live {
            egui::Stroke::new(CHOSEN_WIDTH, accent)
        } else {
            egui::Stroke::new(CHOSEN_GREYED_WIDTH, accent.gamma_multiply(GREYED))
        };
        let thin = if live {
            egui::Stroke::new(THIN_WIDTH, crate::theme::color::LABEL)
        } else {
            egui::Stroke::new(
                THIN_GREYED_WIDTH,
                crate::theme::color::LABEL.gamma_multiply(GREYED),
            )
        };
        for edge in 0..n {
            let on = c.chosen.binary_search(&edge).is_ok();
            draw(edge, if on { chosen } else { thin });
        }
        let (Some((h, _)), Some(chain)) = (hovered, chain) else {
            return;
        };
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()) {
            pick_label(painter, at, edge_label(h, &c.chosen, &chain));
        }
    }

    /// The faces being chosen (M2h.11): the chosen faces filled in the accent where they face
    /// the eye and outlined, greyed while the faces' chip is off; the keyboard's current face
    /// with a blue halo round it; the hovered face filled and outlined in the warning colour,
    /// with a label at the pointer that says what a click does. A fill is drawn over the
    /// scene without its depth, so a chosen face behind the part shows through its outline
    /// only (its triangles face away), and one behind another part shows through that part.
    fn paint_choosing_faces(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: egui::Rect,
        scene: &PickScene,
        c: &Choosing,
    ) {
        let n = scene.face_count(&c.part);
        let (_, _, eye) = self.camera.basis();
        let live = c.allows(PickKind::Face);
        // Triangles filled this frame, over all faces: beyond it a face keeps its outline.
        let mut budget = MAX_FACE_FILL;
        let mut fill = |face: usize, color: egui::Color32| {
            let mut mesh = egui::Mesh::default();
            for t in scene.face_triangles(&c.part, face) {
                let [a, b, c3] = t;
                let (u, v) = (
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c3[0] - a[0], c3[1] - a[1], c3[2] - a[2]],
                );
                let normal = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                if normal[0] * eye[0] + normal[1] * eye[1] + normal[2] * eye[2] <= 0.0 {
                    continue;
                }
                let [Some(pa), Some(pb), Some(pc)] = t.map(|p| self.to_canvas(rect, p)) else {
                    continue;
                };
                let (Some(left), Ok(i)) =
                    (budget.checked_sub(1), u32::try_from(mesh.vertices.len()))
                else {
                    break;
                };
                budget = left;
                for p in [pa, pb, pc] {
                    mesh.colored_vertex(p, color);
                }
                mesh.add_triangle(i, i + 1, i + 2);
            }
            painter.add(egui::Shape::mesh(mesh));
        };
        let outline = |face: usize, stroke: egui::Stroke| {
            for [a, b] in scene.outline(&c.picked(face)) {
                if let (Some(a), Some(b)) = (self.to_canvas(rect, a), self.to_canvas(rect, b)) {
                    painter.line_segment([a, b], stroke);
                }
            }
        };
        let accent = crate::theme::color::ACCENT_HIGHLIGHT;
        let dim = if live { 1.0 } else { GREYED };
        for &face in c.chosen.iter().filter(|&&f| f < n) {
            fill(face, accent.gamma_multiply(FACE_FILL_ALPHA * dim));
        }
        if let Some(k) = c.current.filter(|&k| k < n) {
            outline(k, halo());
        }
        let hovered = match &self.hover {
            Some(h @ Picked::Face { face, .. }) if *face < n => Some((h, *face)),
            _ => None,
        };
        if let Some((_, face)) = hovered {
            // The faces a click takes (a pocket's floor with its walls, a profile's loop of
            // walls), or the face alone where the operation cannot use it.
            let group = c
                .picking
                .group(scene, &c.part, face)
                .unwrap_or_else(|_| vec![face]);
            let warn = crate::theme::color::WARNING;
            for &f in group.iter().filter(|&&f| f < n) {
                fill(f, warn.gamma_multiply(FACE_FILL_ALPHA));
                outline(f, egui::Stroke::new(4.0, warn));
            }
        }
        for &face in c.chosen.iter().filter(|&&f| f < n) {
            outline(face, egui::Stroke::new(2.0, accent.gamma_multiply(dim)));
        }
        let Some((h, face)) = hovered else {
            return;
        };
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()) {
            let what = if c.chosen.binary_search(&face).is_ok() {
                "click to remove"
            } else {
                "click to add"
            };
            // Its kind and slope against the tool axis (M2m.15), where the scene reads them.
            let text = match scene.face_kind(&c.part, face) {
                Some(k) => format!("{} · {} · {what}", h.describe(), groups::kind_words(k)),
                None => format!("{} · {what}", h.describe()),
            };
            pick_label(painter, at, text);
        }
    }

    /// The area an operation would cut (M2d.2), translucent over the scene: a pocket's
    /// cleared area and drilling's discs in the accent, a profile's band in the info blue, so
    /// the side it cuts on shows against the contours; its edges drawn thin in the same tint.
    fn paint_cut_region(&self, painter: &egui::Painter, rect: egui::Rect, r: &region::CutRegion) {
        let base = match r.kind {
            region::RegionKind::Cleared => crate::theme::color::ACCENT_HIGHLIGHT,
            region::RegionKind::Band => crate::theme::color::INFO,
        };
        let fill = base.gamma_multiply(CUT_REGION_ALPHA);
        let mut mesh = egui::Mesh::default();
        for t in &r.triangles {
            let [Some(a), Some(b), Some(c)] = t.map(|p| self.to_canvas(rect, p)) else {
                continue;
            };
            let Ok(i) = u32::try_from(mesh.vertices.len()) else {
                break;
            };
            for p in [a, b, c] {
                mesh.colored_vertex(p, fill);
            }
            mesh.add_triangle(i, i + 1, i + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
        let edge = egui::Stroke::new(1.0, base.gamma_multiply(0.8));
        for o in &r.outlines {
            let pts: Vec<egui::Pos2> = o.iter().filter_map(|&p| self.to_canvas(rect, p)).collect();
            if pts.len() == o.len() {
                painter.add(egui::Shape::closed_line(pts, edge));
            }
        }
    }

    /// Where `p` lands in `rect`.
    fn to_canvas(&self, rect: egui::Rect, p: [f64; 3]) -> Option<egui::Pos2> {
        let [x, y, _] = self.camera.project(p, self.aspect);
        if !(x.is_finite() && y.is_finite()) || x.abs() > 1e6 || y.abs() > 1e6 {
            return None;
        }
        Some(
            rect.center()
                + egui::vec2(
                    (x as f32) * rect.width() / 2.0,
                    -(y as f32) * rect.height() / 2.0,
                ),
        )
    }

    /// The name of the coordinate origin, drawn beside it (the setup's WCS register).
    pub fn set_origin_label(&mut self, label: Option<String>) {
        self.origin_label = label;
    }

    /// Where the coordinate origin and the ends of its X, Y and Z arrows land on the canvas as
    /// drawn last frame: `None` without a workpiece frame (the job frame has no origin of the
    /// setup) or before the first frame. The arrows are the workpiece frame's own axes (rule
    /// 7: nothing here assumes the tool axis), [`ORIGIN_ARROW`] points long on screen
    /// whatever the zoom; an axis seen end-on has no arrow (`None`).
    pub fn origin_axes(&self) -> Option<(egui::Pos2, [Option<egui::Pos2>; 3])> {
        let ViewState::Ready(l) = &self.state else {
            return None;
        };
        if l.frame != Frame::Workpiece {
            return None;
        }
        let rect = self.rect?;
        let o = self.to_canvas(rect, [0.0; 3])?;
        // A step along each axis small enough to stay near the origin on screen.
        let step = self.camera.half_height.max(1e-6) * 0.1;
        let ends = [0, 1, 2].map(|i| {
            let mut p = [0.0; 3];
            p[i] = step;
            let d = self.to_canvas(rect, p)? - o;
            (d.length() > 0.5).then(|| o + d.normalized() * ORIGIN_ARROW)
        });
        Some((o, ends))
    }

    /// The coordinate origin of a workpiece frame: X, Y and Z arrows (red, green, blue) from
    /// the zero point, which is marked with a ring and the origin's name.
    fn paint_origin(&self, ui: &Ui, rect: egui::Rect) {
        let Some((o, ends)) = self.origin_axes() else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect);
        let font = egui::FontId::proportional(crate::theme::size::SMALL);
        for ((end, color), name) in ends.into_iter().zip(ORIGIN_COLORS).zip(["X", "Y", "Z"]) {
            let Some(end) = end else { continue };
            painter.arrow(o, end - o, egui::Stroke::new(2.0, color));
            let along = (end - o).normalized();
            painter.text(
                end + along * 8.0,
                egui::Align2::CENTER_CENTER,
                name,
                font.clone(),
                color,
            );
        }
        painter.circle(
            o,
            3.5,
            crate::theme::color::HEADING,
            egui::Stroke::new(1.0, crate::theme::color::APP),
        );
        if let Some(label) = &self.origin_label {
            painter.text(
                o + egui::vec2(-6.0, 6.0),
                egui::Align2::RIGHT_TOP,
                label,
                font,
                crate::theme::color::HEADING,
            );
        }
    }

    /// Marks the selected part's anchor at `p` (the scene's frame); `None` marks none.
    pub fn set_anchor_mark(&mut self, p: Option<[f64; 3]>) {
        self.anchor_mark = p;
    }

    /// Where the anchor's mark lands on the canvas as drawn last frame, if it is marked.
    pub fn anchor_mark_at(&self) -> Option<egui::Pos2> {
        let rect = self.rect?;
        self.to_canvas(rect, self.anchor_mark?)
    }

    /// The selected part's anchor: a small diamond named "Anchor".
    fn paint_anchor(&self, ui: &Ui, rect: egui::Rect) {
        let Some(at) = self.anchor_mark_at() else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect);
        let r = 5.0;
        let pts = vec![
            at + egui::vec2(0.0, -r),
            at + egui::vec2(r, 0.0),
            at + egui::vec2(0.0, r),
            at + egui::vec2(-r, 0.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            pts,
            crate::theme::color::ACCENT_HIGHLIGHT,
            egui::Stroke::new(1.0, crate::theme::color::APP),
        ));
        painter.text(
            at + egui::vec2(8.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            "Anchor",
            egui::FontId::proportional(crate::theme::size::SMALL),
            crate::theme::color::HEADING,
        );
    }

    /// A ring around the marked point, where it lands in `rect`.
    fn paint_marker(&self, ui: &Ui, rect: egui::Rect) {
        let Some(p) = self.marker else { return };
        let [x, y, _] = self.camera.project(p, self.aspect);
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let at = rect.center()
            + egui::vec2(
                (x as f32) * rect.width() / 2.0,
                -(y as f32) * rect.height() / 2.0,
            );
        let stroke = egui::Stroke::new(2.0, ui.visuals().warn_fg_color);
        ui.painter()
            .with_clip_rect(rect)
            .circle_stroke(at, 9.0, stroke);
    }

    /// Orbit, pan and zoom; `held`: a handle of *Move / turn* has the drag (M2e.7), so the
    /// camera does not orbit or pan with it.
    fn handle_input(&mut self, ui: &Ui, response: &egui::Response, rect: egui::Rect, held: bool) {
        let d = response.drag_delta();
        let (dx, dy) = (f64::from(d.x), f64::from(d.y));
        let shift = ui.input(|i| i.modifiers.shift);
        if held {
            // The handle's drag: no orbit, no pan.
        } else if response.dragged_by(egui::PointerButton::Primary) && !shift {
            self.cube_move = None;
            self.camera.orbit(dx, dy);
        } else if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
            || (response.dragged_by(egui::PointerButton::Primary) && shift)
        {
            self.camera.pan(dx, dy, f64::from(rect.height()));
        }
        if response.double_clicked() {
            self.fit();
        }
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let s = f64::from(scroll);
            let mut factor = if s > 0.0 {
                1.0 / (1.0 + s * 0.002)
            } else {
                1.0 - s * 0.002
            };
            if pinch > 0.0 {
                factor /= f64::from(pinch);
            }
            if factor != 1.0 {
                let at = response.hover_pos().unwrap_or(rect.center());
                let ndc = [
                    f64::from((at.x - rect.center().x) / (rect.width() / 2.0).max(1.0)),
                    f64::from((rect.center().y - at.y) / (rect.height() / 2.0).max(1.0)),
                ];
                self.camera.zoom_at(factor, ndc, self.aspect);
            }
        }
        if let ViewState::Ready(l) = &self.state {
            self.camera.cover(&l.buffers.bounds);
        }
    }
}

/// A short sample of a legend line in `color`, dashed or solid.
fn line_sample(ui: &mut Ui, color: egui::Color32, dashed: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 12.0), egui::Sense::hover());
    let y = rect.center().y;
    let a = egui::pos2(rect.left(), y);
    let b = egui::pos2(rect.right(), y);
    let stroke = egui::Stroke::new(2.0, color);
    if dashed {
        let on = buffers::DASH_PERIOD * buffers::DASH_ON;
        ui.painter().add(egui::Shape::dashed_line(
            &[a, b],
            stroke,
            on,
            buffers::DASH_PERIOD - on,
        ));
    } else {
        ui.painter().line_segment([a, b], stroke);
    }
}

mod overlay;
pub use overlay::BANNER_MIN;
pub use overlay::COMPACT_WIDTH;
pub use overlay::FIT_ALL;
pub use overlay::FIT_SELECTION;
pub use overlay::ISOMETRIC;
pub use overlay::TILT_DOWN;
pub use overlay::TILT_UP;
pub use overlay::TURN_LEFT;
pub use overlay::TURN_RIGHT;
pub use overlay::VIEW_CUBE;
pub use overlay::VIEW_OPTIONS;
pub use overlay::ViewNotice;
pub use overlay::banner_rect;
pub use overlay::triad_rect;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod playback_tests;

#[cfg(test)]
mod pick_tests;

#[cfg(test)]
mod cube_tests;

#[cfg(test)]
mod filter_tests;

#[cfg(test)]
mod edges_tests;
#[cfg(test)]
mod faces_tests;

#[cfg(test)]
pub(crate) mod readability_tests;
