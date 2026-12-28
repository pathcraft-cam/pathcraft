//! `part.replace` (M2n.3, D169): a part of the open job reads another file, a moved or a revised
//! one, and the job keeps what refers to the part: its id, its placement and anchor, the
//! operations that name it, their selections and the nesting instances.
//!
//! **A moved file** (the same bytes, so the same SHA-256) changes `source.path` alone.
//!
//! **A revised file** (other bytes) changes `source.sha256` too, and with it the file that the
//! `faces` and `edges` selections on the part count in (`geometry.faces_sha256`, architecture §3
//! "Face selections"). An index says nothing in another file, so no index is carried as an
//! index. A picked face is carried by what it is: it stays selected when the new file has a
//! face of **exactly the same triangles** (every vertex bit for bit, in the part's placement;
//! their order within the face and the corner a triangle starts at do not matter), and its
//! entry becomes that face's entry in the new file. An edge is carried the same way, by the
//! chain of its vertices, in either direction. There is no tolerance: a face that moved, grew
//! or was tessellated differently is not the same face. The old file's faces are read from the
//! old path while it still holds the recorded bytes, else from the session's kept import
//! (`crate::parts_cache`: the file was overwritten in place); when neither has them, no face
//! is carried.
//!
//! Every picked face or edge that is not carried is a `face_lost` warning at its entry, naming
//! the operation and the face, and leaves the selection. An operation left with no entry at
//! all is switched off and selects `all`, with a `selection_lost` warning: it cuts nothing
//! until it is switched on again, and what it then cuts is the user's to choose. A pocket, a
//! chamfer and a thread on a 3D part read only picked faces, so `all` is no selection for
//! them (D171): such an operation is switched off and keeps the entries it had, which count
//! in the old file; the validator accepts that on a switched-off operation only
//! (`pathcraft_job::stale_selection`, a `selection_stale` warning wherever the job is opened
//! or validated), so it cannot be switched on until its faces are chosen again. Nothing is
//! dropped without its warning (golden rule 2).
//!
//! **A drawing's `curves` and `regions`** carry no check value in the job, and are carried the
//! same way when the file's bytes differ: a selected curve stays when the new drawing has
//! exactly one curve equal to it (the same vertices and bulges in the same order, as
//! imported and placed), under that curve's index there; a selected region stays when the new
//! drawing has exactly one region with the same outer curve and holes. Every other entry is a
//! `curve_lost` warning naming the operation and the curve or region and leaves the
//! selection; an operation left with none is switched off and selects `all`, as above. A
//! drawing whose closed curves cross bounds no regions, so none is carried from or into it.
//!
//! A drawing replaces a drawing and a 3D model a 3D model; the other way round the operations
//! would read a part of another kind.
//!
//! Source: none (an exact comparison; no published algorithm).

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::Severity;
use crate::code;
use crate::commands::edit::EditResult;
use crate::commands::part::part_format;
use crate::edit::PatchOp;
use crate::faces::Faces;
use crate::load::LoadedPart;
use crate::load::PartGeom;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Job;
use pathcraft_job::OpKind;
use pathcraft_job::Part;
use pathcraft_job::PartFormat;
use pathcraft_job::Selection;
use pathcraft_job::Units;
use pathcraft_mesh::Mesh;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub struct Replace;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplaceParams {
    /// The part's id. Default: the job's only part.
    #[serde(default)]
    pub part: Option<String>,
    /// The file the part reads from now on, as the job's `source.path` holds it: absolute, or
    /// relative to the job file. The extension names the format.
    pub path: String,
    /// The file's units. Default: the part's `units_in_file` as it is; a file that states
    /// other units is then an error naming them.
    #[serde(default)]
    pub units_in_file: Option<Units>,
    /// What the change does, for the history. Default: "part <id>: file <path>".
    #[serde(default)]
    pub summary: Option<String>,
}

fn param(pointer: &str) -> Location {
    Location::Param {
        pointer: pointer.to_owned(),
    }
}

fn is_drawing(format: PartFormat) -> bool {
    matches!(format, PartFormat::Dxf | PartFormat::Svg)
}

/// A triangle as its vertices' bits, starting at its smallest corner (the winding kept).
type Tri = [[u64; 3]; 3];

fn tri_key(mesh: &Mesh, triangle: usize) -> Option<Tri> {
    let t = mesh.triangle(triangle)?;
    let v = t.map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]);
    let [a, b, c] = v;
    Some(if a <= b && a <= c {
        [a, b, c]
    } else if b <= c {
        [b, c, a]
    } else {
        [c, a, b]
    })
}

