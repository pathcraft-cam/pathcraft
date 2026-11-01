//! The 3D view (architecture §9.1, M2.4): part, stock and the toolpath coloured by move class,
//! with an orbit, pan and zoom camera, fit-to-part and the standard views.
//!
//! Its data comes from the `view.scene` registry command only (the shell runs it, so it is in
//! the Commands tab like every action); nothing here generates or changes a toolpath. The work
//! is split so that everything but the drawing is tested without a GPU: [`scene`] decodes and
//! checks the command's result, [`buffers`] builds the vertex data and colours, [`camera`] holds
//! the camera math, and `gpu` (feature `wgpu`) draws through an egui_wgpu paint callback.
//! [`playback`] (M2.6) plays the program back on the oracle's stock model from `sim.stock`.

pub mod buffers;
pub mod camera;
#[cfg(feature = "wgpu")]
pub mod gpu;
pub mod playback;
pub mod scene;

use buffers::SceneBuffers;
use camera::Camera;
use camera::StandardView;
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

/// What the user asked the view for that needs a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewAction {
    /// Run `view.scene` again.
    Reload,
    /// Start playback: `sim.stock` with the path.
    Simulate,
    /// The oracle's stocks after these step counts, in one pass: `sim.stock` without the path,
    /// `at` the first, `at_many` the others.
    SimStock(Vec<usize>),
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
    pub solids: usize,
    pub drawings: usize,
    pub has_stock: bool,
    /// The parts' and the stock's bounds in `frame`, for the status bar (M2.5).
    pub part_bounds: Option<Bounds>,
    pub stock: Option<Bounds>,
    pub segments: usize,
    pub totals: Vec<ClassTotal>,
    pub buffers: Arc<SceneBuffers>,
    pub generation: u64,
}

/// What the view shows.
#[derive(Debug, Clone)]
pub enum ViewState {
    /// No job is open: the canvas is hidden.
    NoJob,
    /// `view.scene` failed, or its result did not decode; the message says why.
    Failed(String),
    Ready(Box<Loaded>),
}

pub struct View3d {
    state: ViewState,
    camera: Camera,
    hidden: Vec<MoveClass>,
    show_part: bool,
    show_stock: bool,
    /// The diagnostics of the last `view.scene` (no toolpath yet, job frame, …).
    notes: Vec<String>,
    generation: u64,
    /// The view's aspect ratio last frame, for fitting outside a frame.
    aspect: f64,
    /// The app installed the GPU renderer.
    gpu: bool,
    /// A point the view was moved to (a located finding, M2.5), marked on the canvas until the
    /// scene reloads.
    marker: Option<[f64; 3]>,
    #[cfg(feature = "wgpu")]
    status: Arc<std::sync::Mutex<gpu::GpuStatus>>,
    /// Simulation playback (M2.6), when loaded.
    playback: Option<Box<playback::Playback>>,
    /// Why the last `sim.stock` with the path did not load.
    sim_error: Option<String>,
    /// egui's clock at the last frame, s.
    now: f64,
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
            show_part: true,
            show_stock: true,
            notes: Vec::new(),
            generation: 0,
            aspect: 1.5,
            gpu: false,
            marker: None,
            #[cfg(feature = "wgpu")]
            status: Arc::default(),
            playback: None,
            sim_error: None,
            now: 0.0,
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

