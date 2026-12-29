# G-code output and input rules

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

The detailed rules for the G-code PathCraft writes and reads. The post-processor design is in
[architecture §6](architecture.md#6-post-processor-design-pathcraft-post-l4) and the parser
design in [architecture §7](architecture.md#7-g-code-parser-pathcraft-gcode-l4-depends-on-geom-only);
this file holds the safe output subset every dialect starts from (§1), the controller hazards
behind it (§2), and the parser specification (§3–7), all built on the controller documentation.
Tags and source keys are defined in §8; §9 is the controller acceptance checklist. Section numbers (§n) refer to this file.

## 1. Safe common subset (the default output)

What every dialect emits unless its `Dialect` value (`crates/post/src/dialects/`) enables more.
It is engineering judgment [J] built on the controller documentation; §2 gives the hazards
behind it.

- **Motion.** G0, G1, G2, G3 (arcs only where the dialect's arc semantics are verified,
  architecture §6), IJK center format only, with the I/J/K word for each plane axis always
  emitted explicitly (even when 0, which avoids GRBL error 35 when an offset is omitted [V]
  GR-IF).
  - Arcs ≤ 180° per block. Split full circles (GR-FAQ advice [V]; GRBL has no P word [V]).
    PathCraft's posts write pieces of at most 90° and never a P word, so a helix of several
    turns is a sequence of quarter turns (architecture §6).
  - Helical Z is allowed in G17.
  - G18/G19 arcs are only emitted where a dialect enables them (all listed controllers document
    G17–G19 except where noted). Otherwise linearize. No dialect enables them: `Dialect::arcs`
    writes G17 arcs only (`crates/post/src/dialects/mod.rs`).
- **Arc accuracy.** Guarantee |r_start − r_end| ≤ 0.001 mm (0.00004 in), checked on the
  rounded words (architecture §6, "Exactness after rounding"). That beats the strictest
  documented limit, NIST/Mach3 0.002 mm [V]. Linearize arcs with r < ~0.05 mm or r > ~5 m (helps
  with GRBL error 33 [V] GR-IF) [J], and write an arc piece whose chord is under 4 output grid
  steps as a line (`crates/post/src/arc.rs`) [J].
- **Modes.** G17, G20/G21, G90, G94, G54..G59. G91 is never used for toolpaths.
  GRBL 1.1 lists G40, G43.1 and G49, G80, G91.1 and G93/G94 among its modal groups [V] GR-CMD,
  so its preamble carries every mandatory word: `G21`, `G17 G90 G91.1 G94`, `G40 G80 G49`, `G54`.
  LinuxCNC documents the same words [V] LC-G, plus G61 as exact path, so its preamble is
  `G21`, `G17 G90 G91.1 G94`, `G40 G80 G49`, `G61`, `G54`. Stock Smoothieware lists G17,
  G20/G21, G90, G94 and G54 but none of G40, G49, G80, G91.1 or G61 [V] SMO, so its
  preamble is `G21`, `G17 G90 G94`, `G54` (D102, §2 item 16). The oracle reads LinuxCNC output
  with the RS274NGC profile (G61 exact path, arc tolerance 0.002 mm, stricter than LC-G's).
  - **Exact path (D29).** On dialects that document G61 as exact-path mode (LinuxCNC, Mach3/4)
    the preamble sets `G61`. Reason: their default blending (G64) lets the cut path deviate
    from the programmed path by an amount set in the controller's configuration, which the
    oracle cannot see; with G61 the programmed path the oracle checks is the cut path. Corners
    are slower. GRBL, grblHAL and Smoothieware get neither word (GRBL rejects G64; its junction
    deviation changes speed, not the path).
- **Spindle and coolant.** M3 S…, M5, M7/M8, M9. Never M7 and M8 on the same line (grblHAL [V]
  GH-REF). M4 only on request.
- **Laser (GRBL laser mode).** Laser work goes to a file of its own (one per laser), because the
  controller runs it with laser mode on (`$32=1`) and milling with it off ("you MUST disable
  laser mode" for a spindle [V] GR-LASER). The header comment names `$32=1` and the S value of
  full power (`$30`, the machine's `laser.s_full` [V] GR-CONF). The beam is armed with `M4 S0`:
  M4 is dynamic power, which turns the laser off "when not in motion"; M3 keeps it on at rest,
  so it is never written for a laser (the oracle blocks it, oracle.md §2b) [V] GR-LASER. Each
  burning move carries its power as `S` (power × `s_full`, rounded to the S grid and never out
  of the machine's power range) on its G1/G2/G3 line, which GRBL laser mode runs without
  stopping [V] GR-LASER. `S0` is written before every G0 although laser mode darkens G0 by
  itself: that depends on a setting the text does not show [J]. `M5` disarms. A laser file has
  no spindle start, coolant (air assist is not modelled), T or M6 words. Spindle files carry no
  `$32` note ([roadmap](roadmap.md), "Open").
- **Program.** M30 at the end, except on stock Smoothieware, whose documentation has no
  program end word: its files end after the postamble (D101). M0 (a pause) and M2 are in the
  subset and no post writes them: a program pause in the IR is an `unsupported` error.
- **Tool changes.** Default: split files, one file per tool with the full preamble, and
  another file when a tool comes back (architecture §5, which names them). Emit `T… M6` only
  when the machine definition says the controller handles M6 (grblHAL with tool change,
  LinuxCNC, Mach, UCCNC, Centroid, MASSO, Carbide Motion).
  `pause_m0` (`M5`, a safe-Z retract, `(MSG, …)`, then `M0`) is opt-in. The posts write split
  files only; a machine that asks for another procedure gets an error (`crates/post/src/lib.rs`).
- **Never emitted by default.**
  - G28/G30/G28.1, G92, G10.
  - G41/G42 (CAM computes the compensated path; tool wear is handled by the measured diameter,
    architecture §3).
  - Canned cycles: drilling is expanded into G0/G1 moves.
  - G64, G61 outside the preamble rule above, G43, R-format arcs.
  - Expressions, parameters, O-words, `%`.
  - Block delete `/`, N numbers, checksums.
- **Formatting.**
  - Uppercase.
  - One space between words, or none.
  - At most a fixed number of decimals: mm 3 dp (feed 1 dp), inch 4 dp (feed 2 dp) (D25,
    architecture §6); from M7, an inverse-time feed (`G93`) 3 dp, and a `G93` line whose
    rounded F differs from the exact one by more than 0.5 % is split in two, which doubles F
    (D67, architecture §12.1). Trailing zeros and a trailing
    point are dropped (`X104`, `Y6.6`).
  - Always a leading digit (`0.5`, not `.5`). No exponent notation (NIST number grammar has
    none [V] NIST §3.3.2.1).
  - `-0` is written as `0`.
  - Lines ≤ 70 characters [J; GRBL's limit is undocumented (§9 measures it), and the
    128-character RX buffer is [V] GR-IF].
  - Comments `( … )` only, with no nested `(` or `)` inside and ASCII only, and without `!`,
    `~` and `?`: GRBL intercepts its real-time characters on receipt, anywhere in the stream
    [V] GR-CMD, so also inside a comment.
  - A feed that would be written `F0` is an error.
  - LF line endings (NIST accepts CR, LF or both [V]).
- **Safe-Z move.** Retract with `G0 Z<safe_z>` in the WCS on every controller (D26,
  architecture §6): the oracle verifies it in the workpiece frame. `G53 G0 Z<machine_safe>` is
  documented on GRBL, grblHAL, LinuxCNC, Mach, UCCNC, Centroid and MASSO [V], not on Carbide
  Motion [V] C3D, and differs on Marlin and Smoothie; it is not emitted in v1 and could become a
  per-machine opt-in after the WCS retract.
- **Rapids.** Every `G0` moves only along Z, only in XY at safe Z, or, in a rotary setup, only
  the rotary axis with Z at or above the clearance height (architecture §3, "Rapid policy"; D64,
  architecture §12.1: each file's own rotation right after its retract, and each reorientation;
  any other move that turns a rotary joint is an `unsupported_axis_mode` error), so a
  controller that moves axes independently during G0 ([oracle.md](oracle.md) §2) cannot dog-leg
  into stock or fixtures. A setup that uses `retract: minimum` (architecture §3, D121) may also
  move in XY below safe Z, still along one axis per `G0`, linking keeping each such rapid's
  dog-leg box clear of the material and fixtures. A file assumes nothing
  about where the machine stands in XY when it starts: after its retract along Z (and, in a
  rotary setup, its rotary `G0`), its first motion in XY is a `G0` with both X and Y at that height, before any descent or cut. The post checks
  every `G0` as it writes it, and one that breaks this rule is an error, never a line
  (`crates/post/src/lib.rs`).
- **Motion words.** Repeat the motion word on every motion line. The modal form is legal per
  NIST [V], but this protects Marlin [V] and makes hand-editing safer [J].

## 2. Cross-controller hazards

Why the safe common subset (§1) and the "never emitted" list look the way they do. Each item
is a documented divergence between controllers; a post that ignores one can crash a machine.

1. **Leftover modal state.** NIST/LC M2/M30 do not reset G20/G21 or G43 [V] NIST, LC-M. Mach3
   and Mach4 store the IJ mode in configuration [V] M3-MAN, M4-MAN. Mach4 recommends a safe
   start block at the start and after every tool change [V] M4-MAN.
2. **G28 semantics diverge. Do not emit G28 in v1.**

   | Controller | What G28 does |
   |---|---|
   | LinuxCNC, GRBL, grblHAL | Return to a stored position, via an intermediate point that has offsets applied [V] LC-G, GR-CMD, GH-REF |
   | Mach4, Centroid | Intermediate point in work coordinates, so `G90 G28 Z0` plunges to work Z0 first [V] M4-MAN, CEN |
   | Marlin, Smoothie (default) | Homing [V] MAR-G028, SMO |
   | MASSO | Return to machine home [V] MASSO |

   Retract with `G0 Z<safe_z>` in the WCS instead (D26).
3. **G28.1 semantics diverge.** It is "store position" in LinuxCNC and GRBL [V] LC-G, GR-CMD,
   and "home axes" in Mach3 and UCCNC [V] M3-MAN, UC-MAN. **Never emit it.**
4. **G61 and G64 diverge.** In Marlin, G61 is "restore position" [V]. In Centroid, G64 toggles
   smoothing [V]. GRBL rejects G64 (not supported, error 20) [V] GR-CMD, GR-IF. **Never emit
   G64; emit G61 only where documented as exact path (LinuxCNC, Mach3/4; §1, D29).**
5. **Arc IJK mode.** Mach3 and Mach4 may be configured absolute [V]. GRBL, grblHAL and FluidNC
   support only G91.1 [V] (FluidNC: ESP32 lists G91.1 alone; FNC-G names the modal group
   without its members). Centroid, UCCNC and MASSO have no G90.1/G91.1 words [V, absence], so
   emitting G91.1 there may error [U]. **Emit G91.1 only where it is listed.**
6. **Canned cycles.**
   - GRBL 1.1 rejects them with error 20 [V] GR-WIKI, GR-IF.
   - Marlin "does not implement" them [V].
   - Carbide Motion does not list them [V].
   - grblHAL supports G73/G81/G82/G83 in core [V].
   - The safe default is to **expand drilling into G0/G1 moves**. Canned cycles should be an
     opt-in per controller.
7. **Comment syntax is not universal.**

   | Syntax | Where it works |
   |---|---|
   | `( )` | NIST, LinuxCNC, Mach3, grblHAL, UCCNC, MASSO, ESP32, FluidNC [V] FNC-G |
   | `;` | LinuxCNC, grblHAL, Centroid, Smoothie, ESP32, FluidNC [V] FNC-G |
   | `//` | Mach3 [V] |

   Centroid does not document `( )`, and UCCNC uses `;` as a function argument separator.
   **Default to `( )` and avoid `;`. Use a Centroid-specific `;` mode.** Never put `(` inside a
   comment (nesting is an error) [V] NIST.
8. **R-format arcs.** R arcs near 180° and 360° are numerically unstable [V] NIST, GR-FAQ.
   UCCNC silently adjusts too-small R [V], and Marlin doesn't check IJ end points [V]. **Emit
   IJK only.**
9. **TLO.** M6 does not apply TLO in LinuxCNC [V]. Carbide Motion ignores G43 [V]. MASSO has no
   G43 [V]. GRBL has only G43.1 [V]. **Emit G43 Hn only for LinuxCNC, Mach3/4, Centroid, UCCNC
   and PlanetCNC, and only when the user enables it.** LC-G: G43 without H uses the loaded
   tool, `G43 Hn` tool n's offset, and H0 depends on the tool changer [V]. The RS274NGC reader
   reads `G43 Hn` only when the machine has a tool table (`Profile::tool_table`) and n is the
   tool the last M6 loaded; every other G43, and an M6 to another tool under it without a new
   G43 or G49 on its line, is an error (owner decision, issue #12).
10. **G0 is not always rapid.** Marlin aliases G0 to G1 [V].
11. **M30 side effects.** It may return to machine origin in Carbide Motion [V]. Use a safe Z
    before M30 [J].
12. **M6 on FluidNC sets S to 0.** When M6 changes T within the spindle's range of tool
    numbers, "the S value is set to 0" and the spindle's enable signal stays on; a T in another
    spindle's range stops the old spindle, and the new one "waits for an M3 or M4 and an S
    value"; with the same T "nothing happens" [V] FNC-SP. M6 may also run a macro (`m6_macro`)
    or a tool changer (`atc`) from the machine's configuration [V] FNC-SP, FNC-ATC. **After M6,
    write M3/M4 with an S word again.** M61 sets the tool number without a change [V] FNC-G.
13. **FluidNC facts the FluidNC profile rests on** (`Profile::fluidnc` in `crates/gcode`;
    [oracle.md](oracle.md) §2 step 1).
    - It starts in millimetres, in G54; its documented modal line is `G0 G54 G17 G21 G90 G94`
      [V] FNC-G.
    - Centre-format arcs take a P word for the number of turns; an arc that cannot be fitted to
      its points is error 33, with no tolerance given [V] FNC-G. `arc_tolerance_mm` (0.001 to
      1.0, default 0.002) is how closely the line segments FluidNC cuts an arc into follow it,
      not a check of the radius [V] FNC-CFG. The page has a heading for radius-format arcs and
      no text under it.
    - `(MSG text)` echoes the text: `MSG` and the character after it are stripped [V] FNC-G
      (Grbl_Esp32 documents `(MSG, text)` [V] ESP32).
    - Listed: G0–G4, G10 L2/L20, G17–G21, G28, G28.1, G30, G38.2–G38.9, G40, G43.1, G49, G53,
      G54–G59.3, G90, G91, G92, G92.1, G93, G94, M0, M2, M30, M3–M9, M7.1, M8.1, M61–M67,
      M70–M73 [V] FNC-G; M56 [V] FNC-CFG. Not listed: G61, G61.1, G64, G80, G90.1, G91.1, G95,
      G98, G99, M1, M60 [V, absence] FNC-G. ESP32 lists G61 ("Path Control Modes", no meaning
      given), G80 and G91.1; FNC-EXP names G80 as the motion mode "None".
    - `G53 X20` is described as a "G0 move" [V] FNC-G; what a G53 block without G0/G1 does while
      G1 is modal is not stated [U].
    - F is 0 at startup and a feed move without a feed is an error; G93 needs an F on every
      G1/G2/G3 line [V] FNC-G.
    - Parameters (`#1`, `#<name>`), expressions (`[ ]`) and O-word flow control are supported
      [V] FNC-EXP; lines starting with `$` are commands, `&` separates commands in a config
      macro [V] FNC-MAC; an S word may be a `:`-separated sequence [V] FNC-G.
    - `%` at the start and the end does nothing; one in between ends the file [V] FNC-G.
    - A laser is a spindle type: M3 is constant power, M4 dynamic power, and it is off when
      idle or in a rapid [V] FNC-SP.
    - The longest accepted line is not stated [U].
14. **What the FluidNC post writes** (`crates/post/src/dialects/fluidnc.rs`, whose `//!` note
    has the details; its files are read by the FluidNC profile, so they hold nothing of item
    13 the profile gives an error for).
    - The safe subset of §1 with the preamble `G21`, `G17 G90 G91.1 G94`, `G40 G80 G49`, the
      WCS: FNC-G advises a first line that resets the modal values and documents G40 and G49
      [V]; G80 and G91.1 are the ESP32 words of item 13, and G90.1 is never written. No G61 or
      G64 (not documented): `junction_deviation_mm` "is used by the planner to calculate
      cornering speeds" [V] FNC-CFG.
    - Arcs as centre-format G2/G3 with I and J in G17, in pieces of at most a quarter turn,
      so without the P word. **The machine definition states the controller's
      `arc_tolerance_mm`** (`controller.arc_tolerance_mm`, D94): FluidNC cuts an arc as line
      segments within that value [V] FNC-CFG, which the program text does not show, so a
      FluidNC machine without it, or with a value outside the documented 0.001 to 1.0, is an
      error of the post, and each file's header comment names the value the program relies
      on.
      The engine gives the stated value to the verifier, which blocks one above its gouge
      tolerance (`arc_tolerance`, D94; [oracle.md](oracle.md) §2 step 1).
    - Split files only, so no `T` and no M6: every file starts its spindle with `M3 S…`
      itself, and item 12 cannot leave a spindle at S0. M4 only where the machine's spindle
      turns counter-clockwise; FluidNC accepts it only with a direction pin [V] FNC-SP.
    - `( )` comments, none starting with `MSG`; lines of at most 70 characters [J].
    - No laser work: a FluidNC laser is a spindle type of the configuration [V] FNC-SP with no
      setting a header could name, and the FluidNC profile has no laser mode.

15. **Rotary axes (M6.1; what architecture §12.1 relies on).** Documentation only, checked
    2026-12-11; the full notes and quotes are in the research repository's
    `controller-dialects.md` (LinuxCNC, Smoothieware, Makera Z1, grblHAL).
    - **Word and units.** LinuxCNC: A, B, C turn about lines parallel to X, Y, Z, in degrees,
      and G20/G21 change only X, Y, Z [V] LC-MC, LC-INI. grblHAL: an axis is in degrees only
      when `$376` marks it rotary [V] GH-SET. Smoothieware: A exists only in a build made for
      it, its steps may be "per degree" [V] SMO-6AX, SMO-CFG; whether G20 scales A [U].
    - **Direction.** Positive rotation is counterclockwise seen from the positive end of the
      parallel axis, "from the point of view of the workpiece"; on a turntable that is a turn
      that looks clockwise to someone beside the machine [V] LC-MC. A part-side A joint that
      follows it turns the part by −A about +X, a joint direction of −X in the machine's
      chain [J]. On the other controllers the direction is a matter of wiring and
      configuration [U]; each rotary machine definition states it from a check.
    - **Wrap (D66).** LinuxCNC's default rotary axis is a "wrapped linear axis" whose position
      grows without limit, so A720 is two turns: `Continuous` [V] LC-MC. With
      `WRAPPED_ROTARY = 1` it moves within 0-359.999° and the word's sign gives the direction
      [V] LC-INI: a `Signed` controller, which the posts do not write for (§12.1), so a
      LinuxCNC machine definition must not have it on [J]. grblHAL: `$133=0` allows
      unlimited rotation and `$538` makes `G28` of A take the shorter way [V] GH-SET; how an
      ordinary move wraps [U]. Smoothieware: not stated [U].
    - **Rapids (D64).** LinuxCNC: G0 is coordinated, at the rapid rate or slower, limited by
      each axis's MAX_VELOCITY in machine units per second [V] LC-G, LC-INI. grblHAL: G0
      ignores F, moves at the axes' max rates (`$113` in degrees per minute for A), all axes
      ending together [V] GH-REF, GH-SET. Smoothieware: G0 takes F and remembers it, its
      default `default_seek_rate` is in mm/min [V] SMO, SMO-CFG, and with the documented
      build `PAXIS=3` A is outside the distance a rate applies to [V] SMO-6AX, MKR-FW; how
      fast a G0 of A alone moves [U] (M6.2).
    - **Feed of moves with rotary motion.** LinuxCNC (G94): with X, Y or Z moving, F is for
      XYZ and A starts and stops with them; A alone is "pure rotary motion" and F is in
      degrees per minute [V] LC-MC, LC-G. grblHAL: G1 moves all axes on one synchronized
      line [V] GH-REF; which distance F is for [U]. Smoothieware: [U] (M6.2). M6 writes no
      rotary feed (D67), so none of this reaches M6's output.
    - **G93 (D67).** LinuxCNC: F means the move takes 1/F minutes, an F on every G1/G2/G3
      line, an F on other lines ignored, G0 unaffected, a G1/G2/G3 without F an error, and a
      switch back to G94 needs a new F [V] LC-G. grblHAL: F is "1 / minutes" [V] GH-REF, and
      `$376` "affects feed rate calculations" in G93 [V] GH-SET. Smoothieware: not listed [V,
      absence] SMO, so a Smoothieware machine has no verified G93 and M7's rotary feed moves
      are errors there (§12.1).
    - **Interpolation (M7.1, checked 2026-12-24).** LinuxCNC moves every axis of a G1, A
      included, "at constant speed", each having "completed the same fraction of its required
      motion as the other axes", and plans in "Cartesian space (XYZABCUVW)" without the
      kinematics [V] LC-MC, LC-INI. grblHAL moves all axes "in a synchronized straight line"
      [V] GH-REF. Smoothieware and FluidNC: not stated [U]. The subdivision bound of
      architecture §12.1 rests on this joint-linear motion.
    - **Inverse time in detail (M7.1).** LinuxCNC's feed rules for XYZ and pure rotary motion
      hold "unless inverse time feed or feed per revolution modes are being used" [V] LC-MC,
      so G93 fixes a move's duration whatever the controller counts as its distance. **A G93
      move is not always completed in 1/F minutes.** "If physical limits on axis speed make the
      desired rate unobtainable, all axes are slowed to maintain the desired path" [V] LC-MC,
      and G93's text says only "should be completed in" [V] LC-G. So a joint rate over the axis's
      MAX_VELOCITY runs the move long without an error [J], and only PathCraft's own check of
      joint rates against `max_feed` (§12.1) catches it. Canned cycles are errors in G93 and
      with rotary words [V] LC-G: PathCraft writes cycles in G94 only. grblHAL documents
      neither which lines need F in G93 nor an error for a missing one [V, absence] GH-REF.
      FluidNC needs F on every G1/G2/G3 in G93 (`error:22`) [V] FNC-G (2026-12-08). No
      controller documents a limit on F's size or decimals; LinuxCNC keeps about seventeen
      significant figures [V] LC-OV.
    - **What M7.2 must confirm** (research repository, `hardware-checks/makera-z1/rotary-g93.md`).
      On the owner's Z1: whether `G93` is accepted (M6.2 asks first); if so, whether F is
      needed on every line; the timed duration of a G93 move of A alone, X alone, and X with
      A; what a G93 move above the module's 3600°/min does (slowed, error, or lost steps);
      whether `G94` forgets F. In LinuxCNC's simulator: the same timings, the missing-F error,
      and the silent slowdown above MAX_VELOCITY. No LinuxCNC page names a sim configuration
      with an A axis [V, absence]. M7.11 enables G93 on a dialect only after M7.2
      (roadmap).
    - **Soft limits.** LinuxCNC: `MIN_LIMIT`/`MAX_LIMIT` in machine units abort motion once
      the axis is homed; a rotary axis without them is unlimited [V] LC-INI. grblHAL: `$20`
      checks moves against `$130`-`$135`, where 0 is unlimited [V] GH-SET. Smoothieware: soft
      endstops have keys for X, Y, Z only [V, absence] SMO-END. The joint range of a machine
      definition must lie within the controller's limits [J]: an unwrapped program angle
      past them stops the job.
    - **A's zero.** LinuxCNC's G10 L2 offsets A like any axis [V] LC-G. Smoothieware: "WCS
      is not supported for ABC axis", `G92 A0` resets A [V] SMO-6AX; grblHAL zeroes A at the
      current position [V] GH-COORD. PathCraft's posts write no G10 or G92 [J]: the operator
      zeroes A as for any setup (D63 places only the linear origin).
    - **Smoothieware on the owner's Z1** is checked by M6.2 from the test program written in
      M6.1 (research repository, `hardware-checks/makera-z1/rotary.md`): direction, wrap,
      the speed of G0 and G1 of A alone and with X, G93, G20 and offsets.

16. **What the stock Smoothieware post writes** (`crates/post/src/dialects/smoothieware.rs`,
    whose `//!` note has the details; its files are read by `Profile::smoothieware`, M1.19).
    - Written from the documentation alone and **not accepted on hardware** (D100): no
      controller of the owner's runs stock Smoothieware. Each file's header says so.
    - The preamble `G21`, `G17 G90 G94`, the WCS: G40 and G80 are not listed and their
      reaction is not documented, and the firmware documents neither cutter compensation nor
      canned cycles (D102) [V] SMO.
    - **No program end word** (D101): SMO documents M30 as "Delete file from SD card"
      (`M30 old_file.gcode`) and lists no M2 [V] SMO. The file ends after `M5`, `M9` and the
      retract to the clearance height in the WCS.
    - Arcs as chords (D100), `;` comments [V] SMO, F only on G1 lines (SMO does not say
      whether G0 and G1 share one feed value), M3 only, no coolant start (M7 and M8 are not
      listed), split files with no T or M6, no laser work. Lines of at most 70 characters [J].

## 3. Lexical layer

The `smoothieware` and `makera` profiles take away what their documentation lacks: lowercase
words, `%` lines, N numbers, comments in parentheses (with them `(MSG, …)`), the T word and the P
word of an arc are errors there, and on `makera` R-format arcs too (`Profile::smoothieware` and
`Profile::makera` in `crates/gcode/src/profile.rs`).

- **Encoding.** ASCII. Accept UTF-8 only inside comments.
- **Line endings.** CR, LF or CRLF [V] NIST §3.3.
- **Line length.** Warn above 256 characters (NIST/LC [V]). Warn above a profile limit, e.g. 70
  for GRBL-family [J].
- **Whitespace.** Spaces and tabs are ignored outside comments, even inside numbers
  (`x +0. 12 34`) [V] NIST §3.3. *Strict mode* rejects whitespace inside numbers; it is legal
  but suspicious [J].
- **Case.** Case-insensitive outside comments [V].
- **Blank lines** are ignored [V].
- **Block delete.** A leading `/` is accepted. Default: treat the line as executed and flag a
  warning [J] (the NIST default switch is off, so the line executes [V] NIST §2.2.2).
- **Program markers.** `%` lines follow the NIST rule: the opening `%` must have a closing one,
  and content after the second `%` is ignored [V] NIST §3.1. Also accept Mach-style "a line
  starting with `%` is a comment" as a warning [V] M3-MAN.
- **Forward only.** Lines are read in order, and nothing a line gives depends on the lines after
  it; the one check at the end of the text is an opening `%` without its closing one
  (`pathcraft_gcode::Reader`; the oracle's playback, oracle.md §2 step 3, relies on it).
- **Line numbers.** `N` must come first after `/`. Accept up to 7 digits (GRBL range
  1–9,999,999 [V] GR-IF) and `N<int>.<int>` (LinuxCNC [V] LC-OV). Warn above 5 digits (NIST
  [V]). N is not a word, and duplicates are allowed [V] NIST §3.3.1.
- **Comments.**
  - `( … )`: an unclosed `(` at end of line is an error, and a `(` nested inside a comment is an
    error [V] NIST §3.3.4.
  - `;` runs to the end of the line [V] LC-OV, except inside parentheses [V] LC-OV.
  - `(MSG, …)` is surfaced as a message [V] NIST. The FluidNC profile also reads `(MSG …)`,
    `MSG` and one character of any kind, in parentheses only [V] FNC-G.
  - Optional dialects: `//` (Mach3 [V]) and `:` (Centroid visible comment [V]).
  - Comments are preserved in the AST for round-tripping.
- **Numbers.** `[+-]? digits* ('.' digits*)?` with at least one digit. No exponent [V] NIST
  §3.3.2.1. Parse with a decimal-exact parser (or f64, keeping the source text), keeping ~17
  significant digits [V].
- **Integer-valued words.** G, M, T, H, D, P-for-G10, L and N: values within 1e-4 of an integer
  are treated as integers [V] LC-OV. G and M take a single decimal digit (G91.1, G38.2, G59.3).
- **Words.** A letter followed by a real value [V] NIST §3.3.2. Letters accepted: A B C D F G H
  I J K L M N P Q R S T X Y Z, plus U V W: an `unsupported_axis_mode` error in the strict
  profiles, and in lenient mode a `W-UVW` warning with the word ignored (§6).
- **Unsupported constructs.** `#`, `[`, `O` (expressions, parameters, O-words) produce an
  **error "unsupported construct"** in v1. PathCraft never emits them, and silently mis-reading
  them is unsafe [J].
- **Checksums.** A trailing `*<int>` (RepRap host protocol, [U]) is an error "unsupported
  construct" (`E-CONSTRUCT`) in every read profile; no profile verifies checksums [J].

## 4. Modal groups to model (NIST Table 4 [V], with LinuxCNC/GRBL additions [V] LC-OV, GR-CMD)

| Group | Members | Default (PathCraft read-back assumption) |
|---|---|---|
| G0 (non-modal) | G4, G10, G28, G28.1, G30, G30.1, G53, G92, G92.1, G92.2, G92.3 | — |
| G1 motion | G0, G1, G2, G3, G38.2–G38.5, G73, G80, G81–G89 | G0 (GRBL [V]) or G1 after M2 (NIST [V]). The file must set it before use. |
| G2 plane | G17, G18, G19 | G17 |
| G3 distance | G90, G91 | G90 |
| G4 arc distance | G90.1, G91.1 | G91.1 (LC [V]). A profile whose arc distance mode is controller configuration warns on arcs before it is declared (W-NOARCMODE). |
| G5 feed mode | G93, G94, G95 | G94 |
| G6 units | G20, G21 | **No safe default.** Warn if motion appears before G20/G21 (Centroid default inch, GRBL default mm [V]). |
| G7 cutter comp | G40, G41, G42, G41.1, G42.1 | G40 |
| G8 tool length | G43, G43.1, G43.2, G49 | G49 |
| G10 return mode | G98, G99 | G98 |
| G12 coordinate system | G54–G59, G59.1–G59.3 | G54 |
| G13 path control | G61, G61.1, G64 | Unknown (controller config); after G61, exact path where the profile documents it (D29) |
| M4 stopping | M0, M1, M2, M30, M60 | — |
| M6 tool change | M6 | — |
| M7 spindle | M3, M4, M5 | M5 |
| M8 coolant | M7, M8, M9 | M9. M7 and M8 may both be active [V] NIST. PathCraft never writes them on the same line (grblHAL [V]); the reader warns (W-M7M8, owner decision). |
| M9 overrides | M48, M49 | M48 |

The reader keeps the state of the groups it accepts plus F, S, T, the current position and the
WCS index; codes of the other groups (G41/G42, G43 except as §2 item 9 allows, M48/M49) are errors. Hand-edits are interpreted per controller profile, so a
profile can mark a code "unsupported", which gives an error.

## 5. Per-line semantics

1. **Order.** Words may appear in any order [V] NIST §3.3.6. Execute in NIST Table 8 order [V]
   NIST §3.8:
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
2. **Modal motion.** A line with axis words and no motion G uses the current motion mode [V]
   NIST §3.3.7. Every read profile except `smoothieware` and `makera` reads this as a
   warning-free implicit G1/G0; those two give `E-UNSUPPORTED` (`modal_motion`). No read profile
   flags it otherwise: there is no Marlin read profile (Marlin's modal motion: [V] MAR-G080).
3. **Axis words while G80 is active** are an error, unless a group 0 axis-using code is present
   [V] LC-G, NIST.
4. **Group 0 plus group 1** on one line, both using axis words, is an error [V] NIST §3.4.
5. **G53** applies to its line only, needs G0 or G1, and is an error with G41/G42 active [V]
   LC-G. The FluidNC profile needs the G0 or G1 in the G53 block itself (§2 item 13).
6. **G2/G3.**
   - The plane determines the axis and offset pairs: G17 → X Y with I J; G18 → X Z with I K;
     G19 → Y Z with J K [V] NIST.
   - Center format errors [V] NIST, LC-G:
     - both in-plane offsets missing;
     - on the RS274NGC profile, an offset for the axis normal to the plane (K on G17, J on G18,
       I on G19), `E-ARC-OFFPLANE`: LC-G's centre-format arcs take only the plane's two offsets
       [V], and LinuxCNC's interpreter refuses the word (D85 black-box run; owner decision, issue
       #12). The other profiles ignore it with `W-ARC-OFFPLANE`. Either message names the word
       and the plane's own pair;
     - **radius mismatch above the profile tolerance**. Default 0.002 mm / 0.0002 in (NIST
       [V]). There is no LinuxCNC read profile: the `linuxcnc` dialect's output is read with
       the RS274NGC profile at this tolerance (§1), stricter than LC-G's "(.05 inch/.5 mm) OR
       ((.0005 inch/.005mm) AND .1% of radius)" [V].
   - Also error if G90.1 is active and an offset is missing [V] LC-G.
   - R format errors: both plane axes omitted, or end point equal to start point [V] NIST. Warn
     when the sweep is within 165–195° or above 345° [V] NIST.
   - P word: integer turns. The GRBL, `smoothieware` and `makera` profiles give an error
     (`arc_turns`) [V] GR-WIKI; the RS274NGC and FluidNC profiles read it [V] FNC-G.
   - The FluidNC profile uses the NIST tolerance, because FluidNC documents none (§2 item 13),
     and gives an error for G90.1.
   - Zero radius is an error [J].
7. **G93** with G1/G2/G3 and no F is an error [V] LC-G. A change of feed mode forgets F, so the next
   feed move without its own F is `E-FEED` [V] LC-G, in every mode.
8. **Feed.** A feed move with F = 0 or F never set is an error [J; GRBL behaviour for this is
   [U]].
9. **Repeated letters** on one line (other than G/M per group rules) are an error [V] NIST
   §3.3.5. More than 4 M words is an error [V].
10. **G41/G42** and G41.1/G42.1 are an error (`E-COMP`) in every profile, at the line where they
    appear (architecture §7): the controller would offset the path by a radius from its own tool
    table, so PathCraft cannot verify what is cut. G40 alone is accepted (it is in every preamble).
11. **G28/G30** with G41/G42 active is an error [V] LC-G. Every profile that accepts the code emits a
    hazard warning that semantics differ by controller (§2).
12. **M2/M30** end the read: lines after the program end are ignored with a warning [V] NIST
    §3.1, so the NIST reset list (§3.6.1) never matters to the reader.
13. **Unknown G/M codes** for the selected profile are an **error**, never a silent skip. This
    mirrors GRBL error 20 [V] GR-IF.
14. **Coordinates.** Track absolute vs work coordinates. Under G91, axis words are increments;
    under G91.1, I/J/K are offsets from the start; under G90.1, they are absolute.

## 6. Errors and warnings to raise (a minimal catalogue)

The codes are defined in `crates/gcode/src/diag.rs`.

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
| E-ARC-OFFPLANE | Arc centre offset for the axis normal to the plane (K on G17, J on G18, I on G19), RS274NGC profile (`arc_offplane_error`) | LC-G (centre-format words per plane); owner decision, issue #12 |
| E-ARC-RADIUS | Radius mismatch above tolerance | NIST §3.5.3.2; LC-G |
| E-ARC-R | R arc with no in-plane end point, or end = start | NIST §3.5.3.1 |
| E-ARC-P | P word on G2/G3 on a profile without turns (`arc_turns`: GRBL, `smoothieware`, `makera`) | GR-WIKI |
| E-INVTIME-F | G93 motion without F | LC-G |
| E-G53 | G53 without G0/G1, or with comp on; on the FluidNC profile, without G0/G1 in its own block | LC-G; FNC-G |
| E-COMP | G41/G42 or G41.1/G42.1 present | architecture §7 |
| E-UNITS-MID | G20/G21 changed after motion (configurable), or changed while an F is stored, on every profile: controllers differ on whether F converts at the word or at the move | [J]; oracle.md §2 |
| E-CONSTRUCT | `#`, `[ ]`, O-words, `*` checksums in v1 | [J] |
| E-FEED | Feed move with F never set or F = 0 (§5 item 8); negative values are E-VALUE | [J] |
| E-ARC-ROTARY | Arc block with a rotary axis word | architecture §7 |
| E-WCS-MID | WCS changed after motion (the new position is unknown to the reader) | [J] |
| E-REFPOS | Motion after a G28/G30 move (it starts from a stored position, which is controller state) | [J]; §2 |
| E-VALUE | Value out of range: negative F or S, non-integer T, G4 without P, P turns < 1, M6 without T | [J] |
| E-LIMIT | Line length, line count or event count above the reader's caps | architecture §13 |
| unsupported_axis_mode | A word for an axis the machine lacks (A/B/C; U/V/W in strict mode) | architecture §12 |
| W-NOUNITS | Motion before any G20/G21 | [J]; CEN/GR-CMD defaults differ |
| W-NOARCMODE | Arcs before G90.1/G91.1 on a profile whose arc distance mode is controller configuration (`arc_mode_configurable`; no built-in profile) | M3-MAN, M4-MAN |
| W-G28 | G28, G30, G28.1 or G30.1 present; the oracle blocks on it (owner decision). A G28/G30 move emits its intermediate point as a rapid, then a `ReferenceMove`; the position after it is unknown | §2 |
| W-RARC | R-format arc near 180° or 360° | NIST |
| W-LONGLINE | Line longer than the profile limit (256 NIST) | NIST; GR-IF err 11 |
| W-NDIGITS | N with more than 5 digits | NIST §3.3.1 |
| W-AFTEREND | Words after M2/M30 or after the second `%` (comments and blank lines are not reported); the oracle blocks on it: a sender that streams on sends lines that were never verified | NIST §3.1; oracle.md §2 |
| W-BLOCKDEL | `/` lines present | NIST §2.2.2 |
| W-M7M8 | M7 and M8 on one line | GH-REF |
| W-PATHCTL | G61.1 or G64 present, or G61 on a profile that does not document it as exact path (`g61_exact_path`; blending is controller configuration) | §2 item 4, §1 (D29); oracle.md §2 |
| W-UVW | U/V/W word, ignored (lenient mode only) | §3 |
| W-PCTCOMMENT | Line starting with `%` plus text, read as a comment (lenient mode only) | M3-MAN |
| W-ARC-OFFPLANE | Arc centre offset for the axis normal to the plane, ignored, on the profiles without `arc_offplane_error`; an arc error after it names the word | [J]; §5 item 6 |
| W-LIMIT | More warnings than the reader lists; the rest are counted | [J] |
| W-LASERM3 | M3 on a laser profile: constant power keeps the beam burning while the machine stands still or slows down; laser programs use M4 (dynamic power) | GR-LASER; oracle.md §2b |

## 7. Round-trip requirement

The reader must parse every line PathCraft emits for every v1 profile with zero errors and zero
warnings except W-G28 (never emitted). Every corpus program is posted, read back, and compared
move by move with its IR (`posted_programs_read_back_as_their_ir` in
`crates/engine/src/corpus_tests.rs`) [J]:

- each move's end position equals the IR's, rounded as the post writes it, within 1e-6 mm;
- each move's kind (rapid or feed) and feed, as written, match the IR's;
- a straight move that rounds to no change is absent, and the only other moves allowed are the
  post's own rapids (preamble, retracts between files) and the pieces an IR arc is written as:
  G2/G3 or chords at its feed, each ending within 0.001 mm of its circle and within its height
  range;
- a program with IR arcs writes G2/G3 (every corpus dialect, grbl-1.1, linuxcnc and fluidnc, has
  verified arcs).

The oracle judges the text against part, stock and machine, not against what the job asked for,
so this test is what catches a post that writes a different feed or position than the IR's.

## 8. Tags and source keys

Tags in this file: **[V]** verified in the cited document, **[U]** unverified (not in official
docs, or only in secondary sources), **[J]** engineering judgment with no document behind it.
Sources were last checked on 2026-10-22.

| Key | Source |
|---|---|
| NIST | Kramer, Proctor, Messina, *The NIST RS274NGC Interpreter – Version 3*, NISTIR 6556, 2000: https://tsapps.nist.gov/publication/get_pdf.cfm?pub_id=823374 |
| LC-OV | LinuxCNC G-code overview: https://linuxcnc.org/docs/html/gcode/overview.html |
| LC-G | LinuxCNC G-codes: https://linuxcnc.org/docs/html/gcode/g-code.html |
| LC-M | LinuxCNC M-codes: https://linuxcnc.org/docs/html/gcode/m-code.html |
| LC-MC | LinuxCNC, CNC Machine Overview (checked 2026-12-11): https://linuxcnc.org/docs/html/gcode/machining-center.html |
| LC-INI | LinuxCNC, INI Configuration (checked 2026-12-11): https://linuxcnc.org/docs/html/config/ini-config.html |
| GR-CMD | GRBL v1.1 Commands (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Commands |
| GR-IF | GRBL v1.1 Interface (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Interface |
| GR-CFG | GRBL v1.1 Configuration (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Configuration |
| GR-WIKI | GRBL wiki home: https://github.com/gnea/grbl/wiki |
| GR-FAQ | GRBL FAQ: https://github.com/gnea/grbl/wiki/Frequently-Asked-Questions |
| GR-LASER | GRBL v1.1 Laser Mode (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Laser-Mode |
| GR-CONF | GRBL v1.1 Configuration (wiki), `$30`–`$32`: https://github.com/gnea/grbl/wiki/Grbl-v1.1-Configuration |
| GH-REF | grblHAL G-code & M-code reference: https://grblhal.org/docs/reference/gcode/ |
| GH-SET | grblHAL settings reference (checked 2026-12-11): https://grblhal.org/docs/reference/settings |
| GH-COORD | grblHAL, Coordinate systems (checked 2026-12-11): https://grblhal.org/docs/concepts/coordinates |
| ESP32 | Grbl_Esp32 wiki, Supported GCodes (FluidNC predecessor): https://github.com/bdring/Grbl_Esp32/wiki/Supported-GCodes |
| FNC-G | FluidNC wiki, Supported Gcodes (checked 2026-12-08, as are the other FNC keys): http://wiki.fluidnc.com/en/features/supported_gcodes |
| FNC-CFG | FluidNC wiki, Top Level Keys: http://wiki.fluidnc.com/en/config/top_level_config_items |
| FNC-SP | FluidNC wiki, Spindles: http://wiki.fluidnc.com/en/config/config_spindles |
| FNC-ATC | FluidNC wiki, Using ATCs with FluidNC: http://wiki.fluidnc.com/en/features/atc |
| FNC-MAC | FluidNC wiki, Macros: http://wiki.fluidnc.com/en/config/macros |
| FNC-EXP | FluidNC wiki, GCode Parameters and Expressions: http://wiki.fluidnc.com/en/features/gcode_parameters_expressions |
| M3-MAN | *Using Mach3Mill*, Rev 1.84: https://www.machsupport.com/wp-content/uploads/2013/02/Mach3Mill_1.84.pdf |
| M4-MAN | *Mach4 CNC Controller Mill Programming Guide* v1.1 build 3775 (2014): http://www.machsupport.com/wp-content/uploads/2014/05/Mill%20GCode%20Programming.pdf |
| UC-MAN | UCCNC users manual, manual 1.0047 for software 1.2113: https://www.cncdrive.com/UCCNC/UCCNC_usersmanual.pdf |
| MAR-xxx | Marlin G-code pages, e.g. https://marlinfw.org/docs/gcode/G002-G003.html (the individual page is cited each time) |
| SMO | Smoothieware supported G-codes (checked 2026-12-09, as are SMO-G2 to SMO-GRBL): https://smoothieware.org/supported-g-codes |
| SMO-G2 | Smoothieware, G2 and G3: https://smoothieware.org/g2, https://smoothieware.org/g3 |
| SMO-G28 | Smoothieware, G28: https://smoothieware.org/g28 |
| SMO-G30 | Smoothieware, G30: https://smoothieware.org/g30 |
| SMO-GRBL | Smoothieware, grbl mode: https://smoothieware.org/grbl-mode |
| SMO-6AX | Smoothieware, 6 axis (checked 2026-12-11): https://smoothieware.org/6axis |
| SMO-END | Smoothieware, Endstops (checked 2026-12-11): https://smoothieware.org/endstops |
| SMO-CFG | Smoothieware, Configuration options (checked 2026-12-11): https://smoothieware.org/configuration-options |
| MKR-FW | README of Makera's Smoothieware branch for the Z1 (the build line only; no source file of the branch read): see the research repository's `controller-dialects.md`, "Makera Z1" |
| MASSO | MASSO supported G-codes: https://docs.masso.com.au/supported-g-codes |
| CEN | Centroid CNC12 v5.40+ Mill Operator Manual: https://www.centroidcnc.com/centroid_diy/downloads/operator_manuals/centroid-cnc12-mill-operator-manual.pdf (index: https://www.centroidcnc.com/centroid_diy/centroid_manuals.html) |
| C3D | Carbide 3D, Supported G-codes (Carbide Motion): https://guides.carbide3d.com/faq/supported-gcodes/ |

## 9. Controller acceptance

Each v1 dialect's output is accepted only when the real controller or its official simulator
runs it, in the owner's lab (roadmap M5 exit criterion). The parts of each dialect's set, and
why they were chosen, are in `xtask/src/acceptance.rs` (`SETS`); its tests keep every dialect
of the build with a set of at least three parts whose goldens hold every item below (a dialect
added later, Smoothieware with M1.18 and Makera with M1.20, fails them until its set is chosen).
The stock `smoothieware` dialect is to be the exception (D100): no controller of the owner's runs
it, so it will have no acceptance run and be marked as not accepted on hardware; the Makera
dialect is to be accepted on the owner's Makera Z1 Pro.

**Getting the files.** `cargo xtask acceptance` posts each set with `pathcraft-cli`, verifies
the written files again, checks that they equal their goldens byte for byte, and writes them
to `target/acceptance/<dialect>/` with a `README.md` manifest: the running order, each file's
tool, line count, longest line, arc lines and SHA-256, and the set's longest line with and
without the comment lines. Each part's stock, work offset and tools are in its
`corpus/<part>/README.md`. Only the files of that command are run; a file edited by hand is
not a result.

**Checklist**, per file of the set, in the manifest's order. Record the controller or
simulator and its version, and on GRBL the `$$` settings, before the first file.

1. **Preamble accepted.** The file loads (LinuxCNC: opens with no error in the preview) or
   streams with `ok` for every line up to the first motion, with no error or alarm. On GRBL,
   `$G` after the preamble shows `G21` (or `G20`), `G17`, `G90`, `G94` and `G54`.
2. **Arcs.** Every `G2`/`G3` line runs with no error (GRBL: no error 33, 34 or 35; LinuxCNC:
   no radius or arc error), and the cut follows the preview: helix entries, lead arcs and the
   rounded corners and island walls of `08-pocket-island`.
3. **Line length.** Every line is accepted (GRBL: no error 11); the manifest names the set's
   longest line.
4. **Tool change.** Every dialect splits tool changes into files (§1, "Tool changes"): no file
   holds `M6`; each ends with `M5` and `M30`, and the next one starts only after the operator
   has loaded its tool and set its Z zero, as the file's header comment says.
5. **Cut part.** The part matches its README's dimensions, with no gouge and no stock left on
   the drawing's faces beyond the README's intended leftover (tabs).

A failed item is a result too: it is recorded with the controller's message and the line, and
the fix (post or dialect) comes with a golden that changes.

**GRBL 1.1's line limit and arc radius tolerance.** GRBL's documentation states neither
(checked 2026-12-01): error 11 of GR-IF says "Max characters per line exceeded" with no
number, the 128-character serial receive buffer [V] GR-IF bounds a streamed line but is not
said to be the line limit, error 33 says the arc's target is invalid with no tolerance, and
`$12` [V] GR-CFG is the chord tolerance of arc segmentation, not a check of the radius. Both
are therefore measured on the owner's GRBL 1.1 controller, in air (spindle off, the tool well
above the work and fixtures), from a serial terminal after `G21 G17 G90 G91.1 G94`:

- **Line limit.** Send `G4 P0.01` (a dwell of 0.01 s) padded with trailing zeros to a total
  length of 60, 70, 80, 90, 100, 110, 120 and 127 characters. Record the longest line
  answered `ok` and the error of the first refused one.
- **Arc radius tolerance.** From `G0 X0 Y0`, the quarter arc `G2 X5 Y5 I5 J0 F500` has equal
  start and end radii (5 mm). Send it with the end `Y` raised by e = 0.001, 0.002, 0.005,
  0.01, 0.02, 0.05, 0.1, 0.2 and 0.5 mm (`G2 X5 Y5.001 I5 J0 F500`, ...), returning with
  `G0 X0 Y0` before each. Record the largest e answered `ok` and the error of the first
  refused one.

The measured values decide whether the GRBL dialect's 70-character line limit and the posts'
0.001 mm radius guarantee (§1) keep their margin; a change to the oracle's GRBL profile from
them is an owner decision (AGENTS.md, "Owner questions").

### Results: `grbl-1.1`

Controller or simulator, version, `$$` settings: (not yet run)

| Part | Date | Preamble | Arcs | Line length | Tool change | Cut part | Notes |
|---|---|---|---|---|---|---|---|
| `01-block` | | | | | | | |
| `08-pocket-island` | | | | | | | |
| `15-plate-two-tools` | | | | | | | |
| `16-linuxcnc-plate` | | | | | | | |

| Measured | Value | Controller, version | Date |
|---|---|---|---|
| Longest line accepted (characters) | | | |
| Largest arc radius mismatch accepted (mm) | | | |

### Results: `linuxcnc`

Controller or simulator, version: (not yet run)

| Part | Date | Preamble | Arcs | Line length | Tool change | Cut part | Notes |
|---|---|---|---|---|---|---|---|
| `01-block` | | | | | | | |
| `08-pocket-island` | | | | | | | |
| `15-plate-two-tools` | | | | | | | |
| `16-linuxcnc-plate` | | | | | | | |

### Results: `fluidnc`

FluidNC's set runs on its firmware on the owner's ESP32 without a machine (D88): each file to
its end with no alarm or error, and the position the controller reports at the end against the
file's last X, Y and Z words in place of a cut part. The configuration's `arc_tolerance_mm` is
recorded with the firmware version; each file's header names the value it relies on.

Firmware version, board, `arc_tolerance_mm`: (not yet run)

| Part | Date | Preamble | Arcs | Line length | Tool change | End position | Notes |
|---|---|---|---|---|---|---|---|
| `01-block` | | | | | | | |
| `08-pocket-island` | | | | | | | |
| `15-plate-two-tools` | | | | | | | |
| `16-linuxcnc-plate` | | | | | | | |
