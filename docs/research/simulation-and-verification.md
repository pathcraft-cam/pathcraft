# Stock simulation and program verification

Research behind the oracle (architecture §8): the 3-axis heightmap and tri-dexel stock models and
the checks that verify a G-code program against part and stock. Section numbers (§n) refer to this
file. Tags and provenance: [README](README.md).

## 1. Stock / material-removal simulation

**Recommended approach.** For 3-axis, use a **heightmap (Z-map, single dexel per column)** of f32 heights at cell centers. Store it in lazily allocated 256×256 tiles covering only the stock bounding box.

Update each line move exactly per sample point: new_z = min(old_z, min over t ∈ [0,1] of (z(t) + h(ρ(t)))). This is a 1-D convex minimization ([3D strategies, conventions](3d-strategies.md#conventions-and-the-convexity-property)), with closed forms for:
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
- Tools longer than the flute length: a shank collision is a separate check (§2).
- Tiles crossing the stock boundary: initialize "no stock" as −∞ and stock cells as the stock top.
- Float min-reduction across parallel tiles must be deterministic. It is, since min is associative.
- Part heightmap ray casts must hit watertight geometry; non-manifold STLs give holes, which you should treat as "unknown".

**Known-answer tests.**
- Single plunge of a ball to depth d on a flat stock: crater radius sqrt(2Rd − d²), and the removed volume of the spherical cap is π d²(3R − d)/3.
- Flat slot of length L, width 2R, depth d: removed volume (2R·L + πR²)·d.
- Raster with a ball at stepover s on a flat surface: the maximum leftover equals the flat-surface scallop formula ([3D strategies §5](3d-strategies.md#5-scallop--cusp-height-formulas-known-answer-oracle)) to within ε_interp.
- Raster with a flat tool across a slope θ: the sawtooth step is s·tan θ.
- Diagonal line move with a ball: the capsule bottom equals the mirrored ball-edge drop at random sample points.
- Convergence: as c halves, the max-error metrics change by less than the bound in item 3.

---

## 2. G-code / NC program verification and rapid-move collision checks

**Recommended approach.**

*Verifier pipeline.*
1. Parse the G-code into a canonical move list: modal state, units, G90/G91, work offsets, arc centers in IJK or R form, and planes.
2. Run the heightmap simulator over the move list.
3. Run the stock-vs-part comparison (§1).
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
