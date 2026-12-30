# Oracle (`oracle/`, crate `pathcraft-oracle`) **[ORACLE]**

> **Last reviewed:** 2026-12-18 (oracle review after the M2 and M3 close)

This file belongs to the owner. Nothing in it changes without the owner's approval (AGENTS.md
rule 1 and "Owner questions"); it is a separate file so that `CODEOWNERS` can protect it. The
oracle's place in the crate layers is in [architecture §2](architecture.md#2-crate-map-and-layers).
Section numbers (§n) refer to this file.

The oracle judges programs. It never generates them. Its design priorities, in order: **independent,
simple, correct, then fast.**

The oracle reads programs through `pathcraft-gcode`, so a parser change can change what the oracle
sees. The parser is therefore part of the oracle's trust boundary, and owned like it. So is the
verification reference, `pathcraft-reference` (`crates/reference/`, L4½, D36): a 2D job without a
`verify_part` is judged against the part it derives from the job (architecture §3), so a bug there
can make a wrong program pass. It reads the job, not the strategies, with its own reading of the
selection rules (even-odd nesting, circles, and under `geometry.overlaps` `join` the union of curves
that cross, overlap or touch, D97, built without `geom`'s boolean operations, refusing as
`crossing_curves` a curve inside a joined overlap and a counter touching its outline, D99), and a
test checks that both readings agree on every corpus drawing; `cargo xtask layers` keeps it, like
the oracle, off the generator crates. It also rebuilds each profile tab, which the oracle excuses as
intended leftover (§2 step 4); for that alone it may call `geom`'s offsetting (D47), so a shared
offsetting bug could at worst excuse leftover inside a tab-sized band, or change which parts the tab
hold check judges (§2 step 4b, a `warn` finding), never a `block` finding.

**Wrapped jobs (M7.7, D69).** A setup whose operations are all wrapped onto a cylinder (architecture
§12.1) is judged against `reference::wrap::wrapped_part`: the stock cylinder (or the `radius`
cylinder) minus each removal, read from the job with the reference's own map of the unrolled plane
onto the cylinder (D145), never `strategy::wrap`. A removal's walls are the cutter's side, parallel
to the tool axis where it cut (a slot keeps its width at every depth); its own approximations (the
footprint's exact support function, a bound at each material corner, facets between radii and around
the cylinder) put each wall at most `derive::LINEAR_TOL` outside the true one, on top of what a
drawing's arcs and a profile's band add as on the plane, and never inside it: they can hide leftover
of that size but never make a gouge. The floor is the cylinder `r_w + bottom`, depth measured
radially (D144). What it cannot represent (removals that overlap or reach the cylinder's ends, walls
that meet below the surface, an outside profile, engraving and laser operations) is `unsupported`,
never approximated.

**Nested sheets (issue #305).** On a setup with nesting instances
the derived part keeps every instance of every part standing against the other parts'
operations (`reference::setup_standing`, `derive::derived_part_standing`): each cut records the
part its operation works on, and a face inside another part's outline is not lowered by it, so a
cut into a neighbouring instance is a gouge. A part's own operations, and cuts of no particular
part (facing), remove as before. Every part with an instance counts, machined or not. A drawing's
outline is read by the reference (the outer boundaries of its regions, arcs as polygons outside
them); a mesh or STEP part's silhouette comes from the caller, and without it the derived part is
`unsupported`, never a part dropped silently. Test:
`the_oracle_reports_a_cut_into_a_neighbouring_instance` (`crates/reference`).

**V-carvings (M5.37, D79).** For a `vcarve`
the reference derives the carved shape from the job alone (`reference::carve`,
`reference::sloped`, `reference::terrain`): inside the regions the surface lies
`start_depth + ρ / tan(angle/2)` below the stock top, `ρ` the distance to the drawn outline, no
lower than the floor (the bit's cutting depth, its cone's height at most its flute length, and
`heights.bottom`, whichever is higher; in flat-bottom mode `heights.bottom`, which may not lie
below the cutting depth); outside them, with a start depth, `start_depth − dist / tan(angle/2)`
below the top, no higher than it (the cone cutting above the start plane). The start depth is
the `vcarve`'s `start_depth` (M5.38). Where the bit cannot reach (a region
wider than it cuts at the limit, without flat-bottom mode) the derived part is still floored
there, so what the bit leaves is leftover the oracle reports, like the strategy's
`depth_limited` warning. The distance comes from the outline's segments and vertices, never
from the medial axis the strategy follows (`medial_axis` is on the crate's `deny_calls`); each
vertex's cone is modelled by planar facets that stray at most `CONE_FACET_TOL` from it
(0.001 mm, the owner's value, issue #397, 2026-12-06: the reference's `LINEAR_TOL` for arcs), always towards removing more, so the derived part is never larger than the
carving. A `pocket` or `adaptive` on a carving's curves with `heights.allowance_xy` clears for
it (the job's flat-bottom recipe): its removal is the regions at least the allowance from the
outline, measured with the carving's own distance field. Only sharp V-bits (`tip_d` 0) are
derived; a flat tip is `unsupported`. Tests: `crates/reference/src/carve/tests.rs` (the analytic
surface, never exceeded), `crates/reference/tests/vcarve_corpus.rs` (the corpus V-carvings judged
against the derived part exactly as against their `carved_plate` models, which the derived part
must match within 0.002 mm, the owner's bound (issue #397, 2026-12-06: twice the facet
tolerance; measured at most 0.000975 mm); a wall cut past the outline and a floor too deep caught at their lines).

**The derived surface's cell arrangement (D142).** `reference::sloped` clips each triangle of the
stock's faces into convex cells on its own, in floating point, so the cells' corners and edges
are computed once per cell, and where the drawing and a carving's distance field coincide in
exact arithmetic (an inlay plug's margin arcs centred on the design's corners) they leave
slivers from 1e-9 to 1.2e-8 mm wide. `reference::terrain` therefore welds copies of a corner
within `terrain::WELD` and then snap rounds the arrangement of the cells' edges (J. D. Hobby,
CGTA 13, 1999; Guibas and Marimont, IJCGA 8, 1998) on a grid of `terrain::SNAP` = **2⁻²³ mm** (about 1.19e-7),
the owner's value (D170): every pixel of the grid that holds a corner or a crossing of two edges is hot,
every edge runs through the centre of each hot pixel it meets, and each snapped cell, weakly
simple, is split into simple loops. Neighbouring cells share their edges corner for corner, and
a sliver whose corners fall in hot pixels the edges beside it pass closes up. The limit: snap
rounding keeps the topology of its input, so it holds for cells whose copies of a corner, and
corners on another cell's edge, agree within `WELD` (`sloped`'s differ by about 1e-14 mm);
copies farther apart on either side of a pixel's border, or a corner exactly on a border one
float step off its neighbour's edge (coordinates on odd multiples of 2⁻²⁴ mm, which designs
drawn in decimal or binary fractions do not meet, as they met the borders of a 1e-7 mm grid at
multiples of 1/256 mm), are refused, never repaired. Heights at one snapped corner within
`terrain::SAME_HEIGHT` = **2e-7 mm** are one (D170): half a pixel off where two cells meet, a
60° bit's slope splits them by up to that. The grid is about 10 times the largest rounding seen
and 8e4 times below `gouge_mm`, so the derived part moves by less than a pixel. Rejected: one
scale of 1e-7 mm for the earlier weld, on-edge and sliver distances (a cascade of distance
tolerances, which moved the failure elsewhere with every ordering tried), and exact shared
corners carrying the lines that make them (the most robust, but days of work for no difference
the oracle can see). Tests: `crates/reference/src/terrain/tests.rs` (a sliver closing up,
copies of a corner across a pixel's border, partitions whose copies agree within `WELD`, a
weakly simple loop split, an edge too long to file refused, a T-junction a float step across
a border), `crates/reference/tests/inlay_plug_margins.rs` (the plug of issue #143 at every margin
from 3 to 7 mm in steps of 0.1 mm, and moved by multiples of 1/256 mm and in, and a groove 0.02 mm too deep at a snapped corner reported at its line).

