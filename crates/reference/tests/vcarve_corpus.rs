//! The corpus V-carvings (`22-vcarve-letters` to `32-vcarve-flat-drawing`, M5.7 and M5.8)
//! judged against the part `pathcraft-reference` derives from their jobs (M5.37), not against
//! their hand-built `verify_part` (`carved_plate` in the engine's corpus tests, `part.stl`):
//! their golden programs pass, the derived shape agrees with the model, and injected faults (a
//! wall cut past the outline, a floor too deep) are caught at their line.

#[path = "../../../oracle/tests/common/mod.rs"]
mod common;

use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_job::Job;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_reference::PartView;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

const CARVINGS: [&str; 4] = [
    "22-vcarve-letters",
    "30-vcarve-flat-letters",
    "31-vcarve-sharp-drawing",
    "32-vcarve-flat-drawing",
];

/// The closed LWPOLYLINEs of a DXF (the corpus drawings have straight edges only).
fn dxf_loops(text: &str) -> Vec<Vec<Vec2>> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut loops = Vec::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        if lines[i] == "0" && lines[i + 1] == "LWPOLYLINE" {
            let mut pts = Vec::new();
            let mut x = None;
            i += 2;
            while i + 1 < lines.len() && lines[i] != "0" {
                let (code, value) = (lines[i], lines[i + 1]);
                match code {
                    "10" => x = Some(value.parse::<f64>().unwrap()),
                    "20" => pts.push(Vec2::new(x.take().unwrap(), value.parse().unwrap())),
                    "42" => assert_eq!(value.parse::<f64>().unwrap(), 0.0, "straight edges only"),
                    _ => {}
                }
                i += 2;
            }
            loops.push(pts);
        } else {
            i += 1;
        }
    }
    loops
}

/// A binary STL.
fn stl(bytes: &[u8]) -> Vec<[Vec3; 3]> {
    let n = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    let f = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as f64;
    (0..n)
        .map(|t| {
            let o = 84 + 50 * t + 12;
            [0, 1, 2].map(|k| Vec3::new(f(o + 12 * k), f(o + 12 * k + 4), f(o + 12 * k + 8)))
        })
        .collect()
}

/// A corpus V-carving: its job, its WCS origin, its stock in the WCS, its drawing in the WCS,
/// its `verify_part` model in the WCS, its programs in run order and its verify input.
struct Carving {
    job: Job,
    stock: Aabb3,
    curves: Vec<Polyline>,
    model: Vec<[Vec3; 3]>,
    files: Vec<ProgramFile>,
    input: VerifyInput,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every machine of the library, by id.
fn machines() -> BTreeMap<String, pathcraft_job::Machine> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(repo().join("machines")).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_some_and(|x| x == "json") {
            let m =
                pathcraft_job::Machine::from_json(&std::fs::read_to_string(path).unwrap()).unwrap();
            out.insert(m.id.clone(), m);
        }
    }
    out
}

/// The program files of a corpus job: `expected.nc`, or `expected.T<n>.nc` for each tool.
fn corpus_files(golden: &Path) -> Vec<ProgramFile> {
    let mut names: Vec<String> = std::fs::read_dir(golden)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("expected") && n.ends_with(".nc"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| ProgramFile {
            text: std::fs::read(golden.join(&n)).unwrap(),
            tool: n
                .strip_prefix("expected.T")
                .and_then(|t| t.strip_suffix(".nc"))
                .map(|t| t.parse().unwrap()),
            name: n,
        })
        .collect()
}

