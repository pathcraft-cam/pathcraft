# pathcraft research survey (Phase 1)

Compiled 2026-10-22 by the lead engineer from four parallel research passes. They used web search
and publisher/index records, controller documentation, and license files fetched from crate
tarballs and repositories.

**Clean-room statement.** No source code of copyleft CAM or firmware projects was read for this
survey (FreeCAD CAM, OpenCAMLib, hronn, GRBL, grblHAL, LinuxCNC, Marlin, FluidNC, PyCAM, CAMotics,
Kiri:Moto, libactp). Controller facts come from user documentation and manuals. Prior-art projects
are named only. Citations marked "not verified" in the parts below must be checked before anyone
relies on them. Most papers are paywalled, and descriptions of their methods come from abstracts.

## Contents

| Part | Topics |
|---|---|
| A. 2.5D strategies | geometry kernel, offset pocketing, profiling, zigzag, drilling, ramp/helix/leads, linking and ordering, adaptive clearing, 2.5D rest |
| B. 3D strategies and simulation | drop-cutter, waterline, Z-level roughing, 3D rest, scallop formulas, stock simulation, NC verification |
| C. Controller dialects | per-controller facts, safe common subset, preambles, v1 list, parser spec |
| D. Rust crates | license-verified dependency table, risks, M0 shortlist |

## Summary: difficulty and plan placement

| Topic | Difficulty (1–5) | Milestone | Main risk |
|---|---|---|---|
| Facing | 1 | M0 | none |
| Profiling (offset, tabs, climb) | 2 | M1 | open-contour inside/outside classification |
| Offset pocketing with islands + uncut detection | 4 | M1 | offset robustness on degenerate input |
| Zigzag / raster clearing | 3 | M1 | critical-point handling in monotone decomposition |
| Drilling (expanded cycles), helical bore | 2 | M1 | controller-specific G73/G83 semantics. Expand by default |
| Ramp / helix entry, leads | 2 | M1 | clearance query for helix radius |
| Linking and ordering (NN + 2-opt/Or-opt, keep-down) | 3 | M1 | keep-down safety needs an accurate machined-region model |
| Drop-cutter finishing | 3 (bull-nose edge 4) | M3 | degenerate contact cases. Use the concave 1-D search reference |
| Waterline | 4 | M3 | loop topology. Build the CL-grid isocontour version first |
| Z-level roughing | 3 | M3 | allowance on slopes. Use the Minkowski-enlarged tool trick |
| Rest machining 2.5D / 3D | 3 / 3 | M4 | sliver filtering; must use actual simulated stock |
| Adaptive / constant engagement | 5 (Stage A: 3) | M4 | **patents** (open question D21), controller look-ahead |
| Heightmap simulation (exact sweeps) | 2 | M0 | V-bit blind spot (finer grid) |
| Tri-dexel simulation | 4 | M6 (4th axis) | memory, contouring |
| G-code parser and modal interpreter | 3 | M0 | modal edge cases, arc formats |

Findings that changed the architecture:
1. Every supported cutter profile is convex and nondecreasing in radius. Dropping a tool on a triangle and sweeping
   a tool along a line in a heightmap are therefore 1-D or 2-D *convex* problems with a single optimum.
   The oracle uses an exact per-cell sweep instead of stamping (architecture §8.2).
2. Stock allowance in Z-level roughing is exact if you enlarge the tool (Minkowski) instead of
   offsetting the part.
3. A heightmap at 0.05 mm can miss V-bit gouges up to ~0.06 mm deep. V-bit work gets a 0.01 mm grid.
4. GRBL's arc-radius tolerance is undocumented. The strictest documented limit is 0.002 mm
   (NIST, Mach3), so pathcraft guarantees ≤ 0.001 mm.
5. G28/G28.1/G61/G64 semantics diverge across controllers, and G0 can be non-linear ("dog-leg")
   or aliased to G1. Hence: never emit G28, and check rapids conservatively.
6. No pure-Rust STEP reader is production-grade (open question D20). The OCCT bindings are LGPL.

---

# Part A — 2.5D strategies


## A. Shared geometric foundation (prerequisite for all topics)

**Recommendation.** Use one 2D region kernel for everything: boolean operations, offsets (Minkowski sum or difference with a disk), and area. Prefer a representation that keeps **circular arcs exactly**, as line+arc polylines with a bulge per vertex. Offsetting a polygon by a disk creates arcs at reflex vertices. Tessellating those arcs too early makes offsets repeated over many stepovers drift and inflates G-code. Two Rust options carry permissive licenses:
- `cavalier_contours` (MIT OR Apache-2.0) offsets line+arc polylines and performs booleans on closed polylines.
- `i_overlay` (MIT) provides booleans and offsets on line polygons. It snaps to an integer grid, and one user reported about 6e-6 relative error.

The `clipper2` crate is a binding to the C++ Clipper2 library (BSL-1.0, which is permissive). It is not pure Rust.

The long-term "correct" kernel is a Voronoi diagram, or medial axis, of points, segments, and arcs, following Held's work. That one structure gives exact offsets at any distance, clearance (maximum inscribed disk) queries, uncut-region detection, rest-machining regions, and MAT-based adaptive clearing. **Recommended plan:** ship v1 on an offset/boolean kernel. Design the API so that a Voronoi backend can replace it later.

- Vatti, B. R. "A generic solution to polygon clipping." *Communications of the ACM* 35(7):56–63, 1992. doi:10.1145/129902.129906. [PW, ACM]
- Clipper2 documentation (InflatePaths, ClipperOffset, JoinType, EndType, ArcTolerance): http://www.angusj.com/clipper2/Docs/Overview.htm [FREE]
- cavalier_contours: https://lib.rs/crates/cavalier_contours. Its algorithm description is in the README of the companion C++ repository (docs only). [FREE]
- Held, M. "VRONI: An engineering approach to the reliable and efficient computation of Voronoi diagrams of points and line segments." *Computational Geometry: Theory and Applications* 18(2):95–123, 2001. doi:10.1016/S0925-7721(01)00003-7. [PW]
- Held, M., Huber, S. "Topology-oriented incremental computation of Voronoi diagrams of circular arcs and straight-line segments." *Computer-Aided Design* 41(5):327–338, 2009. doi:10.1016/j.cad.2008.08.004. Author preprint: https://www.sthu.org/research/publications/files/HeHu09.pdf [FREE preprint]

---

## A. 1. Offset-based (contour-parallel) pocketing

**Recommended approach.**
1. Compute the first tool-center region as `P ⊖ disk(R + stock_to_leave)`: offset the outer boundary inward and the islands outward, which is a single offset of the multiply-connected region.
2. Repeat inward offsets by s until the region is empty. The result is a tree of loops that may split into several components: the "TPE-net" or offset tree.
3. Order the loops inside-out or outside-in by tree traversal.
4. Detect uncut material explicitly with a boolean test instead of relying on the stepover rule. Compute `uncut = (P ⊖ R) ⊕ R  \  ⋃_k sweep(loop_k, R)`, where the union of swept disks can be computed as `⋃ (loop_k ⊕ R annulus)`. Add cleanup moves for any non-empty residual. Simple cleanup options are corner "lollipop" or loop moves, or a medial-axis trace through the residual.
5. Finish with a final wall pass at exactly R.

Use **round joins on every outward-growing corner**, so the tool-center path never has sharp convex turns into material. Inward offsets of convex corners stay sharp no matter which join type you choose.

**Algorithm families:**
- **Pair-wise offset with invalid-loop removal** (Choi & Park): offset each segment, then remove local and global invalid loops by intersection tests.
- **Winding-number offset** (Chen & McMains): build the raw offset curve, then keep the regions where the winding number is positive. This is essentially what Clipper-style libraries do.
- **Voronoi-based offset** (Persson 1978; Held 1991/1998; Kim 1998): the trimmed offset at distance d is traced through the Voronoi cells, so no invalid loops ever form. It is exact and runs in O(n) per offset once the diagram exists.
- **Straight skeleton** (Aichholzer et al.): yields **mitered** offsets. It suits sharp-cornered roof-like offsets, but it is the wrong model for a round tool. Keep it for V-carving or chamfer work only.

**Key sources.**
- Held, M. *On the Computational Geometry of Pocket Machining*. LNCS 500, Springer, 1991. doi:10.1007/3-540-54103-9. Chapters cover contour-parallel and direction-parallel surveys, Voronoi computation, and tool-path generation. [PW] The author's project pages are free: https://www.cosy.sbg.ac.at/~held/projects/pocket_off/pocket.html
- Held, M., Lukács, G., Andor, L. "Pocket machining based on contour-parallel tool paths generated by means of proximity maps." *Computer-Aided Design* 26(3):189–203, 1994. Record: https://eprints.sztaki.hu/686/ [PW]
- Held, M. "Voronoi diagrams and offset curves of curvilinear polygons." *Computer-Aided Design* 30(4):287–300, 1998. [PW]
- Persson, H. "NC machining of arbitrarily shaped pockets." *Computer-Aided Design* 10(3):169–174, 1978. This is the earliest Voronoi-offset pocketing paper. Some indexes list the issue or volume differently. [PW]
- Kim, D.-S. "Polygon offsetting using a Voronoi diagram and two stacks." *Computer-Aided Design* 30(14):1069–1076, 1998. doi:10.1016/S0010-4485(98)00063-3. [PW]
- Choi, B. K., Park, S. C. "A pair-wise offset algorithm for 2D point-sequence curve." *Computer-Aided Design* 31(12):735–745, 1999. doi:10.1016/S0010-4485(99)00060-3. [PW]
- Park, S. C., Choi, B. K. "Uncut free pocketing tool-paths generation using pair-wise offset algorithm." *Computer-Aided Design* 33(10):739–746, 2001. doi:10.1016/S0010-4485(00)00109-3. [PW]
- Chen, X., McMains, S. "Polygon offsetting by computing winding numbers." ASME IDETC/CIE 2005, paper DETC2005-85513, pp. 565–575. doi:10.1115/DETC2005-85513. Free PDF: https://mcmains.me.berkeley.edu/pubs/McMainsDAC05OffsetPolygon.pdf [FREE]
- Aichholzer, O., Aurenhammer, F., Alberts, D., Gärtner, B. "A novel type of skeleton for polygons." *J. Universal Computer Science* 1(12):752–761, 1995. doi:10.3217/jucs-001-12-0752. [FREE]
- Huber, S., Held, M. "A fast straight-skeleton algorithm based on generalized motorcycle graphs." *IJCGA* 22(5):471–498, 2012. doi:10.1142/S0218195912500124. [PW; preprint on sthu.org, FREE]
- Mansor, M. S. A., Hinduja, S., Owodunni, O. O. "Voronoi diagram-based tool path compensations for removing uncut material in 2½D pocket machining." *Computer-Aided Design* 38(3):194–209, 2006. doi:10.1016/j.cad.2005.09.001. Classifies uncut regions into corner (5 types), centre (4 types), and neck (2 types). [PW]
- Choy, H. S., Chan, K. W. "A corner-looping based tool path for pocket milling." *Computer-Aided Design* 35(2):155–166, 2003. doi:10.1016/S0010-4485(02)00049-0. Adds loops at sharp corners for corner cleanup and load reduction. [PW]
- Hatna, A., Grieve, R. J., Broomhead, P. "Automatic CNC milling of pockets: geometric and technological issues." *Computer Integrated Manufacturing Systems* 11(4):309–330, 1998. doi:10.1016/S0951-5240(98)00030-5. [PW]
- Smooth or spiral variants, as context for HSM: Held, M., Spielberger, C. "A smooth spiral tool path for high speed machining of 2D pockets." *Computer-Aided Design* 41(7):539–550, 2009. doi:10.1016/j.cad.2009.04.002. [PW] The follow-up "Spiral toolpaths for high-speed machining of 2D pockets with or without islands" is free on arXiv: https://arxiv.org/abs/1412.5034 [FREE]. Bieterman, M. B., Sandstrom, D. R. "A curvilinear tool-path method for pocket machining." *J. Manuf. Sci. Eng.* 125(4):709–715, 2003. doi:10.1115/1.1596579. Its PDE-based method is limited to star-shaped pockets without islands. [PW]

**Difficulty: 4/5.** Getting offsets to work on simple shapes is easy. Making them robust is hard on near-degenerate input: collinear segments, tangential islands, offsets that pinch to zero width, splits and merges, and arcs. Uncut-region detection adds a second layer of boolean robustness.

**Pitfalls.**
- Stepover alone does not guarantee full coverage. At a sharp corner of the offset loops, residual "cusps" remain when the stepover is large. They also appear at **necks**, where a loop splits into two children and a sliver between them goes uncut.
- Offsetting by a tolerance-sized amount over and over accumulates error. Always offset from the **original** boundary by k·s, not from the previous loop.
- Orientation and hole bookkeeping (CCW outer, CW holes) breaks after booleans unless the result is normalized.
- Arc tessellation tolerance must be set relative to machine resolution. 0.005–0.01 mm is plenty for desktop machines.
- Tiny loops shorter than about the tool radius should be dropped or merged.
- Islands that touch the pocket wall are not islands. Union them into the boundary first.

**Acceptance tests (known-answer).**
1. *Circle pocket.* Pocket radius ρ, tool R, stepover s. Loop k is a circle of radius ρ − R − k·s with k = 0..⌊(ρ−R)/s⌋. Check each radius to within ε.
2. *Square pocket, offset area.* Square side L. The region after inward offset d is a square of side L − 2d, area (L−2d)², with sharp corners. The outward offset of a square by d has area L² + 4Ld + πd². Check both exactly.
3. *Corner-cusp threshold.* Consecutive loops at stepover s meet at a convex corner with interior angle α. I derived the coverage condition myself, so cross-check it numerically. The tool disk at the corner of loop k+1 and the swath of loop k leave material uncut iff **s > R·(1 + sin(α/2))**. For a square (α = 90°) the threshold is s > 1.7071·R, about 0.854·D. As α → 0 it tends to s > R; for a straight edge (α = 180°) it is s > 2R. Test that the uncut-region boolean returns empty just below the threshold and non-empty just above it.
4. *Island coverage.* Square pocket with a centered circular island. The union of tool swaths plus the island must equal (P ⊖ R) ⊕ R to within ε in area. Separately, for a square pocket with sharp corners, the unreachable area per corner must be (1 − π/4)·R².
5. *Neck split.* Dumbbell pocket made of two discs joined by a channel of width w with 2R < w < 2R + 2s. The offset tree must split into two children. The uncut detector must flag the residual and cleanup must eliminate it.
6. *Gouge invariant (property test).* For every point p on every tool-center path, dist(p, ∂P) ≥ R − ε. Run this on random polygons (fuzzing).

---

## A. 2. Profiling (outside/inside contours, compensation, tabs, climb vs conventional)

**Recommended approach.**
1. Compute the tool-center path in CAM as a single offset of the part contour by R + stock_to_leave: outward for outside profiles, inward for inside profiles. Use **round joins** at convex corners. A concave corner yields a sharp tool-center corner and leaves an inside radius of R, which is unavoidable.
2. Emit compensated XYZ coordinates by default.
3. Offer controller compensation (G41/G42) only as an optional "wear compensation" mode, for controllers documented to support it. Desktop firmware often lacks it, and LinuxCNC imposes restrictions on entry and exit moves.
4. Choose the direction from spindle rotation and the climb or conventional setting.
5. Implement tabs as Z-modifications of the final pass(es) along arc-length intervals. Use a rectangular step, or a trapezoidal or ramped shape that is gentler on the tool. Place tabs evenly by arc length, avoid corners and arcs, and allow manual overrides.

**Direction rule (derived; standard shop rule).** With M3 (clockwise viewed from above), climb milling has the material on the **right** of the direction of travel. This is the same side relationship as G41, where the tool is left of the contour. So for climb: outside profiles run **clockwise** and inside profiles or pocket walls run **counter-clockwise**, viewed from +Z. Conventional is the reverse. Climb is the usual default on rigid machines. On flexible desktop machines with backlash, conventional or a climb-then-conventional spring pass is sometimes preferred, so expose it as a setting.

**Key sources.**
- LinuxCNC G-code reference: G40/G41/G42/G41.1/G42.1. It states that the entry move must be at least as long as the tool radius, that the move after G40 must be linear and longer than the tool diameter, that compensation works only in the XY and XZ planes, and that G53 is an error while compensation is active. https://linuxcnc.org/docs/html/gcode/g-code.html [FREE, user docs]
- Smid, P. *CNC Programming Handbook*, 3rd ed., Industrial Press, 2008. A practitioner reference for cutter radius compensation and climb/conventional conventions. Cited from my own knowledge; I did not search to verify it. [PW]
- Gupta, S. K., Saini, S. K., Spranklin, B. W., Yao, Z. "Geometric algorithms for computing cutter engagement functions in 2.5D milling operations." *Computer-Aided Design* 37(14):1469–1480, 2005. doi:10.1016/j.cad.2005.03.001. Shows that engagement varies strongly in profile milling, especially into concave corners. [PW]
- Offsetting sources as in Topic 1 (Clipper2 docs, cavalier_contours, Held 1998).

**Difficulty: 2/5.** It is a single offset plus orientation. Tabs and lead moves are bookkeeping, and the hard robustness work is shared with Topic 1.

**Pitfalls.**
- Open contours (DXF polylines) are not profiles. Decide inside or outside from closedness and nesting depth: even depth means outside, odd means inside.
- Inside profiles smaller than the tool produce empty offsets. Report this, never emit anything.
- G41/G42 controllers can gouge or raise an error on concave arcs smaller than R and on very short segments. Avoid them by default.
- Tabs on arcs need arc splitting.
- Tabs must use the **final** depth pass's Z. Tab height is measured from the bottom of the cut, not the stock top.
- A full-depth single pass on a desktop machine snaps tools. Multi-depth stepdown is mandatory, and the passes should be linked by a ramp, not a plunge (see Topic 5).

**Acceptance tests.**
1. Outside profile of a square L with tool R. The path length must be 4L + 2πR, the enclosed area L² + 4LR + πR², and the path CW for climb with M3.
2. Inside profile of a circle ρ. Path is a circle of radius ρ − R, CCW for climb. For ρ < R the result is empty and a diagnostic is returned.
3. Concave L-shaped part. At the concave vertex the tool-center path has a sharp corner located at the intersection of the two offset lines, at distance R/sin(α/2) from the vertex along the bisector.
4. Tabs: n tabs of width w on a path of length ℓ. The total length at tab Z must be n·(w + D) when the tab width is measured on the part and the tool's diameter is added to the tool-center-path length. Each tab center sits at ℓ·(i + 0.5)/n.
5. G41 mode output, round-tripped through an independent compensation calculation, must match the CAM-compensated path within ε.

---

## A. 3. Zigzag / raster (direction-parallel) clearing

**Recommended approach.**
1. Intersect the region `P ⊖ R` with parallel lines at spacing s and angle θ. Each line yields an ordered set of intervals: the tool-path elements.
2. Decompose the region into cells that are **monotone** in the sweep direction. A boustrophedon or trapezoidal decomposition does this: cell boundaries occur at critical vertices, where the number of intervals on a scanline changes.
3. Within each cell, link consecutive intervals by a short move along the boundary offset (the "contour step"). This yields one zigzag per cell with no retracts.
4. Order the cells with the linking machinery of Topic 6.
5. Always follow with a contour-parallel finishing loop at R, because zigzag leaves scallops of height up to s along walls that are not parallel to the raster.
6. Offer an angle optimizer that tries θ ∈ {0°, 15°, …} or the edge directions of the boundary, and minimizes the number of cells or the total path length. Tool retraction is minimized when the cutting direction is parallel to concave edges.

One-way (unidirectional) raster is a trivial variant that keeps climb milling constant at the cost of rapid returns.