    /// The view shows a toolpath: there is a program to play back (Simulate).
    pub fn has_path(&self) -> bool {
        matches!(&self.state, ViewState::Ready(l) if l.segments > 0)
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
        self.marker = None;
        let v = match result {
            Ok(v) => v,
            Err(e) if e.code == code::NO_OPEN_JOB => {
                self.state = ViewState::NoJob;
                self.clear_playback();
                return;
            }
            Err(e) => {
                self.state = ViewState::Failed(format!("{}: {}", e.code, e.message));
                self.clear_playback();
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
                // The part size is in the status bar; the rest is about the view.
                if d.get("code").and_then(Value::as_str) != Some(code::BOUNDING_BOX) {
                    self.notes.push(format!("{sev}: {msg}"));
                }
            }
        }
        let built = v
            .get("value")
            .ok_or_else(|| "the result has no value".to_owned())
            .and_then(Scene::from_value)
            .and_then(|s| buffers::build(&s).map(|b| (s, b)));
        let (scene, buffers) = match built {
            Ok(x) => x,
            Err(e) => {
                self.state = ViewState::Failed(format!("the scene does not load: {e}"));
                self.clear_playback();
                return;
            }
        };
        let refit = match &self.state {
            ViewState::Ready(old) => old.setup != scene.setup || old.frame != scene.frame,
            _ => true,
        };
        if refit {
            self.camera.fit(&buffers.bounds, self.aspect);
            // Playback shows one setup's program.
            self.clear_playback();
        }
        self.camera.cover(&buffers.bounds);
        self.generation = self.generation.wrapping_add(1);
        self.state = ViewState::Ready(Box::new(Loaded {
            setup: scene.setup.clone(),
            frame: scene.frame,
            solids: scene.solids.len(),
            drawings: scene.drawings.len(),
            has_stock: scene.stock.is_some(),
            part_bounds: scene.part_bounds(),
            stock: scene.stock,
            segments: scene.toolpath.as_ref().map_or(0, |t| t.segments()),
            totals: scene
                .toolpath
                .as_ref()
                .map(|t| t.totals.clone())
                .unwrap_or_default(),
            buffers: Arc::new(buffers),
            generation: self.generation,
        }));
        self.follow_origin();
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

    /// The point marked by [`View3d::look_at`].
    pub fn marker(&self) -> Option<[f64; 3]> {
        self.marker
    }

    /// The bit mask of drawn line classes. During playback the path drawn is the program as
    /// the oracle read it, up to the current step, instead of the preview.
    pub fn visible_mask(&self) -> u32 {
        let mask = buffers::visible_mask(&self.hidden, self.show_stock, true);
        if self.playback.is_none() {
            return mask;
        }
        let preview = MoveClass::ALL.iter().fold(0u32, |m, c| m | 1 << c.id());
        let mut sim = 1 << playback::CLASS_SIM_FEED | 1 << playback::CLASS_TOOL;
        if !self.is_hidden(MoveClass::Rapid) {
            sim |= 1 << playback::CLASS_SIM_RAPID;
        }
        (mask & !preview) | sim
    }

    /// Draws the view into `ui`; returns what needs a command.
    pub fn ui(&mut self, ui: &mut Ui) -> Option<ViewAction> {
        let mut action = None;
        use crate::icons::Icon;
        use crate::theme::ActionButton;
        ui.horizontal_wrapped(|ui| {
            crate::theme::heading(ui, "3D view");
            crate::theme::divider(ui);
            let ready = matches!(self.state, ViewState::Ready(_));
            if ui
                .add_enabled(ready, ActionButton::icon_only(Icon::Fit, "Fit"))
                .on_hover_text("Fit the part, stock and toolpath into the view (double-click)")
                .clicked()
            {
                self.fit();
            }
            for v in StandardView::ALL {
                let icon = match v {
                    StandardView::Top => Icon::ViewTop,
                    StandardView::Front => Icon::ViewFront,
                    StandardView::Right => Icon::ViewRight,
                    StandardView::Iso => Icon::ViewIso,
                };
                if ui
                    .add_enabled(ready, ActionButton::icon_only(icon, v.label()))
                    .on_hover_text(format!("{} view", v.label()))
                    .clicked()
                {
                    self.camera.set_view(v);
                    self.fit();
                }
            }
            crate::theme::divider(ui);
            ui.add_enabled(ready, egui::Checkbox::new(&mut self.show_part, "Part"));
            ui.add_enabled(ready, egui::Checkbox::new(&mut self.show_stock, "Stock"));
            crate::theme::divider(ui);
            if ui
                .add(ActionButton::new("Reload view").icon(Icon::Reload))
                .on_hover_text("Run view.scene for the open job")
                .clicked()
            {
                action = Some(ViewAction::Reload);
            }
            let has_path = self.has_path();
            let r = ui.add_enabled(has_path, ActionButton::new("Simulate").icon(Icon::Simulate));
            let r = if has_path {
                r.on_hover_text("Runs sim.stock: play the program back on the oracle's stock model")
            } else {
                r.on_disabled_hover_text("Calculate the setup first")
            };
            if r.clicked() {
                action = Some(ViewAction::Simulate);
            }
        });
        if let Some(a) = self.playback_bar(ui) {
            action = action.or(Some(a));
        }
        let loaded = match &self.state {
            ViewState::NoJob => {
                ui.weak("No job open");
                return action;
            }
            ViewState::Failed(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e.clone());
                return action;
            }
            ViewState::Ready(l) => l.clone(),
        };
        self.legend_ui(ui, &loaded);
        for n in &self.notes {
            ui.weak(n);
        }
        self.canvas_ui(ui, &loaded);
        action
    }