fn load(name: &str) -> Carving {
    let dir = repo().join("corpus").join(name);
    let machines = machines();
    let job = Job::from_json(
        &std::fs::read_to_string(dir.join("job.json")).unwrap(),
        &machines,
    )
    .unwrap();
    let setup = &job.setups[0];
    let pathcraft_job::StockShape::Box { min, max } = setup.stock.shape else {
        panic!("{name}: box stock")
    };
    let (min, max) = (
        Vec3::new(min[0], min[1], min[2]),
        Vec3::new(max[0], max[1], max[2]),
    );
    let pick = |s: pathcraft_job::Side, lo: f64, hi: f64| match s {
        pathcraft_job::Side::Min => lo,
        pathcraft_job::Side::Max => hi,
    };
    let origin = match &setup.wcs.origin {
        pathcraft_job::WcsOrigin::StockCorner { x, y, z } => Vec3::new(
            pick(*x, min.x, max.x),
            pick(*y, min.y, max.y),
            match z {
                pathcraft_job::Face::Top => max.z,
                pathcraft_job::Face::Bottom => min.z,
            },
        ),
        o => panic!("{name}: WCS origin {o:?}"),
    };
    let (smin, smax) = (min - origin, max - origin);
    let mut input = common::input(common::box_mesh(smin, smax), smin, smax);
    input.start = Vec3::new(smin.x, smin.y, smax.z + 50.0);
    input.tools = job
        .tools
        .iter()
        .map(|t| (t.tool.number, t.tool.clone()))
        .collect();
    let pathcraft_job::MachineSel::Ref { id } = &job.machine else {
        panic!("{name}: machine by reference")
    };
    input.dialect = match machines[id].controller.dialect.as_str() {
        "grbl" => pathcraft_gcode::Profile::grbl_1_1(),
        d => pathcraft_gcode::Profile::for_dialect(d)
            .unwrap_or_else(|| panic!("{name}: no reader profile for dialect {d}")),
    }
    // The machine's stated arc tolerance, as the engine sets it (D94, D112).
    .with_arc_tolerance(machines[id].controller.arc_tolerance_mm);
    let part = |id: &str| job.parts.iter().find(|p| p.id == id).unwrap();
    let drawing = part(setup.operations[0].geometry.part.as_deref().unwrap());
    let tf = drawing.transform;
    let curves = dxf_loops(&std::fs::read_to_string(dir.join(&drawing.source.path)).unwrap())
        .into_iter()
        .map(|pts| {
            let vs = pts
                .into_iter()
                .map(|p| {
                    Vertex::line(Vec2::new(
                        tf[0][0] * p.x + tf[0][1] * p.y + tf[0][3] - origin.x,
                        tf[1][0] * p.x + tf[1][1] * p.y + tf[1][3] - origin.y,
                    ))
                })
                .collect();
            Polyline::new(vs, true).unwrap()
        })
        .collect();
    let model_part = part(setup.verify_part.as_deref().unwrap());
    assert_eq!(
        model_part.transform,
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ],
        "{name}: the model is placed as is"
    );
    let model = stl(&std::fs::read(dir.join(&model_part.source.path)).unwrap())
        .into_iter()
        .map(|t| t.map(|p| p - origin))
        .collect();
    // The programs in the order their tools first run.
    let mut order: Vec<u32> = Vec::new();
    for op in &setup.operations {
        let n = job
            .tools
            .iter()
            .find(|t| t.id == op.tool)
            .unwrap()
            .tool
            .number;
        if !order.contains(&n) {
            order.push(n);
        }
    }
    let mut files = corpus_files(&repo().join("tests/golden").join(name));
    files.sort_by_key(|f| {
        f.tool
            .map_or(0, |t| order.iter().position(|&n| n == t).unwrap())
    });
    Carving {
        stock: Aabb3 {
            min: smin,
            max: smax,
        },
        job,
        curves,
        model,
        files,
        input,
    }
}

fn derived(c: &Carving) -> Mesh {
    let top = c.stock.max.z;
    let view = |_: &str| {
        Some(PartView {
            curves: Some(c.curves.as_slice()),
            top,
            solid: None,
        })
    };
    let cuts = pathcraft_reference::setup_cuts(&c.job, 0, &view).unwrap();
    pathcraft_reference::derive::derived_part(c.stock, &cuts).unwrap()
}

/// The top surface of a set of triangles, by a bucket grid.
struct Surface {
    tris: Vec<[Vec3; 3]>,
    grid: BTreeMap<(i64, i64), Vec<usize>>,
}

const BUCKET: f64 = 1.0;

impl Surface {
    fn new(tris: Vec<[Vec3; 3]>) -> Self {
        let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        for (i, t) in tris.iter().enumerate() {
            let (x0, x1) = (
                t.iter().map(|p| p.x).fold(f64::MAX, f64::min),
                t.iter().map(|p| p.x).fold(f64::MIN, f64::max),
            );
            let (y0, y1) = (
                t.iter().map(|p| p.y).fold(f64::MAX, f64::min),
                t.iter().map(|p| p.y).fold(f64::MIN, f64::max),
            );
            for gx in (x0 / BUCKET).floor() as i64..=(x1 / BUCKET).floor() as i64 {
                for gy in (y0 / BUCKET).floor() as i64..=(y1 / BUCKET).floor() as i64 {
                    grid.entry((gx, gy)).or_default().push(i);
                }
            }
        }
        Surface { tris, grid }
    }

