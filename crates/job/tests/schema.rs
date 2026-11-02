//! The published JSON Schemas in `schemas/` match the types. Regenerate them after an intended
//! change with `PATHCRAFT_BLESS=1 cargo test -p pathcraft-job --test schema`. Additive changes
//! extend the current version before v1.0; any other change is a format change and an owner
//! decision (D27; AGENTS.md, "Owner questions").

use std::path::PathBuf;

fn check(file: &str, generated: String) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas")
        .join(file);
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == generated,
        "{} is out of date; regenerate it with PATHCRAFT_BLESS=1 (only additive changes are free: D27)",
        path.display()
    );
}

#[test]
fn job_schema_is_current() {
    check("pathcraft.job-1.json", pathcraft_job::schema::job());
}

#[test]
fn machine_schema_is_current() {
    check("pathcraft.machine-1.json", pathcraft_job::schema::machine());
}

#[test]
fn tools_schema_is_current() {
    check("pathcraft.tools-1.json", pathcraft_job::schema::tools());
}

#[test]
fn schemas_are_deterministic() {
    assert_eq!(pathcraft_job::schema::job(), pathcraft_job::schema::job());
}