**Key sources.**
- Held, M. "A geometry-based investigation of the tool path generation for zigzag pocket machining." *The Visual Computer* 7(5–6):296–308, 1991. [PW] See also Held 1991 (LNCS 500), Ch. 3 ("monotonous areas"). [PW] Author page: https://www.cosy.sbg.ac.at/~held/projects/pocket_zig/pocket.html [FREE]
- Arkin, E. M., Held, M., Smith, C. L. "Optimization problems related to zigzag pocket machining." *Algorithmica* 26(2):197–236, 2000. doi:10.1007/s004539910010. Shows that minimizing retractions is NP-hard for pockets with holes, and gives a linear-time heuristic with at most 5·OPT + 6h retractions. [PW]
- Park, S. C., Choi, B. K. "Tool-path planning for direction-parallel area milling." *Computer-Aided Design* 32(1):17–25, 2000. doi:10.1016/S0010-4485(99)00080-9. Covers inclination selection, a TPE-net, and one-way vs zigzag linking. [PW]
- Tang, K., Chou, S.-Y., Chen, L.-L. "An algorithm for reducing tool retractions in zigzag pocket machining." *Computer-Aided Design* 30(2):123–129, 1998. Metadata found only in reference lists. [PW]
- "Determination of Cutting Direction for Minimization of Tool Retraction Length in Zigzag Pocket Machining," Springer LNCS chapter. doi:10.1007/3-540-44842-X_69. I did not confirm the authors; they appear to be Kim et al. [PW]
- Chen, D. Z., Fleischer, R., Li, J., et al. "Traversing the machining graph." ESA 2006, LNCS. doi:10.1007/11841036_22. Gives optimal linear-time DP for simply connected pockets. Free preprint: https://people.iiis.tsinghua.edu.cn/~jianli/paper/zigzag(version%202).pdf [FREE]
- Choset, H. "Coverage of known spaces: the boustrophedon cellular decomposition." *Autonomous Robots* 9(3):247–253, 2000. doi:10.1023/A:1008958800904. This is the robotics formulation of the same decomposition. [PW]

**Difficulty: 3/5.** Scanline intersection is easy. Robust critical-point handling is fiddly: scanlines through vertices, horizontal edges parallel to the raster, and islands. So is the cell-linking graph.

**Pitfalls.**
- Scanlines passing exactly through vertices produce double-counted or missing intervals. Use a half-open rule or a tiny symbolic perturbation.
- Edges parallel to the raster direction need special handling.
- Zigzag alternates climb and conventional on every pass, which is bad for finish and for flexible machines. Default to one-way for finishing.
- Without a final contour pass, walls are left with scallops.
- The connecting step along the boundary can cross outside a non-monotone region. It must be restricted to the same cell.
- Full-width engagement occurs on the first pass of each cell and at every reversal.

**Acceptance tests.**
1. Rectangle W×H, raster along X. The number of passes is ⌈(H − 2R)/s⌉ + 1, with the last pass clamped to the boundary. Each pass has length W − 2R, and the total cut length is computable in closed form.
2. U-shaped pocket rastered across the U's opening. The result must contain exactly 2 monotone cells plus the base cell, 3 cells in total. Rastering along the U's legs must give 1 cell.
3. Circular pocket ρ. The intervals at height y are [−√((ρ−R)² − y²), +√(…)]. Check them analytically.
4. Coverage property: the union of tool swaths plus the finishing contour covers `(P ⊖ R) ⊕ R` (uncut area = 0).
5. No interval may be emitted outside P ⊖ R (gouge invariant).

---

## A. 4. Drilling cycles and hole operations

**Recommended approach.**
1. **Hole recognition** from 2D input (DXF/SVG): treat full circles, or closed polylines that fit a circle within tolerance, as holes. Group them by diameter.
2. From 3D or B-rep input later, use the feature-recognition literature: cylindrical faces with a planar or conical bottom.
3. Choose the operation by diameter:
   - d ≈ a drill in the tool library: drill.
   - d > D_endmill: **helical bore** (helix interpolation down, then a full circle at the bottom).
   - d < D_endmill: error.
4. Emit canned cycles (G81/G82/G83/G73) only when the post-processor declares support for them. Otherwise expand the cycle into G0/G1 moves with exactly the documented semantics, so behaviour is identical everywhere. Some desktop firmwares do not implement canned cycles; check each firmware's user docs.
5. Order holes with a TSP heuristic (Topic 6).

**Canned-cycle semantics, per LinuxCNC user docs:**
- **G81**: rapid in XY, rapid to R, feed to Z, rapid out.
- **G82**: as G81 plus a dwell P (seconds) at the bottom.
- **G83** (deep peck): feed by Q, rapid back to the **R plane**, rapid back down to just above the previous depth, repeat. The docs state that the retract before final depth always goes to the retract plane even if G98 is in effect.
- **G73** (chip break): feed by Q, then rapid up a small fixed amount, 0.010 in / 0.254 mm in LinuxCNC (this value varies by controller).
- **G98** returns to the initial Z if it is above R; **G99** returns to R.

**Thread milling (brief).** A helical interpolation with pitch p per revolution, at radius (d_major − d_tool)/2 for an internal thread. It needs a single-form or multi-form thread mill. Climb for a right-hand internal thread means going bottom-up with G3 (with M3). Correct for profile interference: a thread mill of non-zero radius distorts the flank profile (Fromentin & Poulachon).

**Key sources.**
- LinuxCNC G-code reference, sections G73, G81, G82, G83, G98/G99, and G2/G3 helical arcs (P word = turns): https://linuxcnc.org/docs/html/gcode/g-code.html [FREE]
- Han, J., Pratt, M., Regli, W. C. "Manufacturing feature recognition from solid models: a status report." *IEEE Trans. Robotics and Automation* 16(6):782–796, 2000. doi:10.1109/70.897789. Free via NIST: https://www.nist.gov/publications/manufacturing-feature-recognition-solid-models-status-report [FREE]
- Fromentin, G., Poulachon, G. "Geometrical analysis of thread milling — part 1: evaluation of tool angles" and "part 2: calculation of uncut chip thickness." *Int. J. Adv. Manuf. Technol.*, 2010. doi:10.1007/s00170-009-2402-3 and doi:10.1007/s00170-009-2401-4. Also "Modeling of interferences during thread milling operation" (same authors, IJAMT, about 2009). [PW]
- Araujo, A. C., Silveira, J. L., Kapoor, S. G., et al. "A model for thread milling cutting forces." *Int. J. Machine Tools & Manufacture*, 2006. I did not confirm the exact author list and pages. [PW]
- Helical Solutions, *Helical Machining Guidebook* (vendor guide) covers entry and helical-boring practice: https://web.mae.ufl.edu/designlab/Advanced%20Manufacturing/Helical_Machining_Guidebook.pdf [FREE, vendor]

**Difficulty: 2/5.** The cycles are fully specified state machines. Hole recognition from 2D is simple circle fitting. Thread milling is a 3/5 because of profile-correction subtleties.

**Pitfalls.**
- G83 vs G73 retract semantics differ between controllers. The G73 retract distance is controller-specific.
- G98/G99 interacts with the "initial Z" captured at the *first* cycle of a series.
- R-plane semantics change in G91 (incremental) mode.
- Q must be positive.
- DXF circles may be split into two arcs. Merge them before recognition.
- Polyline "circles" with few segments yield the wrong diameter unless you fit a circle, not average vertex radii.
- Helical boring with helix radius r_h > R leaves a central core. The core can break free and jam, so ensure r_h ≤ R or add a cleanup pass.
- Desktop spindles have low torque, so a peck strategy is the safe default.

**Acceptance tests.**
1. Implement a tiny reference interpreter for G81/G82/G83/G73 based on the LinuxCNC text. Compare pathcraft's expanded moves against it. Example: G83 with Z_top = 0, R = 2, Z = −10, Q = 3. Feed depths must be −3, −6, −9, −10, with a rapid to R = 2 between pecks. G73 retracts 0.254 mm between pecks.
2. G98 vs G99 final Z must be checked for an initial Z above and below R.
3. Recognition: a DXF containing circles of Ø3, Ø3, Ø6.35 and a 64-gon approximating Ø10 must yield 3 groups, with the 64-gon diameter within 0.01 mm.
4. Helical bore of a Ø20 hole with a D = 6 tool. The helix radius is 7, and the pitch per revolution is ≤ the configured stepdown. The final full-circle pass happens at Z_bottom.
5. Thread mill M10×1.5 internal. Each 360° of rotation must change Z by exactly 1.5, and the direction must be G3 bottom-up for a right-hand thread with climb.

---

## A. 5. Ramp and helix entry, plunge alternatives, lead-in/lead-out

**Recommended approach.** Never plunge an end mill straight into material by default. Use this entry priority:
1. Enter from outside the stock, if the region is open or the path starts outside the stock boundary.
2. Use a **helix** on a circle of radius r_h ≤ the largest inscribed circle of the first region (query the clearance distance). Keep r_h ≥ some minimum (e.g. 0.5·R) so the tool keeps moving laterally. The ramp angle θ sets the pitch, p = 2π·r_h·tan θ.
3. Otherwise use a **zigzag ramp** along the longest straight segment of the first loop, at angle θ.
4. Otherwise use a pre-drilled hole or plunge at a reduced feed, with a warning.

Set the ramp-angle defaults by material. A vendor guide suggests 3–10° for soft or non-ferrous materials and 1–3° for ferrous. For desktop machines, use about 2–5° in aluminium and more in wood.

For **lead-in and lead-out** on profiles and finishing passes, use a tangent arc of radius r_l (default about R) plus an optional straight segment. The arc must lie entirely in already-cleared space or outside the part. On inside contours, verify that the lead arc does not cut the wall: the lead arc's swept disk must not intersect the part. This also hides the dwell mark at the start point. Helical moves should be emitted as G2/G3 with Z (helical arcs) where the post allows it.

**Key sources.**
- LinuxCNC G2/G3 helical arcs, where the axis word perpendicular to the plane moves linearly during the arc and the P word gives the number of turns: https://linuxcnc.org/docs/html/gcode/g-code.html [FREE]
- Helical Solutions *Helical Machining Guidebook* (ramp angles, helical entry, pre-drilling practice). [FREE, vendor]
- Held & Spielberger 2009 (above) on smooth spiral starts from an interior point. [PW]
- Elber, Cohen, Drake 2005 (Topic 7) on C¹ arc-based entry along the medial axis. [FREE preprint]
- No dedicated peer-reviewed paper on entry-strategy engagement turned up in my searches. Most of the knowledge here is practitioner or vendor material, and patents describe entry options (for example, US "Profit milling" filings list pre-drilled, helical, and zigzag ramp entries). Treat this as engineering, not literature.

**Difficulty: 2/5.** The geometry is a circle-fits-in-region query plus arc construction. The fallbacks and their safety checks are where the effort goes.

**Pitfalls.**
- The helix radius must use the **clearance** of the region, not of the tool-center region alone. Computing it needs the medial axis or a sampled distance query.
- Very small helix pitches may be degraded to straight lines by some controllers (LinuxCNC docs note this).
- A ramp on short segments needs many reversals; cap the number of reversals.
- A ramp must start at the correct Z, the previous depth level, not the stock top, or air-cutting time explodes.
- Lead arcs on inside profiles can gouge the opposite wall in narrow slots.
- Non-center-cutting tools must never plunge.

**Acceptance tests.**
1. Helix at radius r_h = 3, angle θ = 3°, from Z = 0 to Z = −2. The pitch is 2π·3·tan3° ≈ 0.9879 mm. The number of turns is 2/0.9879 ≈ 2.0245, and all points lie within ε of radius 3.
2. In a 4 mm wide slot with R = 1.5, a helix (clearance 2 − 1.5 = 0.5 < r_min) must not be chosen. The ramp fallback must be selected, and its swept volume must stay within the slot.
3. A lead-in arc is G1 continuous with the profile at the join, so the tangents are equal within ε.
4. An open-side pocket (one edge on the stock boundary) must choose "enter from outside" with no ramp.

---

## A. 6. Linking and ordering

**Recommended approach.** Model each toolpath chunk as a node with entry and exit points. Closed loops may be rotated to any start point, and reversible chunks may be flipped. Order the nodes subject to **precedence constraints**: inner offset loops before outer when cutting inside-out, all depth level k before level k+1 within a region, and holes after the faces they are drilled from.

Use a cheap pipeline:
1. Nearest-neighbour construction.
2. **2-opt** improvement, which reverses segments; this is valid only when chunks are reversible or when reversing keeps direction-sensitive chunks in their required direction.
3. **Or-opt** improvement, which moves blocks of 1–3 nodes. It respects fixed directions better.
4. Precedence checks on every move.

This is a generalized TSP with precedence. Exact solutions are unnecessary, and NN plus 2-opt typically gets within about 5–10% of optimum.

Links between chunks follow a policy hierarchy:
- **(a) Keep the tool down** (feed move at cutting Z) if the straight segment or arc between them lies entirely inside the already-machined region shrunk by R, i.e. no stock touched. Use a boolean or distance query against the "machined so far" region.
- **(b)** Otherwise do a **minimum-height retract**: lift to the max Z of the material along the link, plus clearance. In 2.5D, the stock top or the top of the tallest feature crossed works.
- **(c)** Otherwise do a full retract to the safe-Z plane.

Use rapid (G0) only above material. G0 does not move in a straight line on all controllers (dog-leg motion), so a G0 link at low Z is a collision risk.

**Key sources.**
- Castelino, K., D'Souza, R., Wright, P. K. "Toolpath optimization for minimizing airtime during machining." *J. Manufacturing Systems* 22(3):173–180, 2003. doi:10.1016/S0278-6125(03)90018-5. Treats ordering as a generalized TSP with precedence constraints. [PW]
- Dewil, R., Vansteenwegen, P., Cattrysse, D. "A review of cutting path algorithms for laser cutters." *Int. J. Adv. Manuf. Technol.* 87:1865–1884, 2016. doi:10.1007/s00170-016-8609-1. A taxonomy of the same problem with precedence. [PW]
- Croes, G. A. "A method for solving traveling-salesman problems." *Operations Research* 6(6):791–812, 1958. doi:10.1287/opre.6.6.791. (2-opt.) [PW]
- Lin, S., Kernighan, B. W. "An effective heuristic algorithm for the traveling-salesman problem." *Operations Research* 21(2):498–516, 1973. doi:10.1287/opre.21.2.498. [PW]
- Rosenkrantz, D. J., Stearns, R. E., Lewis, P. M. "An analysis of several heuristics for the traveling salesman problem." *SIAM J. Computing* 6(3):563–581, 1977. doi:10.1137/0206041. Gives nearest-neighbour bounds. [PW]
- Or, I. "Traveling salesman-type combinatorial problems and their relation to the logistics of regional blood banking." PhD thesis, Northwestern University, 1976. This is the origin of Or-opt. Cited from my own knowledge; not search-verified. [not online]
- Park, S. C., Chung, Y. C., Choi, B. K. "Contour-parallel offset machining without tool-retractions." *Computer-Aided Design* 35(9):841–849, 2003. doi:10.1016/S0010-4485(02)00111-2. TPE-net linking of offset loops with no retractions. [PW]
- Hinduja, S., Mansor, M. S. A., Owodunni, O. O. "Voronoi-diagram-based linking of contour-parallel tool paths for two-and-a-half-dimensional closed-pocket machining." *Proc. IMechE Part B* 224, 2010. doi:10.1243/09544054JEM1596. [PW]
- Arkin, Held, Smith 2000 and Park & Choi 2000 (Topic 3) for zigzag-cell linking.

**Difficulty: 3/5.** The TSP heuristics are textbook. The fiddly part is getting the precedence constraints and the "keep tool down" safety check right, since that check needs an accurate machined-region model.

**Pitfalls.**
- 2-opt reverses sub-tours, which flips climb into conventional for direction-sensitive chunks. Either forbid the reversal or fix up the direction afterwards.
- A loop's start point affects both link length and where the entry or ramp happens. Optimize start points jointly with ordering, or at least after it.
- "Keep tool down" across an island or a tab is a crash.
- The machined region changes over time, so a link is only safe given the chunks executed **before** it.
- G0 dog-leg motion on some controllers.
- With multiple depth levels, linking level k+1 to level k chunks in another region may require going up through uncut stock.

**Acceptance tests.**
1. Points on a circle given in random order. NN plus 2-opt must recover the convex-hull order, the known optimum, with tour length equal to the polygon perimeter.
2. A 10×10 grid of holes at pitch p. The optimal open tour length is 99p (boustrophedon). The heuristic must be ≤ 1.05·99p.
3. Precedence: depth levels must never be visited out of order. Inject random precedence DAGs and verify topological consistency.
4. Two pockets separated by a wall. The link between them must retract above the wall top. Two loops of the same pocket separated only by cleared space must be linked at depth.
5. A property test checks every feed-at-depth link segment: its swept disk must lie entirely inside the machined region at that time, or inside air.

---

## A. 7. Engagement-controlled clearing (adaptive / trochoidal / constant engagement)

**Recommended approach.** Ship this in two stages.

**Stage A: offset-based with engagement limiting.** Compute the engagement angle along the contour-parallel paths of Topic 1. Where it exceeds φ_max, at concave corners or in the first full slot, modify the path locally. Options are adding a corner loop (Choy & Chan), rounding corners (Pateloup et al.), or inserting trochoidal arcs in slot-like regions (Ibaraki et al.). Alternatively, reduce feed there (Bae et al.).

**Stage B: true constant-engagement clearing**, built on a *material-tracking* simulation in 2D.
1. Maintain the remaining-stock region S as a polygon or bitmap.
2. Advance the tool with a step controller that searches the heading direction so that the engagement φ, the angle of the tool's leading half-circle lying inside S, stays near the target φ*.
3. When no direction achieves φ*, end the pass and pick the next start point. Use the farthest uncut point of the medial axis or a boundary point.
4. Link inside the cleared region (Topic 6).

The MAT-based alternative (Elber–Cohen–Drake MATHSM) places maximal inscribed disks along the medial axis and cuts them with arcs. Choose it once the Voronoi kernel exists.

**Engagement angle, analytic basics** (for the R-sided tool in a straight cut with radial width a_e): φ = arccos(1 − a_e/R). Equivalently a_e = R(1 − cos φ). Slotting gives φ = π (180°). For trochoidal arcs of radius r_t advancing by step w per loop, the maximum engagement can be approximated by the arc-in-strip formula. Compute it numerically by circle/region intersection, which is exact for line+arc regions.

**Patent caution.** Commercial constant-engagement strategies are patent-encumbered. One verified example is US 8,295,972 "High performance milling" (Celeritive Technologies, i.e. VoluMill), filed in 2009 with priority 2008 and issued 23 Oct 2012. Related families exist ("Non-concentric milling", "High performance multi-axis milling"). An "Engagement milling" patent, US7577490, also appears in Google Patents results, but I did not verify its assignee. The Freesteel/Autodesk "Adaptive Clearing" (Todd and Dunschen, about 2004) is proprietary prior art. Before implementing Stage B, a freedom-to-operate review is advisable. Stick to methods published in the academic literature listed here, and document provenance.

**Key sources.**
- Stori, J. A., Wright, P. K. "Constant engagement tool path generation for convex geometries." *J. Manufacturing Systems* 19(3):172–184, 2000. doi:10.1016/S0278-6125(00)80010-2. Offsets that hold engagement constant, with a C² trajectory, for convex pockets. [PW]
- Elber, G., Cohen, E., Drake, S. "MATHSM: medial axis transform toward high speed machining of pockets." *Computer-Aided Design* 37(2):241–250, 2005. doi:10.1016/j.cad.2004.05.008. Free preprint: https://gershon.cs.technion.ac.il/papers/hsm.pdf [FREE preprint]
- Ibaraki, S., Yamaji, I., Matsubara, A. "On the removal of critical cutting regions by trochoidal grooving." *Precision Engineering* 34(3):467–473, 2010. doi:10.1016/j.precisioneng.2010.01.007. Detects critical (high-engagement) regions and clears them by trochoidal grooving along the medial area. [PW] The user's term "constant engagement" for Ibaraki most likely refers to this paper or its sequels; I found no separate Ibaraki title with "constant engagement".
- Bae, S.-H., Ko, K., Kim, B. H., Choi, B. K. "Automatic feedrate adjustment for pocket machining." *Computer-Aided Design* 35(5):495–500, 2003. doi:10.1016/S0010-4485(01)00195-6. Uses 2D chip-load at concave corners to modulate feed. [PW] This matches "Bae et al" in the brief; if a different Bae paper was meant, check it.
- Pateloup, V., Duc, E., Ray, P. "Corner optimization for pocket machining." *Int. J. Machine Tools & Manufacture* 44:1343–1353, 2004. doi:10.1016/j.ijmachtools.2004.04.011. [PW] Also Pateloup, Duc, Ray, "B-spline approximation of circle arc and straight line for pocket machining," *Computer-Aided Design* 42:817–827, 2010. [PW]
- Kramer, T. R. "Pocket milling with tool engagement detection." *J. Manufacturing Systems* 11(2):114–123, 1992. doi:10.1016/0278-6125(92)90042-E. Free via NIST: https://www.nist.gov/publications/pocket-milling-tool-engagement-detection [FREE]
- Gupta, Saini, Spranklin, Yao 2005 (Topic 2), on closed-form engagement functions for 2.5D, O(E²), within about 2% of discrete simulation. [PW; an Academia.edu copy exists]
- Wang, H., Jang, P., Stori, J. A. "A metric-based approach to two-dimensional (2D) tool-path optimization for high-speed machining." *J. Manuf. Sci. Eng.* 127(1):33–48, 2005. doi:10.1115/1.1830492. Iteratively improves curvature and engagement. [PW]
- Otkur, M., Lazoglu, I. "Trochoidal milling." *Int. J. Machine Tools & Manufacture* 47(9):1324–1332, 2007. doi:10.1016/j.ijmachtools.2006.08.002. Covers the trochoid engagement model and forces. [PW; author copy on ResearchGate]
- Rauch, M., Duc, E., Hascoët, J.-Y. "Improving trochoidal tool paths generation and implementation using process constraints modelling." *Int. J. Machine Tools & Manufacture* 49(5):375–383, 2009. doi:10.1016/j.ijmachtools.2008.12.006. Free on HAL: https://hal.science/hal-00453396/ [FREE]

