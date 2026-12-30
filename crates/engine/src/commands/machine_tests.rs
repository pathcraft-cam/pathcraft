//! Tests of `machine.get`, `machine.check`, `machine.add` and `machine.dialects` (M2n.1).

use super::example_machine;
use super::example_with;
use crate::CommandError;
use crate::Ctx;
use crate::Location;
use crate::Registry;
use crate::code;
use crate::tests::ctx_with;
use serde_json::Value;
use serde_json::json;

fn call(ctx: &mut Ctx, id: &str, params: Value) -> Result<Value, CommandError> {
    Registry::new().invoke(ctx, id, params)
}

/// The places of an error's problems, as pointers into the params.
fn places(e: &CommandError) -> Vec<String> {
    e.diagnostics
        .iter()
        .map(|d| match &d.location {
            Some(Location::Param { pointer }) => pointer.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn get_hands_out_the_whole_definition_which_checks_as_it_is() {
    let mut ctx = ctx_with(&[]);
    let id = ctx.machines.keys().next().unwrap().clone();
    let v = call(&mut ctx, "machine.get", json!({ "id": id })).unwrap();
    let machine = v["value"]["machine"].clone();
    assert_eq!(machine["id"], json!(id));
    assert!(machine["spindle"]["max_rpm"].as_f64().unwrap() > 0.0);
    let checked = call(&mut ctx, "machine.check", json!({ "machine": machine })).unwrap();
    assert_eq!(checked["value"]["machine"], machine);
    // The text is the machine as a file, which reads back as the same machine.
    let text = checked["value"]["text"].as_str().unwrap();
    let again = pathcraft_job::Machine::from_json(text).unwrap();
    assert_eq!(serde_json::to_value(&again).unwrap(), machine);
    assert!(text.ends_with("}\n"));

    let e = call(&mut ctx, "machine.get", json!({ "id": "nope" })).unwrap_err();
    assert_eq!(e.code, code::UNKNOWN_REFERENCE);
    assert_eq!(
        e.location,
        Some(Location::Param {
            pointer: "/id".into()
        })
    );
}

#[test]
fn check_names_every_problem_at_its_place() {
    let mut ctx = ctx_with(&[]);
    for (edit, place) in [
        (
            Box::new(|m: &mut Value| m["spindle"]["min_rpm"] = json!(30000))
                as Box<dyn Fn(&mut Value)>,
            "/machine/spindle/max_rpm",
        ),
        (
            Box::new(|m: &mut Value| m["axes"][0]["max"] = json!(-400)),
            "/machine/axes/0/max",
        ),
        (
            Box::new(|m: &mut Value| m["feeds"]["max_cut"] = json!(0)),
            "/machine/feeds/max_cut",
        ),
        (
            Box::new(|m: &mut Value| m["controller"]["dialect"] = json!("my-own")),
            "/machine/controller/dialect",
        ),
        (
            Box::new(|m: &mut Value| m["kinematics"]["tool_side"] = json!(["X", "Y"])),
            "/machine/kinematics",
        ),
    ] {
        let e = call(
            &mut ctx,
            "machine.check",
            json!({ "machine": example_with(edit) }),
        )
        .unwrap_err();
        assert_eq!(e.code, code::INVALID_MACHINE, "{place}");
        assert_eq!(places(&e), [place]);
    }
    // The dialect's problem names the dialects there are.
    let e = call(
        &mut ctx,
        "machine.check",
        json!({ "machine": example_with(|m| m["controller"]["dialect"] = json!("my-own")) }),
    )
    .unwrap_err();
    assert!(e.diagnostics[0].message.contains("grbl-1.1"), "{e:?}");
    // What is no machine at all is an error too, never a panic.
    for bad in [
        json!(null),
        json!([]),
        json!("machine"),
        json!({}),
        json!({ "schema": 1 }),
    ] {
        let e = call(&mut ctx, "machine.check", json!({ "machine": bad })).unwrap_err();
        assert_eq!(e.code, code::INVALID_MACHINE, "{bad}");
        assert!(!e.diagnostics.is_empty());
    }
    // Checking changes nothing.
    assert!(!ctx.machines.contains_key("my-router"));
}

#[test]
fn add_puts_a_machine_into_the_session_and_says_what_it_hides() {
    let mut ctx = ctx_with(&[]);
    let before = ctx.machines.len();
    // Refused: nothing is added.
    let e = call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_with(|m| m["axes"][2]["max_feed"] = json!(-1)) }),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_MACHINE);
    assert_eq!(ctx.machines.len(), before);

    let v = call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_machine(), "source": "/c/machines/my-router.json" }),
    )
    .unwrap();
    assert_eq!(v["value"]["id"], json!("my-router"));
    assert_eq!(v["value"]["source"], json!("/c/machines/my-router.json"));
    assert_eq!(ctx.machines.len(), before + 1);
    let listed = call(&mut ctx, "machine.list", json!({})).unwrap();
    assert!(
        listed["value"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "my-router" && m["source"] == "/c/machines/my-router.json")
    );

    // Replaced from the same file: nothing hidden. From another: the first is.
    let faster = example_with(|m| m["feeds"]["max_cut"] = json!(3500));
    let v = call(
        &mut ctx,
        "machine.add",
        json!({ "machine": faster, "source": "/c/machines/my-router.json" }),
    )
    .unwrap();
    assert!(v["value"].get("shadows").is_none(), "{v}");
    assert_eq!(ctx.machines["my-router"].feeds.max_cut, 3500.0);
    let v = call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_machine(), "source": "/d/my-router.json" }),
    )
    .unwrap();
    assert_eq!(v["value"]["shadows"], json!(["/c/machines/my-router.json"]));
    // Without a source it says none.
    let v = call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_machine() }),
    )
    .unwrap();
    assert!(v["value"].get("source").is_none(), "{v}");
    assert_eq!(ctx.machines.len(), before + 1);
}

