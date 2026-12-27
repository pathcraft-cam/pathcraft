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

/// The guide's `--machines machines` names its file `machines/my-router.json` on Windows too,
/// where joining the path would give `machines\my-router.json`.
#[test]
fn a_machine_file_is_named_with_a_forward_slash() {
    let file = |dir: &str| shown_in(Path::new(dir), &Path::new(dir).join("my-router.json"));
    assert_eq!(file("machines"), "machines/my-router.json");
    assert_eq!(file("machines/"), "machines/my-router.json");
    assert_eq!(file("/"), "/my-router.json");
    if cfg!(windows) {
        assert_eq!(
            shown_in(Path::new(r"C:\m\"), Path::new(r"C:\m\a.json")),
            r"C:\m/a.json"
        );
    }
    let dir = tempdir("slash");
    write(&dir.join("machines"), "my-router.json", &renamed("Mine"));
    let rel = dir.join("machines");
    let (found, problems) = machine_files(&rel);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(found[0].0, format!("{}/my-router.json", path(&rel)));
    std::fs::remove_dir_all(&dir).unwrap();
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
    // A source is the directory as given, `/` and the file name, on every platform.
    let user_file = format!("{}/mine.json", path(&cfg.join("machines")));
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
    assert_eq!(lib.sources[GRBL].from, format!("{}/dev.json", path(&given)));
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

/// Opens `e` and runs each of its setups: every program passes the oracle; the errors are
/// returned as (example, code).
fn run_example(r: &Registry, lib: &Library, e: &ExampleJob) -> Vec<(String, String)> {
    let mut ctx = Ctx::new(
        Box::new(WithBuiltins(
            crate::host::RootedHost::new::<&str>(&[]).unwrap(),
        )),
        lib.machines.clone(),
    );
    let opened = r
        .invoke(&mut ctx, "job.open", json!({ "path": e.job }))
        .unwrap_or_else(|err| panic!("{}: {err:?}", e.name));
    let setups: Vec<String> = opened["value"]["job"]["setups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect();
    assert!(!setups.is_empty(), "{}", e.name);
    let mut needs = Vec::new();
    for setup in setups {
        match r.invoke(
            &mut ctx,
            "job.run",
            json!({ "path": e.job, "setup": setup }),
        ) {
            Ok(run) => assert_eq!(
                run["value"]["report"]["pass"],
                json!(true),
                "{} {setup}",
                e.name
            ),
            Err(err) => needs.push((e.name.clone(), err.code)),
        }
    }
    needs
}

/// The built-in examples that cannot compute without something PathCraft does not carry, and
/// the error code each gets: 36's font comes from `PATHCRAFT_FONTS_DIR` (D153).
const EXAMPLES_THAT_NEED: &[(&str, &str)] = &[("36-engrave-text", "font_missing")];

/// Every setup of every built-in example computes, posts and passes the oracle, from the
/// binary alone; an example that needs an input that is not there gets the error naming it
/// (M2l.1).
#[test]
fn every_built_in_example_computes_or_names_what_it_needs() {
    let lib = load_library(None, &env(&[]));
    let examples = builtin_examples();
    // Each example on a thread of its own pool's share: one example is one session.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut needs: Vec<(String, String)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut needs = Vec::new();
                    let r = Registry::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(e) = examples.get(i) else {
                            return needs;
                        };
                        needs.extend(run_example(&r, &lib, e));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    needs.sort();
    let expected: Vec<(String, String)> = EXAMPLES_THAT_NEED
        .iter()
        .map(|(n, c)| ((*n).to_owned(), (*c).to_owned()))
        .collect();
    assert_eq!(needs, expected);
    // The example that needs a font names it, so the start screen can say so.
    let text = builtin_examples()
        .into_iter()
        .find(|e| e.name == "36-engrave-text")
        .unwrap();
    assert_eq!(text.fonts, ["pathcraft-corpus-lines"]);
    assert_eq!(text.kind, ExampleKind::Engraving);
}

#[test]
fn an_examples_kind_and_fonts_come_from_its_job() {
    let kinds: BTreeMap<String, ExampleKind> = builtin_examples()
        .into_iter()
        .map(|e| (e.name, e.kind))
        .collect();
    for (name, kind) in [
        ("01-block", ExampleKind::Milling2d),
        ("09-drill-grid", ExampleKind::Milling2d),
        ("17-hemisphere-r25", ExampleKind::Surfaces3d),
        ("22-vcarve-letters", ExampleKind::Engraving),
        ("33-engrave-barrel", ExampleKind::Engraving),
        ("35-laser-tag", ExampleKind::Laser),
        ("37-laser-dome", ExampleKind::Laser),
        ("49-hex-bar", ExampleKind::Rotary),
        ("52-mounted-plate", ExampleKind::Milling2d),
    ] {
        assert_eq!(kinds[name], kind, "{name}");
    }
    // A job that is not one has no kind and names no font.
    let odd = ExampleJob::new(
        "x".into(),
        "x".into(),
        Some(b"{\"meta\": {\"notes\": \"n\"}}"),
    );
    assert_eq!(
        (odd.kind, odd.fonts.len(), odd.notes.as_str()),
        (ExampleKind::Other, 0, "n")
    );
    let none = ExampleJob::new("x".into(), "x".into(), None);
    assert_eq!((none.kind, none.notes.as_str()), (ExampleKind::Other, ""));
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

fn tool_library(name: Option<&str>) -> String {
    let mut v = json!({
        "schema": "pathcraft.tools/1",
        "tools": [{
            "id": "flat6",
            "tool": {
                "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }]
    });
    if let Some(n) = name {
        v["name"] = json!(n);
    }
    v.to_string()
}

#[test]
fn the_tool_libraries_are_the_files_of_the_configuration_folder() {
    let config = tempdir("tool-libraries");
    let dir = config.join("tool-libraries");
    write(&dir, "b.json", &tool_library(Some("Shop")));
    write(&dir, "a.json", &tool_library(None));
    write(&dir, "c.json", &tool_library(Some("Shop")));
    write(&dir, "broken.json", "{");
    write(&dir, "notes.txt", "not a library");
    std::fs::create_dir_all(dir.join("folder.json")).unwrap();
    // The old file is not read once the app has copied it.
    write(&config, "tools.json", &tool_library(Some("Old")));
    write(&config, "tools.json.copied", "copied");
    let get = env(&[("PATHCRAFT_CONFIG_DIR", config.display().to_string())]);
    let set = load_tool_libraries(&get);
    let names: Vec<&str> = set.libraries.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["a", "Shop"]);
    assert_eq!(
        set.libraries[1].source,
        dir.join("b.json").display().to_string()
    );
    assert_eq!(set.notices.len(), 2, "{:?}", set.notices);
    assert!(set.notices[0].contains("broken.json"), "{}", set.notices[0]);
    assert!(
        set.notices[1].contains("c.json") && set.notices[1].contains("b.json"),
        "{}",
        set.notices[1]
    );

    // The engine lists them for the CLI and MCP.
    let mut ctx = Ctx::new(
        Box::new(crate::host::RootedHost::new::<&str>(&[]).unwrap()),
        BTreeMap::new(),
    );
    ctx.tool_libraries = set.libraries;
    let v = Registry::new()
        .invoke(&mut ctx, "tools.list", json!({}))
        .unwrap();
    assert_eq!(v["value"][1]["name"], json!("Shop"));
    assert_eq!(v["value"][1]["tools"], json!(1));
    std::fs::remove_dir_all(&config).unwrap();
}

#[test]
fn before_the_folder_exists_the_old_tools_json_is_read_where_it_is() {
    let config = tempdir("tool-libraries-legacy");
    assert_eq!(tool_libraries_in(&config), LibrarySet::default());
    let text = tool_library(None);
    write(&config, "tools.json", &text);
    let set = tool_libraries_in(&config);
    assert!(set.notices.is_empty(), "{:?}", set.notices);
    assert_eq!(set.libraries.len(), 1);
    assert_eq!(set.libraries[0].name, "My tools");
    assert_eq!(
        set.libraries[0].source,
        config.join("tools.json").display().to_string()
    );
    // Nothing was written: no folder, the old file as it was.
    assert!(!config.join("tool-libraries").exists());
    assert_eq!(
        std::fs::read_to_string(config.join("tools.json")).unwrap(),
        text
    );

    write(&config, "tools.json", "not a library");
    let set = tool_libraries_in(&config);
    assert!(set.libraries.is_empty());
    assert!(set.notices[0].contains("tools.json"), "{}", set.notices[0]);
    std::fs::remove_dir_all(&config).unwrap();
}

/// The folder is there but the app has not copied the old file (its first read failed and a
/// tool was saved since, or the folder was made by hand): the old tools are still read, under
/// a name of their own where the folder has theirs, and nothing is written.
#[test]
fn an_old_tools_json_not_copied_yet_is_read_beside_the_folder() {
    let config = tempdir("tool-libraries-uncopied");
    let dir = config.join("tool-libraries");
    std::fs::create_dir_all(&dir).unwrap();
    write(&config, "tools.json", &tool_library(None));
    let names = |set: &LibrarySet| -> Vec<String> {
        set.libraries.iter().map(|l| l.name.clone()).collect()
    };
    // An empty folder.
    let set = tool_libraries_in(&config);
    assert_eq!(names(&set), ["My tools"]);
    assert!(set.notices.is_empty(), "{:?}", set.notices);
    // A library of the folder has the name, with other tools.
    let mut other: serde_json::Value =
        serde_json::from_str(&tool_library(Some("My tools"))).unwrap();
    other["tools"][0]["id"] = json!("other");
    write(&dir, "my-tools.json", &other.to_string());
    let set = tool_libraries_in(&config);
    assert_eq!(names(&set), ["My tools", "My tools (tools.json)"]);
    assert_eq!(set.libraries[1].library.tools[0].id, "flat6");
    // The folder holds the copy already (the app stopped before it noted the copy): once.
    write(&dir, "my-tools.json", &tool_library(Some("My tools")));
    assert_eq!(names(&tool_libraries_in(&config)), ["My tools"]);
    // Noted as copied: the folder alone.
    write(&config, "tools.json.copied", "copied");
    write(&dir, "my-tools.json", &other.to_string());
    let set = tool_libraries_in(&config);
    assert_eq!(names(&set), ["My tools"]);
    assert_eq!(set.libraries[0].library.tools[0].id, "other");
    assert!(!dir.join("my-tools-2.json").exists());
    std::fs::remove_dir_all(&config).unwrap();
}

#[test]
fn no_configuration_directory_means_no_tool_libraries() {
    assert_eq!(load_tool_libraries(&env(&[])), LibrarySet::default());
}
