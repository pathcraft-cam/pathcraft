//! 3MF import: packages built in code (stored and deflated entries, Zip64), the core model
//! (meshes, components, build transforms, units), ignored content, errors and hostile input.

use pathcraft_geom::Vec3;
use pathcraft_import::threemf::ImportReport;
use pathcraft_import::threemf::Level;
use pathcraft_import::threemf::Limits;
use pathcraft_import::threemf::ThreeMfError;
use pathcraft_import::threemf::Unit;
use pathcraft_import::threemf::ZipError;
use pathcraft_import::threemf::read;
use pathcraft_mesh::Mesh;
use pathcraft_mesh::stl;
use pathcraft_mesh::stl::Units;

const MM: Units = Units::Millimetres;
const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";

// ---------------------------------------------------------------------------------------------
// Building packages

fn crc32(data: &[u8]) -> u32 {
    let mut c = u32::MAX;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[derive(Clone)]
struct Entry {
    name: String,
    data: Vec<u8>,
    deflate: bool,
}

fn entry(name: &str, data: &[u8], deflate: bool) -> Entry {
    Entry {
        name: name.to_owned(),
        data: data.to_vec(),
        deflate,
    }
}

/// A ZIP archive of the entries; `zip64` writes Zip64 end records and extra fields.
fn zip(entries: &[Entry], zip64: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for e in entries {
        let (method, body) = if e.deflate {
            (8u16, miniz_oxide::deflate::compress_to_vec(&e.data, 6))
        } else {
            (0u16, e.data.clone())
        };
        let offset = out.len() as u32;
        let crc = crc32(&e.data);
        let name = e.name.as_bytes();
        let (csize, usize_) = (body.len() as u32, e.data.len() as u32);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // time, date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&csize.to_le_bytes());
        out.extend_from_slice(&usize_.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&body);

        let mut extra = Vec::new();
        let (c32, u32_, o32) = if zip64 {
            extra.extend_from_slice(&1u16.to_le_bytes());
            extra.extend_from_slice(&24u16.to_le_bytes());
            extra.extend_from_slice(&u64::from(usize_).to_le_bytes());
            extra.extend_from_slice(&u64::from(csize).to_le_bytes());
            extra.extend_from_slice(&u64::from(offset).to_le_bytes());
            (u32::MAX, u32::MAX, u32::MAX)
        } else {
            (csize, usize_, offset)
        };
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&45u16.to_le_bytes());
        central.extend_from_slice(&45u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&c32.to_le_bytes());
        central.extend_from_slice(&u32_.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 4]); // comment length, disk
        central.extend_from_slice(&[0; 6]); // attributes
        central.extend_from_slice(&o32.to_le_bytes());
        central.extend_from_slice(name);
        central.extend_from_slice(&extra);
    }
    let cd_offset = out.len();
    out.extend_from_slice(&central);
    let n = entries.len();
    if zip64 {
        let at = out.len();
        out.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&[45, 0, 45, 0]);
        out.extend_from_slice(&[0; 8]); // disks
        out.extend_from_slice(&(n as u64).to_le_bytes());
        out.extend_from_slice(&(n as u64).to_le_bytes());
        out.extend_from_slice(&(central.len() as u64).to_le_bytes());
        out.extend_from_slice(&(cd_offset as u64).to_le_bytes());
        out.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(at as u64).to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
    }
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let (n16, size32, off32) = if zip64 {
        (0xFFFFu16, u32::MAX, u32::MAX)
    } else {
        (n as u16, central.len() as u32, cd_offset as u32)
    };
    out.extend_from_slice(&n16.to_le_bytes());
    out.extend_from_slice(&n16.to_le_bytes());
    out.extend_from_slice(&size32.to_le_bytes());
    out.extend_from_slice(&off32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;

/// The three parts of a minimal package around `model`.
fn parts(model: &str, deflate: bool) -> Vec<Entry> {
    vec![
        entry("[Content_Types].xml", CONTENT_TYPES.as_bytes(), deflate),
        entry("_rels/.rels", RELS.as_bytes(), deflate),
        entry("3D/3dmodel.model", model.as_bytes(), deflate),
    ]
}

fn package(model: &str, deflate: bool) -> Vec<u8> {
    zip(&parts(model, deflate), false)
}

/// The corners and outward triangles of the cube from 0 to `s` (the STL tests' cube).
fn cube_data(s: f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let v = |x: f64, y: f64, z: f64| Vec3::new(x * s, y * s, z * s);
    (
        vec![
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(1.0, 0.0, 1.0),
            v(1.0, 1.0, 1.0),
            v(0.0, 1.0, 1.0),
        ],
        vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    )
}

fn cube(s: f64) -> Mesh {
    let (v, t) = cube_data(s);
    Mesh::new(v, t).unwrap()
}

/// A `<mesh>` element.
fn mesh_xml(vertices: &[Vec3], triangles: &[[u32; 3]]) -> String {
    let mut s = String::from("<mesh><vertices>\n");
    for p in vertices {
        s += &format!("<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>\n", p.x, p.y, p.z);
    }
    s += "</vertices><triangles>\n";
    for t in triangles {
        s += &format!(
            "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n",
            t[0], t[1], t[2]
        );
    }
    s + "</triangles></mesh>"
}

fn cube_object(id: u32, s: f64) -> String {
    let (v, t) = cube_data(s);
    format!(
        "<object id=\"{id}\" type=\"model\">{}</object>",
        mesh_xml(&v, &t)
    )
}

/// A model part with the given root attributes, resources and build items.
fn model(attrs: &str, resources: &str, build: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model xmlns=\"{CORE}\" {attrs}>\n<resources>\n{resources}\n</resources>\n<build>\n{build}\n</build>\n</model>\n"
    )
}

