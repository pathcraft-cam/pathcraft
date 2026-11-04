//! Renaming an item (M2c.1): the id and every field that names it change together, the job
//! stays valid, and a clash or a bad id changes nothing.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn library() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn tool(id: &str, number: u32) -> Value {
    json!({
        "id": id,
        "tool": {
            "number": number, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        }
    })
}

fn op(id: &str, tool: &str, part: Option<&str>) -> Value {
    let mut o = json!({
        "id": id,
        "tool": tool,
        "kind": { "facing": {} },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "bottom": 20 }
    });
    if let Some(p) = part {
        o["geometry"] = json!({ "part": p });
    }
    o
}

/// Two tools, two STL parts and two setups that name them in every way a job can: an
/// operation's tool and geometry part, a stock from a part, an origin on a part and the part
/// verified against.
fn job() -> Job {
    let part = |id: &str| {
        json!({
            "id": id,
            "source": { "path": format!("{id}.stl"), "sha256": "0".repeat(64), "format": "stl" }
        })
    };
    let v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [tool("flat6", 1), tool("flat3", 2)],
        "parts": [part("block"), part("lid")],
        "setups": [
            {
                "id": "top",
                "stock": { "shape": { "from_part": { "part": "block", "offset": 1 } }, "material": "aluminium" },
                "wcs": { "register": "G54", "origin": { "part_point": { "part": "block", "point": [0, 0, 0] } } },
                "verify_part": "block",
                "operations": [op("face", "flat6", Some("block")), op("rest", "flat3", Some("lid"))]
            },
            {
                "id": "flip",
                "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } }, "material": "aluminium" },
                "wcs": { "register": "G55", "origin": "stock_top_center" },
                "operations": [op("again", "flat6", None)]
            }
        ]
    });
    Job::from_json(&v.to_string(), &library()).unwrap()
}

#[test]
fn references_list_every_field_naming_a_tool_or_part() {
    let j = job();
    assert_eq!(
        j.references(ItemKind::Tool, "flat6"),
        ["/setups/0/operations/0/tool", "/setups/1/operations/0/tool"]
    );
    assert_eq!(
        j.references(ItemKind::Tool, "flat3"),
        ["/setups/0/operations/1/tool"]
    );
    assert_eq!(
        j.references(ItemKind::Part, "block"),
        [
            "/setups/0/stock/shape/from_part/part",
            "/setups/0/wcs/origin/part_point/part",
            "/setups/0/verify_part",
            "/setups/0/operations/0/geometry/part",
        ]
    );
    assert!(j.references(ItemKind::Setup, "top").is_empty());
    assert!(j.references(ItemKind::Operation, "face").is_empty());
    assert!(j.references(ItemKind::Tool, "nope").is_empty());
    assert_eq!(
        j.id_pointer(ItemKind::Operation, "again").as_deref(),
        Some("/setups/1/operations/0/id")
    );
    assert_eq!(j.id_pointer(ItemKind::Part, "nope"), None);
}

/// The pointers name the fields of the job file: each holds the id there.
#[test]
fn reference_pointers_point_into_the_file() {
    let j = job();
    let v: Value = serde_json::from_str(&j.to_json()).unwrap();
    for (kind, id) in [(ItemKind::Tool, "flat6"), (ItemKind::Part, "block")] {
        let mut all = vec![j.id_pointer(kind, id).unwrap()];
        all.extend(j.references(kind, id));
        for p in all {
            assert_eq!(v.pointer(&p), Some(&json!(id)), "{p}");
        }
    }
}

#[test]
fn renaming_each_kind_updates_every_reference_and_keeps_the_job_valid() {
    let cases = [
        (ItemKind::Tool, "flat6", "end-mill_6"),
        (ItemKind::Part, "block", "block.v2"),
        (ItemKind::Setup, "top", "first"),
        (ItemKind::Operation, "face", "facing"),
    ];
    for (kind, from, to) in cases {
        let mut j = job();
        let refs = j.references(kind, from);
        let changed = j.rename(kind, from, to).unwrap();
        assert_eq!(changed.first(), j.id_pointer(kind, to).as_ref(), "{kind:?}");
        assert_eq!(changed.get(1..).unwrap(), refs.as_slice(), "{kind:?}");
        assert_eq!(j.id_pointer(kind, from), None, "{kind:?}");
        assert_eq!(j.references(kind, from), Vec::<String>::new(), "{kind:?}");
        assert_eq!(j.references(kind, to), refs, "{kind:?}");
        assert_eq!(j.validate(&library()), vec![], "{kind:?}");
        // Nothing else changed: renaming back gives the job again.
        j.rename(kind, to, from).unwrap();
        assert_eq!(j, job(), "{kind:?}");
    }
}

#[test]
fn a_rename_onto_a_taken_or_bad_id_changes_nothing() {
    let cases = [
        (
            ItemKind::Tool,
            "flat6",
            "flat3",
            code::DUPLICATE_ID,
            "/tools/0/id",
        ),
        (
            ItemKind::Part,
            "lid",
            "block",
            code::DUPLICATE_ID,
            "/parts/1/id",
        ),
        (
            ItemKind::Setup,
            "flip",
            "top",
            code::DUPLICATE_ID,
            "/setups/1/id",
        ),
        // Operation ids are unique across setups.
        (
            ItemKind::Operation,
            "again",
            "face",
            code::DUPLICATE_ID,
            "/setups/1/operations/0/id",
        ),
        (
            ItemKind::Tool,
            "flat6",
            "6 mm",
            code::INVALID_VALUE,
            "/tools/0/id",
        ),
        (
            ItemKind::Part,
            "block",
            "a/b",
            code::INVALID_VALUE,
            "/parts/0/id",
        ),
        (
            ItemKind::Setup,
            "top",
            "",
            code::INVALID_VALUE,
            "/setups/0/id",
        ),
        (ItemKind::Tool, "nope", "x", code::UNKNOWN_REFERENCE, ""),
    ];
    for (kind, from, to, code, at) in cases {
        let mut j = job();
        let e = j.rename(kind, from, to).unwrap_err();
        assert_eq!(e.code, code, "{kind:?} {to}");
        assert_eq!(
            e.location,
            Location::Pointer(at.to_owned()),
            "{kind:?} {to}"
        );
        assert_eq!(j, job(), "{kind:?} {to}");
    }
}

#[test]
fn a_rename_to_the_same_id_changes_nothing() {
    let mut j = job();
    assert_eq!(
        j.rename(ItemKind::Tool, "flat6", "flat6").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(j, job());
}
