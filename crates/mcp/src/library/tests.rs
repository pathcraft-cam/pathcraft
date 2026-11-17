use super::*;
use pathcraft_engine::Ctx;
use pathcraft_engine::Registry;
use serde_json::json;

const GRBL: &str = "generic-grbl-300x300";

/// A fresh, empty directory of the test's own.
fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pathcraft-lib-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn env(vars: &[(&str, String)]) -> impl Fn(&str) -> Option<String> + use<> {
    let m: BTreeMap<String, String> = vars
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    move |k| m.get(k).cloned()
}

/// The built-in GRBL machine renamed, as a user's file.
fn renamed(name: &str) -> String {
    let text = String::from_utf8(
        builtin_file(&format!("machines/{GRBL}.json"))
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["name"] = json!(name);
    v.to_string()
}

fn write(dir: &Path, file: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(file), text).unwrap();
}

#[test]
fn the_built_in_library_is_the_repository_machines_directory() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../machines");
    let (on_disk, problems) = machine_files(&dir);
    assert!(problems.is_empty(), "{problems:?}");
    let (built_in, problems) = builtin_machines();
    assert!(problems.is_empty(), "{problems:?}");
    let ids = |v: &[(String, Machine)]| v.iter().map(|(_, m)| m.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&built_in), ids(&on_disk));
    assert!(ids(&built_in).contains(&GRBL.to_owned()));
    for (from, _) in &built_in {
        assert!(from.starts_with("builtin:machines/"), "{from}");
    }
}

#[test]
fn without_any_directory_the_built_ins_are_the_library() {
    // No --machines, no PATHCRAFT_MACHINES, no configuration directory: whatever the current
    // directory holds, the library is the built-in one.
    let lib = load_library(None, &env(&[]));
    assert!(lib.problems.is_empty(), "{:?}", lib.problems);
    assert!(lib.machines.contains_key(GRBL));
    assert_eq!(
        lib.sources[GRBL],
        MachineSource {
            from: format!("builtin:machines/{GRBL}.json"),
            shadows: vec![],
        }
    );
    // An empty configuration directory adds nothing.
    let cfg = tempdir("empty-config");
    let lib = load_library(None, &env(&[("PATHCRAFT_CONFIG_DIR", path(&cfg))]));
    assert!(lib.problems.is_empty(), "{:?}", lib.problems);
    assert_eq!(lib.machines.len(), builtin_machines().0.len());
    std::fs::remove_dir_all(&cfg).unwrap();
}

fn path(p: &Path) -> String {
    p.to_str().unwrap().to_owned()
}

#[test]
fn a_user_machine_shadows_the_built_in_and_an_explicit_one_shadows_both() {
    let cfg = tempdir("shadow-config");
    write(&cfg.join("machines"), "mine.json", &renamed("My router"));
    let given = tempdir("shadow-given");
    write(&given, "dev.json", &renamed("Development router"));
    let user_file = path(&cfg.join("machines").join("mine.json"));
    let builtin = format!("builtin:machines/{GRBL}.json");

    let vars = env(&[("PATHCRAFT_CONFIG_DIR", path(&cfg))]);
    let lib = load_library(None, &vars);
    assert!(lib.problems.is_empty(), "{:?}", lib.problems);
    assert_eq!(lib.machines[GRBL].name, "My router");
    assert_eq!(lib.sources[GRBL].from, user_file);
    assert_eq!(lib.sources[GRBL].shadows, vec![builtin.clone()]);

    // --machines wins over the configuration directory and the built-ins.
    let lib = load_library(Some(path(&given)), &vars);
    assert_eq!(lib.machines[GRBL].name, "Development router");
    assert_eq!(lib.sources[GRBL].from, path(&given.join("dev.json")));
    assert_eq!(lib.sources[GRBL].shadows, vec![user_file.clone(), builtin]);

    // And so does $PATHCRAFT_MACHINES, when --machines is not given.
    let other = tempdir("shadow-env");
    write(&other, "env.json", &renamed("Router from the environment"));
    let with_var = env(&[
        ("PATHCRAFT_CONFIG_DIR", path(&cfg)),
        ("PATHCRAFT_MACHINES", path(&other)),
    ]);
    let lib = load_library(None, &with_var);
    assert_eq!(lib.machines[GRBL].name, "Router from the environment");
    let lib = load_library(Some(path(&given)), &with_var);
    assert_eq!(lib.machines[GRBL].name, "Development router");

    // machine.list says where each machine came from and what it hides.
    let lib = load_library(None, &vars);
    let mut ctx = Ctx::new(
        Box::new(crate::host::RootedHost::new::<&str>(&[]).unwrap()),
        lib.machines,
    );
    ctx.machine_sources = lib.sources;
    let list = Registry::new()
        .invoke(&mut ctx, "machine.list", json!({}))
        .unwrap();
    let grbl = list["value"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == GRBL)
        .unwrap();
    assert_eq!(grbl["source"], json!(user_file));
    assert_eq!(
        grbl["shadows"],
        json!([format!("builtin:machines/{GRBL}.json")])
    );
    for d in [cfg, given, other] {
        std::fs::remove_dir_all(d).unwrap();
    }
}