/// A face as its triangles, sorted: what makes two faces the same face. `None` for a face
/// without triangles (nothing to know it by) or with one past the mesh.
fn face_key(mesh: &Mesh, triangles: &[usize]) -> Option<Vec<Tri>> {
    if triangles.is_empty() {
        return None;
    }
    let mut key = triangles
        .iter()
        .map(|&t| tri_key(mesh, t))
        .collect::<Option<Vec<Tri>>>()?;
    key.sort_unstable();
    Some(key)
}

/// An edge as the chain of its vertices' bits, in the direction that sorts first.
fn edge_key(mesh: &Mesh, vertices: &[u32]) -> Option<Vec<[u64; 3]>> {
    if vertices.len() < 2 {
        return None;
    }
    let chain = vertices
        .iter()
        .map(|&v| {
            let p = mesh.vertices().get(usize::try_from(v).ok()?)?;
            Some([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
        })
        .collect::<Option<Vec<[u64; 3]>>>()?;
    let back: Vec<[u64; 3]> = chain.iter().rev().copied().collect();
    Some(chain.min(back))
}

fn solid(p: &LoadedPart) -> Option<(&Mesh, &Faces)> {
    match &p.geom {
        PartGeom::Solid(m) => Some((m, &p.faces)),
        PartGeom::Drawing { .. } => None,
    }
}

/// The entries of the new file's faces by what they are; a face that another has the same
/// triangles as names nothing (it cannot be told from its twin).
fn face_entries(new: &LoadedPart, thread: bool) -> BTreeMap<Vec<Tri>, Option<u32>> {
    let mut by_key = BTreeMap::new();
    let Some((mesh, faces)) = solid(new) else {
        return by_key;
    };
    for (entry, triangles) in faces.nameable(thread) {
        let (Some(key), Ok(entry)) = (face_key(mesh, &triangles), u32::try_from(entry)) else {
            continue;
        };
        by_key
            .entry(key)
            .and_modify(|e| *e = None)
            .or_insert(Some(entry));
    }
    by_key
}

fn edge_entries(new: &LoadedPart) -> BTreeMap<Vec<[u64; 3]>, Option<u32>> {
    let mut by_key = BTreeMap::new();
    let Some((mesh, faces)) = solid(new) else {
        return by_key;
    };
    for (i, edge) in faces.edges().iter().enumerate() {
        let (Some(key), Ok(entry)) = (edge_key(mesh, &edge.vertices), u32::try_from(i)) else {
            continue;
        };
        by_key
            .entry(key)
            .and_modify(|e| *e = None)
            .or_insert(Some(entry));
    }
    by_key
}

/// The part's old file as the job recorded it: read from its path while that still holds the
/// recorded bytes, else the session's kept import of them.
fn old_part(
    ctx: &Ctx,
    loaded: &crate::load::Loaded,
    index: usize,
    part: &Part,
) -> Option<LoadedPart> {
    if let Ok(p) = crate::load::load_part_with_faces(ctx, loaded, index, part, true) {
        return Some(p);
    }
    let path = crate::load::sibling(loaded.path.as_deref(), &part.source.path);
    let key = crate::parts_cache::Key::of(&path, &part.source.sha256, part);
    let (geom, faces, diagnostics) = ctx.session.part_cache.get(&key)?;
    Some(LoadedPart {
        geom,
        faces,
        sha256: part.source.sha256.clone(),
        diagnostics,
    })
}

/// What a revised file does to the selections on the part: the patch, and the warnings.
struct Carried {
    ops: Vec<PatchOp>,
    diagnostics: Vec<Diagnostic>,
    /// Faces and edges carried into the new file.
    kept: usize,
}

/// A drawing's curves, as placed.
fn drawing(p: &LoadedPart) -> Option<&[Polyline]> {
    match &p.geom {
        PartGeom::Drawing { curves, .. } => Some(curves),
        PartGeom::Solid(_) => None,
    }
}

/// A drawing's regions as a `regions` selection counts them (`strategy::planar`): the even-odd
/// regions of its closed curves, in the order of their outer curves. None when the closed
/// curves bound no regions (they cross or touch).
fn drawing_regions(curves: &[Polyline]) -> Vec<Region> {
    let loops: Vec<Polyline> = curves.iter().filter(|c| c.is_closed()).cloned().collect();
    regions_from_loops(&loops).unwrap_or_default()
}

/// The index in `new` of the one item equal to `old[entry]`; `None` when `old` has no such
/// entry or `new` has none or several equal to it (twins cannot be told apart).
fn same_item<T: PartialEq>(old: &[T], new: &[T], entry: u32) -> Option<u32> {
    let item = old.get(usize::try_from(entry).ok()?)?;
    let mut found = new.iter().enumerate().filter(|(_, n)| *n == item);
    let (index, _) = found.next()?;
    if found.next().is_some() {
        return None;
    }
    u32::try_from(index).ok()
}

/// Carries the selections on `part` that count in its old file into the new one (module
/// docs): `faces` and `edges` of a 3D part, `curves` and `regions` of a drawing.
fn carry(job: &Job, part: &Part, old: Option<&LoadedPart>, new: &LoadedPart) -> Carried {
    let mut out = Carried {
        ops: Vec::new(),
        diagnostics: Vec::new(),
        kept: 0,
    };
    let only = match job.parts.as_slice() {
        [p] => Some(p.id.as_str()),
        _ => None,
    };
    let mut plain = None;
    let mut threads = None;
    let mut edges = None;
    let mut regions: Option<(Vec<Region>, Vec<Region>)> = None;
    for (s, setup) in job.setups.iter().enumerate() {
        for (o, op) in setup.operations.iter().enumerate() {
            if op.geometry.part.as_deref().or(only) != Some(part.id.as_str()) {
                continue;
            }
            let geo = format!("/setups/{s}/operations/{o}/geometry");
            let thread = matches!(op.kind, OpKind::Thread(_));
            let (key, one, entries) = match &op.geometry.select {
                Selection::Faces(f) => ("faces", "face", f),
                Selection::Edges(e) => ("edges", "edge", e),
                Selection::Curves(c) => ("curves", "curve", c),
                Selection::Regions(r) => ("regions", "region", r),
                Selection::All => continue,
            };
            let on_solid = matches!(key, "faces" | "edges");
            // A face selection that counts in another file than the part's was stale before.
            if on_solid && op.geometry.faces_sha256.as_deref() != Some(part.source.sha256.as_str())
            {
                continue;
            }
            let mut kept = Vec::new();
            let mut lost = Vec::new();
            for (i, &entry) in entries.iter().enumerate() {
                let at = usize::try_from(entry).ok();
                let carried = match key {
                    "curves" => old
                        .and_then(drawing)
                        .zip(drawing(new))
                        .and_then(|(was, now)| same_item(was, now, entry)),
                    "regions" => old
                        .and_then(drawing)
                        .zip(drawing(new))
                        .and_then(|(was, now)| {
                            let (was, now) = regions.get_or_insert_with(|| {
                                (drawing_regions(was), drawing_regions(now))
                            });
                            same_item(was, now, entry)
                        }),
                    _ => old.and_then(solid).and_then(|(mesh, faces)| {
                        if key == "edges" {
                            let k = edge_key(mesh, &faces.edges().get(at?)?.vertices)?;
                            let map = edges.get_or_insert_with(|| edge_entries(new));
                            return *map.get(&k)?;
                        }
                        let (_, triangles) = if thread {
                            faces.named_for_thread(at?)?
                        } else {
                            faces.named(at?)?
                        };
                        let k = face_key(mesh, &triangles)?;
                        let map = if thread {
                            threads.get_or_insert_with(|| face_entries(new, true))
                        } else {
                            plain.get_or_insert_with(|| face_entries(new, false))
                        };
                        *map.get(&k)?
                    }),
                };
                match carried {
                    Some(e) if !kept.contains(&e) => kept.push(e),
                    _ => lost.push((i, entry)),
                }
            }
            out.kept = out.kept.saturating_add(kept.len());
            let why = if old.is_some() {
                "the new file has no such"
            } else {
                "the old file is not there to compare, so the new file is not known to have this"
            };
            for &(i, entry) in &lost {
                out.diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    if on_solid {
                        code::FACE_LOST
                    } else {
                        code::CURVE_LOST
                    },
                    format!(
                        "operation {} loses {one} {entry} of part `{}`: {why} {one}; choose it \
                         again in the new file if the operation still needs it",
                        op.id, part.id
                    ),
                    Some(Location::Job {
                        pointer: format!("{geo}/select/{key}/{i}"),
                        at: None,
                    }),
                ));
            }
            if lost.is_empty() && &kept == entries {
                // Every entry is what it was, where it was: nothing to write for a drawing; a
                // 3D part's selection still takes the new file's check value.
                if on_solid {
                    out.ops.push(PatchOp::Add {
                        path: format!("{geo}/faces_sha256"),
                        value: json!(new.sha256),
                    });
                }
                continue;
            }
            // A pocket, chamfer or thread on a 3D part reads only picked faces: `all` is no
            // selection for it. It stays switched off with the entries it had, which count in
            // the old file; the validator lets a switched-off operation keep them, and
            // switching it on is refused until they are chosen again (D171).
            let keeps_stale = on_solid
                && matches!(
                    op.kind,
                    OpKind::Pocket(_) | OpKind::Chamfer(_) | OpKind::Thread(_)
                );
            if kept.is_empty() && keeps_stale {
                out.diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    code::SELECTION_LOST,
                    format!(
                        "operation {} keeps none of its {key} of part `{}`, so it is switched \
                         off; its selection still names the old file's {key}, and it cannot be \
                         switched on until its {key} are chosen again in the new file",
                        op.id, part.id
                    ),
                    Some(Location::Job {
                        pointer: format!("{geo}/select"),
                        at: None,
                    }),
                ));
                out.ops.push(PatchOp::Add {
                    path: format!("/setups/{s}/operations/{o}/enabled"),
                    value: json!(false),
                });
            } else if kept.is_empty() {
                out.diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    code::SELECTION_LOST,
                    format!(
                        "operation {} keeps none of its {key} of part `{}`, so it is switched \
                         off and selects all of the part; choose its {key} again in the new \
                         file, then switch it on",
                        op.id, part.id
                    ),
                    Some(Location::Job {
                        pointer: format!("{geo}/select"),
                        at: None,
                    }),
                ));
                out.ops.push(PatchOp::Add {
                    path: format!("{geo}/select"),
                    value: json!("all"),
                });
                if on_solid {
                    out.ops.push(PatchOp::Remove {
                        path: format!("{geo}/faces_sha256"),
                    });
                }
                out.ops.push(PatchOp::Add {
                    path: format!("/setups/{s}/operations/{o}/enabled"),
                    value: json!(false),
                });
            } else {
                out.ops.push(PatchOp::Add {
                    path: format!("{geo}/select"),
                    value: json!({ key: kept }),
                });
                if on_solid {
                    out.ops.push(PatchOp::Add {
                        path: format!("{geo}/faces_sha256"),
                        value: json!(new.sha256),
                    });
                }
            }
        }
    }
    out
}

