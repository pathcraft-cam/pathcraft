//! The field table of a machine definition (`pathcraft.machine/1`, M2n.1): a job's inline
//! machine in the Machine node's inspector and a library machine in the machine library's
//! window (`crate::machine_library`) are edited with the same fields.
//!
//! The table follows the machine it edits: one group of fields per axis the definition has,
//! each label starting with the axis's letter ("X travel from", "A pivot"), so no two fields
//! share a name however many axes there are. Which axes there are is not a field: the three
//! linear axes X, Y and Z are the format's rule, and a rotary axis is added or taken away by
//! the editor's buttons ([`with_rotary`], [`without_axis`]), which change the definition the
//! table is made for. Nothing here knows how many axes a machine has or which way one points
//! (AGENTS.md rule 7): a direction is a vector, a rotary axis has a pivot and a range, and the
//! kinematic chain is the two lists of the format.
//!
//! What a value means is the validator's to check (`Machine::validate`, through `job.validate`
//! for a job's machine and `machine.check` for the library's), as for every editor.

use crate::form::Absent;
use crate::form::Field;
use crate::form::Kind;
use crate::form::Variant;
use crate::labels;
use serde_json::Value;
use serde_json::json;

/// The letters a rotary axis can have (the format's rule).
pub(crate) const ROTARY_LETTERS: [&str; 3] = ["A", "B", "C"];

/// The work offsets a machine can state the origin of.
const REGISTERS: [&str; 6] = ["G54", "G55", "G56", "G57", "G58", "G59"];

fn point(label: &str, ptr: &str, required: bool) -> Field {
    Field::new(label, ptr, Kind::Nums { n: 3, required })
}

/// The fields of the axis at index `i` of the definition, called `name`, of `kind`.
fn axis_fields(i: usize, name: &str, kind: &str) -> Field {
    let at = |member: &str| format!("/axes/{i}/{member}");
    let rotary = kind == "rotary";
    let (length, speed, accel) = if rotary {
        ("deg", "deg/min", "deg/s²")
    } else {
        ("mm", "mm/min", "mm/s²")
    };
    let mut fields = Vec::new();
    if rotary {
        fields.push(
            Field::new(
                &format!("{name} turns without limit"),
                &at("range"),
                Kind::WordOr {
                    word: "continuous".to_owned(),
                    fields: vec![
                        Field::req(&format!("{name} range from ({length})"), "/min")
                            .hint("The lowest angle the axis reaches")
                            .tooltip(
                                "In degrees, below the highest. An index angle outside the \
                                 range is refused.",
                            ),
                        Field::req(&format!("{name} range to ({length})"), "/max")
                            .hint("The highest angle the axis reaches")
                            .tooltip("In degrees, above the lowest."),
                    ],
                },
            )
            .hint("On: the axis turns on and on; off: it has end stops")
            .tooltip(
                "A rotary axis that turns without limit can be wound to any angle; one with \
                 end stops has a lowest and a highest angle.",
            ),
        );
    } else {
        fields.push(
            Field::req(&format!("{name} travel from ({length})"), &at("min"))
                .hint("Where the axis's travel starts, in machine coordinates")
                .tooltip(
                    "The machine coordinate at the low end of the axis's travel, below the \
                     high end. Verification checks every move against the travel.",
                ),
        );
        fields.push(
            Field::req(&format!("{name} travel to ({length})"), &at("max"))
                .hint("Where the axis's travel ends, in machine coordinates")
                .tooltip(
                    "The machine coordinate at the high end of the axis's travel, above the \
                     low end. A Z axis that homes at the top often travels from a negative \
                     value to 0.",
                ),
        );
    }
    fields.push(
        Field::req(&format!("{name} highest feed ({speed})"), &at("max_feed"))
            .hint("The fastest the axis moves")
            .tooltip("Above 0, as the controller is set up. Rapids are estimated with it."),
    );
    fields.push(
        Field::req(&format!("{name} acceleration ({accel})"), &at("max_accel"))
            .hint("How fast the axis gains speed")
            .tooltip("Above 0, as the controller is set up. Cycle times are estimated with it."),
    );
    if rotary {
        fields.push(
            point(&format!("{name} pivot (mm)"), &at("pivot"), true)
                .hint("A point of the line the axis turns about, in machine coordinates")
                .tooltip(
                    "The axis turns about the line through this point along its direction. A \
                     setup held on the axis measures from it.",
                ),
        );
    }
    fields.push(
        point(&format!("{name} direction"), &at("dir"), true)
            .hint(if rotary {
                "The line it turns about, a vector of length 1 (no unit)"
            } else {
                "The way it moves the tool, a vector of length 1 (no unit)"
            })
            .tooltip(if rotary {
                "In machine coordinates; the axis turns about it by the right-hand rule. An \
                 axis that turns the part the usual way about X has the direction -1, 0, 0."
            } else {
                "In machine coordinates: the way a positive move of the axis takes the tool \
                 relative to the workpiece. X is 1, 0, 0 by convention."
            }),
    );
    if rotary {
        fields.push(
            Field::new(
                &format!("{name} unit can be taken off"),
                &at("removable"),
                Kind::Bool,
            )
            .omit_false()
            .hint("On: a setup says whether the rotary unit is on the table")
            .tooltip(
                "A rotary unit that is bolted on for some jobs only. Each setup then says \
                 whether it is mounted, and its body is a keep-out only while it is.",
            ),
        );
        fields.push(
            Field::new(
                &format!("{name} unit's body"),
                &at("body"),
                Kind::Variant {
                    absent: Absent::Omit,
                    variants: vec![Variant::with(
                        "box",
                        vec![
                            point(&format!("{name} body from (mm)"), "/min", true)
                                .hint("The body's low corner, in machine coordinates")
                                .tooltip("Below its high corner on every axis."),
                            point(&format!("{name} body to (mm)"), "/max", true)
                                .hint("The body's high corner, in machine coordinates")
                                .tooltip("Above its low corner on every axis."),
                        ],
                    )],
                },
            )
            .texts(vec![("box".to_owned(), "A box".to_owned())])
            .default_text("none")
            .hint("The unit's housing and tailstock, which the tool must keep out of")
            .tooltip(
                "A box in machine coordinates that does not turn with the part. Verification \
                 reports a tool or holder that enters it.",
            ),
        );
    }
    Field::section(&format!("Axis {name} ({kind})"), fields)
}