fn cube_model(attrs: &str) -> String {
    model(attrs, &cube_object(1, 10.0), "<item objectid=\"1\"/>")
}

fn ok_with(bytes: &[u8], units: Units) -> (Mesh, ImportReport) {
    match read(bytes, units, Limits::default()) {
        Ok(r) => r,
        Err(e) => panic!("unexpected error: {e}"),
    }
}

fn ok(bytes: &[u8]) -> (Mesh, ImportReport) {
    ok_with(bytes, MM)
}

fn err_with(bytes: &[u8], limits: Limits) -> ThreeMfError {
    match read(bytes, MM, limits) {
        Ok(r) => panic!("expected an error, got {:?}", r.1),
        Err(e) => e,
    }
}

fn err(bytes: &[u8]) -> ThreeMfError {
    err_with(bytes, Limits::default())
}

fn err_model(m: &str) -> ThreeMfError {
    err(&package(m, false))
}

/// Six times the signed volume: positive for a solid with outward normals.
fn volume6(m: &Mesh) -> f64 {
    m.iter_triangles().map(|[a, b, c]| a.dot(b.cross(c))).sum()
}

fn messages(r: &ImportReport, level: Level) -> Vec<String> {
    r.notes
        .iter()
        .filter(|n| n.level == level)
        .map(|n| n.message.clone())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Reading

#[test]
fn a_stored_cube() {
    let (mesh, report) = ok(&package(&cube_model(""), false));
    assert_eq!(mesh, cube(10.0));
    assert_eq!(report.unit, Unit::Millimeter);
    assert_eq!(report.model_part, "3D/3dmodel.model");
    assert_eq!((report.build_items, report.meshes), (1, 1));
    assert_eq!((report.triangles, report.vertices), (12, 8));
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    assert_eq!(
        report.to_string(),
        "3MF (units in file: millimeter): 1 build item, 1 mesh placed, 12 triangles, 8 vertices; \
         bounding box (0, 0, 0) to (10, 10, 10) mm, size 10 x 10 x 10 mm"
    );
}

#[test]
fn a_deflated_package_reads_the_same() {
    let stored = ok(&package(&cube_model(""), false));
    let deflated = ok(&package(&cube_model(""), true));
    assert_eq!(stored, deflated);
    // Mixed: one stored, one deflated entry.
    let mut p = parts(&cube_model(""), true);
    p[0].deflate = false;
    assert_eq!(ok(&zip(&p, false)).0, cube(10.0));
}

#[test]
fn zip64_records_are_read() {
    assert_eq!(ok(&zip(&parts(&cube_model(""), true), true)).0, cube(10.0));
}

/// The same triangles in the same order, the same vertex count and box. (STL numbers the
/// vertices it welds in order of first use, 3MF keeps the file's numbering.)
fn assert_same(a: &Mesh, b: &Mesh) {
    assert!(a.iter_triangles().eq(b.iter_triangles()), "{a:?}\n{b:?}");
    assert_eq!(a.vertices().len(), b.vertices().len());
    assert_eq!(a.bbox(), b.bbox());
}

/// The same cube through STL and 3MF gives the same mesh.
#[test]
fn the_same_cube_from_stl_and_3mf_is_the_same_mesh() {
    let (from_stl, _) =
        stl::read(&stl::write_binary(&cube(10.0)), MM, stl::Limits::default()).unwrap();
    let (from_3mf, _) = ok(&package(&cube_model(""), true));
    assert_same(&from_stl, &from_3mf);
    // In inches, too.
    let (from_stl, _) = stl::read(
        &stl::write_binary(&cube(10.0)),
        Units::Inches,
        stl::Limits::default(),
    )
    .unwrap();
    let (from_3mf, _) = ok_with(&package(&cube_model("unit=\"inch\""), false), Units::Inches);
    assert_same(&from_stl, &from_3mf);
}

#[test]
fn units_convert_to_mm() {
    for (unit, units, mm) in [
        ("micron", MM, 0.01),
        ("millimeter", MM, 10.0),
        ("centimeter", MM, 100.0),
        ("meter", MM, 10_000.0),
        ("inch", Units::Inches, 254.0),
        ("foot", Units::Inches, 3048.0),
    ] {
        let (mesh, report) = ok_with(
            &package(&cube_model(&format!("unit=\"{unit}\"")), false),
            units,
        );
        assert_eq!(report.unit.name(), unit);
        let max = mesh.bbox().max;
        assert!((max.x - mm).abs() < 1e-9 * mm, "{unit}: {max}");
        assert_eq!(max.x, max.z);
    }
}

#[test]
fn the_unit_family_must_agree_with_units_in_file() {
    let inch = package(&cube_model("unit=\"inch\""), false);
    assert_eq!(
        err(&inch),
        ThreeMfError::UnitsMismatch {
            file: Unit::Inch,
            part: MM
        }
    );
    let cm = package(&cube_model("unit=\"centimeter\""), false);
    assert!(matches!(
        read(&cm, Units::Inches, Limits::default()),
        Err(ThreeMfError::UnitsMismatch {
            file: Unit::Centimeter,
            ..
        })
    ));
    assert!(matches!(
        err(&package(&cube_model("unit=\"furlong\""), false)),
        ThreeMfError::Model { .. }
    ));
}

#[test]
fn components_and_build_items_place_objects() {
    // Object 2: the cube at the origin and the cube moved 20 mm along x; the item lifts the
    // whole object by 5 mm and doubles it (scale after the components' moves).
    let resources = format!(
        "{}<object id=\"2\"><components>\
         <component objectid=\"1\"/>\
         <component objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 20 0 0\"/>\
         </components></object>",
        cube_object(1, 10.0)
    );
    let m = model(
        "",
        &resources,
        "<item objectid=\"2\" transform=\"2 0 0 0 2 0 0 0 2 0 0 5\"/>",
    );
    let (mesh, report) = ok(&package(&m, true));
    assert_eq!(
        (report.meshes, report.triangles, report.vertices),
        (2, 24, 16)
    );
    assert_eq!(mesh.bbox().min, Vec3::new(0.0, 0.0, 5.0));
    assert_eq!(mesh.bbox().max, Vec3::new(60.0, 20.0, 25.0));
    // The two cubes keep their own vertices, so each is closed on its own.
    assert_eq!(mesh.triangle(12).unwrap()[0], Vec3::new(40.0, 0.0, 5.0));
    assert!((volume6(&mesh) - 6.0 * 2.0 * 8000.0).abs() < 1e-6);
    assert!(messages(&report, Level::Warning).is_empty());
}

#[test]
fn a_mirror_keeps_the_solid_the_right_way_out() {
    let m = model(
        "",
        &cube_object(1, 10.0),
        "<item objectid=\"1\" transform=\"-1 0 0 0 1 0 0 0 1 0 0 0\"/>",
    );
    let (mesh, _) = ok(&package(&m, false));
    assert_eq!(mesh.bbox().min, Vec3::new(-10.0, 0.0, 0.0));
    assert!((volume6(&mesh) - 6000.0).abs() < 1e-9, "{}", volume6(&mesh));
}

#[test]
fn several_build_items_and_overlap_warning() {
    let resources = format!("{}{}", cube_object(1, 10.0), cube_object(2, 5.0));
    let apart = model(
        "",
        &resources,
        "<item objectid=\"1\"/><item objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 10 0 0\"/>",
    );
    let (mesh, report) = ok(&package(&apart, false));
    assert_eq!((report.build_items, mesh.triangle_count()), (2, 24));
    // Touching boxes are not an overlap.
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    let overlapping = model(
        "",
        &resources,
        "<item objectid=\"1\"/><item objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 8 0 0\"/>",
    );
    let (_, report) = ok(&package(&overlapping, false));
    let w = messages(&report, Level::Warning);
    assert_eq!(w.len(), 1);
    assert!(w[0].contains("overlap"), "{w:?}");
}

#[test]
fn materials_supports_and_foreign_content_are_reported() {
    let (v, t) = cube_data(10.0);
    let resources = format!(
        "<basematerials id=\"5\"><base name=\"PLA\" displaycolor=\"#FF0000\"/></basematerials>\
         <m:colorgroup id=\"6\"><m:color color=\"#00FF00\"/></m:colorgroup>\
         <object id=\"1\" pid=\"5\" pindex=\"0\">{}</object>\
         <object id=\"2\" type=\"support\">{}</object>\
         <v:thing/>",
        mesh_xml(&v, &t).replacen("<triangle v1=\"0\"", "<triangle p1=\"0\" v1=\"0\"", 1),
        mesh_xml(&v, &t)
    );
    let m = model(
        "xmlns:m=\"http://schemas.microsoft.com/3dmanufacturing/material/2015/02\" \
         xmlns:v=\"urn:vendor\" xmlns:p=\"http://schemas.microsoft.com/3dmanufacturing/production/2015/06\" \
         requiredextensions=\"m p\"",
        &resources,
        "<item objectid=\"1\" p:UUID=\"x\"/><item objectid=\"2\"/>",
    );
    let (mesh, report) = ok(&package(&m, true));
    assert_eq!(mesh, cube(10.0));
    let info = messages(&report, Level::Info);
    assert!(
        info.iter().any(|m| m.contains("materials and colours")),
        "{info:?}"
    );
    assert!(info.iter().any(|m| m.contains("urn:vendor")), "{info:?}");
    let warn = messages(&report, Level::Warning);
    assert_eq!(warn.len(), 1, "{warn:?}");
    assert!(warn[0].contains("1 support object(s) left out"));
}

#[test]
fn package_parts_are_found_by_relationship() {
    // A model part with another name and case, a relative target, a BOM and an override.
    let types = "\u{feff}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Override PartName=\"/Parts/My%20Part.xml\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\
        </Types>";
    let rels = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Target=\"/Metadata/thumbnail.png\" Id=\"r1\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail\"/>\
        <Relationship Target=\"parts/my%20part.xml\" Id=\"r0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\
        </Relationships>";
    let bytes = zip(
        &[
            entry("[Content_Types].xml", types.as_bytes(), true),
            entry("_rels/.rels", rels.as_bytes(), false),
            entry("Parts/My Part.xml", cube_model("").as_bytes(), true),
        ],
        false,
    );
    let (mesh, report) = ok(&bytes);
    assert_eq!(mesh, cube(10.0));
    assert_eq!(report.model_part, "Parts/My Part.xml");
}

// ---------------------------------------------------------------------------------------------
// Errors

#[test]
fn package_errors() {
    let m = cube_model("");
    let mut p = parts(&m, false);
    p.remove(2);
    assert_eq!(
        err(&zip(&p, false)),
        ThreeMfError::MissingPart {
            name: "3d/3dmodel.model".into()
        }
    );
    let mut p = parts(&m, false);
    p.remove(1);
    assert_eq!(
        err(&zip(&p, false)),
        ThreeMfError::MissingPart {
            name: "_rels/.rels".into()
        }
    );
    let mut p = parts(&m, false);
    p.remove(0);
    assert!(matches!(
        err(&zip(&p, false)),
        ThreeMfError::MissingPart { .. }
    ));
    // No StartPart relationship, or two.
    let mut p = parts(&m, false);
    p[1].data = RELS
        .replace("2013/01/3dmodel", "2013/01/other")
        .into_bytes();
    assert!(matches!(err(&zip(&p, false)), ThreeMfError::Package { .. }));
    let mut p = parts(&m, false);
    p[1].data = RELS
        .replace("</Relationships>", "<Relationship Target=\"/3D/3dmodel.model\" Id=\"rel1\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>")
        .into_bytes();
    assert!(matches!(err(&zip(&p, false)), ThreeMfError::Package { .. }));
    // A wrong content type for the model part.
    let mut p = parts(&m, false);
    p[0].data = CONTENT_TYPES
        .replace("3dmanufacturing-3dmodel+xml", "text+xml")
        .into_bytes();
    assert!(matches!(err(&zip(&p, false)), ThreeMfError::Package { .. }));
    // A target outside the package.
    let mut p = parts(&m, false);
    p[1].data = RELS.replace("/3D/3dmodel.model", "../x.model").into_bytes();
    assert!(matches!(err(&zip(&p, false)), ThreeMfError::Package { .. }));
    // Two entries with one name.
    let mut p = parts(&m, false);
    p.push(entry("3d/3DMODEL.model", b"x", false));
    assert!(matches!(
        err(&zip(&p, false)),
        ThreeMfError::Zip(ZipError::DuplicateName { .. })
    ));
    // Not a ZIP at all.
    assert_eq!(err(b"solid x"), ThreeMfError::Zip(ZipError::NotZip));
    assert_eq!(err(b""), ThreeMfError::Zip(ZipError::NotZip));
}

#[test]
fn xml_errors() {
    assert!(matches!(err_model("<model"), ThreeMfError::Xml { .. }));
    let dtd = format!("<!DOCTYPE model [<!ENTITY a \"b\">]>{}", cube_model(""));
    assert!(matches!(err_model(&dtd), ThreeMfError::Xml { .. }));
    let deep = format!(
        "<model xmlns=\"{CORE}\">{}{}</model>",
        "<a>".repeat(100),
        "</a>".repeat(100)
    );
    assert!(matches!(
        err_model(&deep),
        ThreeMfError::TooDeep { limit: 32, .. }
    ));
    // Not UTF-8: a stray 0xFF byte in the model part.
    let mut p = parts("", false);
    p[2].data = cube_model("").into_bytes();
    p[2].data.insert(60, 0xFF);
    assert!(matches!(
        err(&zip(&p, false)),
        ThreeMfError::Xml { line: 2, .. }
    ));
}

#[test]
fn model_errors() {
    let wrong_root = cube_model("")
        .replace("<model ", "<modl ")
        .replace("</model>", "</modl>");
    assert!(matches!(err_model(&wrong_root), ThreeMfError::Model { .. }));
    let other_ns = cube_model("").replace(CORE, "urn:not-core");
    assert!(matches!(
        err_model(&other_ns),
        ThreeMfError::Unsupported { .. }
    ));
    // Bad vertex coordinates and indices.
    for (from, to) in [
        ("x=\"10\"", "x=\"NaN\""),
        ("x=\"10\"", "x=\"inf\""),
        ("x=\"10\"", "x=\"1e400\""),
        ("x=\"10\"", "q=\"10\""),
        ("v1=\"4\"", "v1=\"8\""),
        ("v1=\"4\"", "v1=\"-1\""),
        ("v1=\"4\"", "v1=\"4294967297\""),
        ("v1=\"4\"", "v1=\"5\""),
        ("<item objectid=\"1\"/>", "<item objectid=\"7\"/>"),
        ("<item objectid=\"1\"/>", "<item/>"),
        (
            "<item objectid=\"1\"/>",
            "<item objectid=\"1\" transform=\"1 0 0\"/>",
        ),
        (
            "<item objectid=\"1\"/>",
            "<item objectid=\"1\" transform=\"0 0 0 0 0 0 0 0 0 0 0 0\"/>",
        ),
        ("<build>", "<build><thing/>"),
        ("type=\"model\"", "type=\"modle\""),
    ] {
        let m = cube_model("");
        assert!(m.contains(from), "{from}");
        let e = err_model(&m.replacen(from, to, 1));
        assert!(matches!(e, ThreeMfError::Model { .. }), "{to}: {e}");
    }
    // Duplicate ids, an empty build, no resources.
    let dup = model(
        "",
        &format!("{}{}", cube_object(1, 1.0), cube_object(1, 2.0)),
        "<item objectid=\"1\"/>",
    );
    assert!(matches!(err_model(&dup), ThreeMfError::Model { .. }));
    assert_eq!(
        err_model(&model("", &cube_object(1, 1.0), "")),
        ThreeMfError::NoPart
    );
    let none = format!("<model xmlns=\"{CORE}\"><build/></model>");
    assert!(matches!(err_model(&none), ThreeMfError::Model { .. }));
    // Only a support: nothing to machine.
    let support = cube_model("").replace("type=\"model\"", "type=\"support\"");
    assert_eq!(err_model(&support), ThreeMfError::NoPart);
    // Errors carry the line of the model part.
    let m = cube_model("").replacen("x=\"10\"", "x=\"nan\"", 1);
    let line = m.lines().position(|l| l.contains("nan")).unwrap() + 1;
    assert_eq!(
        err_model(&m).to_string().split(':').next().unwrap(),
        format!("line {line}")
    );
}

#[test]
fn unsupported_content_is_an_error() {
    let cases = [
        // Beam lattice inside the mesh.
        cube_model("xmlns:b=\"http://schemas.microsoft.com/3dmanufacturing/beamlattice/2017/02\"")
            .replacen(
                "</triangles>",
                "</triangles><b:beamlattice minlength=\"1\" radius=\"1\"/>",
                1,
            ),
        // Slices.
        cube_model("xmlns:s=\"http://schemas.microsoft.com/3dmanufacturing/slice/2015/07\"")
            .replacen(
                "<object id=\"1\"",
                "<object s:slicestackid=\"3\" id=\"1\"",
                1,
            ),
        cube_model("xmlns:s=\"http://schemas.microsoft.com/3dmanufacturing/slice/2015/07\"")
            .replacen("<resources>", "<resources><s:slicestack id=\"3\"/>", 1),
        // Objects in other model parts (production extension).
        cube_model("xmlns:p=\"http://schemas.microsoft.com/3dmanufacturing/production/2015/06\"")
            .replacen(
                "<item objectid=\"1\"/>",
                "<item objectid=\"1\" p:path=\"/3D/other.model\"/>",
                1,
            ),
        // A required extension PathCraft does not read.
        cube_model("xmlns:x=\"urn:future\" requiredextensions=\"x\""),
        // A surface object, and an object without a shape.
        cube_model("").replace("type=\"model\"", "type=\"surface\""),
        model("", "<object id=\"1\"/>", "<item objectid=\"1\"/>"),
    ];
    for m in &cases {
        let e = err_model(m);
        assert!(matches!(e, ThreeMfError::Unsupported { .. }), "{e}\n{m}");
        assert!(e.to_string().contains("not supported"), "{e}");
    }
    let prod = model(
        "xmlns:p=\"http://schemas.microsoft.com/3dmanufacturing/production/2015/06\"",
        &format!(
            "{}<object id=\"2\"><components><component objectid=\"1\" p:path=\"/3D/o.model\"/></components></object>",
            cube_object(1, 1.0)
        ),
        "<item objectid=\"2\"/>",
    );
    assert!(matches!(err_model(&prod), ThreeMfError::Unsupported { .. }));
    // An undeclared prefix in requiredextensions.
    assert!(matches!(
        err_model(&cube_model("requiredextensions=\"zz\"")),
        ThreeMfError::Model { .. }
    ));
    // Type `other` may not be built.
    let other = cube_model("").replace("type=\"model\"", "type=\"other\"");
    assert!(matches!(err_model(&other), ThreeMfError::Model { .. }));
}

#[test]
fn open_and_misoriented_meshes_are_errors() {
    let (v, mut t) = cube_data(10.0);
    t.pop();
    let open = model(
        "",
        &format!("<object id=\"1\">{}</object>", mesh_xml(&v, &t)),
        "<item objectid=\"1\"/>",
    );
    match err_model(&open) {
        ThreeMfError::NotClosed {
            object: 1, uses: 1, ..
        } => {}
        e => panic!("{e}"),
    }
    let (v, mut t) = cube_data(10.0);
    t[3] = [4, 7, 6];
    let flipped = model(
        "",
        &format!("<object id=\"1\">{}</object>", mesh_xml(&v, &t)),
        "<item objectid=\"1\"/>",
    );
    match err_model(&flipped) {
        ThreeMfError::Orientation { object: 1, .. } => {}
        e => panic!("{e}"),
    }
    // A triangle that repeats a vertex.
    let (v, mut t) = cube_data(10.0);
    t[0] = [0, 0, 1];
    let repeat = model(
        "",
        &format!("<object id=\"1\">{}</object>", mesh_xml(&v, &t)),
        "<item objectid=\"1\"/>",
    );
    assert!(matches!(err_model(&repeat), ThreeMfError::Model { .. }));
    // An edge used by four triangles: two cubes sharing an edge in one mesh.
    let (mut v, mut t) = cube_data(10.0);
    let (v2, t2) = cube_data(10.0);
    let shift = Vec3::new(10.0, 10.0, 0.0);
    let base = v.len() as u32;
    v.extend(v2.iter().map(|&p| p + shift));
    t.extend(t2.iter().map(|tri| tri.map(|i| i + base)));
    // Weld the shared edge: corners 2 and 6 of the first cube are 0 and 4 of the second.
    for tri in &mut t[12..] {
        for i in tri.iter_mut() {
            if *i == base {
                *i = 2;
            } else if *i == base + 4 {
                *i = 6;
            }
        }
    }
    let four = model(
        "",
        &format!("<object id=\"1\">{}</object>", mesh_xml(&v, &t)),
        "<item objectid=\"1\"/>",
    );
    match err_model(&four) {
        ThreeMfError::NotClosed { uses: 4, .. } => {}
        e => panic!("{e}"),
    }
    // A mesh without triangles.
    let empty = model(
        "",
        "<object id=\"1\"><mesh><vertices/><triangles/></mesh></object>",
        "<item objectid=\"1\"/>",
    );
    assert!(matches!(err_model(&empty), ThreeMfError::Model { .. }));
}

#[test]
fn cyclic_and_deep_components_are_errors() {
    let selfref = model(
        "",
        "<object id=\"1\"><components><component objectid=\"1\"/></components></object>",
        "<item objectid=\"1\"/>",
    );
    assert!(matches!(
        err_model(&selfref),
        ThreeMfError::Cycle { object: 1, .. }
    ));
    let cycle = model(
        "",
        "<object id=\"1\"><components><component objectid=\"2\"/></components></object>\
         <object id=\"2\"><components><component objectid=\"3\"/></components></object>\
         <object id=\"3\"><components><component objectid=\"1\"/></components></object>",
        "<item objectid=\"1\"/>",
    );
    assert!(matches!(err_model(&cycle), ThreeMfError::Cycle { .. }));
    // A chain of 40 objects, each holding the next.
    let mut res = cube_object(1, 1.0);
    for id in 2..=40 {
        res += &format!(
            "<object id=\"{id}\"><components><component objectid=\"{}\"/></components></object>",
            id - 1
        );
    }
    let deep = model("", &res, "<item objectid=\"40\"/>");
    assert!(matches!(
        err_model(&deep),
        ThreeMfError::ComponentsTooDeep { limit: 32, .. }
    ));
    // 30 levels are fine.
    let ok_deep = model("", &res, "<item objectid=\"30\"/>");
    assert_eq!(ok(&package(&ok_deep, true)).0, cube(1.0));
}

/// Fan-out: each object holds ten of the one before; 10^9 cubes would be placed.
#[test]
fn exponential_component_trees_hit_the_triangle_cap_before_allocating() {
    let mut res = cube_object(1, 1.0);
    for id in 2..=10 {
        res += &format!("<object id=\"{id}\"><components>");
        for k in 0..10 {
            res += &format!(
                "<component objectid=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 {k} 0 0\"/>",
                id - 1
            );
        }
        res += "</components></object>";
    }
    let m = model("", &res, "<item objectid=\"10\"/>");
    assert_eq!(
        err_model(&m),
        ThreeMfError::TooLarge {
            what: "triangles in the build",
            limit: 10_000_000
        }
    );
    // The same with supports only (no triangles placed) does not walk the tree either.
    let sup = m.replace("type=\"model\"", "type=\"support\"");
    assert_eq!(err_model(&sup), ThreeMfError::NoPart);
}

#[test]
fn caps_on_counts() {
    let p = package(&cube_model(""), false);
    let limits = |f: fn(&mut Limits)| {
        let mut l = Limits::default();
        f(&mut l);
        l
    };
    assert_eq!(
        err_with(&p, limits(|l| l.max_triangles = 11)),
        ThreeMfError::TooLarge {
            what: "triangles",
            limit: 11
        }
    );
    assert_eq!(
        err_with(&p, limits(|l| l.max_vertices = 7)),
        ThreeMfError::TooLarge {
            what: "vertices",
            limit: 7
        }
    );
    assert_eq!(
        err_with(&p, limits(|l| l.max_entries = 2)),
        ThreeMfError::Zip(ZipError::TooManyEntries { limit: 2 })
    );
    assert!(matches!(
        err_with(&p, limits(|l| l.max_entry_bytes = 100)),
        ThreeMfError::Zip(ZipError::EntryTooLarge { .. })
    ));
    assert!(matches!(
        err_with(&p, limits(|l| l.max_total_bytes = 1000)),
        ThreeMfError::Zip(ZipError::TotalTooLarge { limit: 1000 })
    ));
    assert!(matches!(
        err_with(&p, limits(|l| l.max_nodes = 20)),
        ThreeMfError::Xml { .. }
    ));
    // A directory that claims 65535 entries fails before reading them.
    let mut huge = p.clone();
    let n = huge.len();
    huge[n - 14..n - 12].copy_from_slice(&0xFFFFu16.to_le_bytes());
    huge[n - 12..n - 10].copy_from_slice(&0xFFFFu16.to_le_bytes());
    assert_eq!(
        err(&huge),
        ThreeMfError::Zip(ZipError::TooManyEntries { limit: 10_000 })
    );
    // Coordinates beyond 1e6 mm after the transforms.
    let far = model(
        "unit=\"meter\"",
        &cube_object(1, 10.0),
        "<item objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 2000 0 0\"/>",
    );
    assert_eq!(err_model(&far), ThreeMfError::OutOfRange { object: 1 });
}

// ---------------------------------------------------------------------------------------------
// The ZIP container under attack

/// A model part of `n` bytes of spaces inside the model: deflates to almost nothing.
#[test]
fn zip_bombs_are_refused() {
    let padding = " ".repeat(8 << 20);
    let m = cube_model("").replacen("<build>", &format!("{padding}<build>"), 1);
    assert!(matches!(
        err(&package(&m, true)),
        ThreeMfError::Zip(ZipError::Ratio { limit: 256, .. })
    ));
    // Stored, it is merely large, and reads.
    assert_eq!(ok(&package(&m, false)).0, cube(10.0));
}

/// The directory understates the size: inflating stops at the declared size.
#[test]
fn an_understated_size_is_an_error_not_a_bigger_buffer() {
    let mut p = package(&cube_model(""), true);
    let cd = find_central(&p, 2);
    let declared = u32::from_le_bytes(p[cd + 24..cd + 28].try_into().unwrap());
    p[cd + 24..cd + 28].copy_from_slice(&(declared / 2).to_le_bytes());
    assert!(matches!(
        err(&p),
        ThreeMfError::Zip(ZipError::SizeMismatch { .. })
    ));
}

/// The offset of the `k`-th central directory header.
fn find_central(p: &[u8], k: usize) -> usize {
    (0..p.len() - 4)
        .filter(|&i| p[i..i + 4] == 0x0201_4b50u32.to_le_bytes())
        .nth(k)
        .unwrap()
}

#[test]
fn damaged_archives_are_errors() {
    let good = package(&cube_model(""), true);
    // A CRC mismatch.
    let mut p = good.clone();
    let cd = find_central(&p, 2);
    p[cd + 16] ^= 1;
    assert!(matches!(err(&p), ThreeMfError::Zip(ZipError::Crc { .. })));
    // Encryption and unknown methods.
    let mut p = good.clone();
    p[cd + 8] |= 1;
    assert!(matches!(
        err(&p),
        ThreeMfError::Zip(ZipError::Encrypted { .. })
    ));
    let mut p = good.clone();
    p[cd + 10] = 12;
    assert!(matches!(
        err(&p),
        ThreeMfError::Zip(ZipError::UnsupportedMethod { method: 12, .. })
    ));
    // Local header offsets that point elsewhere or past the data.
    let mut p = good.clone();
    p[cd + 42..cd + 46].copy_from_slice(&3u32.to_le_bytes());
    assert!(matches!(
        err(&p),
        ThreeMfError::Zip(ZipError::BadSignature { .. })
    ));
    let mut p = good.clone();
    p[cd + 42..cd + 46].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        err(&p),
        ThreeMfError::Zip(ZipError::Truncated { .. })
    ));
    // A compressed size past the end of the file.
    let mut p = good.clone();
    p[cd + 20..cd + 24].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    assert!(matches!(
        err(&p),
        ThreeMfError::Zip(ZipError::Truncated { .. })
    ));
    // The directory offset in the end record points into the data.
    let mut p = good.clone();
    let n = p.len();
    p[n - 6..n - 2].copy_from_slice(&5u32.to_le_bytes());
    assert!(matches!(err(&p), ThreeMfError::Zip(_)));
    // Corrupt Deflate data.
    let mut p = good.clone();
    let local = (0..p.len() - 4)
        .filter(|&i| p[i..i + 4] == 0x0403_4b50u32.to_le_bytes())
        .nth(2)
        .unwrap();
    let data = local + 30 + "3D/3dmodel.model".len();
    for b in &mut p[data..data + 8] {
        *b = 0xFF;
    }
    assert!(matches!(err(&p), ThreeMfError::Zip(_)));
    // A multi-disk archive.
    let mut p = good.clone();
    let n = p.len();
    p[n - 18] = 1;
    assert_eq!(err(&p), ThreeMfError::Zip(ZipError::MultiDisk));
}