    fn legend_ui(&mut self, ui: &mut Ui, l: &Loaded) {
        ui.horizontal_wrapped(|ui| {
            if l.segments == 0 {
                ui.weak("No toolpath");
                return;
            }
            ui.label(format!("{} segments", l.segments));
            for t in l.totals.iter().filter(|t| t.segments > 0) {
                let [r, g, b, _] = buffers::class_color(t.class).map(|x| (x * 255.0) as u8);
                let mut shown = !self.is_hidden(t.class);
                let text =
                    egui::RichText::new(format!("{} ({})", class_label(t.class), t.segments))
                        .color(egui::Color32::from_rgb(r, g, b));
                if ui
                    .checkbox(&mut shown, text)
                    .on_hover_text(format!("{:.1} mm", t.length))
                    .changed()
                {
                    self.set_hidden(t.class, !shown);
                }
            }
        });
    }

    fn canvas_ui(&mut self, ui: &mut Ui, l: &Loaded) {
        if !self.gpu {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The 3D view needs the GPU renderer",
            );
        }
        let size = ui.available_size().max(egui::vec2(32.0, 32.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let aspect = f64::from(rect.width() / rect.height().max(1.0));
        if aspect.is_finite() && aspect > 0.0 {
            self.aspect = aspect;
        }
        self.handle_input(ui, &response, rect);
        if !self.gpu {
            self.paint_marker(ui, rect);
            return;
        }
        #[cfg(feature = "wgpu")]
        {
            let (_, _, d) = self.camera.basis();
            let uniforms = gpu::Uniforms {
                view_proj: self.camera.view_proj(self.aspect, l.buffers.origin),
                eye: d.map(|x| x as f32),
                palette: buffers::palette(),
                part_color: buffers::PART_COLOR,
                background: buffers::BACKGROUND,
                visible: self.visible_mask(),
                show_mesh: self.show_part,
                lod: l.buffers.pick_lod(
                    2.0 * self.camera.half_height
                        / f64::from(rect.height() * ui.ctx().pixels_per_point()).max(1.0),
                ),
            };
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                gpu::ViewCallback {
                    generation: l.generation,
                    buffers: Arc::clone(&l.buffers),
                    uniforms,
                    size: [rect.width(), rect.height()],
                    status: Arc::clone(&self.status),
                    playback: self.playback_frame(),
                },
            ));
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
        // Over the scene, so after its paint callback.
        self.paint_marker(ui, rect);
        #[cfg(not(feature = "wgpu"))]
        let _ = l;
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

    fn handle_input(&mut self, ui: &Ui, response: &egui::Response, rect: egui::Rect) {
        let d = response.drag_delta();
        let (dx, dy) = (f64::from(d.x), f64::from(d.y));
        let shift = ui.input(|i| i.modifiers.shift);
        if response.dragged_by(egui::PointerButton::Primary) && !shift {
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod playback_tests;