/// The field table for the machine definition `machine`, with `dialects` as the controller
/// dialects on offer (`machine.dialects`); a dialect the definition has and the build has not
/// stays unchosen, an error until one is chosen.
pub(crate) fn machine_fields(machine: &Value, dialects: &[String]) -> Vec<Field> {
    let mut fields = vec![
        Field::new("Machine id", "/id", Kind::Text { required: true })
            .hint("The name jobs know the machine by: my-router")
            .tooltip(
                "1 to 64 of A-Z a-z 0-9 - _ and the dot. A job names its machine by this id, \
                 and the machine's file in the machine library is named after it.",
            ),
        Field::new("Machine name", "/name", Kind::Text { required: false })
            .default_text("none")
            .hint("What the machine is, in a few words")
            .tooltip("Free text, shown beside the id where a machine is chosen."),
        Field::new("Machine notes", "/notes", Kind::Text { required: false })
            .omit_empty()
            .default_text("none")
            .hint("Anything worth knowing about it")
            .tooltip("Free text: how it was measured, how its controller is set up."),
    ];
    let dialects: Vec<&str> = dialects.iter().map(String::as_str).collect();
    fields.push(Field::section(
        "Controller",
        vec![
            Field::choice("Controller dialect", "/controller/dialect", &dialects)
                .hint("The controller that reads the program")
                .tooltip(
                    "The post writes the G-code in this dialect, and the verifier reads it \
                     back as this controller would. Never run a program written for another \
                     controller.",
                ),
            Field::num("Arc tolerance (mm)", "/controller/arc_tolerance_mm")
                .own_unit()
                .default_text("not stated")
                .hint("How closely the controller's line segments follow an arc")
                .tooltip(
                    "As the controller is set up (GRBL's $12, FluidNC's arc_tolerance_mm). A \
                     controller that cuts arcs as short lines needs it stated: the verifier \
                     blocks arcs on such a machine without it.",
                ),
        ],
    ));
    fields.push(Field::section(
        "Spindle",
        vec![
            Field::choice(
                "Spindle control",
                "/spindle/control",
                &["pwm", "on_off", "manual"],
            )
            .labels(&labels::SPINDLE_CONTROL)
            .hint("Whether the program sets the spindle's speed")
            .tooltip(
                "Speed set by the program: the S word sets it. Switched by the program: M3 \
                 and M5 switch it, and you set the dial to the speed the program's header \
                 names. By hand: you start it and set it.",
            ),
            Field::req("Lowest speed (rpm)", "/spindle/min_rpm")
                .hint("The slowest the spindle runs")
                .tooltip("0 or more, and not above the highest speed."),
            Field::req("Highest speed (rpm)", "/spindle/max_rpm")
                .hint("The fastest the spindle runs")
                .tooltip(
                    "Above 0 and not below the lowest speed. An operation's spindle speed \
                     outside the range is an error.",
                ),
            Field::new(
                "Spindle turns",
                "/spindle/directions",
                Kind::Strings {
                    options: vec!["cw".to_owned(), "ccw".to_owned()],
                },
            )
            .labels(&labels::SPINDLE_DIR)
            .hint("The ways the spindle can turn; at least one")
            .tooltip(
                "Clockwise seen from above (M3) is what right-hand cutters need. Tick \
                 counterclockwise (M4) only when the spindle can reverse.",
            ),
            Field::req("Spin-up time (s)", "/spindle/spinup_s")
                .hint("How long the spindle takes to reach its speed")
                .tooltip("0 or more. The program waits this long after starting the spindle."),
        ],
    ));
    fields.push(
        Field::new(
            "Laser",
            "/laser",
            Kind::Group {
                optional: true,
                fields: vec![
                    Field::new(
                        "Full-power S value",
                        "/s_full",
                        Kind::Num { required: true },
                    )
                    .hint("The S word that commands the laser's full power")
                    .tooltip(
                        "As the controller is set up (GRBL's $30). A power is written as \
                             that fraction of it.",
                    ),
                    Field::num("Lowest laser power (× full)", "/power_min")
                        .default_text("0")
                        .hint("The lowest power of a burning move, from 0 to 1")
                        .tooltip("A fraction of full power, not above the highest."),
                    Field::num("Highest laser power (× full)", "/power_max")
                        .default_text("1")
                        .hint("The highest power of a burning move, from 0 to 1")
                        .tooltip("A fraction of full power, not below the lowest."),
                ],
            },
        )
        .hint("On: the machine has a laser head on its controller")
        .tooltip(
            "A laser module the controller switches with the spindle's output. Laser \
             operations need it, and a dialect that writes laser programs.",
        ),
    );
    fields.push(Field::section(
        "Feed limits",
        vec![
            Field::req("Highest cut feed (mm/min)", "/feeds/max_cut")
                .hint("The fastest the machine cuts")
                .tooltip(
                    "Above 0. An operation's cut feed above it is limited, and the run says so.",
                ),
            Field::req("Highest plunge feed (mm/min)", "/feeds/max_plunge")
                .hint("The fastest the machine plunges along the tool")
                .tooltip("Above 0. An operation's plunge feed above it is limited."),
            Field::req("Rapid speed (mm/min)", "/feeds/rapid_estimate")
                .hint("How fast rapids go, for the cycle time only")
                .tooltip(
                    "Above 0. It only feeds the time estimate; the controller sets the rapids.",
                ),
        ],
    ));
    fields.push(Field::section(
        "Tool change",
        vec![
            Field::choice(
                "Tools are changed",
                "/tool_change/type",
                &["manual", "automatic"],
            )
            .labels(&labels::TOOL_CHANGE)
            .hint("Who changes the tool")
            .tooltip("By hand, or by a changer the controller runs."),
            Field::choice_or_default(
                "Tool change procedure",
                "/tool_change/procedure",
                &["split_files", "m6", "m6_then_probe", "pause_m0"],
            )
            .labels(&labels::TOOL_CHANGE_PROCEDURE)
            .default_text("One file per tool")
            .hint("What a program does where the tool changes")
            .tooltip(
                "One file per tool: each sets everything it needs; load the tool it names, \
                 set Z zero and run it. The others change the tool inside one program, where \
                 the dialect can.",
            ),
        ],
    ));
    // One group per axis of the definition, in its order.
    for (i, axis) in machine["axes"].as_array().into_iter().flatten().enumerate() {
        let name = axis["name"].as_str().unwrap_or_default();
        let kind = axis["kind"].as_str().unwrap_or_default();
        fields.push(axis_fields(i, name, kind));
    }
    let chain = |label: &str, ptr: &str, hint: &str| {
        Field::new(
            label,
            ptr,
            Kind::Strings {
                options: Vec::new(),
            },
        )
        .hint(hint)
        .tooltip(
            "The axes' letters, from the machine's base outwards, separated by commas. Every \
             axis is on one side; the linear axes are on the tool side by G-code convention.",
        )
    };
    fields.push(Field::section(
        "Kinematic chain",
        vec![
            chain(
                "Axes that move the part",
                "/kinematics/part_side",
                "The axes between the base and the part: a rotary table's",
            ),
            chain(
                "Axes that move the tool",
                "/kinematics/tool_side",
                "The axes between the base and the tool: X, Y, Z",
            ),
        ],
    ));
    fields.push(Field::advanced_for(
        "Advanced machine fields",
        REGISTERS
            .iter()
            .map(|r| {
                point(
                    &format!("{r} origin (mm)"),
                    &format!("/wcs_hint/{r}"),
                    false,
                )
                .default_text("unknown")
                .hint("Where this work offset's zero is, in machine coordinates")
                .tooltip(
                    "When known, verification checks the travel in machine coordinates; \
                     otherwise only that the program's span fits. A machine with a rotary \
                     axis needs it to place the axis.",
                )
            })
            .collect(),
    ));
    fields
}