#[test]
fn a_bad_user_machine_file_is_a_problem_naming_it_and_the_built_ins_still_load() {
    let cfg = tempdir("bad-config");
    let dir = cfg.join("machines");
    write(&dir, "broken.json", "{ \"id\": ");
    write(&dir, "wrong.json", "{\"id\": \"x\", \"axes\": 7}");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("binary.json"), [0xff, 0xfe, 0x00, 0x9f]).unwrap();
    // A directory named like a machine file.
    std::fs::create_dir_all(dir.join("folder.json")).unwrap();
    write(&dir, "a.json", &renamed("First"));
    write(&dir, "b.json", &renamed("Second, same id"));
    let lib = load_library(None, &env(&[("PATHCRAFT_CONFIG_DIR", path(&cfg))]));
    for file in [
        "broken.json",
        "wrong.json",
        "binary.json",
        "folder.json",
        "b.json",
    ] {
        assert!(
            lib.problems.iter().any(|p| p.contains(file)),
            "{file}: {:?}",
            lib.problems
        );
    }
    assert_eq!(lib.problems.len(), 5, "{:?}", lib.problems);
    assert_eq!(lib.machines[GRBL].name, "First");
    assert_eq!(lib.machines.len(), builtin_machines().0.len());
    // A configuration directory whose `machines` is a file, and a --machines that is missing.
    let odd = tempdir("odd-config");
    write(&odd, "machines", "not a directory");
    let lib = load_library(
        Some("/no/such/machines".to_owned()),
        &env(&[("PATHCRAFT_CONFIG_DIR", path(&odd))]),
    );
    assert_eq!(lib.problems.len(), 2, "{:?}", lib.problems);
    assert!(lib.problems[1].contains("/no/such/machines"));
    assert!(lib.machines.contains_key(GRBL));
    for d in [cfg, odd] {
        std::fs::remove_dir_all(d).unwrap();
    }
}

#[test]
fn the_built_in_examples_are_the_corpus_jobs_and_open_from_the_binary() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let (on_disk, note) = examples(Some(path(&corpus)));
    assert_eq!(note, None);
    let (built_in, note) = examples(None);
    assert_eq!(note, None);
    let names = |v: &[ExampleJob]| v.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&built_in), names(&on_disk));
    assert!(names(&built_in).contains(&"07-pocket-rect".to_owned()));
    for (b, d) in built_in.iter().zip(&on_disk) {
        assert_eq!(b.job, format!("builtin:examples/{}/job.json", b.name));
        assert_eq!(b.notes, d.notes);
        assert!(Path::new(&d.job).is_absolute());
    }
    // Every built-in example opens with its parts, through a host that has no file at all.
    let lib = load_library(None, &env(&[]));
    let r = Registry::new();
    for e in &built_in {
        let mut ctx = Ctx::new(
            Box::new(WithBuiltins(
                crate::host::RootedHost::new::<&str>(&[]).unwrap(),
            )),
            lib.machines.clone(),
        );
        r.invoke(&mut ctx, "job.open", json!({ "path": e.job }))
            .unwrap_or_else(|err| panic!("{}: {err:?}", e.name));
        let files = data::EXAMPLES.iter().find(|(n, _)| *n == e.name).unwrap().1;
        assert!(files.len() >= 2, "{}: {files:?}", e.name);
        for (file, _) in files.iter().filter(|(f, _)| *f != "job.json") {
            let part = format!("builtin:examples/{}/{file}", e.name);
            r.invoke(&mut ctx, "part.import", json!({ "path": part }))
                .unwrap_or_else(|err| panic!("{part}: {err:?}"));
        }
    }
    let (none, note) = examples(Some("/no/such/examples".into()));
    assert!(none.is_empty());
    assert!(note.unwrap().contains("PATHCRAFT_EXAMPLES"));
}

#[test]
fn built_in_files_are_read_only_and_unknown_ones_are_errors() {
    let mut h = WithBuiltins(crate::host::RootedHost::new::<&str>(&[]).unwrap());
    let job = h.read("builtin:examples/07-pocket-rect/job.json").unwrap();
    assert!(!job.is_empty());
    assert!(h.read("builtin:examples/07-pocket-rect/part.dxf").is_ok());
    for missing in [
        "builtin:examples/07-pocket-rect/README.md",
        "builtin:examples/07-pocket-rect/../01-block/job.json",
        "builtin:examples/nope/job.json",
        "builtin:machines/nope.json",
        "builtin:",
        "builtin:examples",
    ] {
        assert!(h.read(missing).is_err(), "{missing}");
    }
    let err = h
        .write("builtin:examples/07-pocket-rect/job.json", b"{}")
        .unwrap_err();
    assert!(err.contains("read-only"), "{err}");
    // Other paths go to the host behind (here: no roots, so refused).
    assert!(h.read("job.json").is_err());
}
