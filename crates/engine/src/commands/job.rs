//! `job.validate`.

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Example;
use crate::Expect;
use crate::Output;
use crate::code;
use crate::load::JobSource;
use crate::load::load_job;
use pathcraft_job::MachineSel;
use schemars::JsonSchema;
use serde::Serialize;

pub struct Validate;

#[derive(Debug, Serialize, JsonSchema)]
pub struct JobSummary {
    /// The machine id.
    pub machine: String,
    pub tools: usize,
    pub parts: usize,
    pub setups: usize,
    pub operations: usize,
}

impl Command for Validate {
    const ID: &'static str = "job.validate";
    type Params = JobSource;
    type Output = JobSummary;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Check a job file against pathcraft.job/1 and report every problem with its location.".into(),
            body: "Call it after writing or changing a job and before `job.run`: it is fast and \
                   reads no part files. Give `path`, `session: true` (the job open in the \
                   session, with its unsaved edits) or an inline `job`. Returns the job's \
                   machine id and how many tools, parts, setups and operations it has.\n\n\
                   Errors: `invalid_job` with `diagnostics` listing every problem with a JSON \
                   pointer into the job (or line and column for syntax errors): fix each one and \
                   validate again. Multi-axis values this build cannot machine report \
                   `unsupported_axis_mode`. A setup's `nesting` is checked for its parameters \
                   and each instance's id, part and placement; whether an instance lies on the \
                   stock needs the part's file, so `job.run` checks that. `invalid_params` \
                   without exactly one of `path`, \
                   `session: true` and `job`; `io` when the file cannot be read (missing, or \
                   outside the MCP server's workspace roots)."
                .into(),
            read_only: true,
            examples: vec![
                Example { before: vec![], title: "A valid facing job".into(), params: serde_json::json!({ "job": example_job() }), expect: Expect::Ok(None) },
                Example { before: vec![],
                    title: "An indexed tool axis is not machinable in v1".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["setups"][0]["operations"][0]["tool_axis"] = serde_json::json!({ "indexed": { "joints": { "A": 90 } } });
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![],
                    title: "Adaptive clearing of a drawing, 3 mm deep at a 90° engagement target".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] =
                            serde_json::json!({ "adaptive": { "target_engagement_deg": 90, "stepover": 0.2 } });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "bottom": -3 });
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "Adaptive clearing enters with its own plunges: a helix entry is refused".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] = serde_json::json!({ "adaptive": {} });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "bottom": -3 });
                        v["setups"][0]["operations"][0]["linking"] =
                            serde_json::json!({ "entry": { "helix": { "r": 2, "angle": 3 } } });
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![],
                    title: "Engraving a drawing's curves 0.3 mm deep; the 6 mm end mill's line is 6 mm wide".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] = serde_json::json!({ "engrave": {} });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "bottom": -0.3 });
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "A 2 mm chamfer around a drawing's regions with a 90° chamfer mill, the tip 0.5 mm below the bevel".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["tools"][0]["tool"]["cutter"] =
                            serde_json::json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 });
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] =
                            serde_json::json!({ "chamfer": { "width": 2, "tip_offset": 0.5 } });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({});
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "An engraving runs on its curves: an allowance is refused".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] = serde_json::json!({ "engrave": {} });
                        v["setups"][0]["operations"][0]["heights"] =
                            serde_json::json!({ "bottom": -0.3, "allowance_xy": 0.1 });
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![],
                    title: "Laser work on a router with a laser module: a drawing's curves burnt at 60 % power and its regions filled at 35 %, at the focus height on the stock top".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["machine"] = serde_json::json!({ "inline": laser_machine() });
                        v["lasers"] = serde_json::json!([{ "id": "diode",
                            "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }]);
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"] = serde_json::json!([
                            { "id": "lines", "tool": "diode", "kind": { "laser_line": { "power": 0.6 } },
                              "feeds": { "rpm": 0, "cut": 1500, "plunge": 300 } },
                            { "id": "fill", "tool": "diode", "kind": { "laser_fill": { "power": 0.35, "angle": 45 } },
                              "feeds": { "rpm": 0, "cut": 2500, "plunge": 300 } }
                        ]);
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "A laser operation on a machine without a laser is refused at its tool".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["lasers"] = serde_json::json!([{ "id": "diode",
                            "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }]);
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0] = serde_json::json!({ "id": "lines", "tool": "diode",
                            "kind": { "laser_line": { "power": 0.6, "passes": 3, "focus_step": 0.5 } },
                            "feeds": { "rpm": 0, "cut": 1500, "plunge": 300 } });
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![],
                    title: "A chamfer cuts with a chamfer mill or a V-bit: a flat end mill is refused at the operation's tool".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] =
                            serde_json::json!({ "chamfer": { "width": 2 } });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({});
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![],
                    title: "An M6 × 1 thread milled in a drawing's 5 mm holes with a single-form thread mill, down to 10 mm deep".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["tools"][0] = thread_tool_example();
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["tool"] = serde_json::json!("thread-m6");
                        v["setups"][0]["operations"][0]["kind"] =
                            serde_json::json!({ "thread": { "major_d": 6, "pitch": 1, "passes": 2 } });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "bottom": -10 });
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "A thread is cut with a thread mill: a flat end mill is refused at the operation's tool".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0] = serde_json::json!({ "id": "plate",
                            "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" } });
                        v["setups"][0]["operations"][0]["kind"] =
                            serde_json::json!({ "thread": { "major_d": 6, "pitch": 1 } });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "bottom": -10 });
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![],
                    title: "Z-level roughing of a 3D part with adaptive passes on every level".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["setups"][0]["operations"][0]["kind"] =
                            serde_json::json!({ "zlevel": { "adaptive": { "target_engagement_deg": 90 } } });
                        v["setups"][0]["operations"][0]["heights"] = serde_json::json!({ "step_down": 2 });
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "Two instances of the part on the stock, the second a quarter turn on".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["setups"][0]["nesting"] = serde_json::json!({ "gap": 2, "instances": [
                            { "id": "block-1", "part": "block" },
                            { "id": "block-2", "part": "block",
                              "placement": { "offset": [80, 10, 0], "rotation_deg": 90 } }
                        ] });
                    }) }),
                    expect: Expect::Ok(None),
                },
                Example { before: vec![],
                    title: "An instance turned by an angle its part does not allow".into(),
                    params: serde_json::json!({ "job": example_job_with(|v| {
                        v["parts"][0]["nest_rotations"] = serde_json::json!([0, 180]);
                        v["setups"][0]["nesting"] = serde_json::json!({ "instances": [
                            { "id": "block-1", "part": "block", "placement": { "rotation_deg": 90 } }
                        ] });
                    }) }),
                    expect: Expect::Error(code::INVALID_JOB.into()),
                },
                Example { before: vec![], title: "Neither path nor job".into(), params: serde_json::json!({}), expect: Expect::Error(code::INVALID_PARAMS.into()) },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: JobSource) -> Result<Output<JobSummary>, CommandError> {
        let loaded = load_job(ctx, &p)?;
        let j = &loaded.job;
        let machine = match &j.machine {
            MachineSel::Ref { id } => id.clone(),
            MachineSel::Inline(m) => m.id.clone(),
        };
        Ok(Output {
            value: JobSummary {
                machine,
                tools: j.tools.len(),
                parts: j.parts.len(),
                setups: j.setups.len(),
                operations: j.setups.iter().map(|s| s.operations.len()).sum(),
            },
            // A switched-off operation whose faces count in another file (D171).
            diagnostics: crate::faces::stale_warnings(&loaded),
        })
    }
}

