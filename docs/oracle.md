# Oracle (`oracle/`, crate `pathcraft-oracle`) **[ORACLE]**

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-23 · **Change:** major (D6: tolerances decided; exact part check added,
> so the gouge tolerance holds on walls)

This file belongs to the owner. Nothing in it changes without the owner's approval (AGENTS.md
rule 1 and "Owner questions"); it is a separate file so that `CODEOWNERS` can protect it. The
oracle's place in the crate layers is in [architecture §2](architecture.md#2-crate-map-and-layers).
Section numbers (§n) refer to this file.

The oracle judges programs. It never generates them. Its design priorities, in order: **independent,
simple, correct, then fast.**

## 1. Inputs

```text
verify(gcode_text, VerifyInput {
    part: Mesh (in WCS),           stock: StockShape (in WCS),
    tools: BTreeMap<u32, tool::Cutter>,    # by T number
    kinematics: kin::Chain,        # data only; the oracle has its own forward kinematics
    limits: Limits { axes: [min,max,max_feed] (linear and rotary), max_cut_feed, rpm: [min,max], wcs_origin: Option<Vec3> },
    expect: Expectations { allowance_xy, allowance_z, scallop_max, safe_z, rapid_policy, ignore_regions: [] },
    resolution: Resolution { cell: 0.05 mm, ... },   # from tolerances.json
}) -> Report
```

The oracle has no `Job` type. The engine (or the CLI `verify` command) converts job data into these
plain inputs. Because the oracle cannot see `Job`, it cannot share its bugs.

A split job (one file per tool, architecture §5) is verified as **one sequence**: the files run in
order on one stock model, so rapid, gouge and coverage checks of each file see the stock the
previous files left. The report gives results per file and for the whole job. Verifying each file
on fresh stock would let a rapid through remaining material pass as a move through air.

## 2. Pipeline

1. **Parse and interpret** with `pathcraft-gcode`. Any parse error fails the program. A word
   for an axis the machine does not have fails it too.