impl Command for Replace {
    const ID: &'static str = "part.replace";
    type Params = ReplaceParams;
    type Output = EditResult;

    fn docs() -> CommandDocs {
        let open = crate::commands::edit::open_example;
        CommandDocs {
            summary: "Point a part of the open job at another file, a moved or a revised one, \
                      keeping the job's references to the part; one undo step."
                .into(),
            body: "The part keeps its id, placement, anchor and nesting instances, and the \
                   operations that name it stay as they are. A moved file (the same content) \
                   changes `source.path` alone. A revised file also changes `source.sha256`, \
                   and with it the file that `faces` and `edges` selections on the part count \
                   in: a picked face or edge is carried into the new file only when the new \
                   file has one of exactly the same triangles (or vertex chain), under that \
                   one's index there; an index is never read in another file. Every picked \
                   face or edge not carried is a `face_lost` warning at its entry and leaves \
                   the selection. An operation that keeps none is switched off and selects \
                   `all` (`selection_lost`): choose its faces again, then switch it on; a \
                   pocket, chamfer or thread on a 3D part, which cannot select `all`, is \
                   switched off with its old entries and cannot be switched on until its \
                   faces are chosen again (`selection_stale`). The \
                   old file is compared from its old path, or from this session's kept import \
                   when it was overwritten in place; without either no face is carried. A \
                   drawing's `curves` and `regions` are carried the same way (the same curve; \
                   the same outer curve and holes), `curve_lost` naming each one that is not. \
                   The part is read in its own `units_in_file` unless `units_in_file` is \
                   given.\n\n\
                   Errors: `no_open_job`; `unknown_reference` for a part the job does not \
                   have; `unsupported` for an extension no import reads, and for a drawing in \
                   place of a 3D model or the reverse; `io` and `import_failed` when the file \
                   cannot be read; `invalid_job` when the job would not be valid with it. \
                   Nothing changes on an error."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    title: "A file that is not there".into(),
                    before: open(),
                    params: json!({ "part": "block", "path": "no/such/part.stl" }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example {
                    title: "A drawing in place of a 3D model".into(),
                    before: open(),
                    params: json!({ "path": "plate.dxf" }),
                    expect: Expect::Error(code::UNSUPPORTED.into()),
                },
                Example {
                    title: "An unknown part".into(),
                    before: open(),
                    params: json!({ "part": "lid", "path": "lid.stl" }),
                    expect: Expect::Error(code::UNKNOWN_REFERENCE.into()),
                },
                Example {
                    title: "No job is open".into(),
                    before: vec![],
                    params: json!({ "path": "part.stl" }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: ReplaceParams) -> Result<Output<EditResult>, CommandError> {
        let loaded = crate::load::load_job(
            ctx,
            &crate::load::JobSource {
                session: true,
                ..Default::default()
            },
        )?;
        let job = &loaded.job;
        let index = match &p.part {
            Some(id) => job.parts.iter().position(|q| &q.id == id).ok_or_else(|| {
                CommandError::new(
                    code::UNKNOWN_REFERENCE,
                    format!("no part `{id}` in the job"),
                )
                .at(param("/part"))
            })?,
            None if job.parts.len() == 1 => 0,
            None => {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    format!(
                        "the job has {} parts; name one with `part`",
                        job.parts.len()
                    ),
                )
                .at(param("/part")));
            }
        };
        let part = job
            .parts
            .get(index)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no part"))?;
        let Some(format) = part_format(&p.path) else {
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "{}: the extension names no format a part is read from (stl, step, stp, \
                     3mf, dxf, svg, in any case)",
                    p.path
                ),
            )
            .at(param("/path")));
        };
        if is_drawing(format) != is_drawing(part.source.format) {
            let (is, new) = if is_drawing(format) {
                ("a 3D model", "a drawing")
            } else {
                ("a drawing", "a 3D model")
            };
            return Err(CommandError::new(
                code::UNSUPPORTED,
                format!(
                    "part `{}` is {is} and {} is {new}: its operations would read a part of \
                     another kind; import the file as a part of its own",
                    part.id, p.path
                ),
            )
            .at(param("/path")));
        }
        let mut new_part = part.clone();
        new_part.source.path.clone_from(&p.path);
        new_part.source.format = format;
        if let Some(u) = p.units_in_file {
            new_part.units_in_file = u;
        }
        let resolved = crate::load::sibling(loaded.path.as_deref(), &p.path);
        let bytes = ctx.read(&resolved).map_err(|e| e.at(param("/path")))?;
        new_part.source.sha256 = crate::sha256::hex(&bytes);
        drop(bytes);
        let base = format!("/parts/{index}");
        let mut ops = vec![PatchOp::Add {
            path: format!("{base}/source/path"),
            value: json!(p.path),
        }];
        let mut diagnostics = Vec::new();
        let moved = new_part.source.sha256 == part.source.sha256
            && format == part.source.format
            && new_part.units_in_file == part.units_in_file;
        if !moved {
            // The new file reads, in the part's units and placement, before anything changes.
            let new = crate::load::load_part_with_faces(ctx, &loaded, index, &new_part, true)?;
            ctx.checkpoint()?;
            let old = old_part(ctx, &loaded, index, part);
            let carried = carry(job, part, old.as_ref(), &new);
            ops.push(PatchOp::Add {
                path: format!("{base}/source/sha256"),
                value: json!(new_part.source.sha256),
            });
            ops.push(PatchOp::Add {
                path: format!("{base}/source/format"),
                value: serde_json::to_value(format).map_err(|e| {
                    CommandError::new(code::INVALID_PARAMS, format!("the format: {e}"))
                })?,
            });
            ops.push(PatchOp::Add {
                path: format!("{base}/units_in_file"),
                value: serde_json::to_value(new_part.units_in_file).map_err(|e| {
                    CommandError::new(code::INVALID_PARAMS, format!("the units: {e}"))
                })?,
            });
            ops.extend(carried.ops);
            diagnostics.extend(new.diagnostics);
            if carried.kept > 0 {
                diagnostics.push(Diagnostic::new(
                    Severity::Info,
                    code::FACES_CARRIED,
                    format!(
                        "{} selected face(s), edge(s), curve(s) and region(s) of part `{}` \
                         are in the new file unchanged and stay selected",
                        carried.kept, part.id
                    ),
                    Some(Location::Job {
                        pointer: format!("{base}/source"),
                        at: None,
                    }),
                ));
            }
            diagnostics.extend(carried.diagnostics);
        }
        let new = crate::commands::edit::apply_and_validate(ctx, &ops, "/path")?;
        let summary = p
            .summary
            .unwrap_or_else(|| format!("part {}: file {}", part.id, p.path));
        let mut out = crate::commands::edit::commit(ctx, new, Self::ID, summary, None)?;
        out.diagnostics.extend(diagnostics);
        Ok(out)
    }
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