#[test]
fn the_dialects_are_those_of_the_posts() {
    let mut ctx = ctx_with(&[]);
    let v = call(&mut ctx, "machine.dialects", json!({})).unwrap();
    let ids: Vec<&str> = v["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    let posts: Vec<&str> = pathcraft_post::dialects::all()
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, posts);
    assert!(ids.contains(&"grbl-1.1") && ids.contains(&"linuxcnc"));
    // Every machine of the library has one of them.
    for m in ctx.machines.values() {
        assert!(ids.contains(&m.controller.dialect.as_str()), "{}", m.id);
    }
}

#[test]
fn remove_takes_a_machine_out_of_the_session_but_not_the_open_jobs() {
    let mut ctx = ctx_with(&[]);
    let before = ctx.machines.len();
    call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_machine(), "source": "/c/machines/my-router.json" }),
    )
    .unwrap();
    // The open job is on it: refused, and the library is as it was.
    call(&mut ctx, "job.new", json!({ "machine": "my-router" })).unwrap();
    let e = call(&mut ctx, "machine.remove", json!({ "id": "my-router" })).unwrap_err();
    assert_eq!(e.code, code::MACHINE_IN_USE);
    assert_eq!(
        e.location,
        Some(Location::Param {
            pointer: "/id".into()
        })
    );
    assert!(ctx.machines.contains_key("my-router"));
    // On another machine, or with the machine in the job itself, it goes.
    let other = ctx
        .machines
        .keys()
        .find(|k| *k != "my-router")
        .unwrap()
        .clone();
    call(
        &mut ctx,
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/machine", "value": { "ref": { "id": other } } }] }),
    )
    .unwrap();
    let v = call(&mut ctx, "machine.remove", json!({ "id": "my-router" })).unwrap();
    assert_eq!(
        v["value"],
        json!({ "id": "my-router", "source": "/c/machines/my-router.json" })
    );
    assert_eq!(ctx.machines.len(), before);
    assert!(!ctx.machine_sources.contains_key("my-router"));
    let listed = call(&mut ctx, "machine.list", json!({})).unwrap();
    assert!(
        listed["value"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["id"] != "my-router")
    );
    // Gone, it is an id the library does not have; so is any other text.
    for id in ["my-router", "", "../x"] {
        let e = call(&mut ctx, "machine.remove", json!({ "id": id })).unwrap_err();
        assert_eq!(e.code, code::UNKNOWN_REFERENCE, "{id}");
    }
    assert_eq!(ctx.machines.len(), before);
    // What it hid is named.
    call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_machine(), "source": "/c/a.json" }),
    )
    .unwrap();
    call(
        &mut ctx,
        "machine.add",
        json!({ "machine": example_machine(), "source": "/c/b.json" }),
    )
    .unwrap();
    let v = call(&mut ctx, "machine.remove", json!({ "id": "my-router" })).unwrap();
    assert_eq!(v["value"]["shadows"], json!(["/c/a.json"]));
}