**Chamfers on picked edges (D137, M2j.15).** A chamfer that picks a STEP part's edges is judged
against the part with the bevel it asks for taken off, which the reference derives from the job
and the part alone (`reference::bevel`): the picked edges chained into closed loops where a
vertical wall below meets a horizontal planar face above; the top lowered to
`h − d·(1 − s/w)` within the operation's `width` `w` of the loop, `d = w / tan(α/2)` for the
tool's included angle `α` (a mitre where the material turns in, an arc within the reference's
`PATH_TOL` of the circle, its chords inside it, where it turns away); the walls clipped at
`h − d`; the result checked closed. Anything else (a sloped top, a leaning wall, an open chain,
a bevel deeper than its wall, bevels that meet or touch, a segment of no length across the tool
axis, other part geometry in the wedge a bevel removes, a mesh part) is `unsupported`. The faces'
directions are read within `bevel::FACE_ANGLE_TOL` and the loop's height within
`bevel::HEIGHT_TOL` (D139's 0.01° and 1e-3 mm in a new use, approved by the owner on 2026-12-21).
The surgery's work is held to the reference's `MAX_OWNER_WORK` and its output to
`bevel::MAX_OUTPUT` vertices and triangles (the derived part's segment cap in a new use,
approved by the owner on 2026-12-21), past either `too_large`. Bevels whose inner lines come
within `bevel::MEET_TOL` (D139's 1e-3 mm reused as a distance, approved by the owner on
2026-12-21) of each other or of another boundary of the top face are refused as meeting. Every triangle of the bevelled part keeps the
face it came from, and each chamfer's bevels form a face after the part's, so the target faces
(§2 step 4) are read over the bevelled part's own triangles: a face selection names the part's
faces, a chamfer on edges its bevels (`faces::target_triangles_bevelled`). Tests:
`crates/reference/src/bevel/tests.rs` (a straight-edged and a circular loop against the
analytic bevel; the bevel no gouge, a cut `tol.gouge` + 0.002 mm past it a gouge, at an arc
corner too, an uncut bevel and a cut 0.05 mm short of it leftover; each refusal) and the
engine's `a_bevelled_part_takes_its_target_faces_over_its_own_triangles`.

**Inlays (M5.39, D113).** An inlay plug's `inlay` link and a clearing pocket's `clears` link
never reach the reference. Before it plans and before it calls the reference, the engine
resolves them into a plain flat-bottom `vcarve` (the pocket's bit, `start_depth` S = Df −
glue_gap, `heights.bottom`, on the mirrored design curves plus the margin outline) and plain
`pocket` operations with the same selection and their allowance. The reference judges those as
above. An engine test holds the resolution equal to a hand-computed pair. This independence is
weaker than D33's: a mistake in the resolution (a wrong S, a wrong margin region) reaches the
generator and the oracle alike, so the oracle would judge the plug against a wrong target. Two
things limit that: the mirroring comes from the job's own part transform, which the reference
applies itself; and the planner's fit check compares the plug, depth by depth within
`tol.gouge`, with the pocket the oracle judged independently.

The oracle uses `pathcraft-mesh` for the mesh type only. That crate also holds
generator code: its BVH queries and drop-cutter (`for_each_in_xy`, `triangles_in_xy`,
`ray_hit`, `drop_at`, `drop_many`), which the oracle may never call: they are on its
`deny_calls`, which `cargo xtask layers` enforces, and the oracle has its own BVH.

**Enforcement.** `.github/CODEOWNERS` names the owner for `oracle/`, this file,
`crates/gcode/`, `crates/reference/`, `.github/CODEOWNERS` and
`.github/workflows/owner-paths.yml`. GitHub requires the owner's review for them only once
branch protection on `main` asks for code-owner review, which is an open owner question (D15,
[roadmap.md](roadmap.md), "Open"). Until then the rules in AGENTS.md guard these paths: agents write them only when the owner assigns the work, from a
session that writes no generator code in that milestone, and the owner reviews every such change
before it merges (AGENTS.md, "Parallel agents", D33). The `owner-paths` CI job lists every change
to them in its run summary and fails a pull request that mixes them with other files, unless the
owner labels it `oracle-mixed` (D35). Owner-signed commits checked by an xtask were considered and
not chosen (D15).

## 1. Inputs

```text
verify(gcode_text, VerifyInput {
    part: Mesh (in WCS),           stock: StockShape (in WCS),
    dialect: gcode::Profile,       # the target controller's parser profile
    fixtures: [KeepOut { name, min, max, frame: Workpiece | Machine }],
    tools: BTreeMap<u32, tool::Tool>,      # by T number; data only (cutter, measured_d, flute_length, shank_d, stickout, holder, max_ramp_angle, center_cutting)
    kinematics: kin::Chain,        # data only; the oracle has its own forward kinematics
    limits: Limits { axes: [AxisLimit { name, min: Option, max: Option, max_feed }] (linear and rotary), max_cut_feed, rpm_min, rpm_max, wcs_origin: Option<Vec3> },
    expect: Expectations { allowance_xy, allowance_z, scallop_max, rapid_policy, ignore_regions: [],
                           clearance: Plane { z } | Cylinder { point, axis, radius, unit_body_in_fixtures },
                           faces: Option<Vec<u32>>, target_triangles: Option<Vec<bool>> },
    resolution: Resolution { cell: 0.05 mm },   # from tolerances.json
    start: Vec3,                   # where the reader puts the tool tip before a file's first move (WCS): an
                                   # assumption, not a fact (§2 step 2, "Start position"); rotary axes start at 0
    tessellation_tol: Option<f64>, # the importer's tessellation tolerance, when known; stated in the report
}) -> Report
```

The oracle has no `Job` type. The engine (or the CLI `verify` command) converts job data into these
plain inputs. Because the oracle cannot see `Job`, it cannot share its bugs.

**Operations** are a second, optional input (`verify_operations`): a list of
`OpSpan { name, file, first_line, last_line, target_deg: Option }`, the lines of the posted files
each operation wrote and, where the operation declares one, its engagement target. With it the
oracle measures the radial engagement (§2 step 3c) and reports it per operation name. Spans may
share a name (they are one operation, and must agree on the target) and may not overlap;
malformed spans are `invalid_input`. Without the list the report has no `engagement` section and
with it everything outside that section is the same byte for byte (`oracle/tests/engagement.rs`).

**Tools** are read as data, without `pathcraft-tool`'s helpers: a flat, ball or bull-nose end
mill becomes the oracle's own cutter shape, its measured diameter (`measured_d`) replacing the
nominal one; a bull-nose keeps its corner radius as written, and the oracle checks it
(`0 < r < d/2`, finite) itself, else `invalid_input`. A V-bit, chamfer mill or engraver becomes
the oracle's cone (`profile::cone_shape`): its tip flat (`tip_d`, an engraver's `tip_flat`), its
included angle and its body diameter, checked by the oracle itself (angle above 0° and below
180°, tip at least 0 and below the diameter, a finite cone height), else `invalid_input`. A
measured diameter on a cone kind is `invalid_input` too: its cut width comes from its angle and
tip, and the oracle cannot know which of them the measurement changed. A thread mill is read as
§2c item 1 says. A cutter kind the tool crate gains later (a drill) is `invalid_input` until the
oracle simulates it. A cutter whose shank is narrower than itself (a necked tool, a cone wider
than its shank among them) is simulated with its neck (§2 step 3, "A necked cutter", #41).

**The part** is exactly the mesh the job used (for a 2D job without `verify_part`, the mesh
`pathcraft-reference` derives, above), so strategies and oracle never judge different
geometry. How closely that mesh follows a CAD model (STEP or 3MF tessellation) is the importer's
job; the report states the import's tessellation tolerance when it is known, so a pass is never
read as "within `tol.gouge` of the CAD model" when the mesh is coarser. The oracle checks on its
own, without trusting the importer, that the mesh is closed and edge-manifold (every edge used
by exactly two triangles, no triangle repeating a vertex), because the exact part
check (§2, step 3b) needs a well-defined inside. Any other mesh is the `block`
finding `part_not_closed`, located at the first bad edge in triangle order.

A split job (one file per tool, architecture §5) is verified as **one sequence**: the files run in
order on one stock model, so rapid, gouge and coverage checks of each file see the stock the
previous files left. The report gives results per file and for the whole job. Verifying each file
on fresh stock would let a rapid through remaining material pass as a move through air.

## 2. Pipeline

1. **Parse and interpret** with `pathcraft-gcode`, in strict mode with the target dialect's
   profile. Any parse error fails the program. A word for an axis the machine does not have fails
   it too. The oracle's verdict holds only for G-code whose meaning it knows, so it accepts only
   constructs whose meaning is verified for that dialect ([gcode.md](gcode.md) §1–2). Anything
   whose meaning depends on controller configuration or differs between controllers is a `block`
   finding, even where the parser alone only warns: G28/G30/G28.1/G30.1 (`W-G28`), block delete `/`
   (`W-BLOCKDEL`; the controller's switch decides whether the line runs), motion before G20/G21
   (`W-NOUNITS`), arcs before an arc-distance mode on profiles where it is configurable
   (`W-NOARCMODE`), words after M2/M30 or after the closing `%` (`W-AFTEREND`: the reader
   stops at the program end, so those words are not verified, and a sender that streams on
   sends them; blank lines and comments there are no warning; issue #230), and path control
   (`W-PATHCTL`): G64 and G61.1 always, and G61 on profiles
   that do not document it as exact-path mode. Where the profile does (`g61_exact_path`:
   RS274NGC, so LinuxCNC; D29), G61 makes the programmed path the cut path, which is the path
   this oracle checks, so the parser does not warn and the oracle accepts it. `W-LIMIT` (warnings
   past the parser's cap) blocks too, because the warnings it hides could be any of these.

   **The FluidNC profile** (`gcode::Profile::fluidnc`; its values are the owner's, D94). It
   holds what FluidNC's documentation states ([gcode.md](gcode.md) §2 items 12
   and 13) and gives an error for everything else; the tests are `fluidnc_*` in
   `crates/gcode/src/tests.rs` and `oracle/tests/fluidnc.rs`.

   | Value | Set to | Source and reason |
   |---|---|---|
   | Arc radius tolerance | **0.002 mm**, 0.0002 in | The NIST value, as on the other profiles. FluidNC documents no limit: `arc_tolerance_mm` is the accuracy of its arc segments, and error 33 has no number. The posts guarantee 0.001 mm (§3), so the margin is the same as on GRBL. |
   | I/J mode | incremental only: G91.1 read, G90.1 an error | Grbl_Esp32 lists G91.1 alone; FluidNC's page names the group and no member. |
   | Arc P word (turns) | read | Documented. |
   | R-format arcs | read as on every profile (`W-RARC` near 180° and 360°) | The page has the heading and no text; the meaning is taken from RS274NGC, which FluidNC says it follows closely. |
   | Comments | `( )` and `;`; `(MSG text)` and `(MSG, text)` are messages | Documented. |
   | M6 | read as a tool change that sets S to 0; the reader zeroes S at every M6, also an S of the M6 block | Documented: S is set to 0 when T changes within the spindle's range. Whether T changed depends on the tool in the spindle at the start, and the order of S and M6 in one block is not stated, so both read as the worse case. A macro or tool changer that M6 runs from the machine's configuration is not seen, as on RS274NGC. |
   | G53 | needs G0 or G1 in its block | `G53 X20` is documented as a "G0 move"; under modal G1 the reader would otherwise have to guess. |
   | Units before G20/G21 | mm, with `W-NOUNITS` (a block finding) | Documented start-up state. |
   | Line length warning | 70 characters | Not documented; PathCraft's limit for the GRBL family. |
   | G93, M7 | read | Documented. |
   | G80 | read | Grbl_Esp32 lists it; FluidNC's parameter page names it as the motion mode "None". |
   | G61, G61.1, G64, G95, G98/G99, M1, M60 | error | Not listed by FluidNC. Grbl_Esp32 lists G61 without a meaning. |
   | M7.1, M8.1, M61–M67, M70–M73, M56, G38.x, G43.1, G10, G92; parameters, expressions, O-words, `$` lines, S sequences | error | Documented, but controller state, inputs or program flow the reader cannot judge. |

   Two things the profile cannot see are assumptions about the machine: `arc_tolerance_mm`
   lets the cut arc lie inside the programmed one by up to that value (0.002 mm by default, at
   most 1 mm), and an `m6_macro` or `atc` moves the machine during M6. A stated arc tolerance
   (`Profile::arc_tolerance_mm`) above `tol.gouge` is `arc_tolerance`, a block (D94); so is an
   arc in a program for a machine that states none (`Profile::arc_chords`, below).

   **The Smoothieware and Makera profiles** (`gcode::Profile::smoothieware`: stock Smoothieware
   V1, CNC build, `grbl_mode` on; `gcode::Profile::makera`: Makera's branch of it on the Z1 and
   Z1 Pro; D100, the values are the owner's). They hold what the controllers'
   user documentation states and give an error for everything else; each rule's source is in
   the `///` notes of the two functions, and the tests are `smoothieware_*` and `makera_*` in
   `crates/gcode/src/tests.rs` and `oracle/tests/smoothieware.rs`. Sources, read 2026-12-09:
   SMO ([gcode.md](gcode.md) §8) and its pages `/g2`, `/g3`, `/g28`, `/g30` and `/grbl-mode` on
   smoothieware.org; Makera's code list, https://wiki.makera.com/en/supported-codes (written
   for the Carvera; the Z1 firmware's README names it as its code list).

   | Value | Smoothieware | Makera | Source and reason |
   |---|---|---|---|
   | Arc radius tolerance | **0.002 mm**, 0.0002 in | the same | The NIST value, as on the other profiles: neither documents a check of the end point's radius. |
   | I/J/K | from the start point; G91.1 and G90.1 errors | the same | Both document "relative coordinates" and list no word for the mode. |
   | Arc R word | read (`W-RARC` as on every profile) | error | Smoothieware V1 documents it (V2 refuses it); Makera's page does not have it. |
   | Arc P word (turns) | error | error | Not documented. |
   | Motion word | G0, G1, G2 or G3 in every motion block | the same | Smoothieware: G2/G3 "not modal", and a line under a modal code needs a leading space. Makera's page drops the notes on modal motion. |
   | F word | only in a G1/G2/G3 block | the same | F on G0 "is remembered by subsequent commands" and G1 "takes the same F parameter": whether the two share one value is not stated, and the readings differ for a G1 after a `G0 … F`. |
   | Comments | `;` to the end of the line; a parenthesis is an error, and after the program end it is unread words (`W-AFTEREND`); no `MSG` message | the same | Smoothieware documents `;` alone. Makera's page says nothing about comments: `;` is read on the strength of Smoothieware's page [J]. |
   | Case, N numbers, `%` | uppercase only; N and `%` errors | the same | "Lowercase is reserved for commands"; N and `%` are not documented. |
   | Program end | no end word is read: M2 is not listed, and **M30 is an error** ("Delete file from SD card"). A file ends without an end word: its text simply ends (D101). | **M30** ("End of the program, no action"); M2 an error | Documented. |
   | G94 | read | error | Listed by Smoothieware only. |
   | WCS | G54–G59.3 | G54; the others errors | As listed. |
   | Coolant | M9; M7 and M8 errors | M7 ("Starts the airflow", read as the mist output) and M9; M8 an error | As listed. |
   | G4 | P in seconds | P in seconds | Smoothieware: seconds "in grbl mode", which the profile assumes; Makera: `P<seconds>`. |
   | G28 | `W-G28` (a block finding), G28.1 too | `W-G28`; G28.1 an error | It parks or homes by `grbl_mode` (Smoothieware) or goes to a "clearance position" (Makera). |
   | G30, G53, T, M6 | errors | errors | G30 probes. G53 acts on "the directly following G0/G1", which may be the next line. T selects the tool "for the commands that follow" and "is not compatible with the G-code spec". M6 is not listed by Smoothieware; Makera lists it for the Carvera's tool magazine, and what it does on a Z1 is not documented. |
   | G40, G49, G80, G93, G95, G61, G61.1, G64, G98/G99, M0, M1, M4, M60 | errors | errors | Not listed. A Smoothieware preamble carries neither G40 nor G80 (D102). |
   | Units before G20/G21 | mm, with `W-NOUNITS` (a block finding) | the same | Documented start-up state. |
   | Line length warning | 70 characters | 70 characters | Not documented; PathCraft's output limit [J]. |
   | The controllers' own codes (G10, G29–G33, G38.x, G43.2, G92.x, M17–M999 of the printer, laser, probe and machine functions), console commands | errors | errors | Unknown codes, as on every profile. |

   Assumptions about the machine the profiles cannot see: the controller cuts an arc as line
   segments within a configured accuracy (Smoothieware V1's page names no setting or default;
   Makera's says nothing), `grbl_mode` is on, and on a Makera machine no height map (G32) is
   active, which would make the cut Z follow a probed surface.

   **Arcs cut as line segments** (`Profile::arc_chords`, D94, D112): FluidNC, Smoothieware,
   Makera and GRBL 1.1 cut G2/G3 as line segments within an accuracy the program does not show.
   On these profiles the first arc of each file is `arc_tolerance`, a block at its line, unless
   the machine states that accuracy (`controller.arc_tolerance_mm`, at most `tol.gouge`); on
   GRBL the block names `$12`. RS274NGC does not set the flag. An unstated GRBL `$12` is not
   assumed to be its documented default of 0.002 mm (D112): a user who raised it could pass
   unseen. The bundled GRBL machines state 0.002 mm.
1b. **Forward kinematics** (`oracle::fk`, the oracle's own implementation). Every joint-space
   event becomes a `PoseSegment` (tool tip and axis in the workpiece frame). A move in which a
   rotary joint changes (M6.6: a rapid; a feed move, M7.6, below)
   is subdivided *in joint space*, as the controller interpolates it, into pieces that turn
   every rotary joint by at most a quarter turn and whose pose path deviates from them by less
   than `cell/20` (a piece of whole turns has its midpoint pose at its ends, so the midpoint test
   alone would pass it). The bound is the report's `fk_subdivision_mm` (0 when no rotary joint
   moves); a move that needs more than `fk::MAX_PIECES` pieces is `unsupported`, never coarsened.
   Without rotary motion this step is the identity.

   **A feed move that turns a rotary joint** (M7.6; `oracle/src/turning.rs`, tests
   `oracle/tests/rotary_feed.rs`) is judged on a rotary setup (the clearance cylinder and its
   tri-dexel stock), on a chain whose part side is the one rotary joint and whose tool side is
   linear joints; any other chain is `unsupported_axis_mode`, and so is such a move under a
   plane clearance, in a laser program or in an arc. The controller moves every joint linearly
   (gcode.md §2 item 15), so the tip is `p(s) = R(−θ(s))·(x(s) − c) + c` with the linear axes'
   `x(s)` and the angle `θ(s)` linear in `s`. The oracle's own bound (not `kin`'s, D33): a
   piece of the move swept as a straight move between its true tip positions, at the tool
   axis of its middle, holds every point of the true tool that can lie within `safe_r` of the
   axis within `ε = δ + |Δθ|/2 · V` of the swept tool. Here `δ ≤ (|Δθ|²·ρ_max + 2|Δθ|·|Δx⊥|)/8`
   is the chord's deviation from `|p″|`; `Δθ` (radians) and `Δx` are the piece's; `ρ` is the
   distance of `x` from the axis line; and `V = √((safe_r − t_min)₊² + R²)` is the farthest
   such point from the tip, with `t` the tip's tangent height (linear in the linear joints,
   invariant under the turn) and `R` the widest radius of the cutter, the shank and the holder
   pieces below that reach. The move is split evenly into the fewest pieces whose `ε` stays
   within `ε_arc = cell/20`, the arc chords' value (more than `fk::MAX_PIECES` is
   `unsupported`). Each piece is a fixed-axis feed piece of step 3, its exact part, fixture,
   shank and holder checks with the cutter grown by `ε` as on an arc's chords, its cut
   ungrown; then the tool is cut once more at the move's end pose, so a retract from there
   sees the stock the true tool leaves. Its descent angle is the steepest of its chord and the
   true tip direction at its ends. Machine-frame fixtures are judged on the joints, as for every
   move on a rotary setup. A feed move that is the first to command a rotary joint turns it
   from wherever it stood (D66) and is `start_unknown`. The largest `ε` is the report's
   `fk_subdivision_mm`.
2. **Static checks** over canonical events (no geometry):
   * The preamble sets units, plane and distance mode explicitly before the first motion.
   * `F` is set before the first feed move. A units change (G20/G21) while an F is stored is a
     parse error (`E-UNITS-MID`), never a rescaled feed: controllers differ on whether they
     convert F at the word or at the move, so the limit checks below would otherwise read a
     feed 25.4 times off (issue #232). Per-axis feed component `|Δxᵢ|/|Δx|·F ≤ axis.max_feed`;
     on an arc, the largest share of the tangent along the axis anywhere on it (`oracle::arc`).
     `F ≤ max_cut_feed`.
   * `S` is within `[rpm_min, rpm_max]` whenever the spindle is on. No feed move into stock with
     the spindle off (checked in step 3).
   * Every `T` used has a tool definition.
   * **Start position.** Where the machine stands when a file starts is unknown: the operator
     has just loaded a tool and set Z zero, and the text cannot say. `start` only gives the
     reader a place to count from. Until the program has set a linear axis itself (an axis word
     in absolute distance mode, or under G53; an incremental word sets nothing), the reader's
     value for it is that assumption. A move that begins while X, Y or Z is unset is verified
     only when its path cannot depend on the assumption: a straight move along Z alone that ends
     at a programmed height on or above the clearance plane (the retract that opens a file), or
     a straight move in XY alone at a programmed height on or above the clearance plane. Any
     other move from there (a rapid with X, Y and Z together, a descent before X and Y are set,
     an arc) is the `block` finding `start_unknown`, at its line. This holds for every file of a
     split job: the files run on one stock model, but each starts with the machine anywhere.
     Why: read from an assumed (0, 0, safe Z), a first `G0 X0 Y0 Z2` is a move along Z through
     air; on the machine it is a diagonal or dog-leg rapid below the clearance plane from
     wherever the tool was (issue #229; tests in `oracle/tests/start.rs`).
   * Envelope: every endpoint, and the extreme points of every arc (axis-aligned bbox of the arc),
     lies within the axis travel (`Limits.axes`, rotary axes included). This is absolute if
     `wcs_origin` is known, otherwise a span check plus a warning. A rotary value is a machine
     value (the WCS origin offsets X, Y and Z only), so the rotary range is always judged
     absolutely (M6.6); values are as programmed, unwrapped (D66: A720 is two turns). This
     assumes the controller's work offset holds no rotary value: an A offset in its G54 would
     shift the range by an amount the program text does not show. The
     per-axis feed check covers X, Y and Z. Travel between the ends needs no check: the joints
     move linearly.
   * **Rotary feeds** (M7.6, D67). A feed move that turns a rotary joint is timed as the
     controller reads F: in `G93` it takes `1/F` minutes on every profile that has `G93`. In
     `G94`, where the profile documents it (`Profile::rotary_feed_per_minute`, RS274NGC only:
     LC-MC, gcode.md §2 item 15), it takes the XYZ distance over F, or the turn over F in
     degrees per minute when no linear axis moves. On the other profiles the documentation does
     not say which distance F is for, so the move is `unsupported`, and so is one in `G95`. Each
     joint's rate, `|Δv|` over the duration, constant along the move, is held to its axis's
     `max_feed` (`feed_limit`, `detail` `axis A`). `max_cut_feed` keeps its meaning, a limit on
     the linear axes' speed (the check above); the tip's speed in the workpiece frame is
     reported in the motion record, not held to a limit (whether it should be, and to which, is
     an open owner question). For one rotary joint the tip's speed is `|A + s·B|/T`, the norm of
     an affine vector, so its largest value is at an end of the move.
   * **The motion record** (M7.6). The report's `motion` lists every feed move that turns a
     rotary joint or runs in `G93`, in program order: its feed mode, F, its duration, the tip's
     path length in the workpiece frame (by Gauss–Legendre quadrature of the speed), its
     average, least and largest tip speed, each joint's rate, and the reconstructed pose path.
     The path is the poses at equal steps of `s`, so few that the straight pieces between them
     stay within `path_error_mm` (at most `ε_arc`) of the tip's path, and the axes
     interpolated along them within it of the tool axis. An arc in `G93` gives the chord points
     of step 3. The section is omitted when it is empty, so a 3-axis report is unchanged.
     M7's inverse-time exit criterion reads each move's average (D156); the record also gives
     the per-point spread, the least and the largest tip speed over the average
     (`tip_speed_spread`, `[1, 1]` where the speed is constant), as information that no check
     holds to a limit (M7.23).
3. **Simulation** through the `StockModel` trait:

```rust
pub trait StockModel: Sized {
    /// `margin`: the largest tool or shank radius around the stock; `cap`: the most cells; `coarser`:
    /// the cell sizes to fall back to, in order, above the cap (§3).
    fn from_stock(shape: &StockShape, res: &Resolution, margin: f64, cap: u64, coarser: &[f64])
        -> Result<Self, Unsupported>;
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
   or shank radius. It stores one `f32` top-of-material per cell, sampled at the **cell centre**. It
   returns `Unsupported` for any segment whose tool axis is not +Z.

   **`TriDexel`** (M5.47, D90) is the second model behind the same trait: material as sorted
   intervals (dexels) along rays in three directions, after Benouamer & Michelucci's triple ray
   representation (the dexel is Van Hook's). The Z rays stand at the heightmap's cell centres,
   the X and Y rays at the same lattice in XY and at `(k + ½)·cell` in Z, each storing `f32`
   interval ends. It holds box and cylinder stock (M6.7: each ray starts with its chord through
   the cylinder) and sweeps any fixed tool axis; a move whose tool axis turns is swept in
   pieces at fixed axes (step 1b, M7.6).
   * Every cutter the heightmap sweeps, but a necked one (below), is convex, and reaches
     upward without end as the heightmap takes it, so a straight move sweeps a convex solid that meets every ray in one
     interval. A Z ray loses `[h, ∞)` with the heightmap's own `h`, so the Z rays hold the
     heightmap's heights exactly. An X or Y ray meets the cutter's section at its height, a
     disc whose radius is concave in the height above the tip, so the chord's ends are concave
     and convex along the move and are found exactly (closed forms for horizontal moves and
     plunges, golden section and bisection to 1e-7 mm of tip travel otherwise).
   * The order-dependent observations of a move (shank, start height, deepest, changed cells,
     contact) and the rapid contact are the heightmap's, taken on the Z rays.
   * **A necked cutter** (#41; tests `oracle/tests/necked_tool.rs`, the necked cases of
     `oracle/tests/tridexel.rs` and `oracle/tests/tridexel_tilted.rs`): a tool whose shank is
     narrower than its cutter is two convex pieces, its flutes (the profile up to the flute
     length, within the section there) and the shank's column from their top up, and removes
     what the two sweep. The other cutters reach upward without end as above. On the heightmap
     a column the flutes pass under is lowered as for any cutter when the shank passes over it
     too or the flutes' highest top over the move reaches its top; else the flutes cut under
     stock they do not reach the top of, and the column keeps its height, the true top, over
     the hollow (a height per cell cannot hold it). The heightmap keeps the hollow's lowest floor
     and its move per cell, and the cell gouge checks (§2 step 4, the main grid and the fine
     engraving cells) judge that floor by the same rule as a column's height, so a cut into the
     part under the kept top is a gouge whatever the flute length (the exact check's depth
     search reaches only half of it). A thread's region, whose columns take the heightmap's
     tops, refuses such a hollow (`unsupported`). That move's contact counts the hollow as cut
     stock, and later moves see stock in it: the stock-presence checks (rapid, holder, shank,
     engagement, spindle and ramp) read high there, on the safe side. On a part with an
     overhang of its own the floor below the part's upper envelope can read as a gouge it is
     not (§2 step 4 takes the part as its upper envelope). The tri-dexel's rays hold the hollow: a Z ray loses the
     flutes' interval, X and Y rays the chords of both pieces (the cutter cut off at the flute
     length keeps the convexity the searches need, at any fixed axis), so its tops lie at or
     below the heightmap's and its contact at or below the heightmap's. The exact gouge check
     (§2 step 3b) already takes the cutter up to its flute length. The rapid, fixture and
     engagement checks take the cutter's radius above the flutes, on the safe side.
   * **Any fixed tool axis** `u` (M6.7, `oracle/src/tilted.rs`; tests
     `oracle/tests/tridexel_tilted.rs`). The cutter is convex and reaches without end along
     `u`, so for a ray `o + s·d` and a move `p(t)` the set `{(t, s) : o + s·d ∈ C + p(t)}` is an
     affine preimage of a convex set: at fixed `t` the ray meets the cutter where the convex
     `radial − section(h)` is at most 0, the stretch of the move whose cutter meets the ray is an
     interval (`min_s` of a jointly convex function is convex), and over it the entry is convex
     and the exit concave. Every search runs on a finite domain (the side of the tip `h ≥ 0`
     within the ray's extent through the stock's box, which bounds the cutter's unbounded side),
     to `sweep_search_mm` of travel and at most 200 steps. The +Z path keeps its own code, so
     box-stock runs at +Z are unchanged; at `u = +Z` the general sweep matches it within
     `sweep_search_mm`. At a fixed axis the observations are the +Z path's measured along `u`:
     removed volume, cells and changed cells on the Z rays; deepest, the longest removed piece
     of a ray times the cosine of its direction to `u` (on an oblique axis no ray runs along
     `u`, so this stays within the cutter's width and is no depth of the cut; it is only the
     value of a spindle-off finding); below start, removed material lower
     along `u` than the tip's start; shank, the shank swept the same way against the material
     before the move, its excess the material's height along `u` above the shank's lowest
     start. Cylinder stock too thin for the lattice (a family of rays without material) is
     `unsupported`. A rapid is judged over the box it spans in machine coordinates (a turned box in the
     workpiece frame at a fixed rotary angle), from its lowest point along `u`
     (`TriDexel::rapid_contact_frame`): the tool's circle across `u` swept over that box, so a
     move along `u` sweeps the circle alone. Material counts when it lies more than
     `height_noise_mm` above the floor along `u` and reaches into the circle across `u` further
     than `touch`: the f32 spacing at the ray's ends plus `CHORD_END_MM`, the margin a cut uses
     to tell a touch from an overlap. A wall the tool cut ends on the circle's edge, as a
     heightmap cell beside the tool carries the height its cut left it, so a retract or re-entry
     beside it passes on both models (#140; `oracle/tests/rotary_rapids.rs`,
     `a_pockets_final_retract_passes` and the other `…_passes` tests). On a ray along `u`
     (the Z rays at a tool axis of +Z) the distance across `u` is exact, so there `touch` is an
     allowance of about 1e-5 mm, not rounding. The cell, the ray cap, `sweep_search_mm` and
     `touch` in the rapid check are the existing values, in new uses for the owner. The verifier judges rotary setups on this
     stock from M6.8 (D68).
   * A ray of more than `dexel_intervals_max` intervals is `unsupported`, never truncated; more
     than `tridexel_rays_max` rays coarsens the cell along the heightmap's ladder.
   * `stock_agreement` runs a verification with both models and compares them move by move,
     then the final tops, every lattice point in all three directions, and the volumes (§3).
   Voxel models may follow for 5-axis.

   Sweep algorithm, deliberately simple and **exact at cell centres**:
   * Arcs and helices (any plane, extra turns, the small start/end radius mismatch the parser
     accepts as a spiral) are first split into chords of equal angle, so few that every point
     of the arc lies within `ε_arc = cell/20` of the chord point of the same parameter, along
     every axis, and at most a quarter turn each. The chords are then simulated like line moves. `ε_arc` enters the checks on
     the safe side: the exact part check, the fixture check and the shank check sweep each
     chord with the cutter grown by `ε_arc` and lowered by `ε_arc`, a solid that holds the
     cutter anywhere on its stretch of arc, so no gouge, fixture or shank contact on the arc is
     missed; the heightmap uses the chords as they are, and the leftover tolerance absorbs the
     difference. The ramp angle of an arc is that of its steepest tangent, not of its chords.
     An arc that would need more than 2²⁰ chords is an `unsupported` finding, never coarsened.
     The report's `sweep_error_mm` is `ε_arc` when the program has arcs.
   * For a line move from `a` to `b`, and for every cell `q` in the move's xy bbox grown by R:
     `h[q] = min(h[q], min_{t∈[0,1]} z(t) + profile(ρ_q(t)))`, where `ρ_q(t) = |q − xy(t)|`
     (only where `ρ ≤ R`). Every supported profile is convex and nondecreasing in ρ, and `ρ_q` is convex in t,
     so this is a **1-D convex minimisation** with a single minimum. Flat cutters: closed form
     (clip the segment to the disc around `q`, take the lower endpoint z). All others: golden-section
     search to 1e-7 mm of tip travel along the move. No per-sample "stamping". Stamping leaves artificial scallops, and its error
     analysis is harder to review.
   * A second, independent implementation (dense stamping at spacing `cell/8`) is kept *in tests
     only*. For a flat cutter it must agree with the exact sweep within its own stated bound on
     random moves (`oracle/tests/simulator.rs`); for a ball, no cell may end above any stamp
     (`oracle/tests/ball_bull.rs`).
   * Record removal per move, plus, for blame, the line of the move that produced each cell's
     final height (the earliest line when several moves reach it).
   * **Order.** A cell's final height is the minimum over all moves, and a minimum does not
     depend on order, so the final stock is the same for every processing order (§3). Only the
     checks that ask what the stock was when a move ran depend on order: rapid contact, rapid
     clearance, cutting with the spindle off, the ramp-angle check, removal per move, and the
     per-file results of a split job. They see the stock as it was before their move.
   * **Snapshots** (simulation playback, architecture §9.1): `stock_snapshots` returns the
     stock after each of a set of lines in one pass, each bit for bit the stock of the
     sequence cut off after that line (`prefix_files`: earlier files whole, that file's first
     lines). It runs only what changes the stock: no report, no comparison, no rapid, fixture
     or exact part checks (the exact check fails only where the sweep fails too), and it stops
     after the last line asked for. Where reading the cut-off text gives other events than the
     whole file's reading up to that line (a reading error, an unclosed `%`), that point is
     computed from the cut-off sequence itself. Snapshots × cells is capped
     (`MAX_SNAPSHOT_CELLS`, 64 M); past it the call is an error. It changes no verdict: verify
     runs the same code with every check.
   * **Playback** (simulation playback, architecture §9.1): `StockPlayer` keeps the snapshot
     pass's stock and moves it forward on demand. `advance_to(point)` runs the moves from where
     it is to that line (only forward; an earlier point is an error, and the caller goes back
     from a clone it kept), `stock()` is then bit for bit `stock_snapshots` at that point, and
     `take_changed()` gives the smallest rectangle of grid cells holding every cell whose height
     or blame changed since it was last called: the cells the moves lowered and, where a file
     stops reading after lines that cut, the cells put back to the stock from before it (cells
     inside the rectangle may be unchanged). The reader goes forward only: nothing a line gives
     depends on the lines after it, and the one check at the end of the text is an opening `%`
     without its closing one (`pathcraft_gcode::Reader`, one line at a time; `read` is it run
     to the end). So the snapshot rules come to one: the stock at line `L` of a file is the
     stock before the file, plus the events of its first `L` lines if they read without an
     error (no failing line, no `%` still open), and plus nothing otherwise. Entering a file
     reads it once; each call then costs the moves it runs. Memory is one stock model and the
     current file's events, plus, only inside a file whose reading fails after lines that cut,
     the stock from before that file, and, once a thread mill has cut and the region's stock is
     asked for, the region's kept tiles (below). `memory_bytes()` says how much of it the stock
     models hold, in the units the caps count (issue #44): the heightmap at 8 bytes a cell, a
     rotary setup's tri-dexel at 8 bytes a ray entry or interval, and the region's move log and
     kept tiles (48 bytes a tile cell, 16 an interval); the program's text and readings, shared
     between clones, are not counted.
   * **The thread region's stock** (M5.48, D92): `region_snapshots` and `StockPlayer::region`
     give the region's tri-dexel columns (§2c item 2) at a point, bit for bit those of a run of
     the sequence cut off there, with the snapshot rules above; outside the region the stock is
     the heightmap's, which a thread mill never cuts. The region is that of the cut-off run:
     the tiles its thread-mill moves reach. A column is the stock below the heightmap's height
     there, minus what the teeth of the moves so far removed. Capping and removal only copy
     interval ends, so the columns do not depend on when a cap is applied. The judgement and
     the snapshots step a tile with the same code (`TileStock`), the judgement watching each
     step and the snapshots not: what a watcher sees cannot change the stock. A snapshot keeps
     the region's tiles between points and steps them forward, so a pass costs about one
     replay of the region; a tile the region gains replays the moves before it. The X and Y
     rays are not part of a snapshot: they judge the region, and their span grows with it, so
     a snapshot is the region's Z columns, not a full 3-D stock. A region the log or the replay
     cannot follow (its tile and cell caps, an interval cap) gives a snapshot with no columns and
     the reason. A snapshot does not run the judgement's own bounds (the ray budget, the part's
     cache, the neck and shank sweep), so a region whose judgement is `unsupported` for one of
     them still gives its columns. **Memory:** the entries of a region's stock count against
     `MAX_SNAPSHOT_CELLS`, a column one entry (its map node, about 48 bytes) and each of its
     intervals one more (16 bytes), over all snapshots of one call; the kept tiles count
     against it too, each tile's 4096 cells (48 bytes each: its heights, blame, start heights
     and column slots) and its intervals. Both are checked before anything is allocated past
     them (a tile at its bound before it is copied), and past either the call is an error,
     never a shorter result; kept tiles past theirs are dropped. At the cap a call's snapshots
     hold at most about 3 GB (all columns) and the kept tiles about 3 GB, against 512 MB for the
     heightmap's snapshots: a separate, smaller cap for the region is the owner's choice.
   * **The rotary stock** (M6.10, D68): on a rotary setup the judged stock is the tri-dexel
     (cylinder stock and any fixed tool axis included), and `tri_dexel_snapshots` and
     `StockPlayer::tri_dexel` give it at a point, bit for bit the `TriDexel` of a run of the
     sequence cut off there, every ray in all three directions, with the snapshot rules above.
     Its lattice is fixed, so a snapshot is the full 3-D stock. On a table setup they give
     nothing (the heightmap and the thread region are the judged stock there), and on a
     rotary setup the heightmap and region calls give nothing. A snapshot run builds the
     tri-dexel without the checks' data, and only `RotaryRun::cut` changes it: a check reads
     the stock and never decides whether a move cuts, so a checking run and a snapshot run
     step it alike (`verify_sequence_with_tri_dexel` returns the judged stock, which the
     tests compare with the last snapshot). Both read which move first sets a rotary angle
     (D66), so both refuse the same moves before their cut. `take_changed_tri_dexel` gives a
     box in the workpiece frame that every changed ray passes through: the cutter's reach
     over the moves run, unbounded along the tool axis and clipped to the stock, as the cut
     walks the rays. Snapshots × (rays + further intervals) count against
     `MAX_SNAPSHOT_CELLS`: the rays of every snapshot before the pass, each snapshot's
     intervals before it is copied.
   * **Cancellation** (issue #213): `verify_sequence_cancellable`, `stock_snapshots_cancellable`,
     `region_snapshots`, `tri_dexel_snapshots`, `StockPlayer::advance_to_cancellable` and
     `StockPlayer::region` take the command's `geom::Cancel` token. They check it between moves, between the pieces of a long move, every few thousand cells or
     items in the comparison with the part, in the closing of the achievable surface (once per
     row it filters, and every few hundred cells of a ball or bull-nose closing), and, in the
     player, every few thousand lines while it reads a file it enters. The rasterising of the
     part has no checkpoint (about 0.1 s on `17-hemisphere-r25`). Once the token is set, a verification returns
     `Cancelled` and never a report, so a part-way verification cannot read as a pass. A
     snapshot call returns the error `cancelled` and never a stock. A player stops only at a
     line whose stock it holds, between where it was and where it was going; `position()` says
     where it stopped, and the stock there is the snapshots' stock. A checkpoint only reads the
     token, so an uncancelled call returns exactly what the plain form returns.
   * **Rapids** (G0) are checked conservatively, because some controllers move axes
     independently ("dog-leg") rather than in a straight line. The tool is swept over the
     axis-aligned box spanned by start and end, at the *lower* of the two Z values, without
     removing stock. Stock reaching more than `height_noise_mm` (§3) into it is `rapid_contact`. The tool here, as in the shank and fixture checks, is the cylinder of the
     cutter's radius from its tip, which holds a ball, bull-nose or cone cutter: on the safe side.
     A rapid along the tool axis (the same XY, up or down) sweeps the cutter's own profile
     instead (flat, ball, bull-nose, cone; `RapidSweep::ProfileAlongAxis`, owner decision, issue
     #13): such a move sweeps exactly the profile at its lower end and the cylinder above it, so a
     retract straight up out of a V-groove does not touch the walls the cone just cut. Every other
     rapid keeps the cylinder, and so do the fixture check, the keep-down sweep and the rotary
     setups' rapids.
     **Keep-down rapids** (M2h.15, `RapidPolicy::KeepDown { clearance: c }`): a rapid may
     travel below the clearance plane, and is held to `c` from the simulated stock instead.
     The same sweep runs with the cutter grown by `c` in every direction and its tip lowered by
     `c` (`CutterShape::grown`, the construction of the arc chords), so stock closer than `c`
     to the tool anywhere along the dog-leg box is `rapid_contact`, its distance, measured
     vertically into the grown tool, the value and `c` the limit. A rapid straight up (same XY,
     rising) moves away from the stock and is swept as a retract rapid: it starts where the cut
     left the tool, beside its floor and walls. Every other rapid, a descent included, is swept
     grown (D121, Q2 (b)): "`c` in every direction" is the policy's whole promise, so the oracle
     does not narrow it for descents; linking keeps a setup's descents `c` clear instead. Vertical
     descents keep their standoff too. Fixtures keep the same clearance (D121, Q1 (a)): the
     fixture check runs with the tool grown by `c` and lowered by it, so a low rapid past a clamp
     closer than `c` is `fixture_contact`, in either fixture frame
     (`oracle/tests/keep_down_machine_frame.rs`, #42); cutting moves and retract rapids keep their
     0 mm rule.
     The plane check (a rapid across the work below the clearance plane) does not apply. Keep-down
     rapids on a rotary setup (the clearance cylinder) are `unsupported_axis_mode`. `c` is the
     job's stated clearance, bounded below by the owner's `rapid_keep_down_min_mm` (§3): a
     smaller one is `rapid_clearance` (the job asks for less than the owner allows), one not
     finite and above 0 is `invalid_input` (`oracle/tests/keep_down.rs`).
   * **The clearance cylinder** (M6.6; architecture §12.1, D63, D64; `oracle/src/rotary.rs`,
     tests `oracle/tests/rotary.rs`). `Clearance::Cylinder { point, axis, radius = safe_r }` must
     be the line of the chain's one part-side rotary joint (an identity check of two copies of
     one line, within rounding), else `invalid_input`, or `unsupported_axis_mode` on a machine
     without such a joint; the stock, the part (by its triangles' vertices) and the workpiece-frame fixtures
     lie within `safe_r − height_noise_mm` of the axis, the height the rapid rule below holds a
     tool to, else `invalid_input`, so a tool the rule lets pass touches none of them. The input
     states that its fixtures carry the rotary unit's body (D44: housing and tailstock, a
     machine-frame keep-out), or that the unit has none (`unit_body_in_fixtures`); without that
     statement a rotary setup is `unsupported_axis_mode`, since a body that did not reach the
     oracle could stand in a rapid's way unseen. A tool whose axis is perpendicular to the cylinder's axis is on or
     beyond it when its tip stands at least `safe_r` above the axis line, measured along the
     tool axis (the tangent height); any other tool axis is `unsupported_axis_mode`. The height
     is invariant under a rotation about the axis and linear in the linear joints, so a rapid
     that turns a rotary joint, or comes over the part (its dog-leg footprint, widened by the
     tool's radius, within `safe_r` of the axis and within the stock's extent along it), is
     judged at its lower end: below `safe_r − height_noise_mm` it is `rapid_clearance` at its
     line, the height the value and `safe_r` the limit (`height_noise_mm` is an existing value
     in a new use, for the owner). A rapid across the part reported so is still judged against
     the stock, as one below a table's clearance plane is, so stock it touches is also
     `rapid_contact` on either model (#153); a turning one is judged at its lower end alone. The joint-space bound does not enter: the move's ends hold
     the height's least value exactly. A rapid along the tool axis alone (an approach, a
     retract: its part across the axis at most `height_noise_mm`, which the forward
     kinematics' rounding at an angle that is no multiple of 90° stays far within; the owner's
     option (a) in issue #160) is the standoff's. A piece wholly beyond the cylinder (judged, as the rule is, at
     the move's ends) touches no stock and needs no stock sweep; one inside it, and every feed,
     is judged on the tri-dexel stock (below, M6.8), and the machine-frame fixtures, the unit's
     body among them, are judged on the joints of every move wherever it runs (below). A rotary
     rapid under a plane clearance is `unsupported_axis_mode`; in a laser program see §2b
     item 6. Under the cylinder, a program's first moves are known from its top. A rotary joint may stand
     anywhere when a file starts (D66), so until the program's first word for it
     (`gcode::Program::rotary_set`, absolute mode) its angle is the reader's assumption: before
     then only a move along Z to the cylinder's top, or one wholly at that height or above
     (where the angle does not matter), is verified, and the move that sets the angle may turn
     it without moving in X or Y; anything else is `start_unknown` at its line. The move that
     sets the angle turns the joint from wherever it stood, even when its word equals the
     assumed 0, so it is judged as a rotation: at its lower end, by the rule above.
   * **Rotary setups are judged on the tri-dexel stock** (M6.8, D68; `oracle/tests/
     rotary_judging.rs`). Under the clearance cylinder the run builds a `TriDexel` (cell and
     caps as §3) and no heightmap; a setup under a plane keeps the heightmap path unchanged.
     Feed moves at a fixed tool axis cut the tri-dexel (`TriDexel::cut`); the spindle, shank and
     below-start observations are its own, measured along the tool axis, and the ramp angle is
     taken from the plane across the axis. A rapid's piece at a fixed axis inside the cylinder
     is swept over the box its axes span in machine coordinates (`rapid_contact_frame`, the
     machine's axes from the kinematics at the move's start), and a descent along the tool
     axis keeps the standoff, measured along the axis. The exact part check runs in the frame
     where the tool axis is +Z (`oracle/src/turned.rs`): the part turned there, the move with
     it, the gouge point turned back; a rotation is rigid, so depths are unchanged. The turned
     solids are kept per axis, at most eight. **Fixtures:** a workpiece-frame fixture turns with
     the part, so it is a box mesh judged like the part in the turned frame, the cutter up to
     its flutes and the shank's column above it without end, any overlap `fixture_contact`; a
     rapid's piece checks it as the table's rapid sweep does, with the tool's column over the
     whole footprint of the box its axes span in machine coordinates, from the box's lowest tip
     height up: the cutter's radius up to that tip's flutes, the larger of the cutter's and the
     shank's radius above them, since the tip stands anywhere in the box (in the turned frame, the distance between the footprint and each height slice of
     the turned fixture box). A machine-frame fixture and a rotary unit's body do not turn: in machine
     coordinates the tool stands along +Z with its tip at the joints' XYZ, which a rotation
     does not move, so the vertical-column checks of a table setup judge them exactly on the
     joints of every move, rotations included. Not judged yet on a rotary setup, each refused
     by name as `unsupported`: thread mills, cone cutters, ignore regions and tabs, and the
     radial engagement.
   * **Shank and holder on a rotary setup** (M6.9; `oracle/src/holder.rs`, tests
     `oracle/tests/holder.rs`). A tool with holder data is, above its flutes, a stack of closed
     frusta about its axis: the shank (the shank radius from the flute length to the stickout),
     each holder section, and above the last section a cylinder of its top radius continued
     upward (the spindle is not modelled). A tool without holder data keeps the shank's column
     without end of the other checks. The pieces never cut. At every move at a fixed tool
     axis they are judged as the stock stands before it: material more than `height_noise_mm`
     inside a holder piece (the depth: the distance to the piece's nearest face) is
     `holder_contact`, the shank's being the column swept with the cut; the part more than
     `gouge_mm` inside any piece, judged exactly in the turned frame, is `holder_contact` for a
     holder piece and `gouge` for the shank; any overlap with a fixture is `fixture_contact`,
     a workpiece-frame one in the turned frame, a machine-frame one in machine coordinates.
     `detail` names the piece (`shank`, `holder[i]`, `above holder[i]`). A feed sweeps each
     piece along its move exactly (a piece swept along a line is convex, so the depth along a
     material interval is a concave maximum). A rapid takes each holder piece as the cylinder
     of its larger radius over the box its axes span against the stock (it can only over-report,
     by the piece's taper) and exactly over the whole box against the part and the fixtures:
     the piece swept over the box is the Minkowski sum of two convex sets, whose support is the
     sum of theirs, so its depth into a triangle is again a bisection on the shrunk piece. The
     box's edges alone do not suffice: on a stack that narrows upward or has a gap between
     sections, a tip inside the box brings a wide section to heights no edge carries it to.
     Against the stock, the pieces see material only at the tri-dexel's rays, so the cell
     (`resolution.cell`) bounds how far a graze between rays can go unseen, next to
     `height_noise_mm`, as for the rapid's cutter. Every contact blocks. Severity and
     thresholds are the owner's decisions in M6.9 (`height_noise_mm` and `gouge_mm` are
     existing values in new uses). **Scope of
     the clearance cylinder:** for one part-side rotary joint with the tool along machine Z,
     every point of a holder piece lies further along the tool axis than the tip, so its
     tangent height is at least the tip's. A rapid whose tip stays at or above `safe_r` keeps
     the whole stack outside the cylinder, which holds the stock, the part and the
     workpiece-frame fixtures, and needs no holder sweep. A rapid that does not come over the
     part by the cutter's footprint but whose holder overhangs it is swept as above. A
     tool-side or second rotary joint breaks this argument, as it breaks the subdivision
     bound's.
   * A **feed move that removes material with the spindle off** is an error.
   * **Ramp angle.** A feed move that descends along the tool axis and lowers a cell below the
     tip height at the move's start is `ramp_angle` if its descent angle (measured from the plane
     normal to the tool axis) exceeds the tool's `max_ramp_angle`. The default is 90° (plunging
     allowed) for centre-cutting tools and 0° otherwise, so a tool that cannot cut at its centre
     never plunges or ramps into material unless its data allow a ramp angle. Cutting deeper than
     `flute_length` shows up as `shank_contact` (next item). Radial engagement is measured in
     step 3c; chip load is not checked in v1.
   * **Shank/holder**: the shank (above flute length) is swept like a flat cutter of the shank
     radius at `z_tip + flute_length`, against the stock before the move. Any stock above it is
     `shank_contact`. A tool with holder data also has its holder pieces judged on a table
     setup (M6.21, D118; `oracle/tests/holder_table.rs`), with the pieces and values of M6.9's
     rotary check (below): each heightmap column within a piece's reach is the vertical
     segment of its material, judged with the same concave search (`Heightmap::probe_pieces`),
     more than `height_noise_mm` inside a piece is `holder_contact`; the part more than
     `gouge_mm` inside, judged exactly, is `holder_contact`; any overlap with a fixture, judged
     exactly, is `fixture_contact`. The shank keeps the check above, so no piece is judged
     twice. A rapid takes each holder piece as the cylinder of its larger radius over the
     dog-leg box against the stock (over-reporting only, by the piece's taper) and exactly
     over the whole box against the part and the fixtures, as on a rotary setup. An arc's
     chord tolerance grows each piece on every side, as on a rotary setup (`Frustum::grown`).
     The heightmap only goes down, so a move whose lowest holder piece stays
     `height_noise_mm` above the stock's top reads no column.
   * Fixtures (`KeepOut`) are boxes, checked exactly, without the grid (a grid would have the
     blind spot above, and a clamp is a crash, not a quality issue). The tool is the cutter
     (radius `R` up to `flute_length`) and above it a column of the shank radius that reaches
     up without end (a tool with holder data has its holder pieces judged against the fixtures
     too, M6.9 and M6.21 above): any box part above the tip that the column overlaps in XY counts,
     whatever the box's bottom. A feed move touches a box if,
     where its tip is below the box top (or the flute top is, for the shank), its XY distance
     to the box's rectangle is at most the radius: an exact segment-to-rectangle distance.
     Rapids are swept over their dog-leg box at the lower tip height, as above. Any contact is
     `fixture_contact` (block), whatever the depth. Workpiece-frame fixtures turn with the part;
     machine-frame ones do not (this matters from M6 on) and are placed through `wcs_origin`;
     without it a machine-frame fixture is an `unsupported` finding.
   * Cost is O(moves × bbox cells × search iterations). That is slow, and obviously correct.

   **Known blind spot of the heightmap** (stated in every report): a defect is missed only if it
   contains no cell centre. For gouges this is closed by the exact part check (step 3b); the blind
   spot remains for leftover and coverage. A sideways gouge into a wall parallel to the grid is
   the worst case: it can be up to half a cell (0.025 mm at c = 0.05) wide without containing a
   cell centre, which is why the exact check exists. Maximum undetectable gouge depth: ball `≈ c²/(4R)` (0.0004 mm at c = 0.05 mm, R = 1.5);
   V-bit of half-angle β: `c/(√2·tan β)` (**0.061 mm** for β = 30° at c = 0.05). Where a cone
   cutter cuts, the heightmap gouge finder therefore runs again on finer cells (step 4,
   "Engraving region"; §3).

3b. **Exact part check.** For every feed move, the oracle measures, without the grid, how deep
   the swept cutter enters the part solid (the closed mesh, §1). The cutter is the solid of
   revolution of its profile from the tip up to `flute_length` (every supported cutter is its
   *core*, the vertical solid cylinder of radius `R − ρ` from `ρ` above the tip, grown by its
   corner radius `ρ`: a segment for a ball, `ρ = R`; the cylinder of radius `R` for a flat end
   mill, `ρ = 0`; a cone cutter is the solid of its section, below); above that, the shank check
   applies. A move gouges if its depth exceeds `tol.gouge`. Two cases cover every gouge:
   * The swept cutter crosses the part surface. The depth is how deep a point of the part
     surface lies inside the cutter. Every supported cutter is convex and translates along a
     line, so per triangle that depth is concave along the move: a 1-D convex problem, solved by
     golden-section search to 1e-7 mm of tip travel, the depth at each position by bisection. A
     BVH over the triangles limits the candidates.
   * The cutter lies wholly inside the part and crosses no triangle. A point-in-solid test of
     the tip at the move's start and end (ray-crossing parity, the majority of three fixed skew
     rays) finds it; the depth is the tip's distance to the surface.

   A cone cutter (V-bit, chamfer mill, engraver: tip radius `a`, half angle `θ`, body radius
   `R`) is a convex solid of revolution whose section is a convex polygon (tip flat, flank,
   side, flute top), so a point `z` above the tip and `r` from the axis lies
   `min(z, (a − r) cos θ + z sin θ, R − r, L − z)` inside it, its smallest distance to the
   lines of those edges: concave, so the same two searches apply. The cone shrunk by a depth
   `d` is again such a solid, the hull of up to three coaxial discs, and the bisection asks GJK
   whether the triangle meets it (undecided counts as meeting: a deeper reading). On an arc a
   cone grows by its mitred offset: the cone of the same angle whose tip, flank and side lie
   `ε_arc` outside the original's (from the tip lowered by `ε_arc`, its tip radius grows by
   `ε_arc (1 − sin θ) / cos θ`), which holds the cone grown by a ball because the section is
   convex.

   A `gouge` has location, depth and line, on walls and floors alike. This is a second,
   independent gouge finder next to the heightmap comparison in step 4; a gouge either one finds
   fails the program.

   **Opening at one XY** (`ExactPart::opening`). The same exact geometry answers, for a flat,
   ball, bull-nose or cone cutter (a cone: GJK against the cone continued by its body) with its axis +Z through one XY, the lowest tip height at which it
   touches the part surface without entering it (the cutter continued upward without end). Per
   triangle within the radius, bisection to 1e-9 mm on the tip height of "the cutter meets the
   triangle", which is monotone because the cutter only grows as it descends: for a ball or
   bull-nose cutter the triangle comes within `ρ` of the core (GJK, undecided counts as meeting,
   which can only raise the opening), for a flat end mill the triangle clipped to `z ≥ tip`
   comes within `R` of the axis. It uses neither the heightmap nor `pathcraft-mesh`'s
   drop-cutter, so it is the reference that drop-cutter is compared against (M3 exit criterion,
   ≤ 0.005 mm). Tests: closed forms on flat tops and their edges, sloped planes and ridges, and
   on a bumpy solid the defining property, checked with the exact depth of step 3b (no triangle
   entered at the opening, one entered 1e-4 mm below it).
3c. **Radial engagement** (`oracle::engagement`, M4.1; measured when the caller names the
   operations, §1). How much of the front half of the cutter's edge stands in material while a
   feed move cuts: 180° in a full slot, `arccos(1 − a/R)` in a straight cut of radial depth `a`
   (Choy and Chan 2003; Bae et al. 2003). It is read off the simulated stock, with no code and
   no material model shared with the generators.
   * **Definition.** A piece of a feed move (a line, or one chord of an arc) that travels in
     XY, direction `d`, left normal `n`. The *ring* at tip position `p` is the half circle
     `p + (R + e)·(cos θ·d + sin θ·n)`, `θ ∈ [−90°, 90°]`: the front half of the edge, moved
     outward by the edge offset `e = cell·√2/2`. A ring point is engaged when the stock
     *before the piece*, in the cell that holds the point, stands more than `height_noise_mm`
     above the lowest point of the cutter's cylindrical flank (`p.z + ρ`; `ρ` is 0 for a flat
     end mill, the corner radius for a bull-nose, `R` for a ball, the cone height for a cone
     cutter, where its body starts). The engagement at `p` is
     the angle of the engaged ring points, with the axial depth there (the highest engaged
     stock above the flank's lowest point, and the mean over the engaged arc); a piece's engagement is its largest over the
     positions along it. The piece's own sweep never reaches the front half of the ring before
     the tool does, so the stock before the piece is the stock the edge meets; an arc is
     measured chord by chord on the stock its earlier chords left.
   * **Why the edge offset.** A cell is cut when its centre is under the cutter, so the stock's
     boundary is known to half a cell diagonal. On the edge itself the ring would read cells
     the move before has just cut as air where the edge is entering material: a slot cut as
     two collinear moves would read under 180° at the start of the second. With the offset
     that cannot happen, at a price on the safe side: the reading is that of a cutter `e`
     larger, `arccos((R − a)/(R + e))` for a straight cut, and the grid adds up to another
     half diagonal at each end of the engaged arc. For a 6 mm tool on 0.05 mm cells at
     `a = 0.4·R`: 53.1° true, 53.6° to 54.5° read; at `a = 0.1·R`: 25.8° true, 27.2° to 28.6°.
     For a 2 mm tool at `a = 0.4·R`: 53.1° true, 54.6° to 57.0°. It never reads low by more
     than one ring step.
   * **Sampling.** Ring points every `180°/n`, `n = ⌈4π·(R + e)/cell⌉` (a quarter cell apart;
     0.24° for a 6 mm tool on 0.05 mm cells), each at the middle of its interval, so a full
     slot reads exactly 180°. Positions along a piece at most one cell of XY travel apart, both
     ends included. A tool or move that would need more than 2²⁰ ring points or 2²² positions
     is an `unsupported` finding, never a coarser measurement.
   * **What is measured.** Pieces that remove material and travel in XY. A move along the
     tool axis has no direction across it; the ramp-angle check judges it. Descending pieces
     (ramps and helices, which also cut with the tool's end) are kept apart: an operation's
     `max` is over its level and rising pieces, its `descending_max` over the descending ones.
     The measurement does not weigh the axial depth: the turn that levels the floor after a
     helix reads up to 180° at an axial depth of a helix pitch or less, and it counts (D71):
     a generator that promises an engagement must enter so that no level move slots. The
     report gives the highest and the mean axial depth beside every maximum, so that a shallow
     wedge and a deep cut can be told apart.
   * **Report.** `engagement: { edge_offset_mm, operations: [{ name, cutting_moves, max,
     descending_max, target_deg, limit_deg, moves_over_limit }], outside_operations }`, with
     `max` and `descending_max` as `{ deg, axial_depth_mm, mean_axial_depth_mm, file, line, column, at }` (the tool
     tip). On equal angles the deeper cut is kept, then the earlier one. Cutting moves on lines
     outside every span are reported together as `outside_operations`.
   * **Target** (D71): an operation whose `max` is above `target_deg +
     engagement_over_target_deg` (5°, §3) gets the `warn` finding `engagement_over_target`,
     once, at the place of the maximum, with the number of moves over the limit. Descending
     pieces are not compared. It is a warning because the target is the operation's own aim,
     not a limit of the tool: a program fails only on a safety finding.
   * Deterministic (plain loops in a fixed order, `geom::m` for the ring's sines and cosines)
     and cancellable (a checkpoint every 2¹⁶ ring points). Tests with closed forms:
     `oracle/tests/engagement.rs`.
4. **Comparison with the part**:
   * `part_h[q]`: the part's upper envelope at cell centre `q` (the max z of all triangles covering `q`,
     found by rasterising each triangle over the cells in its bbox). Cells outside the part get
     `−∞` (stock should be fully removed there, down to the setup's floor if any).
   * The comparison below is defined on height fields. A rotary setup's tri-dexel stock has its
     own comparison on the rays (step 4a, `compare_rotary`), with the same report format.
   * **Achievable surface** `ach[q]`: the best a 3-axis cutter can do. This is the morphological
     closing of the target (`part_h + allowance_z`, raised to the part dilated by
     `allowance_xy` where that is higher, and the stock bottom where there is no part; the
     opening of the material, seen from the tool) by the profile of each tool the program
     loads, taking the minimum over tools:
     `drop[p] = max_q (target[q] − profile(max(0, |q−p| − h)))` over `|q−p| ≤ R + h`, then
     `ach[q] = min_p (drop[p] + profile(|q−p|))` over `|q−p| ≤ R`, with `h = cell·√2/2`. A cell
     height stands for the part over the whole cell, and a cutter can touch that square while
     its disc holds no cell centre of it; `h` makes every cell whose square the cutter could
     touch hold it back. Without it a tool placed between centres would seem to reach a fringe
     along every wall and into every corner, and that fringe read as the strategy's misses on
     every 2D corpus part. So `ach` errs towards "cannot reach" by at most `h` along walls, the
     same order as the leftover blind spot, and the report's blind-spot statement says so. These terms are evaluated only for cells that fail the
     leftover test against the target alone (see the cost note in §3). This is how the oracle tells
     "the tool physically cannot reach" from "the strategy missed it" without trusting the
     strategy's warnings.
   * **Reach between cell centres** (D167, D168; `oracle::reach`). The closing places a cutter
     at cell centres only and holds it back `h` all round, so a hole or slot of the tool's own
     size, whose axis is no cell centre, reads as unreachable, and a floor left short in it
     was excused (#245: a Ø5 hole plunged 2 mm short passed). Where the closing excuses
     leftover, a cell is also reached by placements anywhere in the plane: a placement within
     the cutter's radius of the cell is searched for at the cell's target (a pattern search
     over the part's mesh from the cell's centre), and the cutter fits there when no part
     triangle reaches more than `tol.gouge` into it, by the depth the gouge check measures
     (step 3b), and its axis lies outside the part. A placement credits the cells
     within the cutter's radius less `tol.gouge` with its tip height plus the profile, and
     `ach` takes the lower value; the shrunk radius keeps what a program running the tool
     tangent to a wall leaves (coordinates rounded, arcs as chords) from being demanded. An
     exact fit (nothing of the part inside the cutter) always credits; a fit within the margin
     only when no exact fit lies within the cutter's radius of it. Where one does, the cutter fits the feature, and what only a
     placement pushed into its walls reaches is a corner's fringe beyond a cutter tangent to
     them, which is never demanded (an acute corner's fringe grows as the corner narrows).
     The search runs for flat end mills and cone cutters (drills among them), the tools of a
     hole or slot of their own size; a ball's or a bull-nose's reach keeps the lattice's
     surface, since their exact depth against every facet at a 3D part's foot cost a run
     minutes. A search starts only from a floor (a cell whose eight neighbours share its
     target exactly), and only where the lattice reaches it with the cutter shrunk: a flat
     one by `h + tol.gouge`, eroded over `R + h` (every placement that fits implies such a
     lattice placement); a cone by `2h + tol.gouge` in its own closing, a filter of the
     search's cost. Every excused cell then takes the credit of every placement found. Only
     without allowances (the part is then the target), and under the work cap of the
     achievable surface (D72), counted in triangles read. A search
     that finds no placement leaves the cell excused, so the rule can only lower `ach` where a
     placement is shown to fit: it never demands material no placement of the tool reaches.
     The owner's decisions:
     * **D167 (#245), the wall's real position along its normal**, chosen over (b) a separate
       hole-depth check for round holes (narrower: it misses slots and other tight shapes)
       and (c) documenting the limit (a hole of the drill's own size could be drilled short and
       pass).
     * **D168, placements off the lattice, with `tol.gouge` as the margin**: D167 alone holds
       the cutter back only along the wall's normal, yet no cell centre lies on the axis of a
       tool-size hole, and from every centre the tool truly meets the wall, so the floor stayed
       excused. The margin is the gouge check's own: the oracle accepts a placement that cuts
       the part by no more than `tol.gouge`, so what such a placement reaches is reachable,
       and a circle tessellated inside the tool's circle (an exported mesh's usual hole) still
       takes the tool. The margin only ever credits a feature the cutter fits nowhere exactly,
       and then with the cutter shrunk by it, so a program that runs the tool tangent to the
       walls is never asked for more. Rejected: (b) no margin, under which a hole exactly the tool's size
       has a single fitting point that floating point misses and a tessellated hole none at
       all; (c) withdrawing M2l.27, which leaves #245 open.

     Tests: `oracle/tests/tool_size.rs`.
   * **The part dilated by `allowance_xy`** is, per cell, the part's highest height over the
     cells whose centres lie within `allowance_xy` of its centre. When `allowance_xy / cell` is
     within a relative 1e−9 of a whole number `k`, the oracle decides membership in whole cells,
     `di² + dj² ≤ k²`, so a cell exactly `allowance_xy` away belongs to the dilation (in floating
     point 6 · 0.05 exceeds 0.3). Any other allowance keeps the plain floating-point test (D84,
     issue #190; `achievable::allowance_disc`). An allowance that isn't a whole number of cells
     can still under-reach by up to a cell; that is open (D84). The achievable surface's discs keep
     the plain test.
   * **Gouge**: a cell some move cut with `stock_h[q] < part_h[q] − tol.gouge`, unless the cut
     point (the cell centre at `stock_h[q]`) and the point halfway up to `part_h[q]` both lie
     within `tol.gouge` of the part surface:
     that is no gouge by the definition in step 3b, and walls are judged by the exact check.
     Without this, a sub-micron overcut from post rounding beside a wall that does not run along
     the grid would read as a full-depth gouge wherever a cell centre fell into it. The report
     gives location, depth, and the line of the move that caused it (the move that produced the
     cell's final height, step 3).
   * **Engraving region** (`oracle::fine`, M5.2). Where a cone
     cutter cuts, the same gouge rule runs again on `cell_vbit_engraver_mm` (0.01 mm) cells. The
     region is the tiles (squares of 256 × 256 fine cells on one global lattice, 2.56 mm at
     0.01 mm) whose centre lies within the cutter's radius plus half a tile's diagonal of one of
     its feed moves. When a tool is a cone cutter, the run logs every feed piece the main grid
     sweeps (lines and arc chords of every tool, with their blame tags); after the run each tile
     in turn starts from the stock box and takes, in program order, every logged piece that can
     reach it, with the same exact per-cell sweep. A cell's height is a minimum over moves, so
     the tile holds the final stock at its centres, blamed on the earliest move that reached
     them. Memory is one tile and the log, never the region at once. Its gouges are reported
     with the detail `heightmap 0.01 mm` and count in `max_gouge_mm`; leftover and coverage stay
     on the main grid. Bounds: at most 2²² logged pieces, at most the cell cap (64 M) of fine
     cells over the region, and at most 2²² tiles in the box of one move; past any of them the
     region is judged on the main grid alone, with the warning `grid_coarsened` (the exact part
     check still judges every gouge). The report gives `fine_cell_mm` and `fine_cells` when the
     region was judged on fine cells.
   * **Unexpected leftover**: `(stock_h[q] − max(target[q], ach[q]))·cos θ[q] > scallop_max + tol.leftover`
     and `q` not excused by a declared ignore region, with `cos θ[q]` the slope of the part
     facet that gives `part_h[q]` (1 where no part covers `q`; on a shared edge the larger).
     Leftover is measured **normal to the part's surface** (D54): a cusp of normal height `h`
     on a slope θ stands `h / cos θ` above the target, so along Z no finite stepover would hold
     a fixed limit on a steep wall, although the part is cut correctly. The product is exact
     for a layer parallel to a plane and follows the scallop height of the literature (Choi
     and Jerard). Coverage and `scallop_mm` use the same measure; gouges and every safety check
     keep the heights along Z. The excess a finding reports (its value, `max_leftover_mm`)
     stays the height along Z above its target. On a slope the
     achievable surface, widened by `h` per cell (above), stands `h·tan θ` above a plane target,
     so it excuses up to `h·sin θ` normal to the surface beyond the limit (0.031 mm at 60°, at
     most `h` = 0.035 mm) (test `a_layer_just_past_the_limit_normal_to_the_surface_is_still_leftover`).
   * **Ignore regions** (`IgnoreRegion { shape, top }`): leftover the job declares intended,
     such as a profile's holding tab. The shape is a `Polygon` in the XY plane (even-odd) or a
     `Tab { span, radius }`: the points within `radius` of the tool-centre path `span` that lie
     farther than `radius` from both its ends (the slot over the tab, minus the discs the tool
     cuts at the ends of the stretches beside it), or a `TriangleTab { span, radius, base }`,
     the same footprint for a triangular tab (step 4d). A region excuses `q` if `q` lies inside its
     shape and `stock_h[q] ≤ top + scallop_max + tol.leftover` (`top: None`: any height). An excused cell counts as covered, and its leftover is still
     *reported* (`ignored_leftover`, a metric with its area and its height above the target), so a strategy cannot quietly excuse
     itself. Above `top` the cell is judged as everywhere else, its excess measured from `top`.
     The oracle adds no margin: a region is exactly what is declared, so a tab region is the tab
     itself, up to the tab's top. Why: tabs are material the job asks to leave, not a tolerance;
     a margin around them would hide a stretch cut short beside a tab
     (`oracle/tests/ignore_regions.rs`). The tabs come from the verification reference
     (`reference::tabs`, D47), which rebuilds each profile's tool-centre loops from the job and
     the placement rule of architecture §3, and the engine passes them as `Tab` regions with
     the tab's top (a triangular tab, which the reference reads from `tabs.shape`, as a
     `TriangleTab` with the tab's bottom as well). A job declares regions of its own as well (D141, architecture §3): a
     setup's `verify_ignore` lists polygons in the workpiece XY plane, each with an optional
     `top`, for material it leaves on purpose (the frame around a 3D part cut out with tabs),
     and the engine passes each as a `Polygon` region with that top, as it passes a tab. Like
     every region it excuses leftover only, never a `block` finding, and its cells are reported
     as `ignored_leftover`. A profile on picked walls of a 3D part (D134, M2j.3) runs on the walls' own
     loops, which the reference reads from the part's triangles (`reference::walls`): the
     bottom boundary of each band of picked faces joined by shared edges, projected along the
     tool axis; a band with one boundary (an open chain) is an error naming its ends. Its side
     is the operation's (D132), its bottom `heights.bottom` or else the walls' lowest point. A
     profile with `select: all` on a 3D part (M2j.18) runs on the part's silhouette along the
     tool axis, which the reference builds itself (`reference::silhouette`): the union of the
     part's projected triangles as labelled faces of their arrangement, through-holes kept; its
     bottom is `heights.bottom` or else the part's lowest point.
   * **Target faces** (M2h.13, `Expectations::target_triangles`): when the job finishes only
     some faces of the part (a face-limited waterline or raster, architecture §3 "Face
     selections"; a profile, pocket or chamfer on picked faces, D135), the
     mask over the part's triangles says which are the target. A cell that ignore regions do not
     excuse, with stock above its target by more than `scallop_max + tol.leftover`, is
     attributed to the part triangle nearest its stock top `(x, y, stock_h)`, the point the
     normal measure above is taken from. It is the target's unless a non-target triangle is
     nearer than every target triangle by more than `tol.gouge` (the tie margin: an owner
     tolerance in a new use); a tie, and anything within the margin, counts as target, the side
     that reports. Leftover on non-target faces is `unselected_leftover`, two metrics (its area
     and its highest stock above the target, normal to the surface), and its cells leave the
     coverage share, which then measures the target. Nothing else reads the mask: gouges, the
     exact part check and every safety check judge the whole part. The mask comes from the
     verification reference (`reference::faces::target_triangles`, D36), which reads the
     selected faces from the job alone: the union over the setup's enabled operations on the
     part (its 3D operations, and the profiles, pockets, chamfers and threads that pick its
     faces), the whole part as soon as one selects `all`. A STEP part's entries are face
     indices; an STL or 3MF part's are triangle indices, each naming the planar face holding it
     (`pathcraft_mesh::planar`, grouped from the mesh in the reference), where a triangle of no
     area or on a curved surface's facet, or two entries on one face, are errors at the entry.
     A thread's entry on a curved surface's facet instead names the whole smooth surface the
     facet lies on (`PlanarFaces::surfaces`, D139), as `reference::thread` reads it (issue #120). A mask that does not fit the part,
     or names no triangle, is `invalid_input` (`oracle/tests/target_faces.rs`).
4a. **On the tri-dexel rays** (a rotary setup, M6.8, D68; `oracle/src/ray_judge.rs`, tests
   `oracle/tests/rotary_judging.rs`). Every ray of the three directions knows the material it
   held at the start, the material it holds now and, from the part's crossings
   (`Bvh::column_material`, `Bvh::line_material`), the part along it. Material removed where the
   part is (start ∖ now ∩ part) is a gouge when its largest distance to the part's surface
   exceeds `tol.gouge` (`gouge`, detail "tri-dexel", in the final stock and so at no line; the
   exact check reports each move). Material left outside the part (now ∖ part) is leftover by
   its largest distance to the part's surface less the allowance, which is the smaller of
   `allowance_xy` and `allowance_z` (D122). The rays measure a 3-D distance to the surface and
   cannot tell a wall from a floor, and the smaller allowance can only over-report leftover,
   a warning, never pass excess stock. This is D54's measure normal to the surface, in three
   dimensions. The largest distance along a stretch is decided against the
   limit itself by Piyavskii's method (the distance is 1-Lipschitz along a line, and, per
   triangle, convex along a segment, which bounds it by its values at the ends): the interval
   with the largest bound is split first until every bound is at most the limit or a value past
   it is found, at most 4000 evaluations; only a value past the limit is refined further, to a
   quarter of the limit, for the report. A search that runs out reports the largest bound still open, an upper bound,
   never a value below the true largest distance, and the finding's `detail` says so.
   **Coverage** is measured at the
   part's surface: each stretch of the start outside the part that meets the part where a ray
   crosses its surface is one sample, covered when nothing of it is left by more than
   `scallop_max + tol.leftover`; a ray samples only the faces it crosses (the top of a part by
   the Z rays alone, as the heightmap's columns sample it), and a stretch that meets no part
   (waste stock) is judged for leftover but is no sample. A stretch belongs to the face nearest
   its end at the part (`Expectations::faces`, a face per triangle; without it the part is one
   face): `coverage_by_face` gives each face's share, every face listed (one no ray samples
   with no share: its coverage is not known), and `unexpected_leftover` is reported per face
   with its worst point; `faces` on a table setup is `unsupported`. Where a part face lies on a
   stock face, the f32 rounding of the start can leave a stretch shorter than that rounding
   beside the part, counted as covered: coverage there may read slightly high, but no leftover
   is hidden (leftover is judged on the material left, not on samples). There is no achievable surface on this path yet (open): leftover
   is judged against part + allowance, so material a cutter cannot reach in an inside corner is
   reported as leftover, a warning. On a part whose stock lies above its top alone, the rays
   and the heightmap agree: both cover it or both miss it, the same exact gouges and rapid
   findings line for line, the worst leftover and the deepest gouge within one cell (the
   agreement test; its bounds are the owner's decision in M6.8). The report states the
   tri-dexel's blind spot instead of the heightmap's (`metrics.tri_dexel`). Target faces
   (step 4) are not judged on the rays: a mask on a rotary setup is `unsupported`.
4b. **Parts held by tabs** (issue #335). A job that declares profile tabs wants the parts beside
   them still joined to the stock when the program ends; a part cut free is thrown at the tool.
   The check reads the
   final stock, the declared `Tab` regions with a top and the part, never where the program put
   its tabs (`oracle::hold`). At each tab top `L`, *material at `L`* is the cells whose final
   height is at least `L − tol.gouge`, joined through their four edge neighbours; *the edge* is
   every stock cell beside a cell that never held stock, or at the grid's border, so the
   clamped stock and the scrap frame joined to it hold. Every component of material at `L`
   that has a cell within `radius + cell` of a tab's tool-centre span, holds part material at
   `L` (part height at least `L − tol.gouge`) and does not reach the edge is the finding
   `part_not_held`: located at its cell nearest the tab, its free area as the value, `L` as the
   limit, and the line of the deepest cut within the tab's reach. Its message names the
   operations (by the operation spans of step 3c, else by up to five lines) whose cuts took the
   tab's own material (the `Tab` body) below `L`, so a later operation that cuts through a tab
   is named rather than the profile that left it (M2m.11). A component without part
   material (a slug, scrap between parts) is not judged. Material is only ever removed, so the
   final stock is the stock in which a part is least held. The tab tops are taken in
   descending order in one incremental flood, each cell reached once. What a tab leaves is the
   slot over its span less the discs the tool cuts at the ends of the stretches beside it
   (architecture §3), so a tab no wider than the tool bridges nothing and its part is reported,
   as the generator's `tab_not_bridged` warning says (D47). The owner decided on 2026-12-06
   (#335):
   * **Severity `warn`**: D47 keeps jobs whose tabs bridge nothing running, with the
     generator's `tab_not_bridged` warning; a `block` would refuse them.
   * **Slack `tol.gouge`**: a tab is material the job asks to keep, so it may stand as far
     below its top as the part below its surface, the slack the other height checks use.
   * **No minimum bridge width** beyond four-connected cell centres: tabs too narrow to bridge
     are the generator's `tab_not_bridged` warning.

   Tests: `oracle/tests/tab_hold.rs`.
4c. **Scrap** (D162). Stock that a through-cut separates from the part is scrap: a plate's frame
   around a part cut out of it, a hole's slug. The part no longer holds it and nothing asks to
   finish it, so it is the info finding `scrap` (a metric: its area as the value, located at its
   highest cell) and leaves the coverage share (`metrics.scrap_area_mm2`); it is not judged
   against the achievable surface. Leftover on the part's side of the cut is judged as before.
   The check reads the final stock on the heightmap (`oracle::scrap`); the other columns are
   material, joined through their four edge neighbours. Two rules decide what separates (D162):
   * **Cut through** is a column whose stock stands at most the leftover slack
     (`scallop_max + tol.leftover`) above the stock's bottom, or that never held stock. Why:
     step 4 already counts the bottom as reached within that margin, so the check needs no new
     number, and a skin thinner than it is not leftover anywhere else either.
   * **A declared tab's body counts as cut through** (the `Tab` body, step 4b). Why: the tab is
     broken when the part is taken out, so the frame it joins to the part is scrap. Material
     that joins the stock to the part and is not a declared tab (a bridge the job does not ask
     for, a floor) keeps the stock on the part's side, judged as leftover. Every component of material without a cell over the part's footprint is
   scrap; a part with no cell on the grid separates nothing. A cell whose leftover a declared
   region excuses stays `ignored_leftover`, as the job declares it, and a gouged cell is never
   scrap. The
   tab hold check (step 4b) is unchanged: a part held only by its tabs is still `part_not_held`
   when a later cut frees it, and the frame it leaves is scrap. The rays of a rotary setup
   (step 4a) do not judge scrap. The owner decided on 2026-12-27 (#215), from the owner's ruler
   test, where a profile with tabs passed but the frame outside the cut was `unexpected_leftover`
   (1497.5 mm², up to 3 mm) and pulled coverage down to 82 %:
   * **Scrap, an info finding left out of coverage**, chosen over two alternatives.
   * **Rejected: the user declares the frame** with `verify_ignore` (D141). Every user who cuts
     a part from a plate would have to learn to do so.
   * **Rejected: keep the warning.** It is false for these users and lowers their coverage.

   Tests: `oracle/tests/tab_hold.rs` (scrap section).
4d. **Triangular tabs** (D149, D150). A tab whose job says `tabs.shape: triangle` is declared as
   a `TriangleTab { span, radius, base }` region with the tab's top: its section along the
   tool-centre span is a triangle, from `base` (the operation's bottom) at both ends of the
   span to the top at the middle of its length. *The tab's material* is what a flat end mill of
   `radius` leaves with its tip on that triangle: the tool at a point of the span cuts every
   point within its radius down to the triangle's height there, so the material at `q` stands
   at the triangle's lowest height over the stretches of the span within `radius` of `q`
   (`IgnoreRegion::tab_surface`; the height is linear on either side of one peak, so the lowest
   is at an end of such a stretch). On the tool-centre line the material therefore stands
   below the triangle, by the triangle's drop over `radius` along the span, and it reaches the
   triangle at the slot's edges; within `radius` of the span's ends there is none (the `Tab`
   footprint). Three rules follow:
   * **Cut below it: `gouge`, blocking** (D150, the owner, 2026-12-27). A cell of the footprint
     that a move cut, with final stock more than `tol.gouge` below the tab's material (no
     higher than the stock stood at the start, and counted down to `base` only), is a `gouge`
     with detail `triangular tab`: one finding per move, at its deepest cell, the depth as the
     value. A cell within `tol.gouge` of the material's surface across the span is none, as a
     cell that near the part's surface is none (step 3b): its stock stands no lower than the
     material `tol.gouge` nearer the span (`IgnoreRegion::tab_floor`). At the slot's edges the
     material falls off steeply towards the span, so the few µm between an arc and its chords
     would otherwise read as a deep cut (0.02 mm on the 13 mm arc of the test). Why a block: a flank cut too low weakens the tab with no further sign, where a
     rectangular tab cut low shows in the hold check. It reuses `tol.gouge`; the tab is
     material the job asks to keep, as the part is.
   * **Left above it: as at a rectangular tab.** Leftover in the footprint is excused up to the
     tab's top and reported as `ignored_leftover`, above the top it is judged as everywhere
     else (step 4). A tab the program leaves rectangular passes.
   * **Held** (step 4b). The material of a triangular tab nowhere stands at its top across the
     slot, so the hold check takes a cell of the footprint for material at the tab's top when
     it stands as the triangle says: final stock within `tol.gouge` of the tab's material, as
     for the gouge, where the material and the stock both stand more than `tol.gouge` above
     `base`. Every other cell keeps its height. A triangular tab cut low does not hold, and one no wider than the tool has no
     material on the tool-centre line, bridges nothing and has its part reported, as a
     rectangular one. For scrap (step 4c) its body counts as cut through, as a `Tab`'s.

   The model is a flat end mill's; the reference refuses any other cutter for a 2D job. Where
   a loop comes back within `radius` of a tab outside its span (a turn tighter than the tool,
   which the placement rule keeps tabs off), the cut there is reported as a gouge of the tab.
   A region with a base that is not finite and below its top is `invalid_input`. Tests:
   `oracle/tests/tab_hold.rs` (triangular section).
5. **Report** (JSON, deterministic): pass/fail, counts and the worst instances of every check,
   coverage `%` (ungouged cells within tolerance of the target or the achievable surface, whichever
   is higher, normal to the part's surface, or excused by an ignore region; with target faces, of the target's cells; scrap, step 4c, left out), removed volume, max gouge, max leftover,
   simulator resolution and sampling error bounds, runtime (informational, excluded from golden
   comparisons).

   Every finding has one of three **severities**. Safety and quality are kept apart: a program
   fails only on a safety finding, and quality is measured, not used to withhold a file.

   | Severity | Effect | Findings |
   |---|---|---|
   | **block** | The program fails. `job.run` returns the error `verification_failed` with every finding as a diagnostic, and writes no file (architecture §13). | `parse_error` and `unsupported_construct` (step 1), `unsupported_axis_mode`, `unsupported` (a construct or input this build cannot judge yet: an arc of too many chords, a machine-frame fixture without `wcs_origin`, a stock that needs more cells than the cap even at the coarsest cell size), `invalid_input` (malformed oracle input: non-finite limits, bad tool data or another cutter kind (§1), stock coordinates too large for the grid), `preamble`, `feed_limit`, `rpm_limit`, `feed_missing` (feed move without F), `unknown_tool`, `envelope`, `start_unknown`, `rapid_contact`, `rapid_clearance`, `shank_contact`, `holder_contact`, `fixture_contact`, `spindle_off_cut`, `ramp_angle`, `gouge` (either finder), `part_not_closed`, `arc_tolerance` (the machine's stated controller arc tolerance is above `tol.gouge`, or an arc for a controller that cuts arcs as line segments and a machine that states none, D94); for a laser program (§2b) `beam_on_rapid`, `beam_on_at_end`, `power_limit`, `head_contact`, `burn_outside`, `focus_off_surface` (D159) |
   | **warn** | The file is written. The warning stays visible until the job changes and can be acknowledged, not hidden (architecture §9.1). | `unexpected_leftover` (each region with location, area and max height), `engagement_over_target` (step 3c, D71), `envelope_span_only` (no `wcs_origin`), `grid_coarsened` (by the cell cap, §3, or an engraving region past its bounds, step 4), `gcode_warning` (a parser warning not listed in step 1, with its code), `part_not_held` (step 4b), `unburnt` (laser, §2b) |
   | **metric** | A number in the report; the corpus compares it with its floors (§5). | coverage, removed volume, max leftover, the radial engagement per operation (step 3c), measured scallop (`scallop_mm`: the highest stock above its target among the cells counted as covered outside ignore regions, normal to the part's surface; reported for programs with a ball or bull-nose cutter), `ignored_leftover` (leftover in a declared `ignore_regions` entry, with its area), `unselected_leftover` (leftover on faces the job does not ask to finish, step 4 "Target faces": its area and height), `scrap` (stock a through-cut separates from the part, step 4c: its area), `coverage_by_face` (a rotary setup's coverage per face, step 4a), resolution and error bounds, the blind-spot statement, runtime; for a laser program `laser_coverage_pct`, `laser_off_track_mm` and, with projected lines, `laser_focus_off_mm` (§2b) |

   Leftover is not a safety finding on its own: material that one file leaves and the next one
   hits is a `rapid_contact`, `shank_contact` or `gouge`, because a split job is verified as one
   sequence (§1). A new check gets its severity when it is added; moving a finding to a weaker
   severity is an owner decision.

## 2b. Laser programs (M5.11)

A laser program is verified by its own entry point, `verify_laser(files, input, laser)`, so
`VerifyInput` keeps its form. `LaserInput` holds the laser head's data (`pathcraft_tool::Laser`,
read as data: spot diameter, focus distance, power range), the machine's power range and its S
value of full power (`s_full`), and the drawing in the WCS's XY plane: lines the beam follows on
its centre, and regions it fills (even-odd rings). The oracle checks them itself: spot, focus
distance and `s_full` finite and above 0, both power ranges fractions within 0 to 1, rings of at
least 3 finite points; else `invalid_input`. `input`'s tools, spindle range and the stock's
material are not used; its part is what the head must not enter.

1. **Reading.** The reader in laser mode (`gcode::Profile::laser`): `S` is the beam's power on
   the controller's scale, M4 dynamic power (scaled with the actual speed, dark while the
   machine stands still), M5 off. M3, constant power, gives `W-LASERM3`, a `block` finding like
   the configuration-dependent warnings of step 1: it keeps burning while the machine stands
   still or slows down. Everything else in step 1 and every static check of step 2 apply
   (preamble, F, feed limits, envelope, start position), except the spindle range, which the
   power check replaces; fixtures are checked against the head's column (item 4).
2. **Beam off on every rapid and at the end.** The beam is on while M3 or M4 is active with S
   above 0. A rapid with the beam on is `beam_on_rapid`; the beam still on at M2/M30, or at the
   end of a file without them, is `beam_on_at_end`. The program has to say it (S0 or M5): a
   controller that darkens rapids by itself in its laser mode does so by configuration the text
   does not show.
3. **Power within range.** Every power commanded with the beam on, `S / s_full`, lies within
   the machine's range and the head's, else `power_limit` (exact comparison).
4. **No plunge semantics; the head.** A laser removes nothing the oracle models, so no stock
   grid is built and no cutter is swept: a move along Z changes the focus height, which may
   follow a surface, and is no plunge, ramp, cut or rapid below the clearance plane. What can
   crash is the head. The data give its distance above the focus, not its width, so it is the
   column of the spot's radius from `focus_distance` above the focus upward: on a feed move it
   must not enter the part (the exact part check's depth of that column along the move, step
   3b), on a rapid its lowest point must stay above the part's highest point over the dog-leg
   box grown by the spot's radius (each triangle clipped to the box), else `head_contact`, by
   more than the height noise. The same column touches no fixture (`fixture_contact`, exactly,
   as a cutter's column, §2 step 3).
5. **The burnt track against the drawing.** Every feed move with the beam on (an arc as its
   chords, within `ε_arc`) is sampled every tenth of `laser_track_mm`. A sample farther than
   `laser_track_mm` from the drawing (the drawn lines, or a filled region, inside of which the
   distance is 0) is `burn_outside`, the farthest per line; beyond the index cell (the larger of
   10 × `laser_track_mm`, the spot and 0.5 mm) the distance is reported as a lower bound.
   Between samples the distance changes by at most half the spacing, so a stray of up to
   `laser_track_mm` plus half the spacing (plus `ε_arc` on arcs) can pass unseen: the report's
   `sweep_error_mm`. The drawing burnt: drawn lines sampled every quarter spot, filled regions
   on a grid of half the spot, each point burnt when a burning move passes within half the spot
   plus `laser_track_mm`; the rest is the warning `unburnt` and lowers `laser_coverage_pct` (by
   length and area). More than 2²⁶ samples is `unsupported`, never a coarser judgement.

6. **The part turned (M7.8, M7.22, D158).** On a rotary setup (the clearance cylinder; under a
   plane a rotary move stays `unsupported_axis_mode`, as in §2 step 3) a laser program's moves
   are read as any program's: a move that turns a rotary joint is timed as §2 step 2 says
   ("Rotary feeds"). A move made before the program has commanded every rotary joint stands at
   an unknown angle (D66: the joint stands anywhere until then, the move that commands it
   included) and is `unsupported_axis_mode` by name. The beam is judged on every move: a rapid
   with the beam on, a rotation among them, is `beam_on_rapid`, and the power (item 3) and the
   beam at the end (item 2) are judged at their own events. Every other move is judged in the
   **machine frame** at its angle (`oracle/src/laser_rotary.rs`), where the head is item 4's,
   along +Z with its focus at the joints' XYZ: the part, the stock and the workpiece-frame
   fixtures are turned into it by the inverse of the forward kinematics' part motion, and
   machine-frame fixtures stand where they are.
   * **The head** is judged as in item 4 against the part, against the stock (a box stock as a
     solid; a cylinder stock in closed form, the column's least distance from its axis over its
     length, a convex function of the move searched by golden section) and against the
     fixtures (`head_contact` with `detail` `part` or `stock`; `fixture_contact`). Stricter
     than on a table, where the head is held to the part alone: on a rotary setup the stock is
     the larger body under it.
   * **A feed move that turns the joint** moves the head on the straight line of the joints'
     XYZ while only the material turns. It is split evenly into pieces judged at the angle of
     their middle, with the head grown by `ε = safe_r·|Δθ|/2` (radians, `Δθ` a piece's turn):
     every material point lies within `safe_r` of the axis, so it moves by at most that much
     within a piece. The pieces are the fewest with `ε ≤ ε_arc`; the largest `ε` is the
     report's `fk_subdivision_mm`.
   * **A rapid that turns the joint** keeps the whole tool on or beyond the clearance cylinder
     (D64). A laser's tool is its head, so its lowest point, `focus_distance` above the focus
     along the tool axis, is held at or above `safe_r` at the move's lower end, else
     `rapid_clearance` (the reading of D64 for a laser, the owner's decision with M7.22: the
     beam is no material, and holding the focus itself there would refuse every rotation at
     engraving height). Machine-frame fixtures are judged on the joints.
   * **The burnt track** lies on the WCS XY plane only where the forward kinematics is the
     identity (exactly: an angle of 0 or whole turns). Elsewhere it is judged against a drawing
     wrapped onto the cylinder, given with `verify_laser_wrapped`: the drawing in the unrolled
     plane, `x` along the axis and `y` the arc length `s` at the wrap radius, by M7.7's map (the
     reference's convention, D145), the wrap's axis the joint's line (else `invalid_input`).
     A burning feed move whose focus stays on the line straight above the axis in the machine
     frame (no offset across it, exactly, and above it), where the beam meets the wrap cylinder
     at the focus's own angle, is a straight piece there, `s` moving by `r_w·Δθ`; item 5 judges the pieces with `s` modulo the circumference (each
     piece shifted by whole turns towards the drawing's middle, every distance the least over
     the point and its copies a turn either way). A burning move without a wrap, an arc on a
     wrapped drawing and a move whose focus leaves that line are `unsupported_axis_mode` by
     name for the track: off it the beam meets the cylinder at another angle, which needs the
     focus on the surface (open, below). Findings give their points in the WCS.
   * **Open:** the focus's distance from the axis is not held to the wrap radius (focus on the
     surface); 3-axis has D159's `focus_off_surface` with a job tolerance, which the wrapped
     case can follow once M7.18 defines its field. The engine passes the wrap with M7.16 and
     M7.18.

   Tests: `oracle/tests/laser_rotary.rs`.
7. **A projected line's focus on its surface (D159).** A `laser_line` with `onto` keeps the
   focus on the surface of a 3D part under its curves (architecture's laser operations), lowered
   `focus_step` after each pass. The caller gives those lines as data, apart from the drawing:
   `verify_laser_focus(files, input, laser, focus)`, where `FocusInput` holds the `onto` parts'
   meshes in the WCS and, per projected line of the drawing, its part, the job's
   `focus_tolerance`, `passes` and `focus_step` (checked by the oracle: an existing line, listed
   once, an existing part, a finite tolerance above 0, at least one pass, a finite step of at
   least 0; else `invalid_input`). `verify_laser` is the same call with no projected lines. A
   burning move is sampled as in item 5; where a sample lies within `laser_track_mm` of a
   projected line, and of no line at a fixed focus height nor of a filled region, the stretch
   of the move is judged against that line's part: the focus's height above the part's top
   along the tool axis (+Z). Along a straight piece that top is the upper envelope of the
   triangles' planes over the stretches they cover, linear between their ends and the
   crossings of two planes, so the extremes are computed exactly at those breakpoints; a step
   or a slope break between samples is not missed, and no sampling step enters the verdict.
   Pass k holds the focus `k × focus_step` below the surface; the text does not say which pass
   a move is, so a stretch is judged against the pass that fits it best. Farther from it than
   the line's `focus_tolerance`, or over no surface of the part, is `focus_off_surface`
   (block), the farthest per program line, with the distance, above or below, and the point;
   the metric `laser_focus_off_mm` is the farthest a judged focus lies from its pass. It
   blocks rather than warns because a laser out of focus burns a wide, faint line, or none,
   while the track and the coverage still look right: in the owner's ruler test a copy of the
   program with every burning Z raised 2 mm passed with 100 % coverage. A warning (D159 (b))
   would let such a program be exported as verified; leaving it to the generator's own
   `focus_error` (D159 (c)) is the generator judging its own output, which D33 rules out. The
   tolerance is the job's: the operator knows the laser's depth of focus. Blind spots: a pass
   at another pass's depth passes; a stretch near a projected line and a line at a fixed height
   (or a filled region) at once is not judged; the samples at the ends of a stretch bound it, so
   up to one sample spacing at a stretch's end is not judged; the focus of a line at a fixed
   height (`heights.top`) is not judged.

Tests: `oracle/tests/laser.rs` (every check with an injected fault; a burn 0.06 mm off the
drawing is reported, 0.04 mm is not), the reader's laser mode in `crates/gcode`, and
`oracle/tests/playback.rs`: simulation playback (`StockPlayer`, `stock_snapshots`) of a laser
program leaves the stock bit for bit as it was at every line, the corpus's laser parts included.
`oracle/tests/laser_focus.rs`: a ruler with two 16° slopes and tick marks projected onto it;
the correct program passes, and the focus 2 mm high, 2 mm low, one mark off (by 2 mm, −2 mm
and 0.6 mm against a 0.5 mm tolerance; 0.4 mm passes), a chord across a slope break, a burn
over no surface, a pass deeper than the last and bad focus data are each reported.

## 2c. Thread mills (M5.42; D89, D90, D91, D95, D103)

A thread mill is a form tooth (a row of teeth on a multi-form tool) on a neck narrower than the
tooth, then the shank. Its radius is not monotonic in height, and it cuts under material it
leaves standing: the groove of an internal thread lies below the crest of the next turn. Three
parts of §2 assume otherwise. The heightmap keeps one top of material per column, so it would
wipe the crests above the tooth. The sweep's convex minimisation needs a profile that is
nondecreasing in `r`. And the exact check needs a convex cutter. This section replaces those
three assumptions for thread mills only. Every other tool keeps §2 unchanged. The cutter's data
come from M5.43's thread-mill kind, read as data and checked by the oracle itself, as in §1.
The oracle builds its pieces from the raw fields, never from `Cutter::profile` or
`ThreadForm`.

**The entry point.** A program that cuts threads is verified by
`verify_threads(files, input, operations, threads, cancel)`, as §2b's laser entry is, so
`VerifyInput` keeps its form. `threads` is each thread as data (item 4, D89): the engine fills
it from the job's `thread` operation through
`pathcraft_reference::thread::setup_threads`, which reads the job alone (its `//!` docs give the
circles, `z_lo` and the phase). A thread mill verified without threads is judged against the
mesh alone, so a thread cut into a part that has none is a gouge.

**The heightmap invariant.** A thread mill never cuts the heightmap (nor the main tri-dexel). A tooth undercuts, so
lowering a column to it would invent a hole above the crest it leaves. The heightmap therefore
stays at or above the true top of the material, and every check that reads it after a thread
mill is conservative: rapids, the clearance standoff, other tools' shank checks and engagement.
For the rapid, fixture and envelope checks the thread mill is a cylinder of its crest radius
up to the neck's top, which holds the whole tool.

**What the rays see.** The region is a tri-dexel stock (item 2): Z rays at every cell centre
and X and Y rays at the same lattice, every `cell_thread_mm` in Z. A sideways defect on the crest
and root cylinders, which the Z rays run along, is crossed by the X and Y rays wherever the
cylinder is not tangent to them (test `a_sideways_nick_between_the_z_columns_is_reported_by_the_horizontal_rays`).
What remains is a defect thinner than a cell in two directions, which no ray meets. M5.42b adds
the exact check of item 4 as a smaller gate and a cross-check (D91).

1. **The cutter as convex pieces.** The oracle splits the tool into convex solids of
   revolution about its axis:
   - each tooth, a convex section with two flanks at the form angle and a flat or a radius at
     the crest;
   - the neck, a cylinder of the neck radius from the tip up to the shank;
   - the shank, a cylinder of the shank radius that reaches up without end (a holder, with
     holder data, is judged on the heightmap, which stays at or above the true top: M6.21, §2
     step 3).

   The neck cylinder runs down through the teeth to the tip. A tooth is wider than the neck at
   every height (M5.43 refuses a neck wider than the tooth), so the pieces overlap and their
   union is the tool. The teeth are cutting pieces; the neck and the shank are not. A piece's
   radius is monotonic only within that piece, never across pieces.


2. **The thread region and its stock.** The thread region is the set of columns, on
   `cell_thread_mm` cells in tiles of 64, that lie within reach of a thread mill's feed move:
   its crest or shank radius, whichever is wider, grown by a spiral's drift. Its stock is a
   tri-dexel (§2 step 3), local to the region:
   - **Z rays** at each column centre, a sorted list of material intervals along Z, starting as
     the stock box;
   - **X and Y rays** at the same lattice in XY and at `(k + ½)·cell_thread_mm` in Z, spanning
     the region's extent.

   The run's feed moves are logged in program order: a convex tool's as the pieces the main
   stock swept, a thread mill's as its exact lines and helices.
   - **Z rays, per tile.** A heightmap tile takes the convex pieces in order, as the main grid
     did. Before each thread-mill move the columns it reaches are capped at the tile's height
     there (a convex cut removes everything above its lowest point). Then the move's neck and
     shank are checked (item 6) and its teeth cut, each convex piece one interval per window
     (item 3).
   - **X and Y rays.** Every move in order on the rays its box reaches: a convex tool by its
     exact chord (§2 step 3), a thread mill's teeth by item 3b.

   Removal is a union, so the final stock does not depend on the order. Only the checks that
   ask how a ray stood before a move depend on it. The main grid does not judge its cells in
   the region; the rays judge them (item 5). A ray that would need more than
   `dexel_intervals_max` intervals is `unsupported`, never a coarser judgement.

3. **The sweep on a Z ray** (`oracle::thread`). A piece's meridian half-section is two chains
   over `ρ`, the distance from the tool axis: `bot`, its lower surface above the tip, convex and
   nondecreasing in `ρ`, and `top`, its upper surface, concave and nonincreasing, with an
   optional rounded crest that ends both at the piece's radius. Carried along a move with the
   tip at height `z`, it reaches the column at `q` while `ρ_q ≤ R`, and over each connected
   stretch of that window the intervals `[z + bot(ρ_q), z + top(ρ_q)]` vary continuously, so
   their union is one interval: from the least lower end to the greatest upper end.
   - **Lines.** With `t ∈ [0, 1]`, `ρ_q(t)²` is quadratic in `t` and `z(t)` linear. The
     extremes lie at candidates: the move's ends and its closest approach; where `ρ_q` equals a
     chain breakpoint or the piece's radius; and, on a straight segment of slope `b`, the
     stationary points of `z + b·ρ_q`. Each is a root of a quadratic, so there is no search. A
     cylinder (neck, shank) is the case without a slope.
   - **Arcs and helices.** These are not chorded in the region. Take the helix about a centre `c`
     at radius `e`, lead `k` per radian (`k = p / 2π` for one pitch `p` per turn, 0 for a plain
     arc). For a column at distance `d` from `c`, write `ψ` for the angle from the column's
     direction. Then `ρ(ψ)² = A − B cos ψ`, with `A = e² + d²` and `B = 2ed`.
     - **Windows.** The piece reaches the column where `ρ(ψ) ≤ R_piece`. That is a window per
       turn, with ends at `cos ψ = (A − R²) / B` (closed form). Each window cuts one interval,
       so a helix of n turns leaves n grooves, as on the machine.
     - **Flank pieces.** On a piece where `bot` (or `top`) is linear in `ρ`, `f(ψ) = kψ + a +
       bρ(ψ)`. Its stationary points solve `b²B² cos²ψ − 4k²B cos ψ + 4k²A − b²B² = 0`, a
       quadratic in `cos ψ`. The interval end is the extreme of `f` over the window's ends, the
       breakpoints of `bot` (closed form in `cos ψ`) and these roots.
     - **A crest radius.** Its arc is not linear, and its slope turns vertical at the tip, so
       no Lipschitz constant in `ρ` holds there. But `ρ` is monotone between candidates, so on
       each stretch both `z(φ)` and the arc's height are monotone.
       - On a sub-interval `I`, `min z + min arc` is a lower bound off by at most `|k|·|I|`.
       - Bisecting the intervals that could still hold a smaller value certifies the extreme
         to 1e-7 mm, the golden section's accuracy, however steep the arc.
       - The value is taken on the safe side: the lower end no higher than the truth, and the
         upper end no lower.

     No chord error enters the region: flank pieces are exact, and a crest arc is certified
     to 1e-7 mm, as the golden section is elsewhere. What the region adds to `sweep_error_mm`
     is a spiral's drift: a G17 arc whose radius changes is swept at its mean radius with its
     pieces grown by half the change, and `sweep_error_mm` is at least the largest such growth
     (`thread_region.rs`). An arc outside the region is chorded as in §2.

   **3b. The sweep on an X or Y ray.** At each parameter `φ` of the path, the piece's section
   at the ray's height is a disc of radius `σ(h)`, `h` the height above the tip, about the
   tool's axis; it cuts the ray in a chord `x(φ) ± √(σ² − (y₀ − y(φ))²)`. A convex piece's `σ`
   is concave in `h` and has a closed form on its chains and crest arc. On a stretch of `φ`
   where the disc reaches the ray throughout, the chords form a continuous family, so their
   union is one interval. A branch and bound over `φ` finds the union: bounds of `cos` and
   `sin` over a stretch's angles and of `σ` over its heights bound every chord from outside,
   the chord at a point is exact, and a stretch whose bound lies inside the exact chords found
   so far is dropped (only exact chords prune). A stretch whose bound is within `COARSE` (a
   speed setting) of its midpoint's chord is a leaf: its own swept set is one interval holding
   that chord, so each of its ends is found by bisection on the Z rays' exact sweep of the
   leaf's piece of the path (a point is swept when its column's swept heights hold the ray's
   height), on the lattice `k · 5e-8 mm`. The result is the swept set, each end within 1e-7 mm
   and never short; no gap is closed, and the result is the same bit for bit for any `COARSE`.
   Only the ray's stock is searched, and more than 200 000 stretches is `unsupported`.

4. **The exact check, against an analytic thread (M5.42b: packages M5.50, the reference's
   threads; M5.51, this check; M5.52, the achievable surface).** The reference (`pathcraft-reference`) gives
   the oracle each thread as data:
   - the axis, which must be parallel to +Z, else `unsupported_axis_mode`; on a 3D part's faces
     (D139, M5.55) the axis, the diameter in place of a drawn circle's and the default heights
     come from the cylinder the reference fits to the named faces itself
     (`pathcraft_mesh::cylinder::fit` on the part as `PartView::solid` gives it), and faces that
     are not one cylinder, a `side` they contradict, heights outside them and a diameter that
     does not fit the thread are errors;
   - the major diameter, the pitch and the hand;
   - the Z range, internal or external;
   - the ISO 68-1 basic profile, from the formulas (`H = √3/2 · P`);
   - the crest diameter `crest_d` (D116): the drawn circle's diameter, at most `D` around a
     boss and at least `D₁` in a hole. The reference takes the minimum or maximum; the oracle
     refuses a `crest_d` outside `[D₁, D]` as `invalid_input`;
   - the root diameter `root_d` (D116 (c)): the deepest root the job allows, from the
     reference's limits (`pathcraft_reference::thread::root_d`): a nut's root up to
     `D + H/4`, where the flanks meet (ISO 965-1 sets no maximum for a nut's major diameter), a
     bolt's down to `d₃ = D₁ − H/6`, the root of ISO 965-1's rounded design profile. The oracle
     refuses a `root_d` outside the range from the basic root to the flanks' meeting point
     (`D + H/4` inside, `D₁ − H/2` outside) as `invalid_input`.

   It does not tessellate the thread. The thread region's part is that analytic solid: in
   cylindrical coordinates about the axis, the thread wall is `r = W(s)`, where
   `s = (z − hand · p·θ/2π) mod p` and `W` is the profile's polyline, its crest cut off at
   `crest_d/2` (`ThreadSpec::wall_radii`), its flanks run on past the basic root to its root at
   `root_d/2`. A blank made to its tolerance class (an M10 6g bolt's major diameter is
   9.732–9.968) is then no gouge, and a cut past the drawn crest still is
   (`oracle/tests/thread_mill.rs`, `a_cut_past_the_drawn_crest_is_still_a_gouge`). A root cut
   deeper than basic, within `root_d`, is no gouge either, and one past it is
   (`a_root_deeper_than_basic_within_its_limit_is_no_gouge`,
   `a_root_past_its_limit_is_still_a_gouge`). The **target** is the same profile with the
   basic profile's roots (`ThreadSpec::target_radius`): leftover is measured to it, so a root
   left at basic is no leftover. The thread decides its ring from `D₁/2` to `D/2`, widened to
   the root (`ThreadSpec::ring_radii`). The mesh supplies the plain bore (or stud) at the drawn
   diameter, and the thread grooves it within the thread's Z range.

   **Why this is exact.** The thread surface is invariant under the screw motion of lead `p`
   about its axis. So a tooth on a helix coaxial with the thread, at the thread's lead, stands
   still relative to the surface. Its depth into the part is the same all along the move, and
   computing it at one point gives it exactly.
   - **A different lead `p'`.** The relative motion is a pure axial shift of `(p' − p)·ψ/2π`.
     The depth is 1-Lipschitz in that shift, so a Lipschitz search over the shift's range is
     exact to 1e-7 mm.
   - **A helix off the thread's axis, an arc lead-in, or a line.** These use the same search,
     with `L` the tool point's speed.
   - **Depth of a point in the tool.** The tool is a solid of revolution, so a point's depth is
     its 2-D distance to the boundary of the tool's section in the meridian plane through it.
     Per convex piece, the depth is the smallest distance to its section's edge lines, as for a
     cone (§2 step 3b).

   **Where the pieces are not enough.** The largest depth over the pieces can understate the
   tool's depth. Take an inside corner where a tooth's top face (height `top`) meets the neck
   (radius `r_n`). The point `(r_n − 0.5d, top − 0.9d)` is 0.9d deep in the tooth and 0.5d deep
   in the neck, but ≈1.03d deep in the tool. This happens only near such corners.
   - **The rule.** If the tool's depth `d` at a point exceeds its depth in every piece, the
     point lies within `d / sin(α/2)` of an inside corner of the section, where `α` is the
     angle of the outside wedge there. That is √2·d at a 90° tooth-to-neck corner, and 2·d
     where two 60° flanks of touching teeth meet.
   - **Why, at the 90° corner.** A disc inside the tool that lies in no single piece reaches
     past the neck below `top` and past the tooth above it, while avoiding the outside corner
     region. That forces its centre into the box `[r_n − d, r_n] × [top − d, top]`.
   - **The general angle.** `oracle/tests/thread_sweep.rs` checks the bound against a
     brute-force depth on one tooth, several teeth (with neck between, and touching) and
     rounded crests.
   - **How the oracle uses it** (`oracle/src/thread_exact.rs`). It measures the depth in the
     whole tool's section, the teeth, neck and shank as one solid of revolution, so the rule
     needs no separate search: the depth is exact at every point, corners included. Per feed
     move, a certified Lipschitz branch-and-bound over the part's surface (each thread's wall
     over its Z range, and every mesh triangle except where it lies in a thread's ring, the
     ring taken within the thread's Z range) maximises the depth of a surface point in the tool over the move. On the thread's
     screw the move drops out (the wall stands still), elsewhere an inner search over the move
     gives each point's maximum. A posted helix's centre is rounded off the axis (up to about
     0.003 mm at 3 decimals): such a helix is fitted to the screw, the coaxial helix through
     its tool positions by polar angle and height, and the depth grown by how far the tool
     strays from the fit, when that is at most `tol.gouge/4`.
     - **Centred bounds** (#31). Near contact the tool's flank lies almost parallel to the
       thread's flank, so a point's depth there barely changes along the wall, and a Lipschitz
       bound needs cells too small for the budget when a move's deepest point lies just under
       `tol.gouge + DIST_EPS`. The plain wall search (a move off the thread's screw, on the
       wall itself) also bounds a cell and an interval of the move by a centred (mean value)
       form, and keeps the smaller bound. The depth is at most `max(0, d)`, `d` the distance
       to any one element of the tool's section, and for a segment `d ≤ |ℓ| + x`: `ℓ` the
       signed distance to its line, `x` how far the foot lies past its ends. Both are linear in
       the meridian point `(ρ, h)`, so each is bounded by its value at the box's centre plus
       enclosures of its derivatives in `θ`, `z` and the move's `u`, times the half-widths. The
       derivatives of `ρ` and `h` are enclosed over the whole box (the profile is linear
       between its breaks; the direction from the tool's axis turns by at most `2δ/ρ`). The
       bound is used where the centre lies in the tool, and where it is not lower the
       Lipschitz one decides. A cell too small to split is searched over the move by the
       Lipschitz inner search alone, to its full precision
       (`a_cell_too_small_to_split_is_searched_over_the_whole_move`). A round crest's arc has
       no centred bound, and its cells are bounded by Lipschitz alone. It changes no tolerance or budget, and nothing is decided on a
       weaker guarantee: a gouge past `tol.gouge + DIST_EPS` is still never missed
       (`the_centred_bound_holds_over_its_box`,
       `the_centred_enclosures_hold_the_difference_quotients`,
       `a_lead_in_just_under_the_limit_is_decided_within_the_budget`,
       `a_lead_in_just_past_the_limit_is_a_gouge`). The witness's certificate searches the
       offset wall, which the tool must not reach, so its points lie outside the tool and
       are bounded by Lipschitz alone.
     - **The witness** (issues #494, #512). A drilled bore a little inside an internal
       thread's minor diameter (outside an external one's major) leaves a skin the groove cuts
       through, and a bore point's depth in the tool overstates the gouge there. So a point of
       a *skin triangle* (its inward normal at least half radial into the thread's material),
       lying within `tol.gouge` of the ring in the Z range, counts as `min(depth, witness)`.
       The witness is the deepest point by the rays' measure (`gouge_distance`) on the
       horizontal line from it along the normal's horizontal part, sampled every 0.5 µm for
       as long as the line is inside the tool at that instant. The tool's section at one
       height is a disc, so that is one chord, and every sample on it is removed: a reported
       value is a removed point that deep by the rays' own definition. Every other mesh point
       (a floor, a step, a box's edge away from a thread's skin, a bore outside the skin)
       counts its depth, as without a thread (`a_box_edge_cut_past_the_limit_is_a_gouge`). An
       edge inside the skin band is judged by the witness, on purpose
       (`the_external_skin_is_judged_as_the_internal_one`,
       `the_cap_prunes_only_points_with_a_witness`).
     - **The prune.** A skin cell (one that may also run into the thread's ring, whose points
       are not kept, as a mesh at the major or minor diameter does) is capped at
       `max(s, tol.gouge)`, `s` the skin's thickness over `cos β`, when the move holds the
       *certificate*: a wall search over the wall's
       offset `tol.gouge` into the material, against a limit of `−2·DIST_EPS`, finds no point
       inside the tool. The proof is in the module docs: along the chord the radius grows at
       least `cos β` per mm; a skin sample is within `s` of the bore; a thread sample past
       `tol.gouge` lies past the offset wall, so the chord would cross it inside the tool.
       The certificate is a search result, not an assumption. Without it a skin cell is
       bounded by its depth alone, and a budget it exhausts is `unsupported`
       (`the_certificate_holds_off_the_offset_wall`,
       `a_nick_at_the_witness_prunes_limit_is_reported`,
       `the_witness_counts_the_chord_inside_the_tool_only`).
     - **The thread's end faces** are the rays', as planes normal to the Z rays: the annulus
       at `z_lo` and `z_hi` over the ring and the skin band (`tol.gouge`) on its air side.
       Only horizontal triangles at exactly those heights count. Over a skin the groove opens
       through the part's top there, and the band is the thread's end as much as the ring is.
       This relaxes the exact check against judging every face. Over a skin thinner than
       `tol.gouge`, removed material under the top lies within the skin of the bore, so its
       depth by the rays' measure is under `tol.gouge`. Over a thicker skin the bore counts its
       depth, and at one height a point's depth in the tool never falls toward the tool's axis.
       So with the tool's axis inside the bore, the bore's top edge between a band point and
       that axis is at least as deep as the band point. With the axis outside the bore the
       argument does not hold, and the band is the Z rays' alone, as the ring's end face is
       (`only_the_thread_end_face_over_the_skin_band_is_left_to_the_rays`,
       `a_removal_under_the_thread_end_over_the_skin_band_is_judged_by_the_rays`).
     - A move whose kept value passes `tol.gouge` is a `gouge`; one past
       `tol.gouge + DIST_EPS` is never missed by the depth's bound (a skin point's witness,
       sampled, may fall short of its chord's deepest point by under 0.0006 mm). A search
       that runs out of its budget, witness samples and the certificate included, is
       `unsupported`: a finding, never a pass; the moves after it are still checked, so a
       later gouge is named too (#31). The search stops at the first certain gouge,
       so the depth reported for a gouge only this check finds is a lower bound past
       `tol.gouge`, not the deepest.
     - It runs after the rays, on the moves they did not blame, and its gouges join
     theirs (the union, D91). One reporting rule keeps a gouge from being listed twice: a move of the same tool that starts at the previous gouging move's end
     is not reported again when no point past `tol.gouge` lies more than `FRESH` (1 µm) deeper
     than at its start, found by a second search of the same kind. A move that leaves that
     gouge and gouges anywhere else is reported, and so is one whose second search passes its
     budget.
     `oracle/tests/thread_exact.rs` holds a nick between every ray that only this check finds,
     and the cross-check: on the injected faults every move the region blames, this check
     blames too.

   Distance from a point to the thread surface is measured in the axial plane, against the
   profile `W`. That axial distance `δ_ax` is a minimum over part of the surface, so the true 3-D
   distance `δ` is at most `δ_ax`. It is also at least `δ_ax · cos λ₁`: the wall is screw
   invariant, so its normal leaves the axial plane by at most the lead angle at its radius, and
   `λ₁ = atan(p / πD₁)` at the minor diameter is the steepest (3.7° for M6×1).
   - A **gouge** is `δ_ax > tol.gouge`, decided by a search whose slack is `DIST_EPS` (§3), so a
     true gouge deeper than `tol.gouge + DIST_EPS` is never missed; it over-reports by at most
     `tol.gouge · (1/cos λ₁ − 1)`, 2.1e-5 mm for M6×1.
   - A **leftover** is measured as `δ_ax · cos λ₁`, so it is never overstated.


5. **Judgement in the region.** The part's material comes from the thread inside its ring and
   Z range (item 4) and from the mesh elsewhere (`Bvh::column_material` along Z,
   `Bvh::line_material` along X and Y).
   - **Gouge on the Z rays.** A removed stretch inside the part is a `gouge` when some point of
     it lies deeper than `tol.gouge`. The depth is the smaller of the mesh distance and a bound
     of the distance to each thread's wall: within the thread's Z range the axial distance (an
     upper bound, item 4); beyond it the axial offset to the range's end, plus the axial
     distance there unless that point is air in the ring (the end face lies between). The
     mesh's surface inside the ring is not the part's, but it lies in air beyond the wall, so it
     is never nearer than the wall, and material past the root measures from the root. The
     search bisects on `max(f(u), f(v)) + L·(v − u)/2` (`L = 1` along Z) and stops once the
     decision against `tol.gouge` is certain. The gouge is blamed on the move that removed the
     stretch.
   - **Gouge on the X and Y rays,** where the Z rays are blind: the mesh's material outside the
     rings, and bands two cells wide on the minor and major cylinders. The depth is the same
     bound inside the part and 0 outside it, Lipschitz along the ray with
     `L = √(1 + (P / 2πd)²)`, `d` the ray's distance from the thread's axis (taken as at least
     1e-3 mm: a ray that close to the axis meets no thread wall, whose radii start at `D₁/2`).
     The depth can jump at a thread's ring radii: within its Z range the part's material
     switches there from the thread to the mesh, and above or below it the wall bound changes
     form (whether the range's end point is air in the ring). So a removed stretch is split at
     the radii at every height and each side searched on its own, its end taken on its own
     side. Each piece is decided against `tol.gouge` itself; a gouge
     uncovers every column in whose cell it passes the limit. The rays are judged one by one,
     each with its own evaluation budget, in parallel and merged in ray order, so the report
     does not depend on the threads.
   - **Leftover** (Z rays). Stock outside the part, beyond the allowance, is leftover when it
     lies more than `tol.leftover` from the target, measured in the thread's axial half-plane
     times `cos λ₁`, never overstated. Where a thread decides, stock on the target's material
     side (between the basic root and a deeper one, item 4) is not leftover, and otherwise the
     target is its achievable surface (M5.52, `oracle/src/thread_achievable.rs`): the groove
     the teeth of the program's thread mills can reach, the morphological opening of the wall's
     groove by each tooth's section in the half-plane (erosion, then dilation), cut down to the
     target. Stock in the root's corners that a crest narrower or rounder than the ISO root
     cannot reach lies above it and is not leftover; below it, leftover is measured to it,
     which is never more than the axial distance to the target. It is sampled at `P/2000` along the period, an error of at most 0.0004·P.
   - **Runout bands** (D103). At a thread end that lies inside material, a disc tooth cannot
     finish the groove without cutting past the end. This covers the bottom of a blind thread,
     and a top below the part's top. So up to a pitch of partial groove stays there.
     - **Where an end counts as inside material:** the mesh is material at every one of 16
       angles on the ring's middle radius, a quarter pitch beyond the end. Where any of them
       is in air, the end has no band.
     - **What the band excuses:** a band one pitch wide from such an end into the thread.
       Along the columns in the thread's ring, the leftover search leaves the band out, so
       stock in the groove there is not leftover. The band is cut from the column's stock
       intervals as the part is, so the measure is unchanged and stays 1-Lipschitz
       everywhere searched.
     - **What it does not excuse:** leftover past the band is reported as before. Gouges are
       judged in the band as everywhere, so a cut outside the groove is still a gouge.
     - Tests: `runout_bands_lie_at_the_ends_inside_material`,
       `a_helix_ending_above_a_blind_threads_end_passes`,
       `leftover_past_a_blind_threads_runout_band_is_reported`,
       `a_gouge_in_a_blind_threads_runout_band_is_reported` and
       `a_thread_ending_in_air_has_no_runout_band`.
   - **Coverage** counts the region's columns inside the stock, by area, with the main grid's
     cells; a column is covered when no ray finds it gouged and it holds no leftover. The
     removed volume is the Z rays'.
   - **Spindle and ramp** (all three directions). A thread mill's move whose teeth remove
     material with the spindle off is `spindle_off_cut`. One that descends steeper than the
     tool's `max_ramp_angle` (§2 step 3; 0° for a tool that does not cut at its centre) while
     its teeth remove material is `ramp_angle`, so a thread mill program needs
     `max_ramp_angle` at or above its helices' angle.
   - **Bounds.** A judgement past its evaluation budget is `unsupported`, so a faulty program
     ends with findings in bounded time. Memory is bounded the same way: a column whose thread
     wall crosses it more than `dexel_intervals_max` times, more (move, tile) pairs than the
     region keeps, or more runs of ray-gouged columns than it keeps, is `unsupported`, never a
     shortened answer.

6. **Neck and holder** (Z rays). The neck and the shank do not cut. Any stock interval that
   meets their swept interval, as the stock stood before the move, by more than
   `height_noise_mm` is `shank_contact`, with `detail` naming `neck` or `shank`, as §2 step 3.
   It catches a neck that rubs the crests, which happens when a tooth stands out from its neck
   by less than the thread depth. Part material inside them is a `gouge` too.

**Injected faults** (`oracle/tests/thread_mill.rs`). Each is reported at its own line, and a
variant under the limit passes (AGENTS.md, "Parallel agents"):
- **A flank gouge**: the helix 0.0068 mm wider than the correct one (0.0045 mm passes). The disc
  tooth already cuts 0.0072 mm into the flanks on the correct helix (the lead angle); an
  independent sweep of its section gives 0.01059 and 0.00946 mm.
- **A wrong pitch**: a lead off by 0.1 % is reported where the drift passes the limit.
- **A tooth into the wall above**: a retract straight up before backing off.
- **A neck touching the wall**: a tooth standing out 0.9 × the thread depth (`shank_contact`
  at the move in and every turn, and a `gouge`); 1.02 × passes.
- **A helix over-running a blind thread**: the move in and the turns below the thread's end.
- **A sideways nick** between the Z columns, which only the X and Y rays see.

Other tests: the correct M6×1 and M3×0.5, internal and external, pass; the removed volume equals
the grid sum of an independent sweep of the tooth; the ramp both ways; a rapid over the
undercut groove meets the crests above; a program half a pitch off ends in bounded time; the
report is the same on one thread and on four; the full-length M6×1 internal thread passes in
bounded time.

## 3. Tolerances (`oracle/tolerances.json`) **[ORACLE]**

Decided by the owner (D6). `oracle/tolerances.json` holds these values; only the owner changes them.

| Quantity | Value | Rationale |
|---|---|---|
| Heightmap cell size | **0.05 mm** (corpus and default verify) | Below desktop-mill repeatability (~0.02–0.05 mm), so the simulation is not the weakest link. Memory: 100×100 mm stock → 4 M cells × 4 B = 16 MB; 300×300 mm → 36 M cells = 144 MB. |
| Cell-count cap | 64 M cells; above this, cell becomes 0.1 then 0.2 mm, *and the report says so* | Keeps verify usable for full-bed jobs. The coarsening is deterministic. |
| Cell size for V-bit / engraver moves | **0.01 mm**, on tiles covering only the engraving region (§2 step 4; tile size, piece log and bounds from M5.2) | Brings the V-bit blind depth to ≈ 0.012 mm at β = 30°, close to `tol.gouge`. |
| Sweep accuracy | exact per cell (golden section to 1e-7 mm) | No sampling error term. |
| Arc chordal error in sim | ≤ cell / 20 (0.0025 mm) from arc to chord, along every axis; the exact part, fixture and shank checks grow and lower the cutter by it; the holder pieces, whose sections have a finite top, are grown by it on every side instead (`Frustum::grown`) | The chord lies inside the arc, so growing the cutter keeps those checks on the safe side. Lowering a holder section would drop its top and narrow a flank that narrows upward. |
| `tol.gouge` | **0.01 mm** | Gouges are the worst failure. At the corpus cell size this is the strictest value that still clears f32 noise and post rounding (0.001 mm). It holds everywhere, walls included, because the exact part check (§2, step 3b) does not depend on the grid. |
| `tol.leftover` | **0.02 mm** above target (`target = part + allowance`, or the achievable surface), measured normal to the part's surface (D54, §2 step 4) | Looser than gouge. Leftover material is a quality issue, not a safety one. |
| `scallop_max` | from the operations (declared): the engine passes the largest of 0.01 mm and each operation's scallop height from the analytic formula | Scallops are expected. The oracle adds the declared height to the leftover slack. |
| `tol.rapid_contact` | **0** cells (stock reaching more than the height noise into the rapid's tool; any contact is an error) | Rapids must never touch stock. |
| Fixture contact | **0 mm**: any overlap of the tool column with a `KeepOut` box below its top, decided exactly (no grid, no noise allowance) | A clamp hit is a crash. Tool data and fixtures are exact numbers, so no f32 noise arises. |
| Height noise (`height_noise_mm`) | **0.0005 mm**: stock reaching at most this into a rapid is no contact, and a descent may stop this much short of the standoff | Half the post resolution: two programs closer than that cannot be told apart in the G-code, so they must not be judged apart. Far above the f32 rounding of stock heights (≈ 1e-5 mm at 100 mm), which would make a retract from a floor at −6.667 "touch" it. |
| Rapid clearance | Rapids across the part stay on or outside the clearance surface (`z ≥ safe_z` for a plane; for a cylinder the tip at least `safe_r` above the rotary axis along the tool axis, at the lower end of a rapid that turns a rotary joint or comes over the part, §2 step 3, M6.6). Vertical G0 descents must stop ≥ **1.0 mm** above the simulated stock under the full tool footprint | "Rapid below safe Z" is an error, not a warning. Under the keep-down rapid policy (M2h.15, §2 step 3) a rapid may travel lower, held to the job's stated clearance from the stock in every direction, which may not be below `rapid_keep_down_min_mm` (**1.0 mm**, the owner's decision in M2h.15: equal to `rapid_standoff_mm`, it covers stock-top, tool-length and Z-repeatability error). |
| Feed limits | exact (relative tolerance 1e-9 after unit conversion) | Hard machine limits. |
| Ramp angle | exact, against the tool's `max_ramp_angle` | A tool data limit, like the feed limits. |
| Engagement over target (`engagement_over_target_deg`) | **5°** above the operation's declared target (D71) | The M4 exit criterion's number. It has to hold the measurement's own excess (§2 step 3c): up to 1.3° for a 6 mm tool at 40 % stepover, up to 3.8° for a 2 mm tool. |
| RPM limits | exact | Same. |
| Envelope | exact (0 mm margin), tool tip position | The check covers the tip's axis values only. The holder is checked against the stock and the fixtures (`holder_contact`, §2 step 3), not against the axis travel. |
| Post arc rounding | radius mismatch ≤ **0.001 mm** after rounding; IJK only, never R-format; ≤ 180° per block. A rule for the post, not checked by the oracle: its reader accepts the profile's arc tolerance (0.002 mm) and R-format arcs ([gcode.md](gcode.md) §5) | Beats the strictest *documented* controller limit (NIST RS274NGC / Mach3: 0.002 mm). GRBL's limit is not documented. See [gcode.md](gcode.md) §1. |
| Analytic: volume | `|V_sim − V_true| ≤ √2·P·cell·d` (P = boundary length, d = depth) and ≤ 1 % | Derived from boundary-cell count. Typical observed error is far smaller. |
| Analytic: scallop | `h_true − m·cell/2 − e − 1e-4 ≤ h_meas ≤ h_true + 1e-4` (`m` = slope of the stock above the surface at the cusp; `e` = how far the program's chords sag below its curved passes, 0 for straight passes) | A cusp between samples is under-measured by at most slope × half cell. Chords lie inside a convex pass, so they cut lower and under-measure the cusp by at most their sag. Hemisphere R25, ball R3, stepover 1.0: `h_true` = 0.0376 mm at the top (test `ball_raster_on_the_hemisphere_matches_the_closed_form_cell_by_cell`). Measured normal to the surface (D54) the band is the same, scaled by `cos θ`; a raster at 0°, 30°, 60° and 75° with the passes 1.0 mm apart along the surface measures the same normal cusp, 0.0420 mm, within it (test `a_ball_raster_leaves_the_same_normal_cusp_on_every_slope_and_covers_it`). |
| Laser track (`laser_track_mm`) | **0.05 mm** (M5.11): how far the centre of a burning move may stray from the drawing (§2b) | About a quarter of a diode laser's spot (0.1–0.3 mm) and within desktop-machine repeatability; the sampling adds at most 0.0025 mm. |
| Tri-dexel cell and ray cap (`tridexel_rays_max`) | the heightmap's cell (**0.05 mm**), at most **16 M rays** in all three directions; above it the cell becomes 0.1 then 0.2 mm (D91) | The Z rays then sit on the heightmap's cell centres, so the two models can agree exactly. 16 B a ray plus its further intervals, which each ray owns so that the rays of a layer are cut on several cores (M6.20): a 100 × 100 × 50 mm stock is 8.7 M rays (≈ 139 MB) at 0.05 mm; 300 × 300 × 50 mm needs 0.1 mm (12.4 M rays, ≈ 198 MB). |
| Tri-dexel run time (D93, D130; not in `tolerances.json`) | at most **6×** the heightmap's, on the total of the sweeps over the M0–M3 corpus (jobs 01–20) with 4 threads | Measured by `oracle/examples/tridexel_speed.rs`: release build, the 0.05 mm cell, the sweeps alone (each run's feed moves and rapids replayed on each model), the best of 2 replays; 5.7× when the owner set it (M6.20). Printed and tracked, not asserted: the run time of a shared machine varies by up to 50 % between runs. Table setups may move to the tri-dexel stock (D68) at that cost. |
| Intervals per dexel (`dexel_intervals_max`) | **256** (D91) | Far above what a 3-axis program leaves on one ray; past it the run is `unsupported`, never truncated. |
| Tri-dexel against the heightmap | on every M0–M3 corpus program: the same observations on every feed move and rapid, the same final heights (bit for bit), the three directions agreeing at every lattice point except within **1e-4 mm** of a ray's end, and each direction's removed volume within **2 %** of the heightmap's (D91) | Both models are exact at their sample points, so any difference beyond f32 ends and the 1e-7 mm searches is a defect. The X and Y volumes sample the same solid on other rays, so they differ from the Z volume by their own boundary cells. |
| Cell size in the thread region (`cell_thread_mm`) | **0.02 mm** (D89, D91): the tri-dexel tiles where a thread mill's tooth reaches (§2c) | A defect between column centres on a flank 30° from the horizontal stands at most `c/√2 · tan 30° · cos 30° ≈ 0.35 c` proud: 0.007 mm at 0.02, below `tol.leftover`, against 0.018 mm at 0.05. Memory for an M10×1.5 thread 20 mm deep: about 64 k columns of about 15 intervals (16 B each), 15 MB; at 0.01 mm it would be 4 × that. Gouges do not depend on it (§2c item 4). |
| `tol.gouge` and `tol.leftover` in the thread region | **0.01 mm** and **0.02 mm**, unchanged (D89, D91) | The thread is analytic (§2c item 4), so no mesh error needs room. The pitch-diameter tolerance of the common classes (6H, 6g) is about 0.1 mm wide for M3–M12, so 0.01 mm is an order of magnitude stricter. One value everywhere keeps the rule simple. The lead-angle factor is applied to the measurement, not the tolerance. |
| Neck contact | **0** (D89, D91): stock above `height_noise_mm` in the neck's or shank's swept interval is `shank_contact` | The neck does not cut, so any contact rubs. It is the shank rule (§2 step 3) applied to a lower piece of the tool. |
| Slack of the region's distance searches (`DIST_EPS` in `thread_region.rs`) | **1e-4 mm**, plus 1 % of how far a value already passed the limit (D95) | The thread check's resolution: a search stops once no point can pass its threshold by more than this, so a gouge between `tol.gouge` and `tol.gouge + 1e-4` can go unreported (0.0100 to 0.0101 mm). |
| Curves that touch (`curve_touch_mm`) | **0.002 mm** (D97): closed curves of a drawing closer than this touch, so under `geometry.overlaps` `join` they are joined and the gap between them closes (`reference::select`) | Import replaces curved drawing segments by lines within 0.001 mm, so curves that touch in the file can lie up to 2 × 0.001 mm apart after import. A gap closed this way is narrower than a fifth of `tol.gouge`, so joining cannot hide a defect the oracle would report. |
| Analytic: hole position | centroid of removed cells within **0.25 × cell** of nominal (planned with the hole-position test, §4; not applied yet) | Digitised-disk centroid error is a small fraction of a cell. |

The oracle reads `cell_mm`, the cap and coarsening, the arc chord fraction, `gouge_mm`,
`leftover_mm`, the rapid values, `height_noise_mm`, `engagement_over_target_deg`,
`feed_relative`, `cell_vbit_engraver_mm`, `laser_track_mm`, `cell_thread_mm`, and
`tridexel_rays_max` and `dexel_intervals_max` (for `stock_agreement`, the thread region and a
rotary setup's tri-dexel stock) from the file. The engine reads the scallop default
(`scallop_max_default_mm`: the expectations' `scallop_max` is the larger of it and every
enabled operation's declared scallop), and the engine's corpus tests read
`volume_relative_max`. The reference holds `curve_touch_mm` as a constant that a test keeps equal to the
file's. The search accuracy (1e-7 mm) is a constant in the code;
the ramp, rpm and envelope checks are exact comparisons; `scallop_abs_mm` is used by the
analytic tests. The file's fields for these, and for the post arc rounding and
the hole centroid, record the decided values and are not read.

Rationale for "slow and simple": with a 6 mm tool at 0.05 mm, a 1 mm move touches ~3 k cells
(≈ 30 golden-section iterations each for non-flat tools). A 10 m toolpath is therefore ~10⁹–10¹⁰
operations, which is minutes per op single-threaded. The oracle may use `rayon` wherever the result
stays bit-identical:
* The final stock may be computed in parallel across moves and cells. A per-cell `min` is exact
  in floating point, so every order gives the same heights, and blame takes the earliest line on
  ties (§2, step 3).
* The order-dependent checks (§2, step 3, "Order") run against the stock before their move, for
  example by taking moves in order and parallelising over the cells of one move, which never
  conflict.
* Sums (removed volume) are added in a fixed order, because floating-point addition depends on
  order.
* Different checks and different corpus cases are independent anyway.

A faster path must agree with the simple one, which stays as the reference its tests compare
it with (`oracle/tests/reference_equal.rs`). Three are in use, and each skips only work whose
result is known beforehand:
* The sweep (`Heightmap::cut`, reference `cut_reference`: every cell of the move's box) leaves
  out cells farther from the move's line than the tool reaches, the shank test where the stock
  stands no higher than the shank's lowest point, and the cutter where the stock already stands
  no higher than the tip's lowest point (for a ball or bull-nose cutter: plus its profile at
  the cell's distance from the move). Stock heights, blame and every observation of the move
  are bit for bit the reference's.
* The tri-dexel sweep (`TriDexel::cut`, reference `cut_reference`: every Z ray of the move's
  box, every X and Y ray of its rows, columns and layers whose material spans the reach, on one
  thread; M6.20, D93) takes the heightmap's skips on its Z rays, which carry the same heights,
  and leaves out an X or Y ray none of whose intervals meets the cutter's reach along it
  (widened by twice the f32 spacing and ten times the chord search's accuracy), testing first a
  span that holds the material of 16 neighbouring rays of a layer: a gap already cut costs no
  chord. A necked cutter's two pieces (§2 step 3) cut each X and Y ray in the reference's
  order, the flutes' chord before the shank's, and a ray its Z hollow cuts is cut on the
  calling thread like any Z ray. Its observations and its rays are bit for bit the reference's,
  on one thread and on four (the necked cutters among them).
* The exact part check (`ExactPart::gouge`, reference `gouge_reference`: the depth of every
  triangle in the swept cutter's box) leaves out a triangle the cutter cannot enter by more
  than `tol.gouge` anywhere along the move: one whose distance in XY from the move is at least
  `R − tol.gouge` (flat end mill) or `R` (ball, bull-nose), or whose top lies below the lowest
  tip height plus the profile at that distance, or, for a ball or bull-nose cutter, which stays
  farther than `ρ − tol.gouge` from the body the cutter's core sweeps along the move (the hull
  of the core at its two ends; one distance query for the whole move), or, for a cone cutter,
  which misses the cone shrunk by `tol.gouge` at every position of the move (the hull of the
  shrunk cone at its two ends; one GJK query for the whole move; `exact.rs`, `clear_of_sweep`).
  The reference computes a depth of at most `tol.gouge` for such a triangle and discards it.
  For a ball, bull-nose or cone cutter this rests on the depth search (GJK, §2 step 3b)
  separating two bodies at least `tol.gouge` apart before its steps run out, which the tests
  check on triangles around the cutter.

**Cost of the achievable surface.** By brute force the closing (§2, step 4) costs about cells ×
footprint per tool and pass: 100 × 100 mm at 0.05 mm with a 6 mm ball is 4 M × 11 k ≈ 10¹¹
operations. Two rules keep it usable. `ach[q]` is evaluated only for cells that fail the leftover
test against the target alone, on their bounding window; every other cell passes without it. A
faster algorithm must evaluate the same terms and agree bit for bit with the brute-force loops,
which stay in the tests as the reference. For flat cutters the oracle uses one: a flat disc is one
span of cells per row offset, so a disc maximum (or minimum) is the maximum over rows of a 1-D
sliding-window maximum, computed once per row and span width with a monotone deque, about
cells × (R/cell) operations per pass. Maxima and minima are exact in floating point, so it agrees
with the loops bit for bit (test `the_fast_closing_matches_the_brute_force_loops_bit_for_bit`).
A ball or bull-nose profile is not flat, so the oracle evaluates its terms per failing cell by
branch and bound: offsets nearest first, a maximum (minimum) stopping once the flat dilation
(erosion) of the target over the remaining offsets, less (plus) the profile at the next distance,
cannot beat it; `drop` is shared between cells. Every skipped term is no better in floating point
(rounding is monotone), so it agrees with the loops bit for bit too (test
`the_profile_closing_is_the_brute_force_bit_for_bit`). Its work is capped at
`PROFILE_WORK_CAP` offset evaluations (2·10¹⁰, about two minutes: the owner's value, D72);
cells past the cap are judged against the target alone, which never excuses leftover, and the
report counts them (`achievable_skipped_cells`; test
`a_job_just_past_its_work_budget_is_reported_with_its_skipped_cells`).

**Several cores.** With its `parallel` feature (on by default; native targets only, so the wasm32
build runs the same loops in order) the oracle runs independent work of one check on several
cores (`oracle/src/par.rs`, rayon's pool, `RAYON_NUM_THREADS`). A report, the final stock and
the number of checkpoints a run passes are the same on any number of threads, byte for byte
(tests in `oracle/tests/threads.rs`; `cargo xtask golden` runs every corpus program with 1 and 8
threads). The rule that gives this: what runs in parallel is an order-preserving map whose items
are pure functions of their index and of data nobody writes meanwhile; whatever accumulates
across items (a maximum with its tie-break, a float sum, a count, the order of findings, the work
budget) is evaluated afterwards on the calling thread, in the order a single loop has. No item
passes a checkpoint: the calling thread passes them between the maps, a few rows or a few hundred
cells apart. The parallel parts are the positions of an engagement measurement (step 3c), the
tests of a tri-dexel feed move's rays (each Z ray's new height and shank excess, each X and Y
ray's chord, all read from the stock before the move) and the cuts of its X and Y rays, one
layer an item (a layer's rays are its own; the removed lengths are summed afterwards in the
reference's order, and a move one of whose rays could pass `dexel_intervals_max` is cut on the
calling thread in that order, where the reference stops), the chords of a tilted move's rays
(`TriDexel::cut_tilted`, M7.21: geometry of the cutter, the move and the ray alone; the rays are
then read and cut on the calling thread in their order), the
per-cell values of the comparison with the part (step 4), the dilation of the part's envelope by
`allowance_xy` (the same disc filter; a part with a height of −0.0 keeps the per-cell loop, where
the order of the operands decides the sign of a zero), the disc filter of the flat closing
(one column band per thread, each cell with the same operands in the same order) and the cells of
the profile closing (walked together on a shared table of `drop` values; the work is counted in
cell order as one thread counts it, so the same cells go without a height past the cap). The
heightmap's sweep and the exact part check run on one core, and so do the moves of a sweep: a
move's cut depends on the stock the moves before it left.

## 4. Analytic tests (known answers)

* **Volume**: facing, and a circular pocket cut with arcs, with a flat end mill, compared with
  the closed-form volume. Planned: rectangular and island pockets (area minus corner fillets of
  radius R, times depth).
* **Ball-end scallop** on a flat floor: `h = R − √(R² − (s/2)²)`. Stepover is chosen as a multiple
  of the cell so cusps land on sample points.
* **Scallop on a slope** θ: effective stepover `s/cos θ` for raster passes perpendicular to the slope;
  through `verify`, the same normal cusp on every slope from 0° to 75° at full coverage when the
  stepover keeps the spacing along the surface fixed (D54).
* **Hemisphere** R25, ball R3, raster stepover 1.0: the ball's centre runs on circles of the sphere
  of radius 28, so its lower envelope over a column is the inner surface of a torus,
  `z = √((Q − w)² − x²)` (`Q` the circle's radius, `w = √(R² − (y − y_k)²)`): every cell is
  checked against it, and the measured scallop against the band of §3.
* **Hole positions** (planned, not built yet): drill a grid. Hole centres come from
  removed-cell centroids and from the canonical event positions.
* **Facing flatness**: max-min of `stock_h` over the faced area must be 0 (flat tool, same Z).
* **Injected faults**: one feed move pushed 0.5 mm into a wall must give a
  gouge at the right line; one G0 moved through stock must give a rapid-contact error at the right line;
  a missing `G21` must fail; F above the limit must fail.
* **V-grooves** (`oracle/tests/vbit.rs`, M5.2): a V-bit, an engraver and a chamfer mill cut a
  groove along a row of 0.01 mm cell centres; every cell of its section matches
  `−d + profile(|y − y₀|)` to f32 rounding, the deepest is `−d`, and the width at the surface is
  `tip + 2 d tan θ` within one cell. The cone's profile, its exact depth and its opening match
  their closed forms. Faults injected into a part with a 60° V-groove are gouges of both finders:
  the groove 0.05 mm too deep (0.025 mm into the walls), 0.05 mm off its path (0.043 mm), and cut
  by a 90° V-bit (too wide). A 0.04 mm line between the main grid's cell centres is found on the
  fine cells alone.
* **Metamorphic tests** (transformations with a known effect on the report): translating part,
  stock and program together by a whole number of cells gives the same report, translated; a 90°
  rotation about Z that maps grid onto grid gives the same counts and extremes
  (`oracle/tests/metamorphic.rs`); splitting a move into two collinear moves, or reversing a
  feed move, leaves every cell height unchanged within 1e-9 mm (`oracle/tests/simulator.rs`).
* **Mutation tests** measure how much the oracle catches. A generator perturbs passing corpus
  programs: it moves one feed endpoint toward the part by δ, lowers a G0, deletes a retract,
  removes the units word, raises an F. A dense reference check classifies each mutant: for
  gouges a densely sampled flat cutter with its analytic depth in a box part, for rapids the
  tool footprint against the stock outline. Every mutant whose `block` defect is deeper than
  2 × `tol.gouge` must be caught at the right line (detection rate 100 %, asserted by the test);
  the test prints the detection rate between `tol.gouge` and 2 × `tol.gouge`. A
  mutant that moves the cutter away from the part must not produce a new `gouge`.

## 5. Reference corpus (`corpus/`)

Each part directory holds `job.json`, the part (`part.stl`, `part.dxf` or `part.svg`; STEP
files are not committed here: the NIST STEP corpus lives in the private
`pathcraft-cam/pathcraft-corpus` (D50), and
`cargo xtask step-corpus` fetches it at a pinned commit, checks every file against that commit's
checksums and imports it; [workflow.md](workflow.md#corpus-files-d50)), `expect.json` and `README.md` (what it tests). `expect.json` names the job
and the applicable operations (descriptive; no code reads them), and holds the part's **floors**: `min_coverage_pct`,
`max_gouge_mm`, `max_leftover_mm` (the largest height of unexpected leftover above its target,
not an area) and `max_warnings` (the report's `warn` findings). A laser part (§2b) has no
stock grid to measure; its floors measure the drawing it burns instead of the first three:
`min_laser_coverage_pct` (the report's `laser_coverage_pct`, the drawing's burnt share by length
and area) and `max_laser_off_track_mm` (`laser_off_track_mm`, the farthest any burning sample lies
from the drawing), with `max_warnings` as for every part. A part whose ignore regions (§2: its
tabs and its declared `verify_ignore` regions) excuse leftover also holds
`max_ignored_leftover_area_mm2`, a ceiling on the report's `ignored_leftover_area_mm2`, the area
they excuse: like every floor it may only tighten, so a region grown to excuse a defect fails the
corpus, while one excusing less lowers it (`floors --raise`); a part that excuses nothing needs
none. Planned, not built yet: a runtime floor (max runtime ×).

The corpus runs on every dialect of the build (M5.21): GRBL 1.1, LinuxCNC and FluidNC. `floors`
are those of the job's machine's own dialect. `dialects` holds, for every other dialect, either
the floors of the same job on the same machine with that controller (`{ "floors": { … } }`,
naming every metric) or why the job does not apply there (`{ "skip": "<reason>" }`), so no part
is left out silently; an engine test (`every_part_names_every_other_dialect`) holds the entries
to the posts of the build. The goldens of another dialect live in
`tests/golden/<part>/<dialect>/`.

The parts: 01-block, 02-wide-plate, 03-inch-block, 04-offset-wcs and 05-two-tools (facing, STL);
06-profile-plate, 07-pocket-rect, 08-pocket-island, 09-drill-grid, 10-svg-bracket, 11-inch-dxf,
12-nested-pockets, 13-slot-inside, 14-star-pocket, 15-plate-two-tools and 16-linuxcnc-plate
(profile, pocket and drill on DXF and SVG drawings; 15-plate-two-tools also faces);
17-hemisphere-r25 (the steep-and-shallow finishing of D53 with a ball end mill: raster up to
45°, waterline below), 18-stepped-bosses, 19-thin-wall (a wall of 0.8 mm) and 20-freeform
(Z-level roughing; all four on meshes generated in code); 21-nest-sheet (a nested sheet);
22-vcarve-letters, 30-vcarve-flat-letters, 31-vcarve-sharp-drawing and 32-vcarve-flat-drawing
(V-carving, sharp and with a flat bottom); 23-adaptive-open, 24-adaptive-slot,
25-adaptive-sharp and 26-adaptive-island (adaptive clearing); 27-rest-notch (rest machining);
28-chamfered-block (a chamfer with a cone cutter); 29-engrave-plate, 33-engrave-barrel (onto a
curved surface) and 36-engrave-text (single-line font); 34-pcb-isolation (isolation and
cut-out); 35-laser-tag and 37-laser-dome (laser burning, flat and onto a curved surface);
40-profile-walls (a profile on picked walls of a mesh), 41-pocket-on-faces (a pocket on a
picked floor), 42-chamfer-picked-slopes and 46-chamfer-below-stock-top (a chamfer read from
picked bevel faces, the second below the stock's top after facing). Each part's `README.md`
says what it tests.

`cargo xtask verify-corpus` takes every part's metrics from its committed verify reports
(`tests/golden/<part>/[<dialect>/]expected.verify.json`), one per dialect it applies to, and
writes `target/corpus/report.json` (D115). It does not run the jobs a second time: the `golden`
gate's `goldens_match` has just run each part's whole job through engine → post → oracle on
each dialect, asserted that the report passes and that no engine diagnostic is an error, and
proved the committed report equal to that fresh run byte for byte. The committed report holds no
engine diagnostics, so the error check lives in `goldens_match` alone. The merge queue and the full
`cargo xtask ci` always select `golden` and `corpus` together; run on its own, verify-corpus
checks the committed reports, which is meaningful only after `golden`. The path through
`pathcraft-cli run` is held by `apps/pathcraft-cli/tests/cli.rs` (a corpus job gives the golden
bytes). verify-corpus fails if: a report is missing; it does not pass (any `block` finding);
any metric is worse than its floor; or any floor of a part in the tree is weaker than on `main` or `HEAD`, or
removed (floors only rise; checked against `git show
main:corpus/...` and `git show HEAD:corpus/...`), unless the part's `lowered` list records that
lowering with the decision that approved it (D86; corpus/README.md). `cargo xtask floors --check`
runs the last check alone.
