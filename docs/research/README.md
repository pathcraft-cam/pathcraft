# pathcraft research

Research that the design builds on: algorithms and their sources, controller dialect facts, and
dependency licenses. It is a living reference. Edit it in place when a fact is checked, corrected
or added; git keeps the history (AGENTS.md rule 6). Decisions do not live here: they are in
[architecture.md](../architecture.md), and recommendations that wait for the owner carry
**(proposed, open: Dn)**.

| File | Contents |
|---|---|
| [2d-strategies.md](2d-strategies.md) | geometry kernel, offset pocketing, profiling, zigzag, drilling, ramp/helix/leads, linking and ordering, adaptive clearing, 2.5D rest |
| [3d-strategies.md](3d-strategies.md) | cutter profile convexity, drop-cutter, waterline, Z-level roughing, 3D rest, scallop formulas |
| [simulation-and-verification.md](simulation-and-verification.md) | heightmap and tri-dexel stock simulation, NC program verification, rapid-move collision checks |
| [controller-dialects.md](controller-dialects.md) | per-controller facts, documented preambles, recommended v1 controller list, open items |
| [dependencies.md](dependencies.md) | license-verified crate table, transitive audit, wasm32 check, M0 shortlist (replaced by `ATTRIBUTION.md` in M0.1) |

Each file numbers its sections `§1`, `§2`, …; a bare `§n` refers to the same file, and
references to other files are links. The G-code parser specification and the safe common subset
of the post are design rules, so they are in architecture §7 and §6.

## Provenance and clean room

The survey was compiled on 2026-10-22 from web search, publisher and index records, controller
documentation, and license files fetched from crate tarballs and repositories. Most papers are
paywalled, so descriptions of their methods often come from abstracts.

The clean-room rule is AGENTS.md rule 5. For this survey, no source code of these projects was
read: FreeCAD CAM, OpenCAMLib, hronn, GRBL, grblHAL, LinuxCNC, Marlin, FluidNC, PyCAM, CAMotics,
Kiri:Moto, libactp. Controller facts come from user documentation and manuals. Prior-art projects
are named only.

## Evidence tags

| Tag | Meaning | Used in |
|---|---|---|
| **[FREE]** / **[FREE preprint]** | The source, or an author preprint, is freely readable at the given link | literature |
| **[PW]** | Paywalled; the method description comes from the abstract or citing papers | literature |
| **[not online]** | No online copy found | literature |
| **Not verified:** | A citation detail (authors, title, assignee) or a derivation that has not been checked; verify it before an algorithm relies on it | literature, formulas |
| **[V]** | Verified in the cited document (source key from [controller-dialects.md](controller-dialects.md#sources-short-keys-used-below)) | controller facts |
| **[U]** | Unverified: not found in official docs, or only in secondary sources | controller facts |
| **[J]** | Engineering judgment or market estimate, with no document behind it | controller facts, recommendations |
| **OK** / **OK (repo)** / **UNVERIFIED** | License file read in the crate tarball / read in the repository root / not found | dependencies |

## Difficulty and plan placement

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