**Difficulty: 5/5.** Stage A is a 3. Stage B combines a robust evolving-stock model, a numerical heading controller with convergence and termination issues, and non-trivial linking, and it sits in a patent minefield. It is the hardest item in the 2.5D set.

**Pitfalls.**
- Engagement computed against the *nominal* previous path instead of the *actual* remaining stock is wrong after cleanup moves. Always measure against the simulated stock.
- Bitmap stock models need a resolution of at least about R/50 to keep φ errors within a few degrees.
- Heading search can oscillate. Add curvature limits and damping, since the path must be followable by low-acceleration desktop controllers.
- Trochoids on desktop machines are limited by the controller's acceleration and look-ahead. Very small loops slow to a crawl, so model achievable feed.
- Islands of uncut material left between passes ("slivers") cause engagement spikes when later hit. Detect and clear them.
- Patent exposure; see above.

**Acceptance tests.**
1. Engagement function: a straight cut at a_e = R/2 gives φ = arccos(0.5) = 60°; a_e = R gives 90°; a slot gives 180°. Check to within 0.1°.
2. A tool moving along an arc concentric with a previously cut circle (both at constant offset s) has constant φ. Check this numerically on a circle pocket.
3. Square pocket with offset paths: the engagement in concave corners exceeds the straight-line value. Stage A must reduce max φ along the whole path to ≤ φ_max + 2°.
4. Stage B on a 50×50 square, D = 6, φ* = 40°. Over 95% of cutting-path length must stay within ±5° of φ*. Max φ must be ≤ φ* + 10° except at the first entry. The final uncut area is 0 apart from the corner residual (1−π/4)R² per corner.
5. Determinism: identical input must give a bit-identical path, which matters for regression tests.

---

## A. 8. Rest machining in 2.5D

**Recommended approach.** Define the region reachable by a tool of radius r as the **morphological opening** `O_r(P) = (P ⊖ r) ⊕ r`, i.e. the union of all disks of radius r that fit in P. The rest region for a previous tool r₁ and a new tool r₂ < r₁ is then
`Rest = O_{r₂}(P) \ M₁`.
Here M₁ is the **actually machined** region of the earlier operation: the union of its swept disks, which includes leftovers from large stepover, not just the ideal O_{r₁}(P). Use M₁ = O_{r₁}(P) only as a fast approximation.

Then:
1. Inflate Rest by a small overlap.
2. Discard components thinner than a threshold.
3. Clear each component with the pocketing of Topic 1 or Topic 7, constrained to stay inside `P ⊖ r₂`.
4. Link the components with Topic 6.

Corner-only rest machining (pencil-like) can follow the medial-axis branches inside the rest region. Nadjakova & McMains show that the machinable area as a function of r changes discontinuously only at radii read off the Voronoi diagram. These radii are useful for suggesting the next tool size.

**Key sources.**
- Nadjakova, I., McMains, S. "Finding an optimal set of cutter radii for 2.5D pocket machining" (title per citing papers; I could not extract the exact title from the PDF). ASME IMECE 2004, paper IMECE2004-62224, pp. 351–358. Free PDF: https://mcmains.me.berkeley.edu/pubs/IMECE2004-62224.pdf [FREE]
- "On setup level tool sequence selection for 2.5-D pocket machining," *Robotics and Computer-Integrated Manufacturing*, about 2006. ScienceDirect PII S0736584505000438. I did not confirm the authors. [PW]
- Mansor, Hinduja, Owodunni 2006 (Topic 1): uncut-region classification, directly reusable for rest regions. [PW]
- Held 1991, LNCS 500, on Voronoi/clearance-based reasoning about reachability. [PW]
- Choi, B. K., Jerard, R. B. *Sculptured Surface Machining: Theory and Applications*. Kluwer, 1998 (Springer reprint). ISBN 978-0-412-78020-2. eBook doi prefix 10.1007/978-1-4615-5283-3. Covers the C-space / offset view of reachability, mainly for 3D, which generalizes this approach. [PW]
- Vendor docs (Mastercam, hyperMILL, SOLIDWORKS CAM) describe rest-machining UX. This is context only and not authoritative.

**Difficulty: 3/5.** Given a robust boolean/offset kernel and a machined-region model, the computation is a few booleans. The difficulty lies in thin slivers, tolerances, and keeping M₁ accurate across operations.

**Pitfalls.**
- Using ideal O_{r₁}(P) instead of the real swept region misses the stepover cusps from Topic 1.
- Booleans produce hair-thin slivers along walls. Filter them with an erosion/dilation by a small δ, or by an area or width threshold.
- The second tool's entry must happen in already-cleared space (Topic 5), since rest regions often have no helix room.
- Rest regions in corners are tiny. Linking cost dominates, so ordering matters.
- Stock-to-leave values must be consistent between the operations.

**Acceptance tests.**
1. Square pocket with sharp corners, side L, tools r₁ > r₂. Rest area = 4·(1 − π/4)·(r₁² − r₂²), checked to within 1e-6·L². Each component lies within the corner square of side r₁.
2. Circle pocket ρ > r₁ with any tool: rest area = 0, so no operation is emitted.
3. Slot of width w with 2r₂ < w < 2r₁: the whole slot (minus nothing) is the rest region, with area = slot area.
4. Using the actual-swept M₁ from a pocket run at a large stepover (above the Topic 1 threshold) must produce rest components at the corner cusps. Using the ideal opening must not. This verifies that the real model is in use.
5. The union of the operation-1 and operation-2 swept regions must equal O_{r₂}(P) within area tolerance.

---

## A. Cross-cutting recommendations

- **Testing infrastructure:** build one shared "2D swept-region simulator", a union of disks along a path computed by booleans or a fine bitmap. Topics 1, 3, 6, 7 and 8 all use it for coverage, gouge and engagement assertions.
- **Implementation order:** offset kernel → profile → offset pocket + uncut detection → drilling → ramp/helix/leads → linking/TSP → zigzag → rest → engagement Stage A → (FTO review) → engagement Stage B → Voronoi kernel.

---

# Part B — 3D strategies and stock simulation


Conventions used throughout. The tool axis is +Z (3-axis). The CL point is the tool tip, the lowest point on the axis. `R` is the cutter radius, `r` the corner radius of a bull-nose (torus) cutter, and `β` the half-angle of a V-bit/cone, measured between the axis and the flank. Stepover `s` is horizontal unless stated otherwise. Each cutter is described by a radial **profile function** `h(ρ)`, the height of the tool's lower surface above the tip at horizontal distance `ρ ≤ R` from the axis. Everything above the profile is treated as solid tool or shank, which is the correct model for 3-axis work.

| cutter | h(ρ), 0 ≤ ρ ≤ R |
|---|---|
| flat | 0 |
| ball | R − sqrt(R² − ρ²) |
| bull-nose (R, r) | 0 if ρ ≤ R−r, else r − sqrt(r² − (ρ−(R−r))²) |
| cone / V-bit (β) | ρ / tan β (tip radius 0) |
| tapered ball, cone ⊕ sphere | convex as well; it arises from the allowance trick below |

**Key structural fact, used repeatedly (derived here; checked numerically in a scratch script).** Every `h` above is **convex and nondecreasing** in ρ. The horizontal distance ρ(p) = |p_xy − q| is convex in p. A nondecreasing convex function of a convex function is convex, so for any point set that is convex in xy (a vertex, an edge, a triangle), the drop height

  CL_z(q) = max over p ∈ T with |p_xy − q| ≤ R of [ p_z − h(|p_xy − q|) ]

is a **concave maximization over a convex domain**. It has one maximum value, with no spurious local maxima. Two consequences:
1. A slow but correct reference oracle is easy to write: ternary or golden-section search on edges, and nested 1-D concave search on triangles. It can test the fast closed-form contact code.
2. The same convexity holds for the **swept lower surface of a tool along a straight move**. For a fixed sample point, t ↦ z(t) + h(ρ(t)) is convex in t. So per-cell heightmap simulation of a line move has a single minimum (see §6).

---

## B. Drop-cutter 3D finishing (axial / inverse tool offset)

**Recommended approach.** Implement drop-cutter as max over triangles of max(vertex, edge, facet) tests. Use closed forms for flat and ball, and for the bull-nose and cone facet tests. Use robust 1-D concave maximization (golden section to 1e-9 mm, or Brent) for the bull-nose-vs-edge and cone-vs-edge cases instead of the quartic/"offset ellipse" solution. Keep the brute-force concave-maximization oracle in the test suite and run property tests: random triangles and query points, closed form vs oracle. Find candidate triangles with a static 2-D BVH over triangle xy bounding boxes, or a uniform 2-D bucket grid. Visit candidates in descending order of max-z and stop once `tri.max_z ≤ best_cl_z`, which is valid because h ≥ 0. Produce patterns by generating 2-D sample curves (raster/zigzag, spiral, radial, offset) and dropping the tool at points along each curve. Refine adaptively: bisect between samples when the midpoint's CL deviates from the chord by more than the tolerance.

**Contact tests (tip-referenced CL; n = unit facet normal with n_z > 0; skip the facet test for n_z ≈ 0).**
- *Vertex p (all cutters):* if ρ = |p_xy − q| ≤ R, then CL_z = p_z − h(ρ).
- *Facet, ball:* the center c sits on the plane offset by R, so c_z = p0_z + (R − n_x(q_x−p0_x) − n_y(q_y−p0_y)) / n_z and CL_z = c_z − R. The test is valid only if the contact point cc = c − R·n lies inside the triangle.
- *Facet, flat:* let d = −n_xy/|n_xy| (the uphill direction). The contact is the rim point cc_xy = q + R·d, and CL_z = plane_z(cc_xy). Valid only if cc_xy is inside the triangle's xy projection. If n_xy = 0, use q.
- *Facet, bull-nose:* the ring point is a = q + (R−r)·d at height r above the tip. The contact is cc = (a, r) − r·n, and the ring point is at distance r from the plane.
- *Facet, cone:* if the plane's slope angle α < 90° − β, the tip touches: CL_z = plane_z(q), provided q is inside. Otherwise the rim at (q + R d, H = R/tan β) touches: CL_z = plane_z(q + R d) − H. At α = 90° − β the contact is a line, so either formula works.
- *Edge, flat:* clip the edge's xy projection to the disc of radius R. Because z is linear along the edge, CL_z is the larger z of the two clipped endpoints. This is exact.
- *Edge, ball (closed form, verified against brute force to 1e-8 in a scratch script):* in xy, let d be the distance from q to the edge's line and s_m the along-edge coordinate of the foot point. The sphere's section in the edge's vertical plane has radius R' = sqrt(R² − d²). Let φ be the edge's elevation angle. The contact is at s_c = s_m + R' sin φ. If s_c is within the edge, CL_z = z_line(s_m) + R'/cos φ − R.
- *Edge, bull-nose and cone:* closed forms exist (offset ellipse, hyperbola), but maximize the concave 1-D function f(t) instead.

**Patterns.** Raster/zigzag and its crossed variant, spiral (from the center or outside), radial, contour-parallel offsets of the boundary, constant-scallop / iso-scallop (stepover adapted locally from scallop formulas, as in Lin & Koren 1996 and Feng & Li 2002), and pencil (tracing concave creases where a ball has double contact; Park 2005). For pathcraft v1, raster + spiral + radial are the reasonable scope. Constant-scallop and pencil can come later.

**Key sources.**
- B. K. Choi, R. B. Jerard, *Sculptured Surface Machining: Theory and Applications*, Kluwer, 1998, DOI 10.1007/978-1-4615-5283-3 (book; paywalled). The canonical reference for inverse offset, CL surfaces, and clean-up machining.
- B. K. Choi, D. H. Kim, R. B. Jerard, "C-space approach to tool-path generation for die and mould machining", *Computer-Aided Design* 29(9):657–669, 1997, DOI 10.1016/S0010-4485(97)00012-2 (paywalled). The CL surface as a configuration-space obstacle. The abstract suggests a Z-map implementation.
- Hwang & Chang (initials not verified), "Three-axis machining of compound surfaces using flat and filleted endmills", *CAD* 30:641–647, 1998, DOI 10.1016/S0010-4485(98)00021-9 (paywalled). Vertex/edge/facet contacts for flat and filleted cutters on triangulated surfaces.
- H.-T. Yau, C.-M. Chuang, Y.-S. Lee, "Numerical control machining of triangulated sculptured surfaces in a stereo lithography format with a generalized cutter", *Int. J. Production Research* 42(13):2573–2598, 2004, DOI 10.1080/00207540410001671651 (paywalled). Generalized APT-type (torus/taper) cutter vs triangles.
- C.-M. Chuang, C.-Y. Chen, H.-T. Yau, "A reverse engineering approach to generating interference-free tool paths in three-axis machining from scanned data of physical models", *Int. J. Adv. Manuf. Technol.* 19:23–31, 2002, DOI 10.1007/PL00003965 (paywalled). Z-map CL computation against vertices, edges, and faces for ball, flat, and filleted cutters.
- R.-S. Lin, Y. Koren, "Efficient tool-path planning for machining free-form surfaces", *ASME J. Eng. Ind.* 118(1):20–28, 1996, DOI 10.1115/1.2803642. The authors host a free PDF at https://websites.umich.edu/~ykoren/uploads/Efficient_tool-path_planning_for_machining_free-form_surfaces.pdf.
- H.-Y. Feng, H. Li, "Constant scallop-height tool path generation for three-axis sculptured surface machining", *CAD* 34(9):647–654, 2002, DOI 10.1016/S0010-4485(01)00136-1 (paywalled).
- S. C. Park, "Pencil curve detection from visibility data", *CAD* 37(14):1492–1498, 2005, DOI 10.1016/j.cad.2005.03.004 (paywalled). Also Jun, Kim & Park, "A new curve-based approach to polyhedral machining", *CAD* 34(5):379–389, 2002 (paywalled).
- Prior art, named only: OpenCAMLib (LGPL; *do not read its source*). Its user docs at opencamlib.readthedocs.io describe drop-cutter, push-cutter, and waterline in prose.

**Difficulty: 3/5.** The math is short, but correctness depends on careful degenerate-case handling: vertical facets, edges with n_z ≈ 0, contact exactly on an edge, and triangles with near-zero area. The closed-form bull-nose edge contact is the hard part (difficulty 4/5), which is why the concave 1-D search is recommended instead.

**Pitfalls.**
- Inside-triangle tests on cc need a consistent epsilon. A miss is harmless because the edge test catches it, but a false hit gouges.
- Facet normals from STL files are unreliable. Recompute them from the winding and flip so n_z > 0.
- The cone tip radius is zero, so ρ/tan β is not differentiable at the tip. That is fine for the concave search but breaks Newton's method.
- Raster lines with a fixed sample step miss narrow ridges. Adaptive refinement is needed.
- Tool radius exactly equal to the distance to an edge gives sqrt of a negative number. Clamp to 0.
- Pruning by `tri.max_z` must use the tip-referenced bound; it is valid only because h ≥ 0.

**Known-answer tests.**
- Horizontal plane at z0: CL_z = z0 for all tools.
- Plane z = x·tan α, ball: CL_z = q_x tan α + R(1/cos α − 1). Flat: CL_z = (q_x + R) tan α. Bull-nose: CL_z = (q_x + (R−r)) tan α + r(1/cos α − 1). Cone with α < 90°−β: CL_z = q_x tan α.
- Single vertex at the origin, query at ρ: CL_z = −h(ρ).
- Horizontal edge along X at height 0, query offset d in Y, ball: CL_z = sqrt(R² − d²) − R.
- A hemisphere bump of radius ρ_s, ball: CL_z = sqrt((ρ_s+R)² − |q|²) − R, valid while the contact is on the bump (use a finely tessellated sphere, tolerance ≈ chord error).
- V-bit in a 90° V-groove, β = 45°: the tip touches the groove bottom, line contact on both flanks.

---

## B. Waterline / Z-level finishing