1b. **Forward kinematics** (`oracle::fk`, the oracle's own implementation). Every joint-space
   event becomes a `PoseSegment` (tool tip and axis in the workpiece frame). Moves in which a
   rotary joint changes are subdivided *in joint space*, as the controller interpolates them,
   until the pose path deviates by less than `cell/20`; that bound is added to the check
   tolerances. In v1 no rotary joint moves, so this step is the identity, but it runs and is
   tested.
2. **Static checks** over canonical events (no geometry):
   * The preamble sets units, plane and distance mode explicitly before the first motion.
   * `F` is set before the first feed move. Per-axis feed component `|Δxᵢ|/|Δx|·F ≤ axis.max_feed`.
     `F ≤ max_cut_feed`.
   * `S` is within `[min_rpm, max_rpm]` whenever the spindle is on. No feed move into stock with
     the spindle off (checked in step 3).
   * Every `T` used has a tool definition.
   * Envelope: every endpoint, and the extreme points of every arc (axis-aligned bbox of the arc),
     lies within the axis travel. Rotary joints stay within their `range`, and their feed
     (deg/min, from `G93` blocks too) within `max_feed`. This is absolute if `wcs_origin` is known, otherwise a span check
     plus a warning.
3. **Simulation** through the `StockModel` trait:

```rust
pub trait StockModel {
    fn from_stock(shape: &StockShape, res: &Resolution) -> Self;
    /// Remove the volume swept by `cutter` moving along `seg` (tip and tool axis in the
    /// workpiece frame); report contact. Motion the model cannot represent is an error.
    fn sweep(&mut self, cutter: &CutterShape, seg: &PoseSegment) -> Result<Contact, Unsupported>;
    // Contact { removed_volume, max_depth, cells }
}
/// Extra queries for models with one height per XY column (3-axis only).
pub trait HeightField: StockModel {
    fn height_at(&self, x: f64, y: f64) -> Option<f64>;
}
```

   v1 implements **`Heightmap`**, a regular XY grid over the stock bbox plus the largest tool
   radius. It stores one `f32` top-of-material per cell, sampled at the **cell centre**. It
   returns `Unsupported` for any segment whose tool axis is not +Z. M6 adds `TriDexel` (dexels in
   three directions, after Van Hook and Benouamer & Michelucci) behind the same trait; voxel
   models may follow for 5-axis.

   Sweep algorithm, deliberately simple and **exact at cell centres**:
   * Arcs and helices are first split into chords with sagitta `≤ cell/20`, with z interpolated.
     The chord error `ε_arc` is added to the check tolerances.
   * For a line move from `a` to `b`, and for every cell `q` in the move's xy bbox grown by R:
     `h[q] = min(h[q], min_{t∈[0,1]} z(t) + profile(ρ_q(t)))`, where `ρ_q(t) = |q − xy(t)|`
     (only where `ρ ≤ R`). Every supported profile is convex and nondecreasing in ρ, and `ρ_q` is convex in t,
     so this is a **1-D convex minimisation** with a single minimum. Flat cutters: closed form
     (clip the segment to the disc around `q`, take the lower endpoint z). All others: golden-section
     search to 1e-7 mm. No per-sample "stamping". Stamping leaves artificial scallops, and its error
     analysis is harder to review.
   * A second, independent implementation (dense stamping at spacing `cell/8`) is kept *in tests
     only*. It must agree with the exact sweep within its own stated bound on random moves.
   * Record removal per move, plus the line that last lowered each cell (for blame).
   * **Rapids** (G0) are checked conservatively, because some controllers move axes
     independently ("dog-leg") rather than in a straight line. The tool is swept over the
     axis-aligned box spanned by start and end, at the *lower* of the two Z values. Any removal is
     `rapid_contact`. Rapids that rotate a joint are swept over the whole angle interval (M6).
   * A **feed move that removes material with the spindle off** is an error.
   * **Shank/holder**: the shank (above flute length) is swept like a flat cutter of the shank
     radius at `z_tip + flute_length`. Any removal is `shank_contact`.
   * Fixtures (`KeepOut`) are a second heightmap of obstacles. Workpiece-frame fixtures turn
     with the part; machine-frame ones do not (this matters from M6 on). Any tool, shank or holder contact
     with them is `fixture_contact`.
   * Cost is O(moves × bbox cells × search iterations). That is slow, and obviously correct.

   **Known blind spot of the heightmap** (stated in every report): a defect is missed only if it
   contains no cell centre. For gouges this is closed by the exact part check (step 3b); the blind
   spot remains for leftover and coverage. A sideways gouge into a wall parallel to the grid is
   the worst case: it can be up to half a cell (0.025 mm at c = 0.05) wide without containing a
   cell centre, which is why the exact check exists. Maximum undetectable gouge depth: ball `≈ c²/(4R)` (0.0004 mm at c = 0.05 mm, R = 1.5);
   V-bit of half-angle β: `c/(√2·tan β)` (**0.061 mm** for β = 30° at c = 0.05). V-bit and engraver
   tools therefore get a finer grid (§3).

3b. **Exact part check.** For every feed move, the penetration of the swept cutter into the part
   mesh is computed exactly, without the grid: the same convex-profile property as the sweep
   gives, per triangle, a convex minimisation of the distance between the cutter's lower surface
   and the triangle, and a BVH over the triangles limits the candidates. Penetration deeper than
   `tol.gouge` is a `gouge` with location, depth and line, on walls and floors alike. It is a
   second, independent gouge finder next to the heightmap comparison in step 4; a gouge either one
   finds fails the program.
4. **Comparison with the part**:
   * `part_h[q]`: the part's upper envelope at cell centre `q` (the max z of all triangles covering `q`,
     found by rasterising each triangle over the cells in its bbox). Cells outside the part get
     `−∞` (stock should be fully removed there, down to the setup's floor if any).
   * The comparison below is defined on height fields. Tri-dexel models get their own
     comparison in M6; the report format stays the same.
   * **Achievable surface** `ach[q]`: the best a 3-axis cutter can do. This is the morphological
     *opening* of `part_h` by each finishing tool's profile, taking the minimum over tools:
     `drop[p] = max_q (part_h[q] − profile(|q−p|))`, then `ach[q] = min_p (drop[p] + profile(|q−p|))`.
     These are brute-force loops over neighbouring cells. This is how the oracle tells
     "the tool physically cannot reach" from "the strategy missed it" without trusting the
     strategy's warnings.
   * **Gouge**: `stock_h[q] < part_h[q] − tol.gouge`. The report gives location, depth, and the
     line of the move that caused it (the simulator records the last move that lowered each cell).
   * **Unexpected leftover**: `stock_h[q] > max(part_h[q] + allowance_z, ach[q]) + scallop_max + tol.leftover`
     and `q` not inside a declared `ignore_region`. A declared region is still *reported* (as info),
     and the corpus tracks its area, so a strategy cannot quietly excuse itself.
5. **Report** (JSON, deterministic): pass/fail, counts and the worst instances of every check,
   coverage `%` (cells within tolerance of target), removed volume, max gouge, max leftover,
   simulator resolution and sampling error bounds, runtime (informational, excluded from golden
   comparisons).

## 3. Tolerances (`oracle/tolerances.json`) **[ORACLE]**

Decided by the owner (D6). `oracle/tolerances.json` holds these values; only the owner changes them.

| Quantity | Value | Rationale |
|---|---|---|
| Heightmap cell size | **0.05 mm** (corpus and default verify) | Below desktop-mill repeatability (~0.02–0.05 mm), so the simulation is not the weakest link. Memory: 100×100 mm stock → 4 M cells × 4 B = 16 MB; 300×300 mm → 36 M cells = 144 MB. |
| Cell-count cap | 64 M cells; above this, cell becomes 0.1 then 0.2 mm, *and the report says so* | Keeps verify usable for full-bed jobs. The coarsening is deterministic. |
| Cell size for V-bit / engraver moves | **0.01 mm**, on tiles covering only the engraving region | Brings the V-bit blind depth to ≈ 0.012 mm at β = 30°, close to `tol.gouge`. |
| Sweep accuracy | exact per cell (golden section to 1e-7 mm) | No sampling error term. |
| Arc chordal error in sim | ≤ cell / 20 (0.0025 mm), added to check tolerances | The chord lies inside the arc. |
| `tol.gouge` | **0.01 mm** | Gouges are the worst failure. At the corpus cell size this is the strictest value that still clears f32 noise and post rounding (0.001 mm). It holds everywhere, walls included, because the exact part check (§2, step 3b) does not depend on the grid. |
| `tol.leftover` | **0.02 mm** above target (`target = part + allowance`, or the achievable surface) | Looser than gouge. Leftover material is a quality issue, not a safety one. |
| `scallop_max` | from the operation (declared), default 0.01 mm for finishing | Scallops are expected. Their declared height is checked against the analytic formula. |
| `tol.rapid_contact` | **0** removed cells (any contact is an error) | Rapids must never touch stock. |
| Rapid clearance | Rapids across the part stay on or outside the clearance surface (`z ≥ safe_z` for a plane, `r ≥ safe_r` for a cylinder). Vertical G0 descents must stop ≥ **1.0 mm** above the simulated stock under the full tool footprint | "Rapid below safe Z" is an error, not a warning. A keep-down rapid policy is a later, opt-in mode (`rapid_policy = clearance(2.0 mm)`). |
| Feed limits | exact (relative tolerance 1e-9 after unit conversion) | Hard machine limits. |
| RPM limits | exact | Same. |
| Envelope | exact (0 mm margin), tool tip position | Holder or stick-out envelope comes later with holder geometry. |
| Post arc rounding | radius mismatch ≤ **0.001 mm** after rounding; IJK only, never R-format; ≤ 180° per block | Beats the strictest *documented* controller limit (NIST RS274NGC / Mach3: 0.002 mm). GRBL's limit is not documented. See [gcode.md](gcode.md) §1. |
| Analytic: volume | `|V_sim − V_true| ≤ √2·P·cell·d` (P = boundary length, d = depth) and ≤ 1 % | Derived from boundary-cell count. Typical observed error is far smaller. |
| Analytic: scallop | `h_true − m·cell/2 − 1e-4 ≤ h_meas ≤ h_true + 1e-4` (`m` = surface slope at cusp) | A cusp between samples is under-measured by at most slope × half cell. |
| Analytic: hole position | centroid of removed cells within **0.25 × cell** of nominal | Digitised-disk centroid error is a small fraction of a cell. |

Rationale for "slow and simple": with a 6 mm tool at 0.05 mm, a 1 mm move touches ~3 k cells
(≈ 30 golden-section iterations each for non-flat tools). A 10 m toolpath is therefore ~10⁹–10¹⁰
operations, which is minutes per op single-threaded. The oracle may use `rayon` over *independent* work only
(different moves cannot be parallelised because they conflict on cells; different *checks* and
different *corpus cases* can). A faster path, such as exact per-cell segment minima, can be
added later as a second implementation that must agree with the simple one.

## 4. Analytic tests (known answers)

* **Pocket volume**: rectangular, circular and island pockets with a flat end mill. Compare with
  the closed-form volume (area minus corner fillets of radius R, times depth).
* **Ball-end scallop** on a flat floor: `h = R − √(R² − (s/2)²)`. Stepover is chosen as a multiple
  of the cell so cusps land on sample points.
* **Scallop on a slope** θ: effective stepover `s/cos θ` for raster passes perpendicular to the slope.
* **Hole positions**: drill a grid. Hole centres come from removed-cell centroids and from
  the canonical event positions.
* **Facing flatness**: max-min of `stock_h` over the faced area must be 0 (flat tool, same Z).
* **Injected faults** (the M0 exit criteria): one feed move pushed 0.5 mm into a wall must give a
  gouge at the right line; one G0 moved through stock must give a rapid-contact error at the right line;
  a missing `G21` must fail; F above the limit must fail.

## 5. Reference corpus (`corpus/`)

Each part directory holds `part.stl` (and `part.step`/`part.dxf` when relevant), `expect.json`
(applicable operations and their parameters, and **floors**: min coverage %, max leftover area,
max runtime ×), and `README.md` (what it tests). Planned set: open pocket, pocket with 2 islands,
slot narrower than the tool (must warn: unreachable), thin wall 0.8 mm, hole grid (5 diameters),
chamfered block, hemisphere R25, engraved text (single-line font), stepped bosses, PCB isolation
board (later).

`cargo xtask verify-corpus` runs every part × every applicable op through
engine → post → oracle and writes `target/corpus/report.json`. It fails if:
any gouge, rapid, limit or envelope error; any metric worse than its floor; or any floor in the diff
lower than on `main` (floors only rise; checked against `git show main:corpus/...`).
