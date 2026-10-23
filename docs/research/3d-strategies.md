# 3D strategies

Research for 3-axis 3D finishing and roughing: drop-cutter, waterline, Z-level roughing, 3D rest
machining, and the scallop formulas that serve as known answers. Section numbers (§n) refer to this
file. Stock simulation and program verification are in
[simulation-and-verification.md](simulation-and-verification.md). Tags and provenance: [README](README.md).

## Conventions and the convexity property

Conventions used throughout. The tool axis is +Z: this file covers the 3-axis case only. Multi-axis strategies are not researched yet (see the open items in [controller dialects §4](controller-dialects.md#4-open-items-and-unverified-facts)). The CL point is the tool tip, the lowest point on the axis. `R` is the cutter radius, `r` the corner radius of a bull-nose (torus) cutter, and `β` the half-angle of a V-bit/cone, measured between the axis and the flank. Stepover `s` is horizontal unless stated otherwise. Each cutter is described by a radial **profile function** `h(ρ)`, the height of the tool's lower surface above the tip at horizontal distance `ρ ≤ R` from the axis. Everything above the profile is treated as solid tool or shank, which is the correct model for 3-axis work.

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
2. The same convexity holds for the **swept lower surface of a tool along a straight move**. For a fixed sample point, t ↦ z(t) + h(ρ(t)) is convex in t. So per-cell heightmap simulation of a line move has a single minimum (see [simulation §1](simulation-and-verification.md#1-stock--material-removal-simulation)).

---

## 1. Drop-cutter 3D finishing (axial / inverse tool offset)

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

## 2. Waterline / Z-level finishing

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

## 3. Z-level (layered) roughing of 3D parts

**Recommended approach.** For each layer z_k (top to bottom, step-down Δz, with the final layer at or just above the lowest needed level), the **allowed tool-center region** is A_k = {(x,y) : CL_a(x,y) ≤ z_k}. Here CL_a is the drop-cutter CL surface of a **Minkowski-enlarged tool** that accounts for the stock allowance a. This trick is exact because tool ⊕ ball(a) clearing the part is equivalent to the tool clearing part ⊕ ball(a). The enlarged tools stay in the same family:
- ball R becomes ball R+a;
- bull (R, r) becomes bull (R+a, r+a);
- flat R becomes bull (R+a, a);
- a cone becomes a tapered ball.

All of them have the tip shifted down by a, which you add back to z. Extract A_k as polygons with the waterline machinery above, intersect with the stock boundary shrunk by R (or allow outside entry), and subtract the region that is already clear at this level according to the simulated stock ([simulation §1](simulation-and-verification.md#1-stock--material-removal-simulation)) to avoid air cutting. Then hand the region to the 2.5-D pocket/adaptive clearing engine (an offset or trochoidal pattern). Material above is handled automatically: the CL surface already encodes everything above, because the 3-axis tool plus shank is "solid above the profile". Optionally add intermediate "step-up" passes on shallow terraces.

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

## 4. 3D rest machining

**Recommended approach.** Prefer the **simulated stock model** (the heightmap from §6) as the reference. Simulate all previous operations, then define the rest region as the cells where stock_z > part_z_offset(x,y) + allowance + tol. Here part_z_offset is the smaller tool's own CL-reachable surface: compute it as the new tool's swept "ideal" heightmap (the lower envelope of the new tool over its CL surface), not the raw part, so material the new tool can't reach either is not chased. Turn the rest region into polygons (marching squares on the boolean mask, grown by the tool radius) and restrict raster/waterline/roughing toolpaths to it. As a cheaper cross-check, the **reference-tool method** marks regions where CL_small(x,y) < CL_large(x,y) − tol, i.e. where the smaller tool reaches deeper. It ignores what the previous operation actually cut, such as linking moves, leftover stepover, or skipped regions, so use it as a sanity test, not as truth.

**Key sources.**
- Choi & Jerard 1998, chapters on clean-up / pencil machining (book, paywalled).
- Park 2005 (pencil curves) and Jun & Park, "A curve-based approach for clean-up machining", *Computer-Aided Design & Applications* 1(1–4), 2004, DOI 10.1080/16864360.2004.10738266.
- Vendor prose, as evidence that both approaches exist in production: Autodesk PowerMill help ("Stock Models" as an alternative to reference toolpaths), https://help.autodesk.com/cloudhelp/2021/ENU/PWRM-ReferenceHelp/files/GUID-D10996C7-829C-4ABF-987B-DB70A58BAAFA.htm.
- No single canonical open paper on "rest machining from a stock model" was found. It is mostly vendor practice.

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

## 5. Scallop / cusp height formulas (known-answer oracle)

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
