# Contributing to PathCraft

Thank you for helping. The rules for every change, by humans and AI agents alike, are in
[AGENTS.md](AGENTS.md); read it before your first change. This file covers the legal side.

## Licence: inbound = outbound

PathCraft is dual-licensed under MIT OR Apache-2.0. Unless you explicitly state otherwise, any
contribution you intentionally submit for inclusion in PathCraft, as defined in the Apache-2.0
licence, is dual-licensed the same way, without any additional terms or conditions. There is no
contributor licence agreement (CLA).

You keep the copyright to your contributions. The notices in `LICENSE-MIT` and `NOTICE` therefore
name "The PathCraft contributors" as the copyright holder. If you write code as part of your job,
make sure your employer agrees to its release under these terms before you submit it.

## No sign-off (D31, D127)

No commit needs a `Signed-off-by:` line, from the owner, an agent or an outside contributor alike;
there is no Developer Certificate of Origin check. The licence grant above covers every
contribution, so a sign-off would add nothing to it. An outside pull request states the
clean-room statement below in its description, and the reviewer checks that it is there before
approving the pull request.

Commits written with an AI agent carry a `Co-Authored-By:` trailer for the agent. The human who
submits the change is responsible for it, as for any other code they submit.

## Clean room

PathCraft is implemented from papers, textbooks, public specifications and controller
documentation, never from the source code of copyleft CAM or firmware projects (AGENTS.md
rule 5). This holds without a sign-off. With every change you confirm, humans and agents alike,
in the commit message or the pull request description:

> For this change I did not read the source code of copyleft CAM or firmware projects (such as
> FreeCAD CAM, OpenCAMLib, GRBL, grblHAL, FluidNC, LinuxCNC, Marlin, PyCAM or CAMotics).

If your change implements or changes an algorithm, name what it is based on (paper, book chapter,
spec section) in the module's `//! Source:` note. Controller behaviour is cited with a tag and
source key in [docs/gcode.md](docs/gcode.md).
