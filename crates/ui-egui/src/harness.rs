//! The headless test harness (feature `harness`): the shell inside `egui_kittest`, with no
//! window, no display and no GPU, so UI tests run in CI on every platform.
//!
//! Tests find widgets by their accessibility label (`get_by_label`, from
//! [`egui_kittest::kittest::Queryable`]), click them and run frames. Text is laid out with egui's
//! bundled fonts; labels, layout and state are all there. Screenshot tests need a renderer
//! (egui_kittest's `wgpu` feature) and are not part of this harness.

pub use egui_kittest;
pub use egui_kittest::Harness;
pub use egui_kittest::kittest::NodeT;
pub use egui_kittest::kittest::Queryable;

use crate::Dispatch;
use crate::Shell;
use pathcraft_engine::CommandError;
use pathcraft_engine::Ctx;
use pathcraft_engine::Host;
use pathcraft_engine::Registry;
use serde_json::Value;
use std::collections::BTreeMap;

/// The machine files of the repository's library.
pub const LIBRARY: [&str; 2] = [
    include_str!("../../../machines/generic-grbl-300x300.json"),
    include_str!("../../../machines/generic-linuxcnc-400x300.json"),
];

/// The window size the harness lays the shell out in, in points.
pub const SIZE: [f32; 2] = [1280.0, 800.0];

/// Files in memory, for tests that must not touch the file system.
#[derive(Debug, Default, Clone)]
pub struct MemHost {
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Host for MemHost {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("{path}: no such file"))
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

/// The registry without a panic guard (tests only; the desktop app supplies its guarded one).
pub struct EngineDispatch {
    pub registry: Registry,
    pub ctx: Ctx,
}

impl EngineDispatch {
    /// Every registry command, files from `host`, an empty machine library.
    pub fn new(host: MemHost) -> Self {
        EngineDispatch {
            registry: Registry::new(),
            ctx: Ctx::new(Box::new(host), BTreeMap::new()),
        }
    }

    /// With the machine library of the repository's `machines/` (the generic GRBL and LinuxCNC
    /// machines), read at compile time.
    pub fn with_library(host: MemHost) -> Self {
        let mut machines = BTreeMap::new();
        for text in LIBRARY {
            if let Ok(m) = pathcraft_job::Machine::from_json(text) {
                machines.insert(m.id.clone(), m);
            }
        }
        EngineDispatch {
            registry: Registry::new(),
            ctx: Ctx::new(Box::new(host), machines),
        }
    }
}

impl Dispatch for EngineDispatch {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        self.registry.invoke(&mut self.ctx, id, params)
    }
}

/// The shell over `dispatch`, laid out at [`SIZE`] in the dark theme, after its first frames.
pub fn harness<'a>(shell: Shell) -> Harness<'a, Shell> {
    let mut h = Harness::builder()
        .with_size(SIZE)
        .with_theme(egui::Theme::Dark)
        .build_ui_state(|ui: &mut egui::Ui, shell: &mut Shell| shell.ui(ui), shell);
    crate::apply_style(&h.ctx);
    h.run();
    h
}

/// A shell over the bare registry with in-memory files.
pub fn shell() -> Shell {
    Shell::new(Box::new(EngineDispatch::new(MemHost::default())))
}

/// A shell over the bare registry with in-memory files and the repository's machine library.
pub fn shell_with(host: MemHost) -> Shell {
    Shell::new(Box::new(EngineDispatch::with_library(host)))
}

/// The shell with a control inbox (`crate::control`), laid out like [`harness`]; each frame
/// serves the inbox first, as the desktop app does.
pub fn controlled<'a>(c: crate::control::Controlled) -> Harness<'a, crate::control::Controlled> {
    let mut h = Harness::builder()
        .with_size(SIZE)
        .with_theme(egui::Theme::Dark)
        .build_ui_state(
            |ui: &mut egui::Ui, c: &mut crate::control::Controlled| c.ui(ui),
            c,
        );
    crate::apply_style(&h.ctx);
    h.step();
    h
}