/// The example job of the docs: a 100 x 60 x 21 mm block faced 1 mm down with a 6 mm end mill.
/// The library's GRBL router with a laser module, for the laser examples.
fn laser_machine() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../machines/generic-grbl-dc-laser-400x400.json"
    ))
    .unwrap_or(serde_json::Value::Null)
}

pub fn example_job() -> serde_json::Value {
    example_job_with(|_| {})
}

pub fn example_job_with(edit: impl Fn(&mut serde_json::Value)) -> serde_json::Value {
    let mut v = serde_json::json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": { "path": "part.stl", "sha256": "0".repeat(64), "format": "stl" }
        }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op-1", "tool": "flat6", "kind": { "facing": {} },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
            }]
        }]
    });
    edit(&mut v);
    v
}

/// A single-form thread mill for M6 × 1 (crest Ø 3.2, a flat of P/8, neck Ø 2 × 12) as a job's
/// tool entry, ramping at up to 20°: the helix's lead angle on its circle (radius 1.4) is
/// 6.5°. A larger tooth on a smaller circle cuts further past its section on the flanks (the
/// lead angle, oracle.md §2c): Ø 4.8 on a circle of 0.6 mm is a 0.027 mm gouge.
pub fn thread_tool_example() -> serde_json::Value {
    serde_json::json!({
        "id": "thread-m6",
        "tool": {
            "number": 2, "name": "M6 x 1 thread mill",
            "cutter": {
                "kind": "thread_mill", "d": 3.2, "form_angle": 60, "crest_flat": 0.125,
                "teeth": 1, "neck_d": 2, "neck_len": 12
            },
            "flute_length": 2, "shank_d": 6, "stickout": 25, "gauge_length": 65,
            "flutes": 3, "center_cutting": false, "max_ramp_angle": 20
        }
    })
}
