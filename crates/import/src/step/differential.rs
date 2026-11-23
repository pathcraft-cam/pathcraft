//! Differential test of PathCraft's ISO 10303-21 reader (`part21`, M5.36) against the parser it
//! replaces (`ruststep` 0.4.0, a dev-dependency only for this test): every DATA statement is
//! parsed by both, and every instance `ruststep` reads must come out as the same tree; then the
//! whole import runs on each reader's result, and the meshes (bit for bit), reports and errors
//! must agree, apart from the warning about instances that only `ruststep` cannot read.
//!
//! `differential_named_files` takes the files named in `PATHCRAFT_STEP_FILES` (one path per
//! line, as `tests/step_files.rs`): `cargo test --release -p pathcraft-import --features step
//! --lib differential -- --ignored --nocapture`.

use super::Cancel;
use super::Limits;
use super::StepError;
use super::import;
use super::part21;
use super::part21::EntityInstance;
use super::part21::Name;
use super::part21::Parameter;
use super::part21::Record;
use super::part21::Unread;
use pathcraft_mesh::stl::Units;
use ruststep::ast as rs;
use std::fmt::Write as _;
use std::str::FromStr;

fn name(n: &rs::Name) -> Name {
    match n {
        rs::Name::Entity(i) => Name::Entity(*i),
        rs::Name::Value(i) => Name::Value(*i),
        rs::Name::ConstantEntity(s) => Name::ConstantEntity(s.clone()),
        rs::Name::ConstantValue(s) => Name::ConstantValue(s.clone()),
    }
}

fn param(p: &rs::Parameter) -> Parameter {
    match p {
        rs::Parameter::Typed { keyword, parameter } => Parameter::Typed {
            keyword: keyword.clone(),
            parameter: Box::new(param(parameter)),
        },
        rs::Parameter::Integer(i) => Parameter::Integer(*i),
        rs::Parameter::Real(x) => Parameter::Real(*x),
        rs::Parameter::String(s) => Parameter::String(s.clone()),
        rs::Parameter::Enumeration(e) => Parameter::Enumeration(e.clone()),
        rs::Parameter::List(v) => Parameter::List(v.iter().map(param).collect()),
        rs::Parameter::Ref(n) => Parameter::Ref(name(n)),
        rs::Parameter::NotProvided => Parameter::Unset,
        rs::Parameter::Omitted => Parameter::Derived,
    }
}

fn record(r: &rs::Record) -> Record {
    let args = match &r.parameter {
        rs::Parameter::List(v) => v.iter().map(param).collect(),
        other => vec![param(other)],
    };
    Record {
        name: r.name.clone(),
        args,
    }
}

fn instance(e: &rs::EntityInstance) -> EntityInstance {
    match e {
        rs::EntityInstance::Simple { id, record: r } => EntityInstance::Simple {
            id: *id,
            record: record(r),
        },
        rs::EntityInstance::Complex { id, subsuper } => EntityInstance::Complex {
            id: *id,
            records: subsuper.0.iter().map(record).collect(),
        },
    }
}

/// Equality with reals compared bit for bit (`-0.0` and `0.0` differ), and strings as decoded:
/// ruststep keeps a string's control directives (`\X\0A`) and the line breaks a writer puts
/// into a long string to wrap its lines, which PathCraft's reader decodes and leaves out. The
/// string ruststep gives is decoded by PathCraft's reader before it is compared (strings are not
/// read by the mapping).
fn same(a: &Parameter, b: &Parameter) -> bool {
    match (a, b) {
        (Parameter::Real(x), Parameter::Real(y)) => x.to_bits() == y.to_bits(),
        (Parameter::String(mine), Parameter::String(raw)) => {
            let quoted = format!("'{}'", raw.replace('\'', "''"));
            match part21::text::string(&quoted, 0, usize::MAX) {
                Ok((decoded, _)) => *mine == decoded,
                Err(_) => false,
            }
        }
        (Parameter::List(x), Parameter::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (
            Parameter::Typed {
                keyword: k,
                parameter: p,
            },
            Parameter::Typed {
                keyword: l,
                parameter: q,
            },
        ) => k == l && same(p, q),
        _ => a == b,
    }
}

fn same_records(a: &[Record], b: &[Record]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(r, s)| {
            r.name == s.name
                && r.args.len() == s.args.len()
                && r.args.iter().zip(&s.args).all(|(p, q)| same(p, q))
        })
}

fn same_instance(a: &EntityInstance, b: &EntityInstance) -> bool {
    match (a, b) {
        (
            EntityInstance::Simple { id: i, record: r },
            EntityInstance::Simple { id: j, record: s },
        ) => i == j && same_records(std::slice::from_ref(r), std::slice::from_ref(s)),
        (
            EntityInstance::Complex { id: i, records: r },
            EntityInstance::Complex { id: j, records: s },
        ) => i == j && same_records(r, s),
        _ => false,
    }
}

/// What the comparison of one file found.
#[derive(Debug, Default)]
struct Found {
    instances: usize,
    /// Instances only PathCraft's reader reads (ruststep rejects them), by entity name.
    only_new: std::collections::BTreeMap<String, usize>,
    /// Instances neither reader reads.
    unread: usize,
    /// Instances equal only once ruststep's strings are decoded.
    line_breaks: usize,
    /// The import's outcome, the same with both readers.
    outcome: String,
}