/// The rotary letters `machine` has no axis of.
pub(crate) fn free_rotary_letters(machine: &Value) -> Vec<&'static str> {
    let axes = machine["axes"].as_array();
    ROTARY_LETTERS
        .into_iter()
        .filter(|l| !axes.is_some_and(|a| a.iter().any(|x| x["name"] == *l)))
        .collect()
}

/// The names of the rotary axes of `machine`, in its order.
pub(crate) fn rotary_axes(machine: &Value) -> Vec<String> {
    machine["axes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["kind"] == "rotary")
        .filter_map(|a| a["name"].as_str().map(str::to_owned))
        .collect()
}

/// `machine` with a rotary axis `name` after its axes, turning without limit, on the part side
/// of the chain (where a rotary table is); its direction, pivot, feed and acceleration are for
/// the user to fill in. `None` when `machine` has no list of axes.
pub(crate) fn with_rotary(machine: &Value, name: &str) -> Option<Value> {
    let mut m = machine.clone();
    m.get_mut("axes")?
        .as_array_mut()?
        .push(json!({ "kind": "rotary", "name": name, "range": "continuous" }));
    match m.pointer_mut("/kinematics/part_side") {
        Some(Value::Array(side)) => side.push(json!(name)),
        _ => {
            if !m["kinematics"].is_object() {
                m["kinematics"] = json!({});
            }
            m["kinematics"]["part_side"] = json!([name]);
        }
    }
    Some(m)
}

/// `machine` without its axis `name`, in its axes and in its chain. `None` when it has none.
pub(crate) fn without_axis(machine: &Value, name: &str) -> Option<Value> {
    let mut m = machine.clone();
    let axes = m.get_mut("axes")?.as_array_mut()?;
    let n = axes.len();
    axes.retain(|a| a["name"] != name);
    if axes.len() == n {
        return None;
    }
    for side in ["part_side", "tool_side"] {
        if let Some(Value::Array(list)) = m.pointer_mut(&format!("/kinematics/{side}")) {
            list.retain(|a| a != name);
        }
    }
    Some(m)
}

/// A machine definition with nothing in it but what the format fixes: the three linear axes by
/// their letters and directions on the tool side of the chain. Every value is for the user to
/// fill in.
pub(crate) fn blank_machine() -> Value {
    json!({
        "schema": "pathcraft.machine/1",
        "id": "",
        "name": "",
        "axes": [
            { "kind": "linear", "name": "X", "dir": [1, 0, 0] },
            { "kind": "linear", "name": "Y", "dir": [0, 1, 0] },
            { "kind": "linear", "name": "Z", "dir": [0, 0, 1] }
        ],
        "kinematics": { "part_side": [], "tool_side": ["X", "Y", "Z"] },
        "controller": { "overrides": {} }
    })
}
