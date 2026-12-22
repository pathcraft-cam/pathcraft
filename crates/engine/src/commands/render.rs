//! `sim.render_png`: a hillshade PNG of the oracle's final stock model, for a setup's own
//! program or for given G-code files. The picture shows what the oracle simulated; it is not a
//! second simulator.
//!
//! Source: B. K. P. Horn, "Hill shading and the reflectance map", Proc. IEEE 69(1), 1981: the
//! slope of each sample from the 3 × 3 neighbourhood (Horn's weighted differences), Lambertian
//! shading for a light from the north-west at 45° elevation; PNG encoding by the `png` crate
//! (W3C PNG specification, RGB 8-bit, no ancillary chunks, so the bytes depend only on the
//! pixels).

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
use crate::base64;
use crate::code;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use pathcraft_oracle::heightmap::Heightmap;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;

pub const NO_STOCK_MODEL: &str = "no_stock_model";
/// The warning that the thread region's stock (D92) is not drawn, with the oracle's reason.
pub const REGION_UNSUPPORTED: &str = "region_unsupported";

/// Default and largest length of the image's longer side, in pixels.
pub const DEFAULT_SIZE: u32 = 1024;
pub const MAX_SIZE: u32 = 4096;

pub struct RenderPng;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderParams {
    /// Path of the job file. Give this or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session, with its unsaved edits. Give this, `path` or `job`.
    #[serde(default)]
    pub session: bool,
    /// The job itself. Give this or `path`.
    #[serde(default)]
    pub job: Option<Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// G-code files to simulate instead of the setup's own program, in order (as for
    /// `gcode.verify`).
    #[serde(default)]
    pub gcode: Vec<String>,
    /// The T number loaded for each G-code file, in the same order (as for `gcode.verify`).
    #[serde(default)]
    pub tools: Vec<u32>,
    /// Where to write the PNG. Without it the PNG comes back as `png_base64`.
    #[serde(default)]
    pub output: Option<String>,
    /// Length of the longer image side in pixels, 1 to 4096 (default 1024). The image is never
    /// larger than the heightmap (one pixel per cell at most).
    #[serde(default)]
    pub size: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RenderResult {
    pub width: u32,
    pub height: u32,
    /// Heightmap cell size, mm, and cells per pixel along each side.
    pub cell_mm: f64,
    pub cells_per_pixel: f64,
    /// Whether the oracle passed the program (the picture is drawn either way).
    pub pass: bool,
    pub sha256: String,
    /// Where the PNG was written, when `output` was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The PNG in base64, when nothing was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
    /// The oracle's report (oracle.md §2).
    pub report: Value,
    /// The lines each operation wrote in the setup's own program, in program order (as for
    /// `job.run`), so a finding's `file` and `line` name its operation, for failing programs
    /// too. For `gcode` files, the same when they are the program the job posts for the setup
    /// (as for `gcode.verify`), else empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<pipeline::OpLines>,
}

/// An RGB image, rows from the top (+Y) down.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

const BACKGROUND: [f64; 3] = [40.0, 44.0, 52.0];
/// Stock no move has cut.
const UNCUT: [f64; 3] = [214.0, 196.0, 160.0];
/// Cut stock, from the stock bottom to its top.
const CUT_LOW: [f64; 3] = [60.0, 100.0, 165.0];
const CUT_HIGH: [f64; 3] = [175.0, 205.0, 235.0];
/// Unit vector towards the light: azimuth 315° (north-west), elevation 45°.
const LIGHT: [f64; 3] = [-0.5, 0.5, std::f64::consts::FRAC_1_SQRT_2];
const AMBIENT: f64 = 0.3;

/// Pixels per side for `n` cells when the longer side has `long` cells and gets `size` pixels.
fn pixels(n: usize, long: usize, size: u32) -> u32 {
    let size = size as usize;
    if long <= size {
        return n as u32;
    }
    (n.saturating_mul(size) / long).clamp(1, size) as u32
}

/// Hillshade of the stock model. `top` is the stock's initial top (for the colour ramp). The
/// image has at most `size` pixels on its longer side and never more pixels than cells. Where
/// the thread region's stock (`region`, D92) has a column, its top replaces the heightmap's
/// height, cut when it lies below `top` or the column has a gap (a thread's groove), and
/// background where the column holds no material.
pub fn hillshade(
    hm: &Heightmap,
    top: f64,
    size: u32,
    region: Option<&pathcraft_oracle::RegionStock>,
) -> Image {
    let g = hm.grid;
    let bottom = hm.bottom();
    // The thread region's column under a heightmap cell's centre, if any: its top and
    // whether it is cut (`None` inside: no material).
    let region_at = |i: usize, j: usize| -> Option<Option<(f64, bool)>> {
        let r = region?;
        let c = r.cell();
        let (x, y) = (g.cx(i), g.cy(j));
        let iv = r.column((x / c).floor() as i64, (y / c).floor() as i64)?;
        Some(
            iv.last()
                .map(|&(_, hi)| (hi.max(bottom), iv.len() > 1 || hi < top)),
        )
    };
    // A region column is cut by what its shape says; elsewhere the blame tag does. Through-cuts
    // sit at the bottom; no stock is `None`.
    let look = |i: usize, j: usize| -> Option<(f64, u32)> {
        if let Some(col) = region_at(i, j) {
            return col.map(|(z, cut)| (z, u32::from(cut)));
        }
        let (z, tag) = hm.cell(i, j)?;
        let z = f64::from(z);
        z.is_finite().then(|| (z.max(bottom), tag))
    };
    shade(g, bottom, top, size, &look)
}

/// Hillshade of a rotary setup's tri-dexel stock seen from above (M6.17): each Z ray's top,
/// cut where the ray's material differs from `initial`'s (the stock before the program), the
/// background where it holds none. As [`hillshade`] otherwise.
pub fn hillshade_tri_dexel(
    t: &pathcraft_oracle::tridexel::TriDexel,
    initial: &pathcraft_oracle::tridexel::TriDexel,
    size: u32,
) -> Image {
    let bottom = t.bottom();
    let look = |i: usize, j: usize| -> Option<(f64, u32)> {
        let z = f64::from(t.z_top(i, j)?);
        let cut = t.z_ray(i, j) != initial.z_ray(i, j);
        z.is_finite().then(|| (z.max(bottom), u32::from(cut)))
    };
    shade(t.grid, bottom, t.stock_top(), size, &look)
}

/// The hillshade of the heights `look` gives each cell of `g` (its height, at least `bottom`,
/// and a tag, 0 for uncut; `None` for no material), at most `size` pixels on the longer side
/// and never more pixels than cells.
fn shade(
    g: pathcraft_oracle::heightmap::Grid,
    bottom: f64,
    top: f64,
    size: u32,
    look: &dyn Fn(usize, usize) -> Option<(f64, u32)>,
) -> Image {
    let size = size.clamp(1, MAX_SIZE);
    let long = g.nx.max(g.ny).max(1);
    let (w, h) = (pixels(g.nx, long, size), pixels(g.ny, long, size));
    let span = (top - bottom).max(1e-9);
    let cell = |i: i64, j: i64| -> Option<(f64, u32)> {
        look(usize::try_from(i).ok()?, usize::try_from(j).ok()?)
    };
    let at = |i: i64, j: i64| -> Option<f64> { cell(i, j).map(|c| c.0) };
    // Neighbour distance: one pixel's worth of cells, so slopes match the image scale.
    let step = (g.nx / (w as usize).max(1)).max(1) as i64;
    let run = 8.0 * step as f64 * g.cell;
    let mut rgb = Vec::with_capacity((w as usize).saturating_mul(h as usize).saturating_mul(3));
    for py in 0..h as usize {
        // Pixel row 0 is the top of the picture: the largest Y.
        let j = (g.ny.saturating_sub(1)).saturating_sub(py * g.ny / h as usize) as i64;
        for px in 0..w as usize {
            let i = (px * g.nx / w as usize) as i64;
            let colour = match cell(i, j) {
                Some((z, tag)) => {
                    let n = |di: i64, dj: i64| at(i + di * step, j + dj * step).unwrap_or(z);
                    let dzdx = ((n(1, 1) + 2.0 * n(1, 0) + n(1, -1))
                        - (n(-1, 1) + 2.0 * n(-1, 0) + n(-1, -1)))
                        / run;
                    let dzdy = ((n(-1, 1) + 2.0 * n(0, 1) + n(1, 1))
                        - (n(-1, -1) + 2.0 * n(0, -1) + n(1, -1)))
                        / run;
                    let lambert = (-dzdx * LIGHT[0] - dzdy * LIGHT[1] + LIGHT[2])
                        / (1.0 + dzdx * dzdx + dzdy * dzdy).sqrt();
                    let light = AMBIENT + (1.0 - AMBIENT) * lambert.max(0.0);
                    let base = if tag == 0 {
                        UNCUT
                    } else {
                        let t = ((z - bottom) / span).clamp(0.0, 1.0);
                        [0, 1, 2].map(|k| CUT_LOW[k] + t * (CUT_HIGH[k] - CUT_LOW[k]))
                    };
                    base.map(|c| c * light)
                }
                None => BACKGROUND,
            };
            rgb.extend(colour.map(|c| c.round().clamp(0.0, 255.0) as u8));
        }
    }
    Image {
        width: w,
        height: h,
        rgb,
    }
}

/// The image as PNG bytes: fixed filter and compression, no ancillary chunks.
pub fn encode_png(img: &Image) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, img.width, img.height);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Balanced);
        e.set_filter(png::Filter::Paeth);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&img.rgb).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