/// The import of one file, with the units the file states.
fn run(x: &part21::Exchange) -> Result<(pathcraft_mesh::Mesh, super::StepReport), StepError> {
    let l = Limits::default();
    let c = Cancel::never();
    match import(x, Units::Millimetres, &l, &c) {
        Err(StepError::UnitsMismatch { file, .. }) => import(x, file, &l, &c),
        r => r,
    }
}

fn compare(bytes: &[u8]) -> Result<Found, String> {
    let limits = Limits::default();
    let new = part21::read(bytes, &limits).map_err(|e| format!("PathCraft's reader: {e}"))?;
    // ruststep's reading of the same statements, one at a time as the import of M3.5 did.
    let text = part21::statements::decode(bytes);
    let stmts = part21::statements::statements(&text, &limits).map_err(|e| e.to_string())?;
    let (_, data) = part21::sections(&stmts).map_err(|e| e.to_string())?;
    let mut old = part21::Exchange::default();
    let mut found = Found::default();
    let mut by_id = std::collections::BTreeMap::new();
    for e in &new.instances {
        let id = match e {
            EntityInstance::Simple { id, .. } | EntityInstance::Complex { id, .. } => *id,
        };
        by_id.insert(id, e);
    }
    for s in data {
        let id = part21::statements::instance_id(s).ok_or("an instance without a name")?;
        found.instances += 1;
        match rs::EntityInstance::from_str(&format!("{};", s.text)) {
            Ok(e) => {
                let e = instance(&e);
                let Some(mine) = by_id.get(&id) else {
                    return Err(format!(
                        "line {}: ruststep reads #{id}, PathCraft's reader does not: {:?}",
                        s.line,
                        new.unread.get(&id)
                    ));
                };
                if !same_instance(mine, &e) {
                    return Err(format!(
                        "line {}: #{id} differs:\n  ruststep: {e:?}\n  PathCraft: {mine:?}",
                        s.line
                    ));
                }
                if **mine != e {
                    found.line_breaks += 1;
                }
                old.instances.push(e);
            }
            Err(_) => {
                let name: String = s
                    .text
                    .split_once('=')
                    .map(|(_, r)| r.trim_start())
                    .unwrap_or_default()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if by_id.contains_key(&id) {
                    *found.only_new.entry(name.clone()).or_default() += 1;
                } else {
                    found.unread += 1;
                }
                old.unread.insert(
                    id,
                    Unread {
                        line: s.line,
                        name,
                        reason: String::new(),
                    },
                );
            }
        }
    }
    let (a, b) = (run(&old), run(&new));
    let warnings = |r: &super::StepReport| -> Vec<String> {
        // The count of unread instances is the one difference allowed.
        r.warnings
            .iter()
            .filter(|w| !w.message.contains("break the grammar"))
            .map(ToString::to_string)
            .collect()
    };
    found.outcome = match (&a, &b) {
        (Ok((ma, ra)), Ok((mb, rb))) => {
            let bits = |m: &pathcraft_mesh::Mesh| -> Vec<u64> {
                m.vertices()
                    .iter()
                    .flat_map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()])
                    .collect()
            };
            if bits(ma) != bits(mb) || ma.triangles() != mb.triangles() {
                return Err("the meshes differ".into());
            }
            let strip = |r: &super::StepReport| {
                let mut r = r.clone();
                r.warnings.clear();
                r
            };
            if strip(ra) != strip(rb) || warnings(ra) != warnings(rb) {
                return Err(format!("the reports differ:\n  {ra:?}\n  {rb:?}"));
            }
            format!(
                "OK {} triangles, {} vertices, {} warnings (ruststep {})",
                mb.triangle_count(),
                mb.vertices().len(),
                rb.warnings.len(),
                ra.warnings.len()
            )
        }
        (Err(ea), Err(eb)) if ea == eb => format!("ERR {eb}"),
        _ => {
            return Err(format!(
                "the imports differ:\n  ruststep: {:?}\n  PathCraft: {:?}",
                a.as_ref().map(|(_, r)| r.to_string()),
                b.as_ref().map(|(_, r)| r.to_string())
            ));
        }
    };
    Ok(found)
}

fn report(name: &str, bytes: &[u8]) -> String {
    match compare(bytes) {
        Ok(f) => {
            let mut s = format!("{name}\t{} instances\t{}", f.instances, f.outcome);
            let _ = write!(s, "\tunread by both: {}", f.unread);
            if f.line_breaks > 0 {
                let _ = write!(
                    s,
                    "\tinstances with strings decoded differently: {}",
                    f.line_breaks
                );
            }
            if !f.only_new.is_empty() {
                let _ = write!(s, "\tread only by PathCraft: {:?}", f.only_new);
            }
            s
        }
        Err(e) => panic!("{name}: {e}"),
    }
}

/// The fuzz seeds (the generated parts) agree.
#[test]
fn differential_seeds() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/step");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    assert!(names.len() >= 8, "{names:?}");
    for p in names {
        let bytes = std::fs::read(&p).unwrap();
        println!("{}", report(&p.display().to_string(), &bytes));
    }
}

#[test]
#[ignore = "reads files outside the repository (PATHCRAFT_STEP_FILES)"]
fn differential_named_files() {
    let list = std::env::var("PATHCRAFT_STEP_FILES").unwrap_or_default();
    let mut n = 0;
    for path in list.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let name = path.rsplit('/').next().unwrap_or(path);
        println!("{}", report(name, &bytes));
        n += 1;
    }
    println!("{n} files compared");
}
