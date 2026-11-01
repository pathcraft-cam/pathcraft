//! The editors (architecture §9.1): operations (facing, profile, pocket, drill, dropcutter,
//! waterline, zlevel), setup, part and tool library. Each is a [`Form`] over a value of the open
//! job; applying it sends one command (`op.update`, `op.add` or `job.edit`), so each apply is one
//! undo step, and the engine validates the whole job before it accepts anything.

use crate::Shell;
use crate::form::Field;
use crate::form::Form;
use crate::form::Kind;
use crate::form::Variant;
use crate::form::json_patch;
use crate::form::merge_diff;
use crate::icons::Icon;
use crate::messages::Scope;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::Selection;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The operation kind: the tag of `kind`.
pub(crate) fn op_kind(op: &Value) -> String {
    op["kind"]
        .as_object()
        .and_then(|m| m.keys().next().cloned())
        .or_else(|| op["kind"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The slope limit of a raster or waterline (D53): the range of the part's slope it finishes.
fn slope_field(kind_ptr: &str) -> Field {
    Field::new(
        "Slope limit",
        &format!("{kind_ptr}/slope"),
        Kind::Group {
            optional: true,
            fields: vec![
                Field::num("Least slope (deg)", "/min_deg"),
                Field::num("Greatest slope (deg)", "/max_deg"),
            ],
        },
    )
}

/// The body a new operation of `kind` starts from: the format's defaults where a field shows
/// them (a switch shows false where its value is absent).
pub(crate) fn new_kind(kind: &str) -> Value {
    match kind {
        "waterline" => json!({ "flat_levels": true }),
        _ => json!({}),
    }
}

/// The icon of an operation kind.
pub(crate) fn kind_icon(kind: &str) -> Icon {
    match kind {
        "facing" => Icon::Facing,
        "profile" => Icon::Profile,
        "pocket" => Icon::Pocket,
        "drill" => Icon::Drill,
        _ => Icon::Operation,
    }
}

/// The title of an operation kind's own group of fields: `pocket` gives "Pocket".
pub(crate) fn kind_title(kind: &str) -> String {
    let mut c = kind.chars();
    match c.next() {
        _ if kind == "dropcutter" => "Raster finishing".to_owned(),
        _ if kind == "zlevel" => "Z-level roughing".to_owned(),
        Some(first) => first
            .to_uppercase()
            .chain(c)
            .collect::<String>()
            .replace('_', " "),
        None => "Operation".to_owned(),
    }
}

/// The fields of an operation of `kind` in titled groups (operation, geometry, the kind's own
/// fields, feeds, heights, linking); `tools` and `parts` are the job's ids.
pub(crate) fn op_fields(kind: &str, tools: &[String], parts: &[String]) -> Vec<Field> {
    let mut part_options = vec![String::new()];
    part_options.extend(parts.iter().cloned());
    let head = vec![
        Field::section(
            "Operation",
            vec![
                Field::new("Operation name", "/name", Kind::Text { required: false }),
                Field::new("Enabled", "/enabled", Kind::Bool),
                Field::new("Tool", "/tool", Kind::Choice(tools.to_vec())),
            ],
        ),
        Field::section(
            "Geometry selection",
            vec![
                Field::new(
                    "Geometry part",
                    "/geometry/part",
                    Kind::Choice(part_options),
                ),
                Field::new(
                    "Selection",
                    "/geometry/select",
                    Kind::Variant {
                        optional: false,
                        variants: vec![
                            Variant::unit("all"),
                            Variant::with("curves", vec![Field::new("Curves", "", Kind::IntList)]),
                            Variant::with(
                                "regions",
                                vec![Field::new("Regions", "", Kind::IntList)],
                            ),
                        ],
                    },
                ),
            ],
        ),
    ];
    // The kind's own fields.
    let mut f = Vec::new();
    let k = format!("/kind/{kind}");
    let dir = || {
        Field::choice_or_default(
            "Direction",
            &format!("{k}/direction"),
            &["climb", "conventional"],
        )
    };
    match kind {
        "facing" => f.extend([
            Field::num("Stepover (fraction of diameter)", &format!("{k}/stepover")),
            Field::choice_or_default("Pattern", &format!("{k}/pattern"), &["zigzag", "one_way"]),
            Field::num("Pass angle (deg)", &format!("{k}/angle")),
            Field::num("Overrun (mm)", &format!("{k}/overrun")),
        ]),
        "profile" => f.extend([
            Field::choice_or_default("Side", &format!("{k}/side"), &["outside", "inside", "on"]),
            dir(),
            Field::new(
                "Tabs",
                &format!("{k}/tabs"),
                Kind::Group {
                    optional: true,
                    fields: vec![
                        Field::new("Tabs per curve", "/count", Kind::Int { required: true }),
                        Field::req("Tab width (mm)", "/width"),
                        Field::req("Tab height (mm)", "/height"),
                    ],
                },
            ),
        ]),
        "pocket" => f.extend([
            Field::num("Stepover (fraction of diameter)", &format!("{k}/stepover")),
            Field::choice_or_default("Pattern", &format!("{k}/pattern"), &["offset", "zigzag"]),
            Field::num("Pattern angle (deg)", &format!("{k}/angle")),
            dir(),
        ]),
        "drill" => f.extend([
            Field::new(
                "Cycle",
                &format!("{k}/cycle"),
                Kind::Variant {
                    optional: false,
                    variants: vec![
                        Variant::unit("simple"),
                        Variant::with("dwell", vec![Field::req("Dwell (s)", "/seconds")]),
                        Variant::with("peck", vec![Field::req("Peck depth (mm)", "/depth")]),
                    ],
                },
            ),
            Field::new(
                "Hole diameters (mm)",
                &format!("{k}/diameters"),
                Kind::Nums {
                    n: 2,
                    required: false,
                },
            ),
            Field::num("R plane above top (mm)", &format!("{k}/clearance")),
        ]),
        // The 3D operations (M3.10). A raster's stepover is in mm, the clearing operations'
        // a fraction of the diameter (architecture §3).
        "dropcutter" => f.extend([
            Field::req("Stepover (mm)", &format!("{k}/stepover")),
            Field::choice_or_default("Pattern", &format!("{k}/pattern"), &["zigzag", "one_way"]),
            Field::num("Pass angle (deg)", &format!("{k}/angle")),
            slope_field(&k),
        ]),
        "waterline" => f.extend([
            dir(),
            Field::new("Flat-area levels", &format!("{k}/flat_levels"), Kind::Bool),
            slope_field(&k),
        ]),
        "zlevel" => f.extend([
            Field::num("Stepover (fraction of diameter)", &format!("{k}/stepover")),
            Field::choice_or_default("Pattern", &format!("{k}/pattern"), &["offset", "zigzag"]),
            Field::num("Pattern angle (deg)", &format!("{k}/angle")),
            dir(),
        ]),
        _ => {}
    }
    let lead = |label: &str, ptr: &str| {
        Field::new(
            label,
            ptr,
            Kind::Variant {
                optional: true,
                variants: vec![
                    Variant::with(
                        "arc",
                        vec![Field::req(&format!("{label} radius (mm)"), "/r")],
                    ),
                    Variant::with(
                        "line",
                        vec![Field::req(&format!("{label} length (mm)"), "/length")],
                    ),
                ],
            },
        )
    };
    let mut out = head;
    if !f.is_empty() {
        out.push(Field::section(&kind_title(kind), f));
    }
    out.push(Field::section(
        "Feeds and speeds",
        vec![
            Field::req("Spindle (rpm)", "/feeds/rpm"),
            Field::req("Cut feed (mm/min)", "/feeds/cut"),
            Field::req("Plunge feed (mm/min)", "/feeds/plunge"),
            Field::num("Ramp feed (mm/min)", "/feeds/ramp"),
            Field::num("Lead feed (mm/min)", "/feeds/lead"),
        ],
    ));
    out.push(Field::section(
        "Heights",
        vec![
            Field::num("Top (mm)", "/heights/top"),
            Field::num("Bottom (mm)", "/heights/bottom"),
            Field::num("Step down (mm)", "/heights/step_down"),
            Field::num("Allowance XY (mm)", "/heights/allowance_xy"),
            Field::num("Allowance Z (mm)", "/heights/allowance_z"),
        ],
    ));
    let linking = vec![
        Field::new(
            "Entry",
            "/linking/entry",
            Kind::Variant {
                optional: false,
                variants: vec![
                    Variant::unit("plunge"),
                    Variant::with("ramp", vec![Field::req("Ramp angle (deg)", "/angle")]),
                    Variant::with(
                        "helix",
                        vec![
                            Field::req("Helix radius (mm)", "/r"),
                            Field::req("Helix angle (deg)", "/angle"),
                        ],
                    ),
                ],
            },
        ),
        lead("Lead-in", "/linking/lead_in"),
        lead("Lead-out", "/linking/lead_out"),
        Field::choice_or_default(
            "Retract",
            "/linking/retract",
            &["full", "minimum", "keep_down"],
        ),
    ];
    out.push(Field::section("Entry and linking", linking));
    out
}

/// The fields of a setup in titled groups (general, stock and material, coordinates, safe
/// heights, verification); `with_id` for a new one.
pub(crate) fn setup_fields(parts: &[String], with_id: bool) -> Vec<Field> {
    let mut f = Vec::new();
    if with_id {
        f.push(Field::new("Setup id", "/id", Kind::Text { required: true }));
    }
    let point = |label: &str, ptr: &str| {
        Field::new(
            label,
            ptr,
            Kind::Nums {
                n: 3,
                required: true,
            },
        )
    };
    f.push(Field::new(
        "Setup name",
        "/name",
        Kind::Text { required: false },
    ));
    let [
        workholding,
        stock,
        material,
        register,
        origin,
        clearance,
        verify,
    ] = [
        Field::new(
            "Workholding",
            "/workholding",
            Kind::Variant {
                optional: false,
                variants: vec![
                    Variant::unit("table"),
                    Variant::with(
                        "rotary",
                        vec![Field::new(
                            "Rotary joint",
                            "/joint",
                            Kind::Text { required: true },
                        )],
                    ),
                ],
            },
        ),
        Field::new(
            "Stock",
            "/stock/shape",
            Kind::Variant {
                optional: false,
                variants: vec![
                    Variant::with(
                        "box",
                        vec![
                            point("Stock min (mm)", "/min"),
                            point("Stock max (mm)", "/max"),
                        ],
                    ),
                    Variant::with(
                        "from_part",
                        vec![
                            Field::new("Stock part", "/part", Kind::Choice(parts.to_vec())),
                            Field::req("Stock offset (mm)", "/offset"),
                        ],
                    ),
                    Variant::with(
                        "cylinder",
                        vec![
                            point("Cylinder axis", "/axis"),
                            point("Cylinder centre (mm)", "/center"),
                            Field::req("Cylinder radius (mm)", "/radius"),
                            Field::req("Cylinder length (mm)", "/length"),
                        ],
                    ),
                ],
            },
        ),
        Field::new(
            "Material",
            "/stock/material",
            Kind::Variant {
                optional: false,
                variants: vec![
                    Variant::unit("aluminium"),
                    Variant::with(
                        "plastic",
                        vec![Field::new(
                            "Plastic kind",
                            "/kind",
                            Kind::Text { required: true },
                        )],
                    ),
                    Variant::with(
                        "wood",
                        vec![Field::new(
                            "Wood kind",
                            "/kind",
                            Kind::Text { required: true },
                        )],
                    ),
                    Variant::unit("pcb"),
                    Variant::with(
                        "other",
                        vec![Field::new(
                            "Material name",
                            "",
                            Kind::Text { required: true },
                        )],
                    ),
                ],
            },
        ),
        Field::choice(
            "WCS register",
            "/wcs/register",
            &["G54", "G55", "G56", "G57", "G58", "G59"],
        ),
        Field::new(
            "Coordinate origin",
            "/wcs/origin",
            Kind::Variant {
                optional: false,
                variants: vec![
                    Variant::with(
                        "stock_corner",
                        vec![
                            Field::choice("Corner X", "/x", &["min", "max"]),
                            Field::choice("Corner Y", "/y", &["min", "max"]),
                            Field::choice("Corner Z", "/z", &["top", "bottom"]),
                        ],
                    ),
                    Variant::unit("stock_top_center"),
                    Variant::with(
                        "part_point",
                        vec![
                            Field::new("Origin part", "/part", Kind::Choice(parts.to_vec())),
                            point("Point on the part (mm)", "/point"),
                        ],
                    ),
                    Variant::with("explicit", vec![point("Origin (mm)", "")]),
                ],
            },
        ),
        Field::new(
            "Clearance",
            "/clearance",
            Kind::Variant {
                optional: false,
                variants: vec![
                    Variant::with(
                        "plane",
                        vec![
                            Field::num("Clearance Z (mm)", "/clearance_z"),
                            Field::num("Safe Z (mm)", "/safe_z"),
                        ],
                    ),
                    Variant::with(
                        "cylinder",
                        vec![
                            Field::req("Clearance radius (mm)", "/clearance_r"),
                            Field::req("Safe radius (mm)", "/safe_r"),
                        ],
                    ),
                ],
            },
        ),
        Field::new(
            "Verify against part",
            "/verify_part",
            Kind::Choice({
                let mut o = vec![String::new()];
                o.extend(parts.iter().cloned());
                o
            }),
        ),
    ];
    f.push(workholding);
    vec![
        Field::section("General", f),
        Field::section("Stock and material", vec![stock, material]),
        Field::section("Coordinates", vec![register, origin]),
        Field::section("Safe heights", vec![clearance]),
        Field::section("Verification", vec![verify]),
    ]
}

pub(crate) fn part_fields() -> Vec<Field> {
    vec![
        Field::section(
            "Units",
            vec![Field::choice_or_default(
                "Units in file",
                "/units_in_file",
                &["mm", "inch"],
            )],
        ),
        Field::section(
            "Placement",
            vec![
                Field::new("Transform", "/transform", Kind::Rows { rows: 3, cols: 4 }).hint(
                    "Rows of a 3 × 4 matrix: rotation, scale and mirror; the last column moves \
                     (mm)",
                ),
            ],
        ),
    ]
}

/// The fields of a tool in titled groups (identification, cutter shape, lengths, cutting).
pub(crate) fn tool_fields() -> Vec<Field> {
    let identity = vec![
        Field::new("Tool id", "/id", Kind::Text { required: true }),
        Field::new(
            "Tool number (T)",
            "/tool/number",
            Kind::Int { required: true },
        ),
        Field::new("Tool name", "/tool/name", Kind::Text { required: true }),
    ];
    let cutter = vec![
        Field::new(
            "Cutter",
            "/tool/cutter",
            Kind::Tagged {
                tag: "kind".to_owned(),
                // The diameter is one field of every kind (a pointer, not a label, keys it), so
                // it stays when the user picks another kind.
                variants: vec![
                    Variant::with("flat", vec![Field::req("Cutter diameter (mm)", "/d")]),
                    Variant::with("ball", vec![Field::req("Cutter diameter (mm)", "/d")]),
                    Variant::with(
                        "bull",
                        vec![
                            Field::req("Cutter diameter (mm)", "/d"),
                            Field::req("Corner radius (mm)", "/r"),
                        ],
                    ),
                ],
            },
        ),
        Field::num("Measured diameter (mm)", "/tool/measured_d"),
    ];
    let lengths = vec![
        Field::req("Flute length (mm)", "/tool/flute_length"),
        Field::req("Shank diameter (mm)", "/tool/shank_d"),
        Field::req("Stickout (mm)", "/tool/stickout"),
        Field::req("Gauge length (mm)", "/tool/gauge_length"),
    ];
    let cutting = vec![
        Field::new("Flutes", "/tool/flutes", Kind::Int { required: true }),
        Field::new("Centre cutting", "/tool/center_cutting", Kind::Bool),
        Field::num("Max ramp angle (deg)", "/tool/max_ramp_angle"),
    ];
    vec![
        Field::section("Identification", identity),
        Field::section("Cutter shape", cutter),
        Field::section("Lengths", lengths),
        Field::section("Cutting", cutting),
    ]
}

impl Shell {
    /// Draws form `key` over `source`, reloading it when the source changed (an undo, another
    /// command), and an apply button. Returns the edited value when the user applied it and
    /// every field read as its type; otherwise the problems are shown beside the fields.
    pub(crate) fn form_ui(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
        apply: &str,
    ) -> Option<Value> {
        self.form_ui_with(ui, key, source, fields, apply, None).0
    }

    /// [`Shell::form_ui`] with a cancel button beside the apply button; the second value says
    /// whether it was clicked.
    pub(crate) fn form_ui_with(
        &mut self,
        ui: &mut Ui,
        key: &str,
        source: &Value,
        fields: &[Field],
        apply: &str,
        cancel: Option<&str>,
    ) -> (Option<Value>, bool) {
        let form = self
            .ws
            .forms
            .entry(key.to_owned())
            .or_insert_with(|| Form::load(fields, source));
        if form.source != *source {
            *form = Form::load(fields, source);
        }
        // Click-to-locate from the Messages tab: the field this editor focuses and marks.
        if let Some(f) = self.ws.focus.take_if(|f| f.editor == key) {
            form.locate(&f.pointer, &f.note);
        }
        form.ui(ui, key, fields);
        ui.add_space(theme::space::XS);
        let (applied, cancelled) = ui
            .horizontal(|ui| {
                let a = ui.add(ActionButton::new(apply).icon(Icon::Verified).primary());
                let c = cancel.is_some_and(|c| theme::button(ui, c).clicked());
                (a.clicked(), c)
            })
            .inner;
        ui.add_space(theme::space::M);
        if cancelled {
            return (None, true);
        }
        if !applied {
            return (None, false);
        }
        self.msgs.begin(Scope::Edit(key.to_owned()));
        let built = form.build(fields);
        if built.is_none() {
            for (field, problem) in form.problems.clone() {
                self.msgs.field(
                    key,
                    &field,
                    format!("{problem}; nothing was sent (see the marked field)"),
                );
            }
        }
        (built, false)
    }

    /// The inspector: the properties of the selection.
    pub(crate) fn inspector_ui(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Inspector");
        ui.add_space(theme::space::XS);
        egui::ScrollArea::vertical()
            .id_salt("inspector_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // The 3D view's picks (M2b.6) first, so Use picked contours sits above the
                // operation it applies to.
                self.picks_ui(ui);
                match self.ws.selection.clone() {
                    Selection::None => {
                        theme::label(ui, "Nothing selected");
                        theme::hint(
                            ui,
                            "Select an operation or a part in the left panel's Geometry & \
                             operations tab, or click a part, a contour or a toolpath segment \
                             in the 3D view, to see it here.",
                        );
                    }
                    Selection::Op(id) => self.op_editor(ui, &id),
                    Selection::NewOp(kind) => self.new_op_editor(ui, &kind),
                    Selection::Part(id) => self.part_editor(ui, &id),
                }
            });
    }

    fn op_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some((s, o)) = j.find_op(id) else { return };
        let Some(op) = j.ops(s).get(o).cloned() else {
            return;
        };
        let (tools, parts) = (j.ids("tools"), j.ids("parts"));
        let kind = op_kind(&op);
        selection_header(ui, kind_icon(&kind), &format!("Operation {id} · {kind}"));
        if let Some(st) = self.op_status(id) {
            let (icon, color) = crate::left_panel::status_look(&st);
            theme::icon_text(ui, icon, color, format!("Status: {}", st.label()));
        }
        theme::hint(
            ui,
            format!(
                "Tool axis: {}",
                serde_json::to_string(&op["tool_axis"]).unwrap_or_default()
            ),
        );
        ui.add_space(theme::space::XS);
        let fields = op_fields(&kind, &tools, &parts);
        let Some(new) = self.form_ui(ui, &format!("op:{id}"), &op, &fields, "Apply operation")
        else {
            return;
        };
        match merge_diff(&op, &new) {
            Some(changes) => {
                self.edit("op.update", json!({ "id": id, "changes": changes }));
            }
            None => self.nothing_changed(),
        }
    }

    /// A new operation: its form starts from the kind's defaults, the job's first tool and that
    /// tool's preset for the stock's material, if it has one; feeds are never made up.
    fn new_op_editor(&mut self, ui: &mut Ui, kind: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(s) = self.setup_index() else {
            ui.weak("Add a setup first");
            return;
        };
        let setup_id = self.setup.clone().unwrap_or_default();
        let (tools, parts) = (j.ids("tools"), j.ids("parts"));
        let tool = j.job["tools"].get(0);
        let material = &j
            .setups()
            .get(s)
            .map_or(Value::Null, |x| x["stock"]["material"].clone());
        let feeds = tool
            .and_then(|t| t["presets"].as_array())
            .and_then(|p| p.iter().find(|p| p["material"] == *material))
            .map_or(
                json!({}),
                |p| json!({ "rpm": p["rpm"], "cut": p["cut"], "plunge": p["plunge"] }),
            );
        let template = json!({
            "enabled": true,
            "tool": tool.map_or(Value::Null, |t| t["id"].clone()),
            "kind": { kind: new_kind(kind) },
            "feeds": feeds,
        });
        selection_header(
            ui,
            kind_icon(kind),
            &format!("New {kind} operation in setup {setup_id}"),
        );
        if tools.is_empty() {
            theme::status(
                ui,
                theme::Severity::Warning,
                "The job has no tools: add one in the tool library (Job tab)",
            );
        }
        ui.add_space(theme::space::XS);
        let mut fields = op_fields(kind, &tools, &parts);
        let id_field = Field::new("Operation id", "/id", Kind::Text { required: false });
        match fields.first_mut().map(|f| &mut f.kind) {
            Some(Kind::Section { fields: first, .. }) => first.insert(0, id_field),
            _ => fields.insert(0, id_field),
        }
        let (built, cancel) = self.form_ui_with(
            ui,
            "new-op",
            &template,
            &fields,
            "Add the operation",
            Some("Cancel new operation"),
        );
        if cancel {
            self.ws.selection = Selection::None;
            self.ws.forms.remove("new-op");
            return;
        }
        let Some(op) = built else { return };
        if let Some(v) = self.edit("op.add", json!({ "setup": setup_id, "op": op })) {
            self.ws.forms.remove("new-op");
            self.ws.selection = match v["value"]["op_id"].as_str() {
                Some(id) => Selection::Op(id.to_owned()),
                None => Selection::None,
            };
        }
    }

    fn part_editor(&mut self, ui: &mut Ui, id: &str) {
        let Some(j) = &self.ws.job else { return };
        let Some(i) = j.position("parts", id) else {
            return;
        };
        let part = j.job["parts"][i].clone();
        selection_header(ui, Icon::Part, &format!("Part {id}"));
        theme::hint(
            ui,
            format!(
                "{} · {}",
                part["source"]["format"].as_str().unwrap_or_default(),
                part["source"]["path"].as_str().unwrap_or_default()
            ),
        );
        ui.add_space(theme::space::XS);
        let built = self.form_ui(
            ui,
            &format!("part:{id}"),
            &part,
            &part_fields(),
            "Apply part",
        );
        if let Some(new) = built {
            self.patch(&format!("/parts/{i}"), &part, &new, &format!("part {id}"));
        }
        if ui
            .add(ActionButton::new("Remove part").icon(Icon::Remove))
            .clicked()
        {
            self.begin(Scope::Edit(format!("part:{id}")));
            self.edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "remove", "path": format!("/parts/{i}") }],
                    "summary": format!("remove part {id}"),
                }),
            );
        }
    }

    fn nothing_changed(&mut self) {
        self.msgs.push(
            Severity::Info,
            code::NOTHING_CHANGED,
            "Nothing changed; no command was sent",
            None,
            None,
        );
    }

    /// `job.edit` with the patch from `old` to `new` at `base`; nothing changed sends nothing.
    pub(crate) fn patch(&mut self, base: &str, old: &Value, new: &Value, summary: &str) {
        let ops = json_patch(base, old, new);
        if ops.is_empty() {
            self.nothing_changed();
            return;
        }
        self.edit("job.edit", json!({ "patch": ops, "summary": summary }));
    }

    /// The tool library window: the job's tools (architecture §3), edited with `job.edit`.
    pub(crate) fn tools_window(&mut self, ctx: &egui::Context) {
        if !self.ws.tools_open || self.ws.job.is_none() {
            return;
        }
        let mut open = true;
        // Over the 3D view, clear of the ribbon and the panels' editors.
        let at = ctx.content_rect().center() - egui::vec2(190.0, 220.0);
        egui::Window::new("Tool library")
            .open(&mut open)
            .default_pos(at.max(egui::pos2(0.0, 120.0)))
            .default_width(380.0)
            .vscroll(true)
            .show(ctx, |ui| self.tools_ui(ui));
        if !open {
            self.ws.tools_open = false;
        }
    }

    fn tools_ui(&mut self, ui: &mut Ui) {
        let Some(j) = &self.ws.job else { return };
        let tools = j.job["tools"].as_array().cloned().unwrap_or_default();
        theme::group_with(ui, Some(Icon::Tool), "Tools of the job", |ui| {
            if tools.is_empty() {
                theme::hint(ui, "No tools yet: fill in the new tool below and add it.");
            }
            for t in &tools {
                let id = t["id"].as_str().unwrap_or_default().to_owned();
                let text = format!(
                    "T{} {id} · {}",
                    crate::form::number_text(&t["tool"]["number"]),
                    t["tool"]["name"].as_str().unwrap_or_default()
                );
                if ui
                    .selectable_label(self.ws.tool_sel.as_deref() == Some(&id), text)
                    .clicked()
                {
                    self.ws.tool_sel = Some(id);
                }
            }
            if ui
                .add(ActionButton::new("New tool").icon(Icon::Add))
                .clicked()
            {
                self.ws.tool_sel = None;
                self.ws.forms.remove("new-tool");
            }
        });
        ui.add_space(theme::space::S);
        let fields = tool_fields();
        match self.ws.tool_sel.clone() {
            Some(id) => {
                let Some(i) = tools.iter().position(|t| t["id"] == id) else {
                    return;
                };
                let old = tools.get(i).cloned().unwrap_or_default();
                selection_header(ui, Icon::Tool, &format!("Tool {id}"));
                if let Some(new) =
                    self.form_ui(ui, &format!("tool:{id}"), &old, &fields, "Apply tool")
                {
                    self.patch(&format!("/tools/{i}"), &old, &new, &format!("tool {id}"));
                    if let Some(new_id) = new["id"].as_str()
                        && self
                            .ws
                            .job
                            .as_ref()
                            .is_some_and(|j| j.position("tools", new_id).is_some())
                    {
                        self.ws.tool_sel = Some(new_id.to_owned());
                    }
                }
                if ui
                    .add(ActionButton::new("Remove tool").icon(Icon::Remove))
                    .clicked()
                {
                    self.begin(Scope::Edit(format!("tool:{id}")));
                    self.edit(
                        "job.edit",
                        json!({
                            "patch": [{ "op": "remove", "path": format!("/tools/{i}") }],
                            "summary": format!("remove tool {id}"),
                        }),
                    );
                }
            }
            None => {
                // A new tool, a flat end mill until the user picks another cutter kind; every
                // dimension must be typed in, and it is not taken for centre cutting until the
                // user says so (a plunge needs a centre-cutting tool).
                let number = tools
                    .iter()
                    .filter_map(|t| t["tool"]["number"].as_u64())
                    .max()
                    .map_or(1, |n| n.saturating_add(1));
                let template = json!({
                    "tool": {
                        "number": number,
                        "cutter": { "kind": "flat" },
                        "center_cutting": false,
                    }
                });
                selection_header(ui, Icon::Tool, "New tool");
                if let Some(tool) = self.form_ui(ui, "new-tool", &template, &fields, "Add the tool")
                {
                    let id = tool["id"].as_str().unwrap_or_default().to_owned();
                    if self
                        .edit(
                            "job.edit",
                            json!({
                                "patch": [{ "op": "add", "path": "/tools/-", "value": tool }],
                                "summary": format!("add tool {id}"),
                            }),
                        )
                        .is_some()
                    {
                        self.ws.forms.remove("new-tool");
                        self.ws.tool_sel = Some(id);
                    }
                }
            }
        }
    }
}

/// The title above an editor: what is selected, with its icon.
fn selection_header(ui: &mut Ui, icon: Icon, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::S;
        theme::icon(
            ui,
            icon,
            theme::size::ICON + 4.0,
            theme::color::ACCENT_STROKE,
        );
        theme::title(ui, text);
    });
}