impl Command for RenderPng {
    const ID: &'static str = "sim.render_png";
    type Params = RenderParams;
    type Output = RenderResult;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Render the oracle's final stock model of a setup as a hillshade PNG.".into(),
            body: "Runs the pipeline of `job.run`, or takes the run the session judged for the \
                   same inputs as `job.run` does (or, with `gcode`, reads those files as \
                   `gcode.verify` does), and draws the oracle's final heightmap seen from above: \
                   +Y up, light from the north-west, uncut stock sand-coloured, cut stock blue \
                   from the stock bottom (dark) to its top (light), no stock dark grey. The \
                   picture is drawn whether or not the program passes, so a gouge can be seen; \
                   `pass` and the report say whether it did. No G-code is written. The bytes \
                   depend only on the inputs. Call it after `job.run` fails, to see where the \
                   findings are; it returns the failing run's `ops` too, which name the \
                   operation of each line. On a setup that turns the part on a rotary axis it \
                   draws the oracle's tri-dexel stock from above instead, the top of each Z ray, \
                   cut where the ray's material is not the stock's before the program. Over MCP \
                   the PNG comes as image content.\n\n\
                   Errors: `io` when a part or G-code file cannot be read, or the PNG cannot be \
                   written; `invalid_params` for a parameter out of range (`size`) or without \
                   exactly one of `path`, `session: true` and `job`."
                .into(),
            read_only: false,
            examples: vec![
                Example {
                    before: vec![],
                    title: "A job whose part file is missing".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job(), "output": "out.png" }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example {
                    before: vec![],
                    title: "An image size out of range".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job(), "size": 0 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: RenderParams) -> Result<Output<RenderResult>, CommandError> {
        let size = p.size.unwrap_or(DEFAULT_SIZE);
        if !(1..=MAX_SIZE).contains(&size) {
            return Err(CommandError::new(
                code::INVALID_PARAMS,
                format!("size {size} is not between 1 and {MAX_SIZE} pixels"),
            )
            .at(Location::Param {
                pointer: "/size".into(),
            }));
        }
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        let cancel = ctx.cancel.clone();
        let (shape, report, stock, mut diagnostics, ops, region, rotary) = if p.gcode.is_empty() {
            if !p.tools.is_empty() {
                return Err(CommandError::new(
                    code::INVALID_PARAMS,
                    "tools apply to G-code files only",
                )
                .at(Location::Param {
                    pointer: "/tools".into(),
                }));
            }
            // The session's judged run when nothing it depends on changed (M2e.11): after a
            // `job.run` of the same job this draws its stock without running the pipeline.
            let c = crate::reuse::checked(ctx, &loaded, p.setup.as_deref())?;
            let ops = pipeline::op_lines(&c.generated.program, &c.lines);
            let mut d = c.generated.diagnostics.clone();
            d.extend(pipeline::report_diagnostics(
                c.judged.report(),
                c.judged.names(),
            ));
            let report = (
                c.judged.report().pass,
                pipeline::report_value(c.judged.report()),
            );
            let (files, _, _) = c.judged.playback_parts();
            let region = crate::sim_region::final_region(&files, &c.input, &cancel)?;
            let rotary = rotary_picture(&files, &c.input, size, &cancel)?;
            (
                c.input.stock,
                report,
                c.judged.stock().cloned(),
                d,
                ops,
                region,
                rotary,
            )
        } else {
            let c = pipeline::check_files(ctx, &loaded, p.setup.as_deref(), &p.gcode, &p.tools)?;
            let report = (c.report.pass, pipeline::report_value(&c.report));
            let region = crate::sim_region::final_region(&c.files, &c.input, &cancel)?;
            let rotary = rotary_picture(&c.files, &c.input, size, &cancel)?;
            (
                c.input.stock,
                report,
                c.stock.map(Arc::new),
                c.diagnostics,
                c.ops,
                region,
                rotary,
            )
        };
        // A rotary setup's stock is the oracle's tri-dexel one (M6.17), seen from above.
        let picture = match rotary {
            Some(Some(p)) => Some(p),
            Some(None) => {
                let mut e = CommandError::new(
                    NO_STOCK_MODEL,
                    "the oracle could not model the stock, so there is nothing to draw",
                );
                e.diagnostics = diagnostics;
                return Err(e);
            }
            None => None,
        };
        if let Some((img, cell, nx)) = picture {
            return finish(ctx, &p.output, img, cell, nx, report, ops, diagnostics);
        }
        let Some(hm) = stock else {
            let mut e = CommandError::new(
                NO_STOCK_MODEL,
                "the oracle could not model the stock, so there is nothing to draw",
            );
            e.diagnostics = diagnostics;
            return Err(e);
        };
        let top = match shape {
            pathcraft_oracle::StockShape::Box { max, .. } => max.z,
            pathcraft_oracle::StockShape::Cylinder { .. } => {
                return Err(CommandError::new(
                    code::UNSUPPORTED_AXIS_MODE,
                    "cylindrical stock has no top view (tri-dexel: roadmap M6)",
                ));
            }
        };
        // A region the oracle could not give leaves the heightmap's view, with the reason.
        let region = match region {
            Ok(r) => r,
            Err(why) => {
                diagnostics.push(Diagnostic::new(
                    Severity::Warning,
                    REGION_UNSUPPORTED,
                    format!("the thread region is not drawn: {why}"),
                    None,
                ));
                None
            }
        };
        let img = hillshade(&hm, top, size, region.as_ref());
        finish(
            ctx,
            &p.output,
            img,
            hm.grid.cell,
            hm.grid.nx,
            report,
            ops,
            diagnostics,
        )
    }
}

/// The picture of a rotary setup's final tri-dexel stock (M6.17, [`hillshade_tri_dexel`]) with
/// its cell size and its cells along X; `None` on a table setup, `Some(None)` where the oracle
/// has no tri-dexel stock. `cancelled` once `cancel` is set.
#[allow(clippy::type_complexity)]
fn rotary_picture(
    files: &[pathcraft_oracle::ProgramFile],
    input: &pathcraft_oracle::VerifyInput,
    size: u32,
    cancel: &crate::Cancel,
) -> Result<Option<Option<(Image, f64, usize)>>, CommandError> {
    if crate::sim_rotary::check(input)?.is_none() {
        return Ok(None);
    }
    let Some(last) = files.len().checked_sub(1) else {
        return Ok(Some(None));
    };
    let points = [
        // Before the first line of the first file: the stock before the first move.
        pathcraft_oracle::SnapshotAt { file: 0, line: 0 },
        pathcraft_oracle::SnapshotAt {
            file: last,
            line: usize::MAX,
        },
    ];
    let snaps =
        pathcraft_oracle::tri_dexel_snapshots(files, input, &points, cancel).map_err(|e| {
            if e.code == code::CANCELLED {
                return crate::cancelled();
            }
            CommandError::new(
                NO_STOCK_MODEL,
                format!("the oracle's tri-dexel stock: {} ({})", e.message, e.code),
            )
        })?;
    Ok(Some(match (snaps.first(), snaps.get(1)) {
        (Some(Some(start)), Some(Some(end))) => Some((
            hillshade_tri_dexel(end, start, size),
            end.grid.cell,
            end.grid.nx,
        )),
        _ => None,
    }))
}

/// Writes or returns the PNG of `img` (`output`) with the result's fields.
#[allow(clippy::too_many_arguments)]
fn finish(
    ctx: &mut Ctx,
    output: &Option<String>,
    img: Image,
    cell: f64,
    nx: usize,
    report: (bool, Value),
    ops: Vec<pipeline::OpLines>,
    diagnostics: Vec<Diagnostic>,
) -> Result<Output<RenderResult>, CommandError> {
    let bytes = encode_png(&img)
        .map_err(|e| CommandError::new(code::INVALID_PARAMS, format!("PNG encoding: {e}")))?;
    if let Some(path) = output {
        ctx.host.write(path, &bytes).map_err(|e| {
            CommandError::new(code::IO, e).at(Location::File {
                path: path.clone(),
                pointer: None,
                line: None,
                column: None,
            })
        })?;
    }
    Ok(Output {
        value: RenderResult {
            width: img.width,
            height: img.height,
            cell_mm: cell,
            cells_per_pixel: nx as f64 / f64::from(img.width.max(1)),
            pass: report.0,
            sha256: sha256::hex(&bytes),
            png_base64: output.is_none().then(|| base64::encode(&bytes)),
            path: output.clone(),
            report: report.1,
            ops,
        },
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_counts_keep_the_aspect_and_never_upscale() {
        assert_eq!(pixels(200, 200, 1024), 200);
        assert_eq!(pixels(2000, 2000, 1000), 1000);
        assert_eq!(pixels(1200, 2000, 1000), 600);
        assert_eq!(pixels(1, 2000, 10), 1);
    }
}