    fn top(&self, x: f64, y: f64) -> Option<f64> {
        let key = ((x / BUCKET).floor() as i64, (y / BUCKET).floor() as i64);
        let mut best: Option<f64> = None;
        for &i in self.grid.get(&key)? {
            let [a, b, c] = self.tris[i];
            let d = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if d.abs() < 1e-14 {
                continue;
            }
            let l1 = ((b.x - x) * (c.y - y) - (b.y - y) * (c.x - x)) / d;
            let l2 = ((c.x - x) * (a.y - y) - (c.y - y) * (a.x - x)) / d;
            let l3 = 1.0 - l1 - l2;
            if l1 >= -1e-12 && l2 >= -1e-12 && l3 >= -1e-12 {
                let z = l1 * a.z + l2 * b.z + l3 * c.z;
                best = Some(best.map_or(z, |w: f64| w.max(z)));
            }
        }
        best
    }
}

/// The largest height of the derived part above the model and below it, at points 0.05 mm
/// apart off the drawing's lattice, inside the stock by 0.1 mm.
fn agreement(c: &Carving, mesh: &Mesh) -> (f64, f64) {
    let ours = Surface::new(mesh.iter_triangles().collect());
    let model = Surface::new(c.model.clone());
    let (lo, hi) = (c.stock.min, c.stock.max);
    let step = 0.05;
    let (nx, ny) = (
        ((hi.x - lo.x - 0.2) / step) as usize,
        ((hi.y - lo.y - 0.2) / step) as usize,
    );
    let (mut above, mut below) = (0.0f64, 0.0f64);
    for i in 0..=nx {
        for j in 0..=ny {
            let x = lo.x + 0.1 + step * i as f64 + 0.0137;
            let y = lo.y + 0.1 + step * j as f64 + 0.0071;
            let (Some(a), Some(b)) = (ours.top(x, y), model.top(x, y)) else {
                continue;
            };
            above = above.max(a - b);
            below = below.max(b - a);
        }
    }
    (above, below)
}

/// How far (mm) the derived part may stand above or below a corpus carving's `carved_plate`
/// model. The owner's value (D79, issue #397, 2026-12-06): twice the cone facets' tolerance
/// (`CONE_FACET_TOL`), within which both models follow the true cone; measured agreement is at
/// most 0.000975 mm.
const AGREEMENT_MM: f64 = 0.002;

fn agrees(above: f64, below: f64) -> bool {
    above <= AGREEMENT_MM && below <= AGREEMENT_MM
}

fn judge(name: &str) {
    let c = load(name);
    let mesh = derived(&c);
    assert_eq!(pathcraft_oracle::solid::first_open_edge(&mesh), None);
    let (above, below) = agreement(&c, &mesh);
    eprintln!(
        "{name}: derived part {} triangles; above the model by at most {above:.6} mm, below it by at most {below:.6} mm",
        mesh.triangle_count()
    );
    assert!(agrees(above, below), "{name}: {above} above, {below} below");
    // Judged against the derived part exactly as against the model: the same verdict and
    // the same findings at the same places.
    let run = |part: Mesh| {
        let mut input = c.input.clone();
        input.part = part;
        pathcraft_oracle::verify_sequence(&c.files, &input)
    };
    let (ours, theirs) = (run(mesh), run(model_mesh(&c)));
    let key = |r: &pathcraft_oracle::Report| {
        r.findings
            .iter()
            .map(|f| {
                (
                    f.code,
                    f.file,
                    f.line,
                    f.at.map(|p| p.map(|x| (x * 1e3).round() as i64)),
                )
            })
            .collect::<Vec<_>>()
    };
    assert!(ours.pass, "{name}: {:?}", common::blocks(&ours));
    assert_eq!(ours.count(code::GOUGE), 0, "{name}");
    assert_eq!(key(&ours), key(&theirs), "{name}");
    eprintln!(
        "{name}: against the derived part as against the model: pass, {} findings, max leftover {} mm (model {} mm)",
        ours.findings.len(),
        ours.metrics.max_leftover_mm,
        theirs.metrics.max_leftover_mm
    );
}

#[test]
fn corpus_22_passes_against_the_derived_part() {
    judge(CARVINGS[0]);
}

#[test]
fn corpus_30_passes_against_the_derived_part() {
    judge(CARVINGS[1]);
}

#[test]
fn corpus_31_passes_against_the_derived_part() {
    judge(CARVINGS[2]);
}

#[test]
fn corpus_32_passes_against_the_derived_part() {
    judge(CARVINGS[3]);
}

