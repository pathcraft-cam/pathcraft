//! 3MF parts through `part.import` and `job.run` (M3.4).

use crate::Registry;
use crate::sha256;
use crate::tests::MemHost;
use crate::tests::block_files;
use crate::tests::ctx_with;
use serde_json::Value;
use serde_json::json;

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

/// A ZIP archive of stored entries.
fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let (name, data) = (name.as_bytes(), data.as_bytes());
        let offset = out.len() as u32;
        let mut common = Vec::new();
        common.extend_from_slice(&[0; 4]); // flags, method: stored
        common.extend_from_slice(&[0; 4]); // time, date
        common.extend_from_slice(&crc32(data).to_le_bytes());
        common.extend_from_slice(&(data.len() as u32).to_le_bytes());
        common.extend_from_slice(&(data.len() as u32).to_le_bytes());
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0]);
        central.extend_from_slice(&common);
        central.extend_from_slice(&[0; 10]); // comment length, disk, attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let n = entries.len() as u16;
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// A 3MF package of a box from the origin to `size` (in `unit`), with a base material.
fn box_3mf(size: [f64; 3], unit: &str, drop_triangle: bool) -> Vec<u8> {
    let c = |i: usize| {
        [
            if i & 1 == 0 { 0.0 } else { size[0] },
            if i & 2 == 0 { 0.0 } else { size[1] },
            if i & 4 == 0 { 0.0 } else { size[2] },
        ]
    };
    let mut triangles = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    if drop_triangle {
        triangles.pop();
    }
    let mut mesh = String::from("<mesh><vertices>");
    for p in (0..8).map(c) {
        mesh += &format!("<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", p[0], p[1], p[2]);
    }
    mesh += "</vertices><triangles>";
    for t in &triangles {
        mesh += &format!(
            "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>",
            t[0], t[1], t[2]
        );
    }
    mesh += "</triangles></mesh>";
    let model = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <model unit=\"{unit}\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n\
         <resources><basematerials id=\"1\"><base name=\"Oak\" displaycolor=\"#A0522D\"/></basematerials>\n\
         <object id=\"2\" type=\"model\" pid=\"1\" pindex=\"0\">{mesh}</object></resources>\n\
         <build><item objectid=\"2\"/></build>\n</model>\n"
    );
    zip(&[
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/></Types>",
        ),
        (
            "_rels/.rels",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>",
        ),
        ("3D/3dmodel.model", &model),
    ])
}

#[test]
fn part_import_reads_a_3mf_package() {
    let r = Registry::new();
    let mut ctx = ctx_with(&[("p.3mf", box_3mf([1.0, 2.0, 3.0], "centimeter", false))]);
    let v = r
        .invoke(&mut ctx, "part.import", json!({ "path": "p.3mf" }))
        .unwrap();
    assert_eq!(v["value"]["bbox"]["max"], json!([10.0, 20.0, 30.0]));
    assert_eq!(v["value"]["triangles"], json!(12));
    assert_eq!(v["value"]["vertices"], json!(8));
    let codes: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["code"])
        .collect();
    assert_eq!(codes, [&json!("bounding_box"), &json!("import_info")]);
    let bbox = v["diagnostics"][0]["message"].as_str().unwrap();
    assert!(
        bbox.starts_with("p.3mf: 3MF (units in file: centimeter)"),
        "{bbox}"
    );
    let info = v["diagnostics"][1]["message"].as_str().unwrap();
    assert!(info.contains("3D/3dmodel.model, line 3"), "{info}");
    assert!(ctx.session.parts.contains_key("p.3mf"));

    // A centimetre file against an inch part, and an open mesh.
    let e = r
        .invoke(
            &mut ctx,
            "part.import",
            json!({ "path": "p.3mf", "units_in_file": "inch" }),
        )
        .unwrap_err();
    assert_eq!(e.code, "import_failed");
    assert!(e.message.contains("centimeter"), "{}", e.message);
    let mut ctx = ctx_with(&[("open.3mf", box_3mf([1.0, 1.0, 1.0], "millimeter", true))]);
    let e = r
        .invoke(&mut ctx, "part.import", json!({ "path": "open.3mf" }))
        .unwrap_err();
    assert_eq!(e.code, "import_failed");
    assert!(e.message.contains("is not closed"), "{}", e.message);
    let mut ctx = ctx_with(&[("bad.3mf", b"PK not really".to_vec())]);
    let e = r
        .invoke(&mut ctx, "part.import", json!({ "path": "bad.3mf" }))
        .unwrap_err();
    assert_eq!(e.code, "import_failed");
}

/// The block job with its part as STL and as the same box in 3MF writes the same program.
#[test]
fn job_run_reads_a_3mf_part_like_the_same_stl() {
    let run = |files: &[(&str, Vec<u8>)]| {
        let host = MemHost::default();
        for (p, b) in files {
            host.0.borrow_mut().insert((*p).to_owned(), b.clone());
        }
        let mut ctx = ctx_with(&[]);
        ctx.host = Box::new(host.clone());
        let v = Registry::new()
            .invoke(
                &mut ctx,
                "job.run",
                json!({ "path": "corpus/block/job.json", "output": "out.nc" }),
            )
            .unwrap_or_else(|e| {
                panic!(
                    "{e}\n{}",
                    serde_json::to_string_pretty(&e.diagnostics).unwrap()
                )
            });
        assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
        let out = host.0.borrow().get("out.nc").cloned().unwrap();
        (v, out)
    };
    let (files, _) = block_files();
    let (_, from_stl) = run(&files);

    let part = box_3mf([100.0, 60.0, 20.0], "millimeter", false);
    let (_, mut job) = block_files();
    job["parts"][0]["source"] =
        json!({ "path": "part.3mf", "sha256": sha256::hex(&part), "format": "3mf" });
    let files = vec![
        ("corpus/block/part.3mf", part),
        (
            "corpus/block/job.json",
            serde_json::to_vec_pretty(&job).unwrap(),
        ),
    ];
    let (v, from_3mf) = run(&files);
    assert_eq!(from_3mf, from_stl);
    let diags = v["diagnostics"].as_array().unwrap();
    assert!(
        diags.iter().any(|d| d["code"] == json!("bounding_box")
            && d["message"].as_str().unwrap().contains("3MF")),
        "{diags:?}"
    );
}