/// Never crash (AGENTS.md rule 3): truncations, bit flips and garbage give errors or meshes.
#[test]
fn hostile_bytes_never_panic() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let samples = [
        package(&cube_model(""), false),
        package(&cube_model(""), true),
        zip(&parts(&cube_model(""), true), true),
    ];
    for base in &samples {
        for cut in 0..base.len() {
            let _ = read(&base[..cut], MM, Limits::default());
        }
        for _ in 0..3000 {
            let mut b = base.clone();
            for _ in 0..1 + rnd() % 4 {
                let i = (rnd() % b.len() as u64) as usize;
                b[i] = rnd() as u8;
            }
            let _ = read(&b, MM, Limits::default());
        }
    }
    for len in 0..300 {
        let b: Vec<u8> = (0..len).map(|_| rnd() as u8).collect();
        let _ = read(&b, MM, Limits::default());
    }
    // Garbage behind a valid end record.
    for _ in 0..300 {
        let mut b: Vec<u8> = (0..200).map(|_| rnd() as u8).collect();
        b.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        b.extend((0..18).map(|_| rnd() as u8));
        let n = b.len();
        b[n - 2..].copy_from_slice(&[0, 0]);
        let _ = read(&b, MM, Limits::default());
    }
}

/// Checks a seed of the fuzz corpus (`fuzz/seeds/threemf`, docs/workflow.md, "Fuzzing") against
/// the bytes generated here; `PATHCRAFT_BLESS=1` rewrites it.
fn fuzz_seed(name: &str, bytes: &[u8]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/seeds/threemf")
        .join(name);
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, bytes).unwrap();
    }
    assert!(
        std::fs::read(&path).is_ok_and(|b| b == bytes),
        "{} is out of date; regenerate it with PATHCRAFT_BLESS=1",
        path.display()
    );
}

/// The seeds are packages every reader path meets: stored and deflated entries, Zip64 records,
/// an inch model, and components placed with transforms.
#[test]
fn the_fuzz_seeds_are_current() {
    let cube = cube_model("unit=\"millimeter\"");
    fuzz_seed("cube-stored.3mf", &package(&cube, false));
    fuzz_seed("cube-deflated.3mf", &package(&cube, true));
    fuzz_seed("cube-zip64.3mf", &zip(&parts(&cube, true), true));
    fuzz_seed(
        "cube-inch.3mf",
        &package(&cube_model("unit=\"inch\""), false),
    );
    let assembly = model(
        "unit=\"millimeter\"",
        &format!(
            "{}\n<object id=\"2\" type=\"model\"><components>\
             <component objectid=\"1\"/>\
             <component objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 20 0 0\"/>\
             </components></object>",
            cube_object(1, 10.0)
        ),
        "<item objectid=\"2\" transform=\"0 1 0 -1 0 0 0 0 1 5 5 0\"/>",
    );
    ok(&package(&assembly, false));
    fuzz_seed("components.3mf", &package(&assembly, true));
}
