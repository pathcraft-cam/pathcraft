# Controller dialects

Per-controller G-code facts, the documented preambles, and the recommended v1 controller list.
They feed the `Dialect` values in `crates/post` and the parser's dialect options. The rules that
pathcraft applies on top (safe common subset, parser specification) are in
[architecture §6 and §7](../architecture.md#6-post-processor-design-pathcraft-post-l4). Add new
controller facts here, with a tag and a source key. Section numbers (§n) refer to this file.

Sources last checked on 2026-10-22. Clean room: only user documentation, wikis, manuals and public specs were read. No firmware or CAM source code was opened. One web search returned a summary of a GitHub issue that quoted GRBL firmware code. That material is **not** used as a source here and is flagged where it touches a claim (§1.1).

The tags **[V]**, **[U]** and **[J]** are defined in the [README](README.md#evidence-tags).

## Sources (short keys used below)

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

## 1. Per-controller facts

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
- **Modal groups.** See [architecture §7.2](../architecture.md#72-modal-groups-to-model-nist-table-4-v-with-linuxcncgrbl-additions-v-lc-ov-gr-cmd) [V] NIST Table 4. LinuxCNC adds G90.1/G91.1 (arc distance), G95, G33, G73, G38.x and others to its groups [V] LC-OV, LC-G.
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

## 2. Per-controller preambles

This table records what each controller documents. The preamble the post always emits, and the
default output (safe common subset), are design rules in
[architecture §6](../architecture.md#6-post-processor-design-pathcraft-post-l4); where a row
here differs, the architecture wins. The order follows the NIST execution order [V] NIST Table 8. Everything goes on its own line(s) so that one rejected word fails visibly.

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

## 3. Recommended v1 controller list [J] (proposed, open: D3)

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

## 4. Open items and unverified facts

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
- **Multi-axis (not researched yet; needed before M6, open question D22).** Which v1
  controllers drive a rotary axis, and how: axis words, wrap/rollover behaviour, `G93`
  inverse-time feed, TCP modes. The claim that GRBL 1.1 drives only X, Y and Z is unverified.
  Also open: 4th-axis inverse kinematics and singularity handling, wrapped-toolpath methods, and
  tri-dexel comparison against the part.