**Recommended approach.** Use the **CL-surface isocontour** formulation. A tool at (x, y, z) is collision-free exactly when CL(x, y) ≤ z, so the waterline at height z is the boundary of {(x,y) : CL(x,y) ≤ z}. For a reviewable implementation: (1) sample CL on a regular grid over the part bounding box plus R; (2) run marching squares at level z; (3) refine each crossing on a grid edge by bisection using exact drop-cutter calls, which also gives an exact-to-tolerance oracle; (4) link the segments into closed loops, using the half-edge structure that marching squares produces naturally; (5) simplify the loops with Douglas–Peucker within tolerance. Asymptotic deciders, or a grid sampled finer than the smallest feature, prevent ambiguous saddle cells from mis-connecting loops. The faster production alternative is **push-cutter fibers**: push the tool along X-fibers and Y-fibers at constant z against the vertex/edge/facet set to get exact interval endpoints, then assemble the fiber intervals into a "weave" graph and extract loops. It is prior art (OpenCAMLib, described on Wallin's blog), and its push-cutter tests are the same contact math as drop-cutter, solved along a horizontal direction. Build the CL-grid version first and use it as the oracle for any fiber/weave version.

**Key sources.**
- C.-M. Chuang, H.-T. Yau, "A new approach to z-level contour machining of triangulated surface models using fillet endmills", *CAD* 37(10):1039–1051, 2005, DOI 10.1016/j.cad.2004.10.005 (paywalled). Slices the mesh, then offsets the contour per vertex according to cutter shape and local surface.
- S. C. Park, "Sculptured surface machining using triangular mesh slicing", *CAD* 36(3):279–288, 2004 (paywalled; DOI not confirmed by search).
- A. Wallin, blog posts on push-cutter, fibers, and weave (prose descriptions, acceptable under clean-room): http://www.anderswallin.net/category/cnc/cam/waterline-cam/. The "faster waterline" post describes switching the weave to a directed half-edge graph. Wallin's own CAM page says the OCL waterline "requires a rewrite", which is a warning about how fragile weave assembly is.
- OpenCAMLib operations docs (prose): https://opencamlib.readthedocs.io/en/stable/operations.html.
- Choi & Jerard 1998 (book above), chapters on Z-level/contour machining.

**Difficulty: 4/5.** Each contact test is easy, but robust loop topology is not: tangential contacts at exactly level z, nested islands, and loop orientation (climb vs conventional).

**Pitfalls.**
- Plateaus exactly at level z produce degenerate contours. Offset the level by a tiny epsilon, or skip levels that coincide with flat areas.
- Fiber spacing or grid resolution determines which thin features are found. Thin slots narrower than the sampling step can vanish.
- Loops must be oriented consistently, with islands opposite to outer loops, for climb milling.
- On shallow regions waterline leaves wide scallops. Pair it with raster or scallop finishing below a slope threshold (steep/shallow split).

**Known-answer tests.**
- Vertical cylinder boss of radius ρ_b, any tool: the waterline is a circle of radius ρ_b + R.
- Hemisphere of radius ρ_s, ball tool, level z (z measured from the sphere center, tip-referenced): loop radius = sqrt((ρ_s+R)² − (z+R)²).
- Cone part with half-angle γ, flat tool: the loop radius grows linearly with depth, at a rate equal to the slope of the cone's side, plus R.
- Box with a rectangular pocket: two loops (outer and island), checked for orientation and nesting.

---

## B. Z-level (layered) roughing of 3D parts

**Recommended approach.** For each layer z_k (top to bottom, step-down Δz, with the final layer at or just above the lowest needed level), the **allowed tool-center region** is A_k = {(x,y) : CL_a(x,y) ≤ z_k}. Here CL_a is the drop-cutter CL surface of a **Minkowski-enlarged tool** that accounts for the stock allowance a. This trick is exact because tool ⊕ ball(a) clearing the part is equivalent to the tool clearing part ⊕ ball(a). The enlarged tools stay in the same family:
- ball R becomes ball R+a;
- bull (R, r) becomes bull (R+a, r+a);
- flat R becomes bull (R+a, a);
- a cone becomes a tapered ball.

All of them have the tip shifted down by a, which you add back to z. Extract A_k as polygons with the waterline machinery above, intersect with the stock boundary shrunk by R (or allow outside entry), and subtract the region that is already clear at this level according to the simulated stock (§6) to avoid air cutting. Then hand the region to the 2.5-D pocket/adaptive clearing engine (an offset or trochoidal pattern). Material above is handled automatically: the CL surface already encodes everything above, because the 3-axis tool plus shank is "solid above the profile". Optionally add intermediate "step-up" passes on shallow terraces.

**Key sources.**
- Choi & Jerard 1998 (book; roughing chapter); Choi, Kim, Jerard 1997 (C-space).
- Park 2004, mesh slicing (above).
- Chuang & Yau 2005 (above), for per-layer contour offsetting with fillet cutters.
- For 2.5-D clearing of each region, see the 2.5-D survey section (pocketing, offset curves).

**Difficulty: 3/5** once waterline and 2-D pocketing exist. Without them, 4/5.

**Pitfalls.**
- Approximating the allowance by offsetting the 2-D slice polygons is wrong on sloped walls. Use the Minkowski-tool CL instead.
- Layers that miss flat floors leave up to Δz of extra stock on them. Detect horizontal facets and insert layers exactly at floor heights (plus the allowance).
- Small isolated regions smaller than the tool diameter produce degenerate pockets.
- Ramp/helix entry must stay inside A_k.
- Tiny regions can trap the tool; check the linking moves.
- The terrace a flat end mill leaves on a slope θ is up to Δz vertically, or **Δz·cos θ** measured normal to the surface, on top of the allowance.

**Known-answer tests.**
- Hemisphere dome, flat tool R, allowance a: at level z the cleared region's inner boundary has radius sqrt((ρ_s + a)² − z²) + R. This holds while the contact is on the dome, z ≥ 0.
- Cube with a step: layers exactly at the step face leave exactly a on the floor.
- Slope θ, Δz: the maximum vertical leftover is Δz + a/cos θ, i.e. a measured normal to the surface.
- Volume check: removed volume = stock − simulated remaining. This should converge as the layers get finer.

---

## B. 3D rest machining

**Recommended approach.** Prefer the **simulated stock model** (the heightmap from §6) as the reference. Simulate all previous operations, then define the rest region as the cells where stock_z > part_z_offset(x,y) + allowance + tol. Here part_z_offset is the smaller tool's own CL-reachable surface: compute it as the new tool's swept "ideal" heightmap (the lower envelope of the new tool over its CL surface), not the raw part, so material the new tool can't reach either is not chased. Turn the rest region into polygons (marching squares on the boolean mask, grown by the tool radius) and restrict raster/waterline/roughing toolpaths to it. As a cheaper cross-check, the **reference-tool method** marks regions where CL_small(x,y) < CL_large(x,y) − tol, i.e. where the smaller tool reaches deeper. It ignores what the previous operation actually cut, such as linking moves, leftover stepover, or skipped regions, so use it as a sanity test, not as truth.

**Key sources.**
- Choi & Jerard 1998, chapters on clean-up / pencil machining (book, paywalled).
- Park 2005 (pencil curves) and Jun & Park, "A curve-based approach for clean-up machining", *Computer-Aided Design & Applications* 1(1–4), 2004, DOI 10.1080/16864360.2004.10738266.
- Vendor prose, as evidence that both approaches exist in production: Autodesk PowerMill help ("Stock Models" as an alternative to reference toolpaths), https://help.autodesk.com/cloudhelp/2021/ENU/PWRM-ReferenceHelp/files/GUID-D10996C7-829C-4ABF-987B-DB70A58BAAFA.htm.
- I found no single canonical open paper on "rest machining from a stock model". It is mostly vendor practice.

**Difficulty: 3/5**, given the simulator. The main difficulty is turning a noisy cell mask into clean regions.

**Pitfalls.**
- Heightmap cell aliasing produces speckled masks. Apply morphological open/close (radius about 1–2 cells) and drop regions smaller than a threshold area.
- Rest regions must be expanded so the tool enters on already-cut material.
- Comparing against the raw part instead of the new tool's reachable surface makes the new tool chase corners it can't reach.
- The heightmap can't see undercuts; for 3-axis that is correct.

**Known-answer tests.**
- 90° inside corner (two vertical walls), large flat R1 then small flat R2: the rest region in the plan view is the corner fillet zone between radius R2 and R1, area (1 − π/4)(R1² − R2²).
- Fillet groove of radius ρ, ball R1 > ρ then R2 < ρ: rest material only along the groove. The band half-width follows from where R1 loses contact.
- A no-op check: when the previous tool equals the new tool, the rest region is empty.

---

## B. Scallop / cusp height formulas (known-answer oracle)

All of these are exact. They were checked against brute-force 2-D envelope simulations in a scratch script to agree within about 1e-5 at the sampling resolution used. Let s be the horizontal stepover between adjacent parallel passes and h the cusp height.

**Ball end, flat horizontal surface.**
- h = R − sqrt(R² − (s/2)²), valid for s ≤ 2R.
- Inverse: s = 2·sqrt(2Rh − h²).
- Small-step approximation: h ≈ s²/(8R).
- Example: R = 3, s = 1 gives h = 0.041960 (approximation 0.041667).

**Ball end, plane inclined at angle θ, slope across the stepover direction (raster lines along the contour direction).** Adjacent ball centers lie on the offset plane, a distance L = s / cos θ apart along the plane. Then:
- h_n (normal to the surface) = R − sqrt(R² − (s / (2 cos θ))²);
- the vertical height above the surface is h_n / cos θ.

Example: R = 3, s = 1, θ = 30° gives h_n = 0.056080. If the slope is along the cutting direction instead, the flat formula applies unchanged.

**Ball end, curved surface in the stepover cross-section.** Let ρ be the surface radius of curvature and L the arc length between contact points on the surface, so the half-angle is φ = L/(2ρ).
- Convex: a = ρ + R, and h = a cos φ − sqrt(R² − a² sin² φ) − ρ.
- Concave (requires ρ > R): a = ρ − R, and h = ρ − a cos φ − sqrt(R² − a² sin² φ).
- Approximation: h ≈ (L²/8)(1/R ± 1/ρ), with + for convex and − for concave.
- Examples: R = 3, ρ = 20, L = 1 gives convex 0.048421 (approximation 0.047917) and concave 0.035563 (approximation 0.035417).
- The curvature correction appears in Lin & Koren 1996 and in Vickers & Quan 1989.

**Bull-nose (R, r), flat surface.** The flat core has width 2(R − r). Let g = s − 2(R − r) be the gap between the corner-circle centers.
- If g ≤ 0, h = 0: the bottoms overlap.
- Otherwise h = r − sqrt(r² − (g/2)²), valid for s ≤ 2R.
- Example: R = 3, r = 1, s = 5 gives h = 0.133975.

**Bull-nose, plane inclined at θ across the stepover.** Each pass touches with its uphill corner arc. The uphill side of a groove is a circular arc of radius r. The downhill side is that arc over the angle θ, then the flat bottom, which rises from the surface at angle θ, then the far corner arc. Let L = s / cos θ.
- If L ≤ 2r·sin θ, the cusp lies on the two arcs and h_n = r − sqrt(r² − (L/2)²). Check: R = 3, r = 1, θ = 30°, s = 0.8 gives 0.113058, matched by brute force.
- Otherwise the cusp lies between the arc and the tilted flat bottom, or for very large steps the far arc. There, solve the 2-D intersection of the two profile curves numerically.

**Recommendation.** Ship a tiny 2-D "profile envelope" reference function as the oracle: drop each pass onto the inclined line, take the lower envelope of the profiles, and take the maximum residual. It is about 40 lines and handles every cutter, slope, and stepover. Test the closed forms above against it.

**Flat end mill on a slope θ.**
- *Slope across the stepover direction:* passes leave a sawtooth with vertical step h_z = s·tan θ, or h_n = s·sin θ normal to the surface (for s ≤ 2R). Check: θ = 30°, s = 1 gives h_z = 0.57735.
- *Slope along the cutting direction:* the disc's leading rim point touches, and at lateral offset y the leftover is (R − sqrt(R² − y²))·tan θ. So the cusp at y = s/2 is h_z = (R − sqrt(R² − (s/2)²))·tan θ, which is the flat-surface ball formula times tan θ. Check: R = 3, s = 1, θ = 30° gives 0.024226, matched by brute force.

**Z-level terraces (flat end mill, step-down Δz, slope θ):** h_z = Δz, h_n = Δz·cos θ.

**V-bit (half-angle β) on a flat surface:** h = (s/2) / tan β. There is no cusp-free stepover for a sharp tip.

**Key sources.**
- G. W. Vickers, K. W. Quan, "Ball-mills versus end-mills for curved surface machining", *ASME J. Eng. Ind.* 111(1):22–26, 1989, DOI 10.1115/1.3188728 (paywalled).
- Lin & Koren 1996 (above, free PDF).
- Feng & Li 2002 (above).
- Choi & Jerard 1998.

**Difficulty: 1/5** for the formulas and **2/5** for the 2-D envelope oracle.

**Pitfalls.**
- Say whether h is vertical or normal; both appear in the literature.
- Say whether the stepover is horizontal or along the surface.
- Formulas break down when s > 2R (no overlap).
- For a concave surface with ρ < R the tool can't reach the bottom.

---

## B. Stock / material-removal simulation

**Recommended approach.** For 3-axis, use a **heightmap (Z-map, single dexel per column)** of f32 heights at cell centers. Store it in lazily allocated 256×256 tiles covering only the stock bounding box.

Update each line move exactly per sample point: new_z = min(old_z, min over t ∈ [0,1] of (z(t) + h(ρ(t)))). This is a 1-D convex minimization (§ intro), with closed forms for:
- flat: clip the segment to the disc of radius R around the sample, then take the lowest z at the clipped endpoints;
- ball: the capsule bottom, which is the ball-edge drop formula mirrored in z.

Use golden section for the other tools. Linearize arcs and helices into chords with sagitta ≤ c/4 (sagitta = r_arc(1 − cos(Δθ/2))). The chord lies on the concave side of the arc, so it slightly *over*-cuts on the inside and under-cuts on the outside; account for the sagitta in the tolerances. Do **not** "stamp" the tool at discrete steps along the move: stamping at spacing δ leaves an artificial scallop of about δ²/(8R) between stamps for a ball, and misses everything between stamps for a flat tool.

Keep a tri-dexel or sparse-voxel (VDB-style) model as future work for 4/5-axis and undercuts. The B-rep boolean and ADF approaches are far more complex than a verifier needs.

**Representations, with memory figures.** Bed 300×300 mm; Z range 100 mm where relevant.

| representation | 3-axis exact? | cell 0.1 mm | cell 0.05 mm | notes |
|---|---|---|---|---|
| Heightmap (f32) | yes, no undercuts | 3000² = 9 M cells → **36 MB** | 6000² = 36 M → **144 MB** | 0.025 mm: 576 MB; 0.01 mm: 3.6 GB. A second map of target part heights doubles this. A 150×100 mm stock at 0.05 mm is 6 M cells = 24 MB |
| Tri-dexel | yes, incl. undercuts and multi-axis | about 9 M + 3 M + 3 M dexels × (≥1 segment of 8 B + list overhead) ≈ 150–500 MB | ×4 | segment lists per ray; rendering needs a contouring step |
| Dense voxel (1 bit) | approximate (staircase) | 9×10⁹ voxels → 1.1 GB | 7.2×10¹⁰ → 9 GB | impractical dense |
| Dense SDF f32 | approximate | 36 GB | – | impractical dense |
| Sparse voxel / VDB narrow band | approximate | ∝ surface area; tens to hundreds of MB | ×4 | good for 5-axis later |
| ADF (adaptive distance field) | high accuracy (<1 µm reported) | low | – | complex; patented (MERL) |
| B-rep boolean | exact | grows with the number of moves | – | slow and fragile over 10⁵ moves |

f32 precision is ample: one ULP at 100 mm is about 7.6e-6 mm.

**Heightmap error bound for a cell size c.** These numbers set the verifier's tolerances.
1. *At sample points the simulated stock is exact* (up to float error and arc linearization) with per-sample analytic sweeps. Comparing stock_z against the part's top surface z at the *same* (x,y) adds no discretization error.
2. *Blind spots between samples.* A defect is missed only if it contains no sample point. A circular crater is guaranteed to be detected only if its radius ≥ c/√2 (half the cell diagonal). That gives these maximum *undetectable* gouge depths:
   - ball R: d < R − sqrt(R² − c²/2) ≈ c²/(4R). For R = 1.5 mm and c = 0.05 mm that is about 0.0004 mm, negligible.
   - flat R ≥ c/√2: any plunge is detected, but a sideways gouge into a vertical wall thinner than c can be missed. The lateral blind band is < c.
   - V-bit with half-angle β: d < c / (√2·tan β). For β = 30° and c = 0.05 that is 0.061 mm, **not** negligible. Use a finer local grid, or check V-bit moves analytically against the mesh.
   - In general, a feature narrower than c in plan view is invisible.
3. *Interpolating between samples* (rendering, volume, iso-contours). Bilinear error ≤ M·(√2 c)²/8 = M c²/4, where M is the maximum second derivative of the surface. For a ball-cut surface at slope α, M = 1/(R cos³ α). Example: R = 1.5, c = 0.05, α ≤ 45° gives ≤ 0.0012 mm. Cell-constant (nearest) interpretation gives a vertical error up to (c/√2)·tan α, which grows without bound on steep walls. Use normal distance there, not vertical.
4. *Recommended verifier tolerance:* tol_check = tol_user + ε_arc (the chord sagitta) + ε_interp (only if interpolating) + 1e-6. Report the blind spots of item 2 as a known limitation, or use a supplementary analytic check.

**Recommended desktop cell size: 0.05 mm by default, 0.1 mm for previews.**
- Desktop routers hold about ±0.05–0.1 mm. Typical finishing balls (R ≥ 1 mm) have a sub-micron blind depth at 0.05 mm, and a full bed costs 144 MB, or about 24 MB for a typical stock.
- Offer 0.025 mm (576 MB per full bed; tile only the stock) for small engraving and V-carve jobs.

**Comparing simulated stock with the target mesh.**
- Precompute the part's top-surface heightmap with a vertical ray cast per sample. That is the topmost hit, which is correct for 3-axis.
- Classify each sample:
  - **gouge** if stock_z < part_z − tol;
  - **leftover** if stock_z > part_z + allowance + tol;
  - otherwise OK.
- On steep regions (|n_z| small), refine the classification with the true 3-D **point-to-mesh distance**: the closest point on a triangle (Eberly), via a BVH over the mesh, signed by the vertical ray test. This avoids vertical-distance amplification of 1/cos α.
- Report the maximum gouge depth, the maximum leftover, and the area per class. Also produce a colour map, which is the Jerard et al. 1989 "colour-coded out-of-tolerance display".

**Key sources.**
- T. Van Hook, "Real-time shaded NC milling display", *ACM SIGGRAPH Computer Graphics* 20(4):15–20, 1986, DOI 10.1145/15922.15887 (ACM's issue TOC also lists 10.1145/15886.15887; paywalled/ACM DL). It introduced dexels: image-space boolean subtraction on a z-buffer.
- M. O. Benouamer, D. Michelucci, "Bridging the gap between CSG and Brep via a triple ray representation", *Proc. 4th ACM Symp. Solid Modeling and Applications*, pp. 68–79, 1997, DOI 10.1145/267734.267755 (ACM DL). Tri-dexel ("triple ray") representation plus marching-cubes reconstruction.
- H. Müller, T. Surmann, M. Stautner, F. Albersmann, K. Weinert, "Online sculpting and visualization of multi-dexel volumes", *Proc. ACM SM'03*, pp. 258–261, 2003 (ACM DL). Tri-dexel milling simulation faster than real time.
- R. L. Drysdale, R. B. Jerard, B. Schaudt, K. Hauck, "Discrete simulation of NC machining", *Algorithmica* 4(1):33–60, 1989, DOI 10.1007/BF01553878 (paywalled). Point-vector ("mow the grass") method with error analysis.
- S. R. Maeng, N. Baek, S. Y. Shin, B. K. Choi, "A Z-map update method for linearly moving tools", *CAD* 35(11):995–1009, 2003, DOI 10.1016/S0010-4485(02)00161-6 (paywalled). Exact Z-map update against the swept surface of an APT tool on line moves.
- D. Jang, K. Kim, J. Jung, "Voxel-based virtual multi-axis machining", *Int. J. Adv. Manuf. Technol.* 16:709–713, 2000, DOI 10.1007/s001700070022 (paywalled).
- A. Sullivan, H. Erdim, R. N. Perry, S. F. Frisken, "High accuracy NC milling simulation using composite adaptively sampled distance fields", *CAD* 44:522–536, 2012, DOI via ScienceDirect S0010448512000255. A free version is MERL TR2012-025, https://www.merl.com/publications/docs/TR2012-025.pdf. Note the related MERL patents (US 8010328).
- K. Museth, "VDB: High-resolution sparse volumes with dynamic topology", *ACM TOG* 32(3):27, 2013, DOI 10.1145/2487228.2487235.
- Y. Boz, H. Erdim, I. Lazoglu, "A comparison of solid model and three-orthogonal dexelfield methods for cutter-workpiece engagement calculations in three- and five-axis virtual milling", *Int. J. Adv. Manuf. Technol.* 81:811–823, 2015, DOI 10.1007/s00170-015-7251-7 (paywalled). In their tests the B-rep (Parasolid) approach was faster and more accurate than dexels for computing cutter–workpiece engagement (CWE), which is not the same task as whole-part verification.
- D. Eberly, "Distance between point and triangle in 3D", Geometric Tools, https://www.geometrictools.com/Documentation/DistancePoint3Triangle3.pdf (free).
- Prior art, named only: CAMotics (GPL; do not read its source).

**Difficulty.** Heightmap with exact sweeps: **2/5**. Tri-dexel: **4/5**. Sparse SDF/VDB: **4/5**. ADF or B-rep: **5/5**.

**Pitfalls.**
- Sampling at cell corners vs centers: pick one and document it.
- Stamping instead of sweeping (see above).
- Helical arcs: linearize with z interpolated.
- Tools longer than the flute length: a shank collision is a separate check (§7).
- Tiles crossing the stock boundary: initialize "no stock" as −∞ and stock cells as the stock top.
- Float min-reduction across parallel tiles must be deterministic. It is, since min is associative.
- Part heightmap ray casts must hit watertight geometry; non-manifold STLs give holes, which you should treat as "unknown".

**Known-answer tests.**
- Single plunge of a ball to depth d on a flat stock: crater radius sqrt(2Rd − d²), and the removed volume of the spherical cap is π d²(3R − d)/3.
- Flat slot of length L, width 2R, depth d: removed volume (2R·L + πR²)·d.
- Raster with a ball at stepover s on a flat surface: the maximum leftover equals the flat-surface scallop formula (§5) to within ε_interp.
- Raster with a flat tool across a slope θ: the sawtooth step is s·tan θ.
- Diagonal line move with a ball: the capsule bottom equals the mirrored ball-edge drop at random sample points.
- Convergence: as c halves, the max-error metrics change by less than the bound in item 3.

---

## B. G-code / NC program verification and rapid-move collision checks

**Recommended approach.**

*Verifier pipeline.*
1. Parse the G-code into a canonical move list: modal state, units, G90/G91, work offsets, arc centers in IJK or R form, and planes.
2. Run the heightmap simulator over the move list.
3. Run the stock-vs-part comparison (§6).
4. Run per-move rule checks (below).

*Per-move rule checks.*
- **(a) Rapid (G0) contact.** Any G0 whose swept tool volume intersects the current stock is an error. Because many controllers execute G0 per axis ("dog-leg" / non-linear positioning, configurable on some industrial controls) rather than as a straight line, check conservatively: the tool profile swept over the axis-aligned box spanned by the start and end points, at the lower of the two Z values. Equivalently, require max stock_z over (the xy box ⊕ disc R) < min(z_start, z_end) − clearance. The typical retract → traverse → plunge pattern makes this check cheap and nearly exact.
- **(b) Non-cutting-geometry contact during G1/G2/G3.** Model the shank and holder as stacked cylinders or cones above the flute length L_f. For each move, the shank bottom at z_tip + L_f must clear max stock_z within the shank radius along the move. Compute that from the same heightmap with a "max over swept disc" query, the dual of the cutting update.
- **(c) Plunge / ramp checks.** Flag vertical plunges into material with non-center-cutting tools, and ramp angles above a tool limit.
- **(d) Limits.** Flag moves outside the machine envelope or below the spoilboard/fixture Z.
- **(e) Arc validity.** Check that the radius computed from the start point matches the radius from the end point within a tolerance; controllers reject or behave inconsistently otherwise.

*Fixtures.* Represent clamps as additional heightmap obstacles that must never be touched by any part of the tool.

**Key sources.**
- R. B. Jerard, R. L. Drysdale, K. Hauck, B. Schaudt, J. Magewick, "Methods for detecting errors in numerically controlled machining of sculptured surfaces", *IEEE Computer Graphics & Applications* 9(1):26–39, 1989, DOI 10.1109/38.20331 (paywalled). Introduced software NC proving with colour-coded out-of-tolerance display.
- R. B. Jerard, S. Z. Hussaini, R. L. Drysdale, B. Schaudt, "Approximate methods for simulation and verification of numerically controlled machining programs", *The Visual Computer* 5:329–348, 1989, DOI 10.1007/BF01999101 (paywalled).
- Drysdale et al. 1989, *Algorithmica* (above).
- C. B. Kim, M. Y. Yang, "Verification of NC tool path and manual and automatic editing of NC code", *Int. J. Production Research* 33(3), 1995, DOI 10.1080/00207549508930172 (paywalled). Z-map verification comparing CAD and CAM data.
- Huang & Oliver, "NC milling error assessment and tool path correction", SIGGRAPH '94. Listed at https://history.siggraph.org/learning/nc-milling-error-assessment-and-tool-path-correction-by-huang-and-oliver/.
- O. Ilushin, G. Elber, D. Halperin, R. Wein, M.-S. Kim, "Precise global collision detection in multi-axis NC-machining", *CAD* 37(9):909–920, 2005, DOI 10.1016/j.cad.2004.09.018. Free PDF: http://www.math.tau.ac.il/~danha/papers/nc_cad04.pdf. Covers holder and shank collisions and space subdivision exploiting the tool's axial symmetry; the main source for 4/5-axis later.
- Prior art, named only: CAMotics, LinuxCNC's preview, GRBL (do not read their sources).

**Difficulty: 2/5** for 3-axis heightmap-based checks. **3/5** for complete G-code semantics, since modal-state edge cases and arc formats cause most of the bugs. **4–5/5** for exact multi-axis collision.

**Pitfalls.**
- Assuming G0 is a straight line.
- Forgetting the holder: desktop collets and nuts are often wider than the tool.
- Checking rapids against the *final* part instead of the *current* stock; checking against the part gives false negatives at the start of the job.
- Incremental mode (G91) and work offsets (G54–G59).
- The R-form arc sign convention (negative R means the >180° arc).
- Full circles given with R are ambiguous.
- Unit switches mid-program (G20/G21).

**Known-answer tests.**
- A G0 at Z below the stock top across the stock: must flag.
- The same rapid with a dog-leg-only collision (both endpoints clear at their own heights, but the straight-line or axis-first path dips into the stock corner): must flag under the conservative rule.
- Shank collision: a deep narrow pocket deeper than L_f must flag even though the cutting part is fine.
- An arc whose R-form and IJK-form give the same path: the simulated heightmaps must match bitwise.
- A deliberately gouging program (CL dropped 0.2 mm onto a plane) must report a gouge depth of 0.2 mm ± tol over the expected area.

---

# Part C — Controller dialects


Research date: 2026-10-22. Clean room: only user documentation, wikis, manuals and public specs were read. No firmware or CAM source code was opened. One web search returned a summary of a GitHub issue that quoted GRBL firmware code. That material is **not** used as a source here and is flagged where it touches a claim (§1.1).

Legend: **[V]** means verified in the cited doc. **[U]** means unverified (not found in official docs, or only in secondary sources). **[J]** means my own engineering judgment or market estimate, with no doc behind it.

## C. Sources (short keys used below)

| Key | URL |
|---|---|
| NIST | Kramer, Proctor, Messina, *The NIST RS274NGC Interpreter – Version 3*, NISTIR 6556, 2000: https://tsapps.nist.gov/publication/get_pdf.cfm?pub_id=823374 |
| LC-OV | LinuxCNC G-code overview: https://linuxcnc.org/docs/html/gcode/overview.html |
| LC-G | LinuxCNC G-codes: https://linuxcnc.org/docs/html/gcode/g-code.html |
| LC-M | LinuxCNC M-codes: https://linuxcnc.org/docs/html/gcode/m-code.html |
| GR-CMD | GRBL v1.1 Commands (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Commands |
| GR-IF | GRBL v1.1 Interface (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Interface |
| GR-CFG | GRBL v1.1 Configuration (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Configuration |
| GR-WIKI | GRBL wiki home: https://github.com/gnea/grbl/wiki |
| GR-FAQ | GRBL FAQ: https://github.com/gnea/grbl/wiki/Frequently-Asked-Questions |
| GH-ADD | grblHAL wiki, Additional G- and M-codes: https://github.com/grblHAL/core/wiki/Additional-G--and-M-codes |
| GH-REF | grblHAL G-code & M-code reference: https://grblhal.org/docs/reference/gcode/ |
| ESP32 | Grbl_Esp32 wiki, Supported GCodes (FluidNC predecessor): https://github.com/bdring/Grbl_Esp32/wiki/Supported-GCodes |
| FNC | FluidNC wiki: http://wiki.fluidnc.com/en/features/supported_gcodes. **The server refused connections (ECONNREFUSED) on every attempt, so its content is not verified.** The GitHub wiki now only says the docs moved there: https://github.com/bdring/FluidNC/wiki/Supported-GCodes |
| M3-MAN | *Using Mach3Mill*, Rev 1.84: https://www.machsupport.com/wp-content/uploads/2013/02/Mach3Mill_1.84.pdf |
| M4-MAN | *Mach4 CNC Controller Mill Programming Guide* v1.1 build 3775 (2014): http://www.machsupport.com/wp-content/uploads/2014/05/Mill%20GCode%20Programming.pdf |
| UC-MAN | UCCNC users manual, manual 1.0047 for software 1.2113: https://www.cncdrive.com/UCCNC/UCCNC_usersmanual.pdf |
| MAR-xxx | Marlin G-code pages, e.g. https://marlinfw.org/docs/gcode/G002-G003.html (the individual page is cited each time) |
| SMO | Smoothieware supported G-codes: https://smoothieware.org/supported-g-codes |
| PCNC | PlanetCNC G-code index (cnc.zone): https://cnc.zone/gcode/gcodes/gcodes. The page has no statement of ownership, so it is **[U]** as an official PlanetCNC source. |
| MASSO | MASSO supported G-codes: https://docs.masso.com.au/supported-g-codes |
| CEN | Centroid CNC12 v5.40+ Mill Operator Manual: https://www.centroidcnc.com/centroid_diy/downloads/operator_manuals/centroid-cnc12-mill-operator-manual.pdf (index: https://www.centroidcnc.com/centroid_diy/centroid_manuals.html) |
| C3D | Carbide 3D, Supported G-codes (Carbide Motion): https://guides.carbide3d.com/faq/supported-gcodes/ |

---

## C. 1. Per-controller facts

### 1.0 Baseline: RS274NGC (NIST) and LinuxCNC

All the hobby controllers below are written against this baseline.

- **Line format.** A line is an optional block delete `/`, then an optional line number, then words, parameter settings and comments, then the end of line. Lines are limited to 256 characters ("maximum (currently 256)"). Any input not explicitly allowed is illegal and raises an error. Spaces and tabs are allowed anywhere outside comments: `g0x +0. 12 34y 7` is the same as `g0 x+0.1234 y7`. Input is case-insensitive outside comments. Blank lines are ignored. [V] NIST §3.3. LinuxCNC gives the same 256 limit [V] LC-OV.
- **Line numbers.** NIST: `N` plus an unsigned integer of at most 5 digits (0–99999). Numbers may repeat or be out of order. If present, N must come first. [V] NIST §3.3.1. LinuxCNC also allows `N` integer[.integer] [V] LC-OV.
- **Numbers.** A number is an optional sign, digits, an optional decimal point and digits. A decimal point is not required. About 17 significant figures are retained. [V] NIST §3.3.2.1. LinuxCNC treats a value within 0.0001 of an integer as an integer where an integer is required [V] LC-OV.
- **Comments.** `( … )` comments cannot be nested and must close on the same line. `(MSG, …)` is a message. If a line has several comments, only the last one is used. [V] NIST §3.3.4. LinuxCNC adds `;` to the end of the line, and `;` inside parentheses is not a comment [V] LC-OV.
- **`%`.** The first non-blank line may be just `%`. Demarcating with `%` is optional if the file has M2/M30 and required otherwise. It is an error to have an opening `%` without a closing one. Everything after the second `%` is ignored. [V] NIST §3.1, LC-OV.
- **Repeats.** A line may not have two G words from the same modal group. It may have at most 4 M words, and no two from the same M group. Every other letter may appear only once per line. [V] NIST §3.3.5.
- **Word order.** Words on a line can be reordered without changing its meaning. Execution order is fixed by Table 8, not by position. [V] NIST §3.3.6, §3.8, LC-OV.
- **Group 0 vs group 1.** It is an error to put a group 1 G-code and a group 0 G-code on the same line if both use axis words. G10, G28, G30 and G92 are the axis-using group 0 codes. [V] NIST §3.4.
- **Modal groups.** See §4.2 [V] NIST Table 4. LinuxCNC adds G90.1/G91.1 (arc distance), G95, G33, G73, G38.x and others to its groups [V] LC-OV, LC-G.
- **M2/M30 reset.** M2/M30 reset to: G92 offsets zeroed, G54, G17, G90, G94, overrides on, G40, M5, G1 motion and M9. They do **not** reset units (G20/G21) or tool length offset (G43). [V] NIST §3.6.1, LC-M.
- **Arc tolerance, NIST.** A center-format arc is an error if the start→center and end→center distances differ by more than **0.0002 in / 0.002 mm** [V] NIST §3.5.3.2.
- **Arc tolerance, LinuxCNC (current).** The error threshold is "more than (.05 inch/.5 mm) OR ((.0005 inch/.005mm) AND .1% of radius)" [V] LC-G (G2/G3 center format). LC-OV separately says "tolerance checks of arcs are done for .001 and .0001 according to the active units" [V] LC-OV. The two pages describe this differently, and pathcraft should use the stricter NIST/LC-G numbers.
- **R-format arcs.** NIST: it is an error if both plane axis words are omitted or if the end point equals the start point. Nearly full circles are "outrageously bad" and semicircles are "very bad". Arcs from tiny to 165° and from 195° to 345° are OK. [V] NIST §3.5.3.1.
- **G90.1/G91.1.** G91.1 (incremental IJK) is the LinuxCNC default. Under G90.1, both center words must be given or it is an error. [V] LC-G.
- **G28/G30.** These go to stored machine positions (params 5161–5166 / 5181–5186). With axis words, the tool first moves to the commanded intermediate point *with offsets applied*. Warning: "Only use G28 when your machine is homed to a repeatable position and the desired G28 position has been stored with G28.1." With no stored position, the tool goes to the machine origin. Both are errors while cutter compensation is on. [V] LC-G.
- **G43/G49.** G43 without H uses the tool from the last `Tn M6`. G43 causes no motion: the offset applies on the next move of the compensated axis. [V] LC-G. M6 does not change the TLO, so "use G43 after the M6" [V] LC-M.
- **G41/G42.** XY or XZ plane only. The lead-in must be at least the tool radius. After G40 the next move must be linear and longer than the tool diameter, and an arc right after G40 is an error. [V] LC-G.
- **G64.** `G64` alone means best speed with no deviation bound. `G64 P<tol>` bounds the deviation. `Q` is the naive-CAM collinear merge tolerance. [V] LC-G.
- **Canned cycles.** G80 cancels them, and any other group 1 code also cancels. LinuxCNC implements G81, G82, G83, G73, G84, G85, G86 and G89. G87/G88 are not implemented. G98/G99 set the retract level. It is an error to program axis words while G80 is active. [V] LC-G.
- **G53.** Applies to its own line only, needs G0 or G1 active, and is an error with cutter compensation on. [V] LC-G.
- **Feed modes.** G93 requires F on every G1/G2/G3. Switching to G94/G95 without a new F is an error. [V] LC-G.

### 1.1 GRBL 1.1 (gnea)

- **Market relevance [J].** Very high installed base: cheap 3018 routers, older Shapeoko and X-Carve, many laser/CNC boards. Development is frozen, and newer hardware is moving to grblHAL and FluidNC. It still has to be a first-class target in 2026.
- **Supported codes [V] GR-CMD.**
  - Motion: G0, G1, G2, G3, G38.2–G38.5, G80.
  - Coordinate systems: G54–G59.
  - Plane: G17, G18, G19.
  - Distance mode: G90, G91.
  - Arc distance mode: **G91.1 only**.
  - Feed mode: G93, G94.
  - Units: G20, G21.
  - Cutter compensation: **G40 only**.
  - Tool length offset: **G43.1 (dynamic) and G49 only**.
  - Program flow: M0, M1, M2, M30.
  - Spindle: M3, M4, M5.
  - Coolant: M7, M8, M9.
  - Non-modal: G4, G10 L2, G10 L20, G28, G30, G28.1, G30.1, G53, G92, G92.1.
- **Power-up defaults [V] GR-CMD.** G0, G54, G17, G90, G91.1, G94, G21, G40, G49, M5, M9.
- **Not supported [V] GR-WIKI.**
  - Canned cycles: "no canned cycles" by design.
  - G2/G3 with a P word (multiple full turns).
  - Tool databases.
  - G41/G42.
  - **G90.1** (not in GR-CMD).
  - **G64/G61** (not listed).
- **What happens to unsupported codes [V] GR-IF.**
  - error 20: "Unsupported or invalid g-code command found in block".
  - error 21: "More than one g-code command from same modal group found in block".
  - Unsupported codes therefore **raise an error, not a silent skip**. One exception, M6, is below.
- **M6 [U].** M6 is not in GR-CMD or GR-WIKI. Forum and issue reports say stock 1.1 answers `error:20` and that some older senders stripped it, e.g. https://github.com/winder/Universal-G-Code-Sender/issues/1498 and https://forum.sienci.com/t/m6-error20-unsupporded-command/6483. **Treat M6 as unsupported.** T words are tracked and reported in `$G` [V] GR-CMD.
- **Comments [U].** GR-CMD says comments in jog commands "are removed by the pre-parser". GR-FAQ says text in `()` is ignored. `;` is not explicitly documented in the gnea wiki. The Grbl_Esp32 wiki, a derivative, documents both `()` and `;` [V] ESP32.
- **Line numbers [V] GR-IF.** error 27: "`N` line number value is not within the valid range of `1` - `9,999,999`".
- **Checksums.** None documented [V, absence].
- **Line length.** error 11 is "Max characters per line exceeded". The serial RX buffer is 128 characters [V] GR-IF. **The numeric line limit is not documented [U].** The commonly cited 80-character figure is unverified.
- **Arc tolerance.**
  - $12 arc tolerance controls how arcs are segmented [V] GR-CFG.
  - error 33 means an invalid target: an arc cannot be generated [V] GR-IF.
  - error 34 is an R-format geometry error, and the doc suggests splitting the arc into semicircles or quadrants or using IJK instead [V] GR-IF.
  - error 35 means the IJK word for the selected plane is missing [V] GR-IF.
  - GR-FAQ recommends splitting arcs into 90° or 180° pieces and cites the NIST R-mode guidance [V].
  - **The exact radius-mismatch threshold is NOT in the official wiki docs [U].** The "0.005 mm AND 0.1% of radius, or 0.5 mm" figure circulating online comes from people quoting firmware, which is outside clean room. The figure in the original request ("0.002 mm/0.1%") was also not found. **pathcraft should guarantee radius mismatch < 0.002 mm (NIST) and satisfy every controller by construction.**
- **G28/G30 [V] GR-CMD.** Positions are stored with G28.1/G30.1 in EEPROM. GR-FAQ notes G28/G30 are "not standardized". Hazard: if G28.1 was never set, G28 goes to the EEPROM default position [U].
- **Program end [V] GR-CMD.** M2 and M30 are supported. `%` is not documented [U]; most senders strip it.

### 1.2 grblHAL

- **Market relevance [J].** High and growing. It is the "modern GRBL" on 32-bit boards. Sienci LongMill, AltMill and SLB [U, vendor docs not fetched] and many Teensy/STM32/RP2040 boards run it. It reports a GRBL-compatible protocol.
- **Extra codes [V] GH-ADD.**
  - Canned cycles for all drivers and configurations: G73, G81, G82, G83, G98, G99.
  - G85, G86, G89 are in GH-REF.
  - G43 and G43.2 need the tool table to be enabled.
  - M6 is available only if the driver supports manual tool change or an ATC. Otherwise "M6 commands should be handled by the sender or stripped out".
  - M62–M68 I/O.
- **Comments [V] GH-REF.** "Use parentheses `()` or semicolons `;`".
- **G41/G42 [V] GH-REF.** They "Require firmware with tool table support enabled" and are "Currenly available as a plugin". G40 "does nothing" if built without compensation. **Do not depend on G41/G42.**
- **G43 [V] GH-REF.** Only with tool table support. G43.1 (dynamic offset) and G49 are in core.
- **G64/G61 [V] GH-REF.** G61 exact stop is documented. G64 appears only in a tip ("preferred mode"), so whether `G64 P` is supported is [U].
- **G90.1 [U].** Only G91.1 appears in the modal table [V] GH-REF. Treat G90.1 as unsupported.
- **G28/G30 [V] GH-REF.** Warning: "Do not use `G28` or `G30` unless the machine has been homed (`$H`)". It is a two-part move: the intermediate point first, then the stored position.
- **M6 tool change modes.** Set by `$341` [V] GH-REF. Without an ATC it acts like a programmed stop, M0 [V] GH-REF.
- **Coolant [V] GH-REF.** M7 and M8 are both in the coolant group, so they cannot share a block. M9 turns both off.
- **Line length, checksum, arc threshold.** Not documented on these pages [U].

### 1.3 FluidNC (ESP32)

- **Market relevance [J].** Medium. It is the default on many ESP32 controller boards (e.g. V1 Engineering Jackpot, 6-pack). It is popular with DIY routers, MPCNC/LowRider and plotters.
- **Codes.** The official wiki was unreachable, so everything here is **[U]** for current FluidNC. The predecessor Grbl_Esp32 wiki [V] ESP32 lists:
  - G0–G3, G4, G10 L2/L20, G17–G19, G20/G21, G28/G30, G28.1/G30.1, G38.2–G38.5.
  - G40 only ("off" mode only).
  - G43.1 and G49.
  - G53, G54–G59, G61, G80, G90/G91, G91.1, G92, G92.1, G93/G94.
  - M0, M2, M30, M3, M4, M5, **M6**, M7, M8, M9, M56, M62–M65, M67.
- **Comments [V] ESP32.** `()`, `(MSG, …)` and `;`.
- **Canned cycles.** Not documented in ESP32 [V, absence]. Assume none [U].
- **M6.** A forum report says a Jackpot/FluidNC board "ignores the tool change codes" unless a tool changer is configured: https://forum.v1e.com/t/tool-change-m06/41944 [U, forum].
- **Practical stance [J].** Treat FluidNC like the GRBL 1.1 subset until wiki.fluidnc.com can be checked.

### 1.4 LinuxCNC

- **Market relevance [J].** Medium among hobbyists. It dominates mill/lathe retrofits (Mesa cards) and is the reference RS274NGC implementation. It is the best target for validating "correct" semantics.
- **Codes.** Full RS274NGC and more. See §1.0 for G90.1/G91.1, G64 P Q, G41/G42/G41.1/G42.1, G43/G43.1/G43.2/G49, the G73/G8x cycles, G98/G99, G93/G94/G95 and G28/G30 [V] LC-G.
- **Comments [V] LC-OV.** `()` and `;`.
- **Format [V] LC-OV.** 256-character lines. `%` rules as in NIST. Two G words from one modal group is an error. O-words must not share a line with unrelated words.
- **Hazards.**
  - G28 without a stored position goes to machine origin [V] LC-G.
  - TLO is not applied by M6, so G43 must follow it [V] LC-M.
  - G64 without P allows unbounded corner deviation [V] LC-G.
  - Units and G43 survive M2/M30 [V] LC-M.

### 1.5 Mach3

- **Market relevance [J].** Legacy but still widespread on parallel-port and ESS/UC-series hobby machines and older Chinese routers. Development is discontinued (no doc fetched for that claim [U]).
- **Language [V] M3-MAN.** Ch. 10 is largely the NIST text.
  - Supported: G28/G30, G28.1, G40/G41/G42, G43/G44/G49, G61/G64 (constant velocity), G73, G81–G89, **G90.1/G91.1**, G98/G99, M6.
  - Line numbers: N, 0–99999, at most 5 digits.
- **Comments [V] M3-MAN §10.5.5.**
  - `( … )` comments.
  - **A line starting with `%` "is treated as a comment"**.
  - An alternative comment form is **`//`** to the end of the line.
  - `;` is **not** documented in the 1.84 manual [U].
- **IJ mode hazard [V] M3-MAN §5 "Initial State", §10.7.26.** The I/J mode (Inc vs Absolute) is a **configuration setting** (Config > State). A wrong mode gives "large incorrectly oriented arcs". **Always emit G91.1 explicitly.**
- **G28.1 means something different [V] M3-MAN §10.7.11.** In Mach3, `G28.1 X~ Y~ Z~` means "**reference the given axes**", i.e. home toward the switches. It is **not** "store G28 position" as in LinuxCNC and GRBL. G28 moves via the programmed point to the home position held in params 5161–5166 [V] M3-MAN §10.7.10.
- **M6 [V] M3-MAN §10.8.3.** Calls the M6Start macro, waits for Cycle Start, then runs M6End. If tool change requests are set to be ignored in Config > Logic, "M6 has no effect".
- **Arc tolerance [V] M3-MAN §10.7.3.** Same as NIST: 0.0002 in / 0.002 mm.

### 1.6 Mach4

- **Market relevance [J].** Medium. It is the commercial successor to Mach3, used with ESS, PoKeys and other motion devices, and by MachMotion retrofits.
- **Supported codes [V] M4-MAN, Ch. 2 list.**
  - G90.1/G91.1 (group 4), G93/G94/G95, G98/G99.
  - G73, G81–G89 (G87 marked "Implementation based on machine and control configuration").
  - G61/G64, G28/G28.1/G30, G41/G42, G43/G49.
  - M6, M7/M8/M9.
- **Arc center mode [V] M4-MAN.** Changed "by G code, G90.1 and G91.1, or in the general tab in the Mach configuration". **Always emit G91.1.**
- **Safe start block [V] M4-MAN "Format".** The manual's example is `G00 G90 G17 G54 G40 G49 G80`. It recommends using it at program start and "before or immediately following every tool change".
- **G28 hazard [V] M4-MAN "G28 Zero Return".**
  - The manual says to "Exercise caution". G28 is Fanuc-style: the axis values are the **intermediate point**.
  - The example is `G28 Z0.` In G90 that means *first go to work Z0, then to home*.
  - The manual's figure contrasts `G91 G28 Z0` with `G90 G53 Z0`. The `G90 G28 Z0` form plunges to work zero before retracting.
  - G28.1 is "Home Axis" [V].
- **M6 [V] M4-MAN.** Performs the tool change to T. Whether T means the current or the next tool "is configured in the control parameters".
- **Comments, line length, `;`.** Not found in the extracted text [U]. The manual's macro examples use `( )`.

### 1.7 UCCNC (CNCdrive)

- **Market relevance [J].** Low to medium. Used with CNCdrive UC100/UC300/AXBB motion controllers, common in the EU and on Chinese routers sold with UC boards.
- **Modal groups [V] UC-MAN §4.1.1.** The interpreter lists these groups and members:
  - Group 0 (non-modal): G4, G10, G28, G28.1, G31, G33.x, G76, G52, G53, G92, G92.1.
  - Group 1 (motion): G0, G1, G2, G3, G73, G80, G81–G86, G89.
  - Group 2 (plane): G17, G18, G19.
  - Group 3 (distance): G90, G91.
  - Group 5 (feed mode): G93, G94.
  - Group 7 (cutter comp): G40, G41, G42.
  - Group 8 (tool length): G43, G44, G49.
  - Group 10 (canned return): G98, G99.
  - Group 12 (coordinate systems): G54–G59.
  - Group 13 (path control): G61, G61.1, G64.
  - Also G50/G51 (scale) and G68/G69 (rotation).
  - **There is no G20/G21, no G90.1/G91.1 and no G30 anywhere in this manual** (software 1.2113) [V, absence]. Units are set by configuration [U].
- **Unsupported codes [V] UC-MAN §4.** Codes the interpreter "can't understand" are shown **red** in the code viewer. Whether they halt the run is not stated [U].
- **G28 [V] UC-MAN.** Moves to the set home coordinates via an optional intermediate point. "Warning: Only execute a G28 when the machine is homed." **G28.1 = "Home axis"** (homing), as in Mach3.
- **G64 [V] UC-MAN.** `G64 D… E… H… L… P… Q…`, with parameters read from the configuration.
- **M6 [V] UC-MAN.** Configurable: ignore, stop and wait for the operator, or run the M6 macro.
- **Comments [V] UC-MAN.** `( )` is used. **`;` is used as the argument separator in math functions**, so `;` as a comment is unsafe [J]. `;` comments are not documented [U].
- **R-arc tolerance [V] UC-MAN, General settings.**
  - An "Arc radius tolerance" setting applies to R-format arcs.
  - If R is too small to define a center, the midpoint is used. An error is raised only if the deviation exceeds R plus the tolerance.
  - **This silently tolerates bad R values. Prefer IJK.**

### 1.8 Marlin (CNC/laser features)

- **Market relevance [J].** Low for mills, but non-zero: MPCNC and LowRider builds on 3D-printer boards, and laser/pen machines.
- **Arcs [V].**
  - G2/G3 require `ARC_SUPPORT`.
  - Planes need `CNC_WORKSPACE_PLANES`.
  - In I/J form, the target "is not error-checked. The arc ends based on the angle of the destination". **There is no radius-mismatch error at all.**
  - Segment length is `MM_PER_ARC_SEGMENT`.
  - Source: https://marlinfw.org/docs/gcode/G002-G003.html
- **G0 [V].** On Cartesian machines G0 is an alias of G1, so a "rapid" uses the feed rate unless a separate G0 feedrate is configured. https://marlinfw.org/docs/gcode/G000-G001.html
- **Modal motion [V].**
  - "Marlin does not implement CNC canned cycles". G80 only cancels the motion mode and needs `GCODE_MOTION_MODES`.
  - Without that option, a coordinates-only line is **not** a move. **Always emit G0/G1/G2/G3 on every motion line for Marlin.**
  - Source: https://marlinfw.org/docs/gcode/G080.html
- **G28 [V].** **G28 = home axes** (moves to endstops). It is not a stored-position return. https://marlinfw.org/docs/gcode/G028.html
- **G61 [V].** **G61 = "restore a saved position"**, not exact stop. **Never emit G61 or G64 for Marlin.** https://marlinfw.org/docs/gcode/G061.html
- **Work coordinates [V].** G53–G59.3 need `CNC_COORDINATE_SYSTEMS`. "Use G53 to use the native machine space (aka Workspace 0)". https://marlinfw.org/docs/gcode/G054-G059.html. **Whether G53 is modal in Marlin is [U]**, and it may persist unlike in RS274.
- **Spindle [V].** M3/M4/M5 need `SPINDLE_FEATURE` or `LASER_FEATURE`. S is in the configured unit (PWM 0–255 by default, percent or RPM). https://marlinfw.org/docs/gcode/M003.html
- **Units [V].** G20 is supported: https://marlinfw.org/docs/gcode/G020.html. The build flag it needs is [U].
- **Comments, checksum, N.** Marlin's host protocol uses `N…*checksum` (RepRap style). The reprap.org page returned HTTP 502, so this is **[U]**.

### 1.9 Smoothieware

- **Market relevance [J].** Low and declining: older Carvey/X-Carve-adjacent boards and laser cutters.
- **Supported codes [V] SMO.** G0–G3, G4, G17–G19, G20/G21, G28, G53–G59, G90/G91, G92, M3/M5.
- **Not listed [V, absence].** G90.1, canned cycles, M6. T*n* "will change the tool".
- **Comments [V] SMO.** Only `;` is documented.
- **Hazards [V] SMO.**
  - G28 means **home** in default mode, and "in CNC/grbl mode this is move to park position, use `$H` to home".
  - G28.2 is the inverse.
  - G30 is a Z probe by default.
  - G3 is described as "not modal".
  - G53: "the directly following G0/G1 will be executed in MCS coordinates", which is not same-line semantics.
- **Practical stance [J].** Do not support Smoothie in v1.

### 1.10 PlanetCNC (TNG)

- **Market relevance [J].** Low to medium. Mk3/Mk4 USB controllers are common in the EU and on some Chinese routers.
- **Codes [U as official].** The cnc.zone index [V] PCNC lists:
  - G00–G03, G17–G19, G20/G21 (also G70/G71).
  - G40, G41/G41.1, G42/G42.1, G43/G43.1/G44/G49.
  - G53, G54–G59.3, G28/G28.1, G30/G30.1, G61, G64.
  - G73, G80–G89, **G90.1/G91.1**, G93/G94, G98/G99.
- **Not verified.** Detailed semantics (comments, `%`, limits) were not checked [U].

### 1.11 MASSO (G3 / Touch)

- **Market relevance [J].** Medium for prosumer routers in Australia, the US and UK (e.g. Sherline / Accu-Pro bundles). Growing.
- **Supported codes [V] MASSO.**
  - G00–G03, G04, G10, G17–G19, G20/G21, G28 ("Return To Machine Home"), G30 ("Move to Parking Position"), G38.x.
  - G40/G41/G42, G53, G54–G59, G54.1, G68/G69.
  - G73, G80, G81, G82, G83, G90/G91, G92, G93/G94/G95, G98/G99.
  - M00–M09, M30, M62–M66, M98/M99.
  - `( )` comments and N.
- **Not listed [V, absence].** **G43/G49, G64, G90.1/G91.1** are absent. A Sherline note says MASSO does not use G43/G49 because the controller tracks tool length itself [U, secondary]: https://www.sherline.com/masso-g-and-m-codes/
- **Unsupported codes.** An "Invalid Gcode" article exists, but its behavior was not read [U].
- **G41 [U].** A forum moderator reports G41 uses P plus wear, and that `G41 D…` was ignored and the move lost: https://forums.masso.com.au/threads/controller-doing-random-things-when-compensation-is-on-and-there-is-a-value-in-the-diameter-wear.5039/

### 1.12 Centroid Acorn / AcornSix / Oak (CNC12)

- **Market relevance [J].** Medium for knee-mill and router retrofits in the US. Acorn is the low-cost board.
- **Code list [V] CEN Ch. 12.**
  - G00–G03, G04, G09, G10, G17–G19, G20/G21, G22/G23, G28/G29/G30.
  - G40/G41/G42, G43/G44/G49, G50/G51, G52, G53, G54–G59, G64 (smoothing), G65, G68/G69.
  - G73, G74, G76, G80–G85, G89, G90/G91, G92, G93/G94, G98/G99, G117–G119.
  - **There is no G90.1/G91.1 and no G61 in the list.** G09 is "Decelerate and Stop".
  - Defaults are marked `*`, including **G20 (inch) as the default** [V].
- **Arc centers [V] CEN §12.3.** I/J/K are "the center point of the arc as incremental values from the start position". A closed 360° circle must use IJK, because "Method 1 [R] will not work".
- **Comments [V] CEN §11.2.12–13.**
  - `;` is an "Internal Comment Identifier".
  - `:` is a "Visible Comment Identifier".
  - **`( )` is not documented as a comment in CNC12.** Parentheses appear only for expression precedence. Whether `( … )` comments are accepted is [U]. Emit `;` comments for Centroid.
- **G28 [V] CEN §12.11.** Goes via an intermediate point "specified in the local coordinate system", so `G90 G28 Z0` first goes to work Z0. Z is sequenced separately (up first, down last).
- **G64 [V] CEN.** `G64 ON|OFF` toggles proprietary smoothing. Bare `G64` only cancels G61-style decel. **This is not LinuxCNC `G64 P`.**
- **M6 [V] CEN §14.** "Changes the tool that is in the spindle by using other custom M-codes" (macro).

### 1.13 Carbide Motion (Shapeoko / Nomad)

This is a sender/firmware combination, not in the original list, but relevant.

- **Market relevance [J].** High among Shapeoko and Nomad users.
- **Supported [V] C3D.** G0–G3, G4, G17–G19, G20/G21, G28, G28.2 (homing), G90/G91, M0/M1/M2/M30, M3/M5, M6 (tool-length-sensor workflow).
- **Accepted but ignored [V] C3D.**
  - **G40, G43, G49, G54–G59**, M7, M9.
  - "care must be taken … not to overwrite" its internal WCS.
  - M30 "may return the machine to the machine origin".
- **Not listed [V, absence].** G53, G91.1, G93/G94, canned cycles.
- **Practical stance [J].** Treat as GRBL 1.1 minus G53, G91.1 and G94. A separate "Carbide Motion" post variant is advisable.

### 1.14 Cross-controller hazard summary

1. **Leftover modal state.** NIST/LC M2/M30 do not reset G20/G21 or G43 [V] NIST, LC-M. Mach3 and Mach4 store the IJ mode in configuration [V] M3-MAN, M4-MAN. Mach4 recommends a safe start block at the start and after every tool change [V] M4-MAN.
2. **G28 semantics diverge. Do not emit G28 in v1.**

   | Controller | What G28 does |
   |---|---|
   | LinuxCNC, GRBL, grblHAL | Return to a stored position, via an intermediate point that has offsets applied [V] LC-G, GR-CMD, GH-REF |
   | Mach4, Centroid | Intermediate point in work coordinates, so `G90 G28 Z0` plunges to work Z0 first [V] M4-MAN, CEN |
   | Marlin, Smoothie (default) | Homing [V] MAR-G028, SMO |
   | MASSO | Return to machine home [V] MASSO |

   Use `G53 G0 Z<safe>` instead, where supported.
3. **G28.1 semantics diverge.** It is "store position" in LinuxCNC and GRBL [V] LC-G, GR-CMD, and "home axes" in Mach3 and UCCNC [V] M3-MAN, UC-MAN. **Never emit it.**
4. **G61 and G64 diverge.** In Marlin, G61 is "restore position" [V]. In Centroid, G64 toggles smoothing [V]. GRBL rejects G64 (not supported, error 20) [V] GR-CMD, GR-IF. **Emit G64 only for LinuxCNC and Mach3/4.**
5. **Arc IJK mode.** Mach3 and Mach4 may be configured absolute [V]. GRBL, grblHAL and FluidNC support only G91.1 [V]. Centroid, UCCNC and MASSO have no G90.1/G91.1 words [V, absence], so emitting G91.1 there may error [U]. **Emit G91.1 only where it is listed.**
6. **Canned cycles.**
   - GRBL 1.1 rejects them with error 20 [V] GR-WIKI, GR-IF.
   - Marlin "does not implement" them [V].
   - Carbide Motion does not list them [V].
   - grblHAL supports G73/G81/G82/G83 in core [V].
   - The safe default is to **expand drilling into G0/G1 moves**. Canned cycles should be an opt-in per controller.
7. **Comment syntax is not universal.**

   | Syntax | Where it works |
   |---|---|
   | `( )` | NIST, LinuxCNC, Mach3, grblHAL, UCCNC, MASSO, ESP32 [V] |
   | `;` | LinuxCNC, grblHAL, Centroid, Smoothie, ESP32 [V] |
   | `//` | Mach3 [V] |

   Centroid does not document `( )`, and UCCNC uses `;` as a function argument separator. **Default to `( )` and avoid `;`. Use a Centroid-specific `;` mode.** Never put `(` inside a comment (nesting is an error) [V] NIST.
8. **R-format arcs.** R arcs near 180° and 360° are numerically unstable [V] NIST, GR-FAQ. UCCNC silently adjusts too-small R [V], and Marlin doesn't check IJ end points [V]. **Emit IJK only.**
9. **TLO.** M6 does not apply TLO in LinuxCNC [V]. Carbide Motion ignores G43 [V]. MASSO has no G43 [V]. GRBL has only G43.1 [V]. **Emit G43 Hn only for LinuxCNC, Mach3/4, Centroid, UCCNC and PlanetCNC, and only when the user enables it.**
10. **G0 is not always rapid.** Marlin aliases G0 to G1 [V].
11. **M30 side effects.** It may return to machine origin in Carbide Motion [V]. Use a safe Z before M30 [J].

---

## C. 2. Safe common subset and preambles

### 2.1 Safe common subset (the default output) [J, built on the facts above]

- **Motion.** G0, G1, G2, G3, IJK center format only, with the I/J/K word for each plane axis always emitted explicitly (even when 0, which avoids GRBL error 35 when an offset is omitted [V] GR-IF).
  - Arcs ≤ 180° per block. Split full circles (GR-FAQ advice [V]; GRBL has no P word [V]).
  - Helical Z is allowed in G17.
  - G18/G19 arcs are only emitted when the profile flag `arcs_xz_yz` is set (all listed controllers document G17–G19 except where noted). Otherwise linearize.
- **Arc accuracy.** Guarantee |r_start − r_end| ≤ 0.001 mm (0.00004 in). That beats the strictest documented limit, NIST/Mach3 0.002 mm [V]. Linearize arcs with r < ~0.05 mm or r > ~5 m (helps with GRBL error 33 [V] GR-IF) [J].
- **Modes.** G17, G20/G21, G90, G94, G54..G59. G91 is never used for toolpaths.
- **Spindle and coolant.** M3 S…, M5, M7/M8, M9. Never M7 and M8 on the same line (grblHAL [V] GH-REF). M4 only on request.
- **Program.** M0 (optional pause), and M30 at the end (also M2).
- **Tool changes.** By default, emit `M5`, a safe-Z retract, `(MSG, …)` or a comment, then `M0`. Emit `T… M6` only when the profile enables it (grblHAL with tool change, LinuxCNC, Mach, UCCNC, Centroid, MASSO, Carbide Motion).
- **Never emitted by default.**
  - G28/G30/G28.1, G92, G10.
  - G41/G42 (CAM computes the compensated path).
  - Canned cycles: drilling is expanded into G0/G1 moves.
  - G64/G61, G43, R-format arcs.
  - Expressions, parameters, O-words, `%`.
  - Block delete `/`, N numbers, checksums.
- **Formatting.**
  - Uppercase.
  - One space between words, or none.
  - Fixed decimals: mm 3 dp (feed 1 dp), inch 4 dp (feed 2 dp).
  - Always a leading digit (`0.5`, not `.5`). No trailing-zero requirement. No exponent notation (NIST number grammar has none [V] NIST §3.3.2.1).
  - `-0.000` normalized to `0.000`.
  - Lines ≤ 70 characters [J; GRBL's limit is undocumented, and the 128-character RX buffer is [V] GR-IF].
  - Comments `( … )` only, with no nested `(` or `)` inside and ASCII only.
  - LF line endings (NIST accepts CR, LF or both [V]).
- **Safe-Z move.** Use `G53 G0 Z<machine_safe>` only on controllers that document G53: GRBL, grblHAL, LinuxCNC, Mach, UCCNC, Centroid, MASSO [V]. Not Carbide Motion (G53 not listed) [V] C3D, and not Marlin or Smoothie (different semantics). Otherwise retract to a work-Z clearance height.
- **Motion words.** Repeat the motion word on every motion line. The modal form is legal per NIST [V], but this protects Marlin [V] and makes hand-editing safer [J].

### 2.2 Per-controller preamble

The order follows the NIST execution order [V] NIST Table 8. Everything goes on its own line(s) so that one rejected word fails visibly.

| Controller | Recommended preamble | Notes |
|---|---|---|
| GRBL 1.1 | `G21` (or `G20`) / `G17 G90 G94` / `G91.1` / `G40` / `G49` / `G54` | G80 is in the motion group and is legal [V] GR-CMD, but optional. **Do not emit** G90.1, G64, G61, G43, G41/42, G28 or M6 (error 20) [V] GR-CMD, GR-IF. |
| grblHAL | Same as GRBL, then `G80` | Add `G43 H<n>` after `M6` only if the tool table is enabled [V] GH-ADD. |
| FluidNC | Same as GRBL 1.1 | [U] until wiki.fluidnc.com is verified. |
| LinuxCNC | `G21` / `G17 G90 G91.1 G94` / `G40 G49 G80` / `G54` / `G64 P<tol> Q<tol>` (optional, e.g. P0.02 Q0.01 mm) | All [V] LC-G, LC-OV. After every `T<n> M6`, emit `G43 H<n>` if TLO is enabled [V] LC-M. |
| Mach3 | `G21` / `G17 G90 G91.1 G94` / `G40 G49 G80` / `G54` / `G64` | **G91.1 is mandatory** [V] M3-MAN. Comments use `( )`. |
| Mach4 | `G00 G90 G17 G54 G40 G49 G80` (the manual's own safe start) + `G21` + `G91.1` + `G94` | Repeat after each tool change [V] M4-MAN. |
| UCCNC | `G17 G90 G94` / `G40 G49 G80` / `G54` | **No G20/G21/G91.1 words**, because units come from configuration [V, absence] UC-MAN. pathcraft must warn the user to match units. Comments use `( )` only. |
| Marlin | `G21` / `G90` / `G17` (if `CNC_WORKSPACE_PLANES`) / `G54` (if `CNC_COORDINATE_SYSTEMS`) | Never G28, G61 or G80-dependent modal motion [V] MAR pages. Treat as experimental. |
| Smoothie | `G21 G90 G17 G54` | Not recommended for v1. |
| PlanetCNC | `G21` / `G17 G90 G91.1 G94` / `G40 G49 G80` / `G54` | [U] semantics. |
| MASSO | `G21` / `G17 G90 G94` / `G40 G80` / `G54` | **No G43/G49 or G91.1** [V, absence] MASSO. |
| Centroid | `G21` (important: **the default is G20** [V] CEN) / `G17 G90 G94` / `G40 G49 G80` / `G54` | **No G91.1** (IJK is always incremental [V] CEN). Comments use `;`. Do not emit `G64 P`. |
| Carbide Motion | `G21` / `G17 G90` | G40, G43, G49 and G54–G59 are ignored [V] C3D. Avoid G53. |

Postamble [J]: `M5`, `M9`, a safe-Z retract (G53 where valid), an optional XY park via work-coordinate G0 (never G28), then `M30`.

---

## C. 3. Recommended v1 controller list [J]

1. **GRBL 1.1 ("grbl").** The largest installed base. Its strict subset defines the safe common subset, and its error-20 behaviour means unsupported output fails loudly [V] GR-IF.
2. **grblHAL.** The GRBL dialect plus optional G73/G81–G83, G43 and M6 [V] GH-ADD. It is cheap to add as a profile over GRBL with feature flags (`canned_cycles`, `tool_table`, `tool_change`).
3. **LinuxCNC.** The reference RS274NGC semantics with complete public docs (LC-*). It is ideal for validating the parser and the preamble, and it covers G64 P/Q, G43 and the full canned cycles.
4. **"Generic RS274 / Mach3-Mach4"** (one profile with a Mach3/Mach4 switch). This covers Mach3/4 and, approximately, PlanetCNC. The key differences are documented ([V] M3-MAN, M4-MAN): G91.1 is mandatory and G28.1 differs.
5. **FluidNC.** Include it as an alias of the GRBL profile, marked "beta", until wiki.fluidnc.com is reachable and checked.

**Defer to v1.x:**
- UCCNC: no unit words, `;` caveat.
- Centroid: `;` comments, inch default, no G91.1.
- MASSO: no G43, no G91.1.
- Carbide Motion: ignored WCS and G43.

Each is a small delta profile off the safe subset once someone tests on hardware.

**Do not target:** Marlin and Smoothie. Their G28, G61, G53 and modal-motion semantics are incompatible [V] MAR, SMO. At most, offer an "experimental Marlin CNC" profile later.

**Reasoning [J].** Three dialect families cover essentially all desktop mills in 2026:
- GRBL-family firmware (GRBL, grblHAL, FluidNC, Carbide Motion);
- RS274NGC proper (LinuxCNC);
- Windows/PC controllers (Mach, UCCNC, PlanetCNC).

v1 needs one strong representative of each, plus grblHAL because it is where the GRBL ecosystem is going. Profiles should be data-driven: feature flags plus a preamble template. Each new controller is then a config file, not new code.

---

## C. 4. Parser specification (read back pathcraft output plus typical hand edits)

### 4.1 Lexical layer

- **Encoding.** ASCII. Accept UTF-8 only inside comments.
- **Line endings.** CR, LF or CRLF [V] NIST §3.3.
- **Line length.** Warn above 256 characters (NIST/LC [V]). Warn above a profile limit, e.g. 70 for GRBL-family [J].
- **Whitespace.** Spaces and tabs are ignored outside comments, even inside numbers (`x +0. 12 34`) [V] NIST §3.3. *Strict mode* rejects whitespace inside numbers; it is legal but suspicious [J].
- **Case.** Case-insensitive outside comments [V].
- **Blank lines** are ignored [V].
- **Block delete.** A leading `/` is accepted. Default: treat the line as executed and flag a warning [J] (the NIST default switch is off, so the line executes [V] NIST §2.2.2).
- **Program markers.** `%` lines follow the NIST rule: the opening `%` must have a closing one, and content after the second `%` is ignored [V] NIST §3.1. Also accept Mach-style "a line starting with `%` is a comment" as a warning [V] M3-MAN.
- **Line numbers.** `N` must come first after `/`. Accept up to 7 digits (GRBL range 1–9,999,999 [V] GR-IF) and `N<int>.<int>` (LinuxCNC [V] LC-OV). Warn above 5 digits (NIST [V]). N is not a word, and duplicates are allowed [V] NIST §3.3.1.
- **Comments.**
  - `( … )`: an unclosed `(` at end of line is an error, and a `(` nested inside a comment is an error [V] NIST §3.3.4.
  - `;` runs to the end of the line [V] LC-OV, except inside parentheses [V] LC-OV.
  - `(MSG, …)` is surfaced as a message [V] NIST.
  - Optional dialects: `//` (Mach3 [V]) and `:` (Centroid visible comment [V]).
  - Comments are preserved in the AST for round-tripping.
- **Numbers.** `[+-]? digits* ('.' digits*)?` with at least one digit. No exponent [V] NIST §3.3.2.1. Parse with a decimal-exact parser (or f64, keeping the source text), keeping ~17 significant digits [V].
- **Integer-valued words.** G, M, T, H, D, P-for-G10, L and N: values within 1e-4 of an integer are treated as integers [V] LC-OV. G and M take a single decimal digit (G91.1, G38.2, G59.3).
- **Words.** A letter followed by a real value [V] NIST §3.3.2. Letters accepted: A B C D F G H I J K L M N P Q R S T X Y Z, plus U V W as an unsupported-axis warning.
- **Unsupported constructs.** `#`, `[`, `O` (expressions, parameters, O-words) produce an **error "unsupported construct"** in v1. pathcraft never emits them, and silently mis-reading them is unsafe [J].
- **Checksums.** A trailing `*<int>` (RepRap host protocol, [U]) is accepted and verified in a "marlin" read mode. Otherwise it is an error [J].

### 4.2 Modal groups to model (NIST Table 4 [V], with LinuxCNC/GRBL additions [V] LC-OV, GR-CMD)

| Group | Members | Default (pathcraft read-back assumption) |
|---|---|---|
| G0 (non-modal) | G4, G10, G28, G28.1, G30, G30.1, G53, G92, G92.1, G92.2, G92.3 | — |
| G1 motion | G0, G1, G2, G3, G38.2–G38.5, G73, G80, G81–G89 | G0 (GRBL [V]) or G1 after M2 (NIST [V]). The file must set it before use. |
| G2 plane | G17, G18, G19 | G17 |
| G3 distance | G90, G91 | G90 |
| G4 arc distance | G90.1, G91.1 | G91.1 (LC [V]). Warn if a file uses arcs without declaring it. |
| G5 feed mode | G93, G94, G95 | G94 |
| G6 units | G20, G21 | **No safe default.** Warn if motion appears before G20/G21 (Centroid default inch, GRBL default mm [V]). |
| G7 cutter comp | G40, G41, G42, G41.1, G42.1 | G40 |
| G8 tool length | G43, G43.1, G43.2, G49 | G49 |
| G10 return mode | G98, G99 | G98 |
| G12 coordinate system | G54–G59, G59.1–G59.3 | G54 |
| G13 path control | G61, G61.1, G64 | Unknown (controller config) |
| M4 stopping | M0, M1, M2, M30, M60 | — |
| M6 tool change | M6 | — |
| M7 spindle | M3, M4, M5 | M5 |
| M8 coolant | M7, M8, M9 | M9. M7 and M8 may both be active [V] NIST, but **pathcraft rejects them on the same line** (grblHAL [V]). |
| M9 overrides | M48, M49 | M48 |

The reader keeps a state struct of these groups plus F, S, T, the current position, the WCS index, the last tool and the active H. Hand-edits are interpreted per controller profile, so a profile can mark a code "unsupported", which gives an error.

### 4.3 Per-line semantics

1. **Order.** Words may appear in any order [V] NIST §3.3.6. Execute in NIST Table 8 order [V] NIST §3.8:
   1. comment
   2. G93/G94
   3. F
   4. S
   5. T
   6. M6
   7. M3/M4/M5
   8. M7/M8/M9
   9. M48/M49
   10. G4
   11. plane
   12. units
   13. G40–G42
   14. G43/G49
   15. WCS
   16. G61/G64
   17. G90/G91
   18. G98/G99
   19. G28/G30/G10/G92
   20. motion (G53 modifier applies)
   21. M0/M1/M2/M30

   Note that **G20/G21 on the same line as coordinates takes effect before the motion.**
2. **Modal motion.** A line with axis words and no motion G uses the current motion mode [V] NIST §3.3.7. Read this as a warning-free implicit G1/G0, but flag it in "marlin" mode [V] MAR-G080.
3. **Axis words while G80 is active** are an error, unless a group 0 axis-using code is present [V] LC-G, NIST.
4. **Group 0 plus group 1** on one line, both using axis words, is an error [V] NIST §3.4.
5. **G53** applies to its line only, needs G0 or G1, and is an error with G41/G42 active [V] LC-G.
6. **G2/G3.**
   - The plane determines the axis and offset pairs: G17 → X Y with I J; G18 → X Z with I K; G19 → Y Z with J K [V] NIST.
   - Center format errors [V] NIST, LC-G:
     - both in-plane offsets missing;
     - an offset for an axis outside the plane (warning);
     - **radius mismatch above the profile tolerance**. Default 0.002 mm / 0.0002 in (NIST [V]). LinuxCNC mode uses LC-G's "(.05 inch/.5 mm) OR ((.0005 inch/.005mm) AND .1% of radius)" [V].
   - Also error if G90.1 is active and an offset is missing [V] LC-G.
   - R format errors: both plane axes omitted, or end point equal to start point [V] NIST. Warn when the sweep is within 165–195° or above 345° [V] NIST.
   - P word: integer turns. GRBL profile gives an error [V] GR-WIKI.
   - Zero radius is an error [J].
7. **G93** with G1/G2/G3 and no F is an error [V] LC-G. A switch to G94 without F is an error per LinuxCNC [V] LC-G (lenient mode: warning).
8. **Feed.** A feed move with F = 0 or F never set is an error [J; GRBL behaviour for this is [U]].
9. **Repeated letters** on one line (other than G/M per group rules) are an error [V] NIST §3.3.5. More than 4 M words is an error [V].
10. **G41/G42** while compensation is already on is an error. G41/G42 in G19 is an error. An arc directly after G40 is an error [V] LC-G. Warn in all non-LinuxCNC profiles.
11. **G28/G30** with G41/G42 active is an error [V] LC-G. In all profiles, emit a hazard warning that semantics differ by controller (§1.14).
12. **M2/M30** apply the NIST reset list [V] NIST §3.6.1. Lines after the program end are ignored with a warning [V] NIST §3.1.
13. **Unknown G/M codes** for the selected profile are an **error**, never a silent skip. This mirrors GRBL error 20 [V] GR-IF.
14. **Coordinates.** Track absolute vs work coordinates. Under G91, axis words are increments; under G91.1, I/J/K are offsets from the start; under G90.1, they are absolute.

### 4.4 Errors and warnings to raise (a minimal catalogue)

| Code | Condition | Source |
|---|---|---|
| E-PAREN | `(` not closed by end of line, or `(` nested inside a comment | NIST §3.3.4 |
| E-PERCENT | Opening `%` without a closing `%` | NIST §3.1 |
| E-NUM | Malformed number: no digits, two decimal points | NIST §3.3.2.1 |
| E-WORD | Unknown letter, or letter without a value | NIST §3.3 |
| E-DUPWORD | Same letter twice; two G codes from one modal group; two M codes from one group; more than 4 M words | NIST §3.3.5; GRBL err 21 |
| E-UNSUPPORTED | Code unsupported by the active profile | GR-IF err 20 |
| E-G0G1 | Group 0 and group 1 on the same line, both using axis words | NIST §3.4 |
| E-G80AXIS | Axis words while G80 is active | LC-G |
| E-ARC-NOOFFSET | Missing in-plane I/J/K (or both under G90.1) | NIST; LC-G; GRBL err 35 |
| E-ARC-RADIUS | Radius mismatch above tolerance | NIST §3.5.3.2; LC-G |
| E-ARC-R | R arc with no in-plane end point, or end = start | NIST §3.5.3.1 |
| E-ARC-P | P word on G2/G3 under the GRBL profile | GR-WIKI |
| E-INVTIME-F | G93 motion without F | LC-G |
| E-G53 | G53 without G0/G1, or with comp on | LC-G |
| E-COMP | G41/G42 errors | LC-G |
| E-UNITS-MID | G20/G21 changed after motion (configurable) | [J] |
| E-CONSTRUCT | `#`, `[ ]`, O-words in v1 | [J] |
| W-NOUNITS | Motion before any G20/G21 | [J]; CEN/GR-CMD defaults differ |
| W-NOARCMODE | Arcs before G90.1/G91.1 on a Mach profile | M3-MAN, M4-MAN |
| W-G28 | G28/G30/G28.1 present | §1.14 |
| W-RARC | R-format arc near 180° or 360° | NIST |
| W-LONGLINE | Line longer than the profile limit (256 NIST) | NIST; GR-IF err 11 |
| W-NDIGITS | N with more than 5 digits | NIST §3.3.1 |
| W-AFTEREND | Content after M2/M30 or after the second `%` | NIST §3.1 |
| W-BLOCKDEL | `/` lines present | NIST §2.2.2 |
| W-M7M8 | M7 and M8 on one line | GH-REF |

### 4.5 Round-trip requirement

The reader must parse every line pathcraft emits for every v1 profile with zero errors and zero warnings except W-G28 (never emitted). A golden test should run post → parse → re-simulate and compare positions within 1e-6 [J].

---

## C. Open items / unverified

- FluidNC current G/M list and M6/ATC behaviour (wiki.fluidnc.com unreachable).
- GRBL 1.1:
  - documented line-length number;
  - documented arc radius threshold;
  - documented `;` comment support (gnea wiki);
  - M6 behaviour, which is only known from forums.
- grblHAL support for G90.1 and `G64 P`.
- Mach4 comment syntax (`;`) and line limit.
- UCCNC current version (manual covers 1.2113): G20/G21 support and `;` comments.
- Centroid acceptance of `( )` comments.
- MASSO "Invalid Gcode" behaviour (error vs skip).
- PlanetCNC official status of cnc.zone.
- Marlin G53 modality and N/`*` checksum protocol (reprap.org returned 502).
- All market-share statements are [J] estimates. No market data source was consulted.
- **Multi-axis (not researched in Phase 1; needed before M6, open question D22).** Which v1
  controllers drive a rotary axis, and how: axis words, wrap/rollover behaviour, `G93`
  inverse-time feed, TCP modes. The claim that GRBL 1.1 drives only X, Y and Z is unverified.
  Also open: 4th-axis inverse kinematics and singularity handling, wrapped-toolpath methods, and
  tri-dexel comparison against the part.

---

# Part D — Candidate Rust crates (licenses verified from files)


## D. Method

- **Declared license and version.** Taken from the crates.io API (`/api/v1/crates/<name>`, field `versions[].license` for the max stable version). I also read the `license` field in the `Cargo.toml` inside the published `.crate` tarball (from `static.crates.io`). The two agreed for every crate.
- **License files.** I read the LICENSE*/COPYING* files inside the published `.crate` tarball, and the repo-root file at `https://raw.githubusercontent.com/<owner>/<repo>/HEAD/<file>`. A script classified each text (Apache-2.0 / MIT / BSD / BSL / MPL / GPL / LGPL markers). Anything unusual I read by hand.
- **Maintenance.** From the GitHub API: open issues and PRs counted together, last push, stars, archived flag.
- **wasm32 and C/C++ code.** I built a scratch crate with every core (L0–L5) candidate and ran `cargo check --target wasm32-unknown-unknown` (rustc/cargo 1.99). Then I ran `cargo tree -i cc/cmake/bindgen/cxx/pkg-config` on both the core graph and a separate UI/infra graph. I also aggregated every transitive license with `cargo metadata`.
- **Not read.** No source code of copyleft CAM or firmware projects. The step-conformance README mentions "camcraft"; I did not open it.

Legend:
- **OK**: license file read, and it matches the declaration.
- **OK (repo)**: no license file in the crate tarball; repo-root file read and it matches.
- **UNVERIFIED**: no license file could be fetched.

## D. Summary table

| crate | purpose | version (date) | license verified | license file URL(s) read | wasm32 | risk |
|---|---|---|---|---|---|---|
| cavalier_contours | 2D polyline (with arcs) offset / boolean | 0.9.0 (2026-08-20) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/jbuckmccready/cavalier_contours/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles (checked) | low; single maintainer, 9 open |
| i_overlay | 2D polygon boolean, buffering, outline (offset) | 9.1.0 (2026-10-14) | MIT OR Apache-2.0, OK (repo); deps i_float/i_shape MIT, OK (tarball) | https://raw.githubusercontent.com/iShape-Rust/iOverlay/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles (rayon optional) | low; 1 open, very active; 132 releases (API churn) |
| geo | geometry algorithms | 0.33.1 (2026-04-20) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/georust/geo/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles with `default-features=false` | med: pins `i_overlay >=4.5.1,<4.6` (duplicate i_overlay if you also use 9.x); optional `proj` feature is C |
| geo-types | geometry primitives | 0.7.20 (2026-08-02) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE-MIT/APACHE; repo same as geo | compiles | low |
| geo-clipper / clipper-sys | Clipper1 wrapper | 0.9.0 / 0.8.0 (2025-02-08) | ISC, OK (tarball + repo); bundled clipper.cpp header says BSL-1.0 | https://raw.githubusercontent.com/lelongg/geo-clipper/HEAD/LICENSE.txt , https://raw.githubusercontent.com/lelongg/clipper-sys/HEAD/LICENSE.txt | NO: C++ via cc + bindgen | high: not pure Rust, stale since 2025-02 |
| geo-offset | offset on geo-clipper | 0.4.0 (2025-02-08) | ISC declared; no license file in tarball or repo: **UNVERIFIED** | none found | NO (via clipper-sys) | high, reject |
| clipper2-rust | pure-Rust Clipper2 port (boolean, offset, rect clip, Minkowski) | 1.2.0 (2026-09-18) | BSL-1.0, OK (tarball + repo) | https://raw.githubusercontent.com/larsbrubaker/clipper2-rust/HEAD/LICENSE | compiles (only dep num-traits) | med: crate created 2026-02, AI-assisted port, 1 maintainer (MatterHackers), 28 stars; claims 463 tests matching C++ |
| clipper2 (+ clipper2c-sys) | Clipper2 C++ wrapper | 0.6.0 (2026-05-06) | MIT OR Apache-2.0, OK (repo); clipper2c-sys same, ships clipper2c/LICENSE | https://raw.githubusercontent.com/tirithen/clipper2/HEAD/LICENSE-MIT.md , .../LICENSE-APACHE.md ; https://raw.githubusercontent.com/tirithen/clipper2c-sys/HEAD/LICENSE-MIT.md | NO: C++ (cc) | high for core: not pure Rust |
| clipper2-sys | another C++ binding | 1.0.0 (2026-03-29) | MIT, OK (tarball) | tarball LICENSE | NO: cxx | reject (51 recent downloads) |
| kurbo | Bezier, arcs, offset, flattening | 0.13.1 (2026-05-13) | Apache-2.0 OR MIT, OK (tarball + repo) | https://raw.githubusercontent.com/linebender/kurbo/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low (Linebender org) |
| lyon_path / lyon_geom / lyon_tessellation | path model, curve math, tessellation | 1.0.19 / 1.0.20 / 1.0.23 (2026-03 to 2026-10) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/nical/lyon/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low; effectively single maintainer (nical) |
| robust | exact geometric predicates | 1.2.0 (2025-05-10) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE-MIT/APACHE | compiles | low; stable, finished |
| spade | Delaunay / CDT | 2.15.1 (2026-03-24) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/Stoeoef/spade/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low; single maintainer |
| earcutr | ear-clipping triangulation | 0.5.0 (2025-05-29) | ISC, OK (tarball) | tarball LICENSE (Mapbox ISC) | pure Rust | low; superseded by `earcut` |
| earcut (georust) | ear-clipping triangulation | 0.4.11 (2026-07-26) | MIT OR Apache-2.0, OK (tarball; also ships LICENSE-ISC for the Mapbox origin) | tarball LICENSE-MIT/APACHE/ISC | compiles | low; older 0.4.5 declared "ISC" |
| rstar | R*-tree | 0.13.0 (2026-05-24) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/georust/rstar/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low |
| glam | f32/f64 vector math | 0.34.1 (2026-10-06) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/bitshifter/glam-rs/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | low; single main maintainer, frequent 0.x breaks |
| nalgebra | linear algebra | 0.35.0 (2026-05-24) | Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/dimforge/nalgebra/HEAD/LICENSE | compiles | low/med: heavy, 435 open, slow compiles |
| approx | float comparison | 0.5.1 (2022-01-23) | Apache-2.0, OK (tarball) | tarball LICENSE | compiles | low; finished/stale |
| ordered-float | total-order floats | 5.5.0 (2026-08-21) | MIT, OK (tarball) | tarball LICENSE-MIT | compiles | low |
| parry3d / parry3d-f64 | collision, distance, BVH, mesh queries | 0.31.1 (2026-09-18) | Apache-2.0, OK (repo) | https://raw.githubusercontent.com/dimforge/parry/HEAD/LICENSE | compiles (f64 checked) | med: big dep tree, frequent breaking releases, 58 open |
| stl_io | STL read/write | 0.11.0 (2026-03-15) | MIT, OK (tarball + repo) | https://raw.githubusercontent.com/hmeyer/stl_io/HEAD/LICENSE | compiles (zero deps) | low; single maintainer |
| tobj | OBJ loader | 4.0.5 (2026-08-02) | MIT, OK (tarball) | tarball LICENSE.md | pure Rust | low (likely not needed) |
| bvh | BVH | 0.13.0 (2026-10-12) | MIT, OK (tarball + repo) | https://raw.githubusercontent.com/svenstaro/bvh/HEAD/LICENSE | compiles with `default-features=false, features=["std"]` | low |
| obvhs | fast BVH (CWBVH) | 0.4.0 (2026-10-05) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/DGriffin91/obvhs/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | med: f32/glam only, single maintainer |
| meshopt | meshoptimizer bindings | 0.7.0 (2026-10-17) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/gwihlidal/meshopt-rs/HEAD/LICENSE-MIT , .../LICENSE-APACHE | NO for pure Rust: C++ via cc + bindgen | reject for core |
| truck-stepio / -meshalgo / -modeling (+ geometry, topology, polymesh) | STEP to B-rep to mesh | 0.3.0 / 0.4.0 / 0.6.0 (all 2024-09-20) | Apache-2.0, OK (repo) | https://raw.githubusercontent.com/ricosjp/truck/HEAD/LICENSE | compiles (topology needs rayon; vtk is non-wasm only) | **high**: no release in 2 years while master moves (#135); real-file failures (below); meshalgo default `vtk` feature pulls C liblzma on native |
| ruststep | STEP Part 21 parser and EXPRESS codegen | 0.4.0 (2024-09-20) | Apache-2.0, OK (repo) | https://raw.githubusercontent.com/ricosjp/ruststep/HEAD/LICENSE | compiles | med: repo last push 2025-03 |
| step-io | new STEP Part 21 reader | 0.3.0 (2026-10-21) | MIT OR Apache-2.0, OK (tarball + repo) | https://raw.githubusercontent.com/elgar328/step-io/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles | high maturity risk: created 2026-04, 4 stars |
| iso-10303 | EXPRESS codegen and STEP parser | 0.5.0 (2021-05-28) | MIT declared; no license file in tarball; no LICENSE found at repo root: **UNVERIFIED** | none | n/a | reject: abandoned, unverified |
| foxtrot (crates.io name) | **not** the Formlabs STEP viewer: the crate is a Bevy game template | 0.1.0 (2025-05-28) | MIT OR Apache-2.0 OR CC0-1.0 (no file in tarball) | n/a | n/a | wrong crate |
| Formlabs/foxtrot (repo, unpublished) | STEP to mesh viewer | git only | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/Formlabs/foxtrot/HEAD/LICENSE-MIT , .../LICENSE-APACHE | (has a web demo) | high: last push 2022-09, 18 open, unmaintained |
| opencascade / opencascade-sys | OCCT bindings | 0.3.0 (2026-08-24) | **LGPL-2.1**, OK (repo file is LGPL-2.1) | https://raw.githubusercontent.com/bschwind/opencascade-rs/HEAD/LICENSE | NO: C++ (cmake, cxx, occt-sys) | **REJECT**: the Rust binding itself is LGPL-2.1, not only OCCT |
| ogeom (found while checking STEP readers) | pure-Rust B-rep kernel and STEP reader | 0.11.5 (2026-10-19) | crates.io and tarball say MIT OR Apache-2.0 (tarball has LICENSE-MIT/APACHE), but **repo HEAD is LGPL-2.1-only** (COPYING; README: "derivative work of Open CASCADE") | https://raw.githubusercontent.com/gilbertorconde/ogeom-rs/HEAD/COPYING ; README | n/a | **REJECT**: license conflict |
| brepkit (found) | B-rep kernel | n/a | AGPL-3.0 (GitHub API) | not fetched | n/a | **REJECT** |
| dxf | DXF read/write | 0.6.2 (2026-10-03) | MIT, OK (tarball + repo) | https://raw.githubusercontent.com/ixmilia/dxf-rs/HEAD/LICENSE.txt | compiles **only if the app enables `uuid` feature `js`** on wasm | low/med; pulls chrono, image(bmp), uuid |
| usvg | SVG parse and simplify | 0.48.1 (2026-08-02) | Apache-2.0 OR MIT, OK (tarball + repo) | https://raw.githubusercontent.com/linebender/resvg/HEAD/LICENSE-MIT , .../LICENSE-APACHE | compiles with `default-features=false` | low; use no-default to avoid system fonts and memmap |
| svgtypes | SVG path/attribute parsing | 0.16.1 (2026-01-09) | Apache-2.0 OR MIT, OK (tarball) | tarball LICENSE-MIT/APACHE | compiles | low |
| ttf-parser | font outlines | 0.25.1 (2024-11-29) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE-MIT/APACHE | compiles | low; Harfbuzz org moving to skrifa |
| rustybuzz | text shaping | 0.20.1 (2024-11-12) | MIT, OK (tarball) | tarball LICENSE | pure Rust | **repo ARCHIVED**; use `harfrust` 0.15.0 (MIT, 2026-10-22; compiles on wasm) |
| hershey (codeberg kicad-rs) | Hershey .jhf parser (no font data) | 0.1.2 (2025-03-26) | Apache-2.0 OR LGPL-3.0, OK (tarball has both texts; choose Apache) | tarball LICENSE-Apache-2.0, LICENSE-LGPL-3.0 | pure Rust | low; tiny, easy to replace |
| Hershey font data | single-line engraving fonts | kamalmostafa/hershey-fonts | .jhf data: custom permissive notice (any use, keep attribution, do not ship NTIS format). Repo tools are **GPL-2** | https://raw.githubusercontent.com/kamalmostafa/hershey-fonts/HEAD/COPYING | data only | take only the .jhf files and notice, never the repo's code |
| egui / eframe / egui-wgpu | GUI | 0.37.0 (2026-10-15) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/emilk/egui/HEAD/LICENSE-MIT , .../LICENSE-APACHE | web supported (not compile-checked) | low; note `epaint_default_fonts` is OFL-1.1 + Ubuntu-font-1.0 |
| egui_plot | plots | 0.38.0 (2026-10-19) | MIT OR Apache-2.0, OK (repo) | https://raw.githubusercontent.com/emilk/egui_plot/HEAD/LICENSE-MIT , .../LICENSE-APACHE | yes | low |
| wgpu | GPU | 30.0.1 (2026-08-22) | MIT OR Apache-2.0, OK (tarball) | tarball LICENSE.MIT/.APACHE | yes (WebGPU/WebGL) | low; 1305 open (large project) |
| rfd | file dialogs | 0.17.2 (2026-01-12) | MIT, OK (tarball) | tarball LICENSE | yes (web picker) | low; Linux default xdg-portal + wayland (wayland-backend builds a C shim via cc; app shell only) |
| three-d | 3D renderer | 0.19.0 (2026-04-17) | MIT, OK (tarball) | tarball LICENSE | yes | not needed if egui+wgpu |
| clap | CLI | 4.6.7 (2026-09-14) | MIT OR Apache-2.0, OK | tarball | n/a | low |
| serde / serde_json | serialization | 1.0.229 / 1.0.154 | MIT OR Apache-2.0, OK | tarball | compiles | low |
| schemars | JSON Schema | 1.2.3 (2026-10-12) | MIT, OK (tarball) | tarball LICENSE | compiles | low; 122 open |
| thiserror / anyhow | errors | 2.0.21 / 1.0.104 | MIT OR Apache-2.0, OK | tarball | compiles | low |
| tracing | logging | 0.1.44 (2025-12-18) | MIT, OK (tarball) | tarball LICENSE | compiles | low |
| rayon | parallelism | 1.12.0 (2026-04-14) | MIT OR Apache-2.0, OK | tarball | compiles; sequential on wasm unless wasm-bindgen-rayon (Apache-2.0) | low |
| indexmap | ordered map | 2.14.2 (2026-09-05) | Apache-2.0 OR MIT, OK | tarball | compiles | low |
| rmcp | official MCP Rust SDK | 3.7.0 (2026-10-22) | Cargo: Apache-2.0. LICENSE file says MIT-to-Apache **transition**: unrelicensed contributions stay MIT. Both permissive | https://raw.githubusercontent.com/modelcontextprotocol/rust-sdk/HEAD/LICENSE | not needed (host only) | low/med: fast-moving (69 versions); auth features pull jsonwebtoken+aws_lc_rs (C), so avoid them |
| rust-mcp-sdk | alternative MCP SDK | 2.0.0 (2026-08-27) | MIT (crates.io only): **UNVERIFIED file** | not fetched | n/a | fallback only |
| tokio | async runtime | 1.54.1 (2026-10-21) | MIT, OK (tarball) | tarball LICENSE | host only | low |
| png | PNG | 0.18.1 (2026-02-14) | MIT OR Apache-2.0, OK | tarball | compiles | low |
| image | images | 0.25.10 (2026-03-10) | MIT OR Apache-2.0, OK | tarball | yes with `default-features=false` | med with defaults (optional dav1d is C; use features=["png"]) |
| tiny-skia | 2D raster (previews, height maps) | 0.12.0 (2026-02-02) | BSD-3-Clause, OK (tarball + repo) | https://raw.githubusercontent.com/linebender/tiny-skia/HEAD/LICENSE | compiles | low |
| insta / proptest / criterion | tests and benches | 1.49.0 / 1.12.0 / 0.8.2 | Apache-2.0 / MIT OR Apache-2.0 / Apache-2.0 OR MIT, OK (tarball) | tarball | dev only | low |
| cargo-deny / cargo-about | license and advisory tooling | 0.20.2 / 0.9.2 | MIT OR Apache-2.0, OK (tarball) | tarball | tool | low |
| serialport | serial sender | 4.10.1 (2026-09-08) | **MPL-2.0**, OK (tarball + repo) | https://raw.githubusercontent.com/serialport/serialport-rs/HEAD/LICENSE.txt | no | med: MPL file-level copyleft (fine unmodified, keep in a separate optional crate); default `libudev` links system libudev (LGPL, dynamic) via pkg-config, so disable it; pulls `unescaper` (MIT OR GPL-3.0, choose MIT) |

## D. Transitive license audit (`cargo metadata` over scratch graphs)

- **Core graph (281 crates on wasm32; all core candidates above).** All permissive: MIT and/or Apache-2.0, plus Zlib, BSD-2/3, BSL-1.0, ISC, Unicode-3.0, Unlicense OR MIT, and `r-efi` (MIT OR Apache-2.0 OR LGPL-2.1+, so choose MIT).
  - **Native C code:** only `lzma-sys` (via `truck-meshalgo` default `vtk` → vtkio → xz2). Use `default-features = false, features = ["tessellation", "analyzers", "filters"]`.
  - `rdst` (via obvhs) lists jemalloc and criterion only under custom cfgs (`tuning`/`bench`). They are inactive.
- **UI/infra graph (egui, eframe, wgpu, rfd, clap, rmcp, tokio, image, serialport).** Non-trivial entries:
  - `epaint_default_fonts`: OFL-1.1 AND Ubuntu-font-1.0.
  - `self_cell`: Apache-2.0 OR GPL-2.0.
  - `unescaper`: MIT OR GPL-3.0.
  - `serialport`: MPL-2.0.
  - `clipboard-win`: BSL-1.0.
  - `libloading`: ISC.
  - Unicode-3.0 (icu_*).

  The cargo-deny allowlist must include OFL-1.1, Ubuntu-font-1.0 (or disable eframe `default_fonts`), and MPL-2.0 if serialport ships. The OR-GPL crates resolve to their permissive option automatically.

## D. Per-crate notes

**2D offsetting / boolean (the core CAM choice)**
- **cavalier_contours.** The only mature pure-Rust library that offsets polylines *with arc segments* (bulge) natively. That matters for G2/G3 output and for pocketing without polygonising. Pure Rust; deps are ahash (no-rng), smallvec, static_aabb2d_index, num-traits. Active (push 2026-10-21). One maintainer.
- **i_overlay.** Robust integer-snapped booleans plus outline/buffer. Very active with a fast major-version cadence (9.x), so pin it. `geo` 0.33 internally pins i_overlay 4.5.x, so using both means two copies.
- **clipper2-rust.** BSL-1.0 is permissive. The port claims full parity with Clipper2 C++, ported with Claude by MatterHackers. It is young (Feb 2026) and has one main maintainer. A good candidate as a second offset engine or for differential testing against cavalier_contours.
- **geo-clipper / clipper2 / clipper2-sys.** All compile C++ (cc / cxx). They break the pure-Rust rule and wasm32-unknown-unknown without emscripten. Reject for L0–L5.

**STEP import (truck)**
- **Released vs master.** Released truck crates are from 2024-09-20. The repo is active (push 2026-10-19), but issue #135 asks for a release because boolean panics and hangs are fixed only on master.
- **Real-world file problems** (issue titles/bodies read via GitHub API):
  - #136: Fusion 360 STEP products fail to load, because `description` is treated as required when ISO 10303-41 makes it OPTIONAL.
  - #133: an edge that fails conversion is dropped with only `eprintln`, and later edges get misnumbered. Faces silently get the wrong edges and the result is still `Ok`.
  - #123/#128: panic "tolerance must be no less than 1e-6" (NaN) when axis ∥ ref_direction.
  - #91: shapeops not implemented for stepio types.
- **Independent benchmark.** The step-conformance project (github.com/dan335/step-conformance, README read, 2026-10-12) scores shop parts as:

  | reader | shop parts passed |
  |---|---|
  | OpenCascade | 28/28 |
  | truck master | 23/28 |
  | truck released | 21/28 |

  Released truck also "ignores assembly placements". **Conclusion:** truck is usable for a best-effort import of simple AP203/AP214 parts. It is not reliable for production files. Plan for a git pin or fork, `catch_unwind` around import, and validation (face count, bounding box) before trusting results. STL import is the safe M0 path.
- **ogeom.** Licensing trap: the published 0.11.5 tarball says MIT/Apache, but the repo now declares LGPL-2.1-only as an OCCT derivative. Do not use.
- **brepkit.** AGPL. Do not use.
- **opencascade-rs.** The bindings themselves are LGPL-2.1 and need C++ OCCT. Rejected on both counts.

**Text / engraving**
- **Shaping.** rustybuzz is archived; use `harfrust` (MIT) plus `ttf-parser` (or skrifa, MIT OR Apache-2.0) for outline fonts.
- **Single-line fonts.** Use the original Hershey .jhf data under its permissive notice (keep the attribution text). Do not copy code from the kamalmostafa repo (GPL-2). The `hershey` parser crate is dual Apache/LGPL (pick Apache), and a .jhf parser is roughly 100 lines to write in-house.

**UI**
- egui, eframe, egui-wgpu, egui_plot and wgpu are mature, permissive and web-capable.
- rfd works natively and on web. On Linux it uses xdg-portal by default, with no GTK.
- Disable eframe `default_fonts` only if OFL/Ubuntu-font licenses are unwanted (both are permissive font licenses).

**MCP**
- rmcp is the official SDK, very active, with a tokio dependency. Use features `server` and `transport-io` only. Avoid `auth`, which pulls aws-lc-rs (C).

**Serial**
- serialport is MPL-2.0 (borderline per policy). Keep it in a separate optional sender crate, unmodified, with default features off (`libudev` off).

## D. wasm32 compile check result

`cargo check --target wasm32-unknown-unknown` **succeeded**. The dependency set:

```
cavalier_contours, i_overlay, geo (no-default + earcut, spade), geo-types, kurbo, lyon_geom, lyon_path,
robust, spade, earcut, rstar, clipper2-rust, glam, nalgebra, approx, ordered-float, parry3d-f64,
stl_io, bvh (no-default + std), obvhs, truck-stepio, truck-meshalgo, truck-modeling, step-io, dxf,
usvg (no-default), svgtypes, ttf-parser, harfrust, serde, serde_json, schemars, thiserror, tracing,
indexmap, png, tiny-skia, rayon
```

The only fix needed was `uuid = { version = "1", features = ["js"] }` under `[target.wasm32-unknown-unknown.dependencies]`, required by dxf. Compiling is not the same as being correct at runtime: rayon runs sequentially on wasm.

## D. Recommended shortlist for M0 (minimal)

- **Core (L0–L5, all wasm-clean):**
  - `glam` (DVec2/DVec3), or nalgebra if you need matrix solvers. Prefer glam for M0.
  - `cavalier_contours` for offsets and pocketing with arcs.
  - `i_overlay` for booleans and region ops.
  - `kurbo` for curve flattening and arc fitting.
  - `robust` for predicates.
  - `rstar` for spatial index.
  - `stl_io` for mesh input.
  - `serde`, `serde_json`, `schemars`, `thiserror`, `tracing`.
  - Optionally `clipper2-rust` as a cross-check engine in tests.
- **Shell:** `clap`, `anyhow`. Defer the egui stack until the UI milestone.
- **Dev:** `insta`, `proptest`, plus cargo-deny with an allowlist of MIT, Apache-2.0, BSD-2/3, ISC, Zlib, BSL-1.0, Unicode-3.0, Unlicense, and later OFL-1.1/Ubuntu-font-1.0. Deny GPL/LGPL/AGPL. Treat MPL-2.0 as an exception for serialport only.
- **Defer (M1+):**
  - dxf and usvg for 2D input.
  - truck-* for STEP, behind a feature flag, with a git pin and validation.
  - parry3d-f64 or obvhs for 3D queries.
  - rmcp and tokio, kept in a host-only crate.
  - harfrust, ttf-parser and Hershey data for engraving.
  - serialport in a separate optional crate.
- **Avoid:** geo-clipper, geo-offset, clipper2 (C++), clipper2-sys, meshopt, opencascade*, ogeom, brepkit, iso-10303, the `foxtrot` crates.io name, rustybuzz (archived), image with default features.