/// The program with the first line of the file for tool `tool` that `pick` accepts replaced by
/// what `pick` returns for it, and that line's 1-based number. The fixture finds its line by
/// content, so a program the generator writes differently keeps its injection.
fn inject(
    files: &[ProgramFile],
    tool: Option<u32>,
    pick: &dyn Fn(&str) -> Option<String>,
) -> (Vec<ProgramFile>, usize) {
    let mut at = None;
    let out = files
        .iter()
        .map(|f| {
            if f.tool != tool {
                return f.clone();
            }
            let text = String::from_utf8(f.text.clone()).unwrap();
            let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
            let (k, with) = lines
                .iter()
                .enumerate()
                .find_map(|(k, l)| pick(l).map(|w| (k, w)))
                .unwrap_or_else(|| panic!("{}: no line to inject into", f.name));
            lines[k] = with;
            at = Some(k + 1);
            ProgramFile {
                text: (lines.join("\n") + "\n").into_bytes(),
                ..f.clone()
            }
        })
        .collect();
    (out, at.unwrap())
}

/// A feed move's line with its Z word replaced.
type WithZ<'a> = Box<dyn Fn(f64) -> String + 'a>;

/// The Z word of a feed move, and the line with it replaced by `z`.
fn feed_z(line: &str) -> Option<(f64, WithZ<'_>)> {
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.first() != Some(&"G1") {
        return None;
    }
    let k = words.iter().position(|w| w.starts_with('Z'))?;
    let z: f64 = words[k][1..].parse().ok()?;
    Some((
        z,
        Box::new(move |nz: f64| {
            let mut w: Vec<String> = words.iter().map(|s| s.to_string()).collect();
            w[k] = format!("Z{nz:.3}");
            w.join(" ")
        }),
    ))
}

fn first_gouge(c: &Carving, files: &[ProgramFile]) -> (usize, usize) {
    let mut input = c.input.clone();
    input.part = derived(c);
    let r = pathcraft_oracle::verify_sequence(files, &input);
    assert!(!r.pass);
    r.with_code(code::GOUGE)
        .map(|g| (g.file, g.line))
        .min()
        .unwrap_or_else(|| panic!("no gouge: {:?}", common::blocks(&r)))
}

#[test]
fn a_wall_cut_past_the_outline_is_a_gouge_at_its_line() {
    // 0.3 mm deeper on the letters' centre line: the 60° bit's flanks cut 0.17 mm past both
    // walls. The line is the first feed move across X and Y at least 2.7 mm deep.
    let c = load("22-vcarve-letters");
    let (files, line) = inject(&c.files, None, &|l| {
        let (z, with) = feed_z(l)?;
        (l.contains('X') && l.contains('Y') && z <= -2.7).then(|| with(z - 0.3))
    });
    assert_eq!(first_gouge(&c, &files), (0, line));
}

#[test]
fn a_floor_too_deep_is_a_gouge_at_its_line() {
    // The V-bit 0.2 mm below the flat floor at −2: the first plunge to the floor (`G1 Z-2`).
    let c = load("32-vcarve-flat-drawing");
    let file = c.files.iter().position(|f| f.tool == Some(1)).unwrap();
    let (files, line) = inject(&c.files, Some(1), &|l| {
        (l.trim() == "G1 Z-2").then(|| "G1 Z-2.2".to_owned())
    });
    assert_eq!(first_gouge(&c, &files), (file, line));
}

/// The `verify_part` model as a mesh, its corners welded (the STL repeats them bit for bit).
fn model_mesh(c: &Carving) -> Mesh {
    let mut ids: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    let mut verts = Vec::new();
    let tris = c
        .model
        .iter()
        .map(|t| {
            t.map(|p| {
                *ids.entry([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
                    .or_insert_with(|| {
                        verts.push(p);
                        verts.len() as u32 - 1
                    })
            })
        })
        .collect();
    Mesh::new(verts, tris).unwrap()
}

/// The model's triangles moved by `dz` along the tool axis.
fn lifted(c: &Carving, dz: f64) -> Carving {
    Carving {
        model: c
            .model
            .iter()
            .map(|t| t.map(|p| p + Vec3::new(0.0, 0.0, dz)))
            .collect(),
        job: c.job.clone(),
        stock: c.stock,
        curves: c.curves.clone(),
        files: c.files.clone(),
        input: c.input.clone(),
    }
}

#[test]
fn a_disagreement_just_past_the_bound_fails() {
    // The model moved 0.0021 mm down or up: the derived part stands that much (and its own
    // measured difference) above or below it, just past the owner's 0.002 mm.
    let c = load("22-vcarve-letters");
    let mesh = derived(&c);
    let (above, below) = agreement(&c, &mesh);
    assert!(agrees(above, below));
    for dz in [-0.0021, 0.0021] {
        let (a, b) = agreement(&lifted(&c, dz), &mesh);
        assert!(!agrees(a, b), "moved {dz}: {a} above, {b} below");
    }
}
