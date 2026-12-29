# Installing and the first start

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

PathCraft is two programs: `pathcraft`, the desktop app, and `pathcraft-cli`, the command line
(which is also the MCP server for agents). Both carry the machine library and the examples
inside them and run from any directory. Nothing is written outside the program folder except your settings ([below](#where-your-settings-live)) and,
after a crash, its report.

## The package

A release has, for Windows, a setup (`…-setup.exe`, installed for your user only) and a
portable zip; for Linux x86_64, a `.deb` and a portable zip; and `SHA256SUMS`, the checksums of
them all. No macOS package is released. The portable zip,
`pathcraft-<version>-<platform>.zip`, holds one folder with the two programs and, in `licences/`, the licence texts (`LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`,
`ATTRIBUTION.md`, the licences of the app's fonts and the notice of its built-in Hershey
engraving fonts, and jagua-rs's MPL-2.0 licence with where
its source is). Unpack it where you keep programs and
start `pathcraft` from there. To use `pathcraft-cli` from any terminal, put the folder on your
`PATH`.

The builds are **not code-signed**. Windows and macOS therefore warn before the first start of
a build that was downloaded; the sections below show how to start it anyway. Only do that for
a package you got from the project or built yourself, and compare its checksum with
`SHA256SUMS` first:

```sh untested
sha256sum -c --ignore-missing SHA256SUMS  # Linux
Get-FileHash pathcraft-*                  # Windows PowerShell: compare with SHA256SUMS
```

## Windows

Run the setup, which installs for your user without administrator rights, or unpack the zip
(right-click, "Extract All…") and start `pathcraft.exe`.

At the first start of a downloaded build, Windows shows "Windows protected your PC". Click
**More info**, then **Run anyway**. Windows asks once per file, so `pathcraft-cli.exe` asks
again when you first start it from the Explorer; started from a terminal it does not.

The programs need no Visual C++ runtime. The app needs a graphics driver with DirectX 12 or
Vulkan.

## macOS

No macOS package is released; build it from source ([below](#building-from-source)). A
program built on your own Mac is not blocked. A zip of `cargo xtask dist` copied from another
Mac is: at its first start macOS refuses
with a message that it cannot check the program. Close the message, open **System Settings**,
go to **Privacy & Security**, scroll to the note that `pathcraft` was blocked, click **Open
Anyway** and confirm with your password. Do the same for `pathcraft-cli` when macOS blocks it.

The app draws with Metal, which every supported Mac has.

## Linux

Install the `.deb` (it needs glibc 2.35 or newer) and start *PathCraft* from your desktop's
menu or `pathcraft` from a terminal:

```sh untested
sudo apt install ./pathcraft*.deb
```

Or unpack the zip and start `pathcraft`:

```sh untested
unzip pathcraft-*.zip
cd pathcraft-*/
./pathcraft
```

The app needs a graphics driver with Vulkan (Mesa's software driver lavapipe also works) and
loads the Wayland or X11 libraries of your desktop when it starts. Dropping files onto the
window works on X11; on Wayland use the app's file dialogs.

## Building from source

With [rustup](https://rustup.rs) installed, the repository's `rust-toolchain.toml` selects the
compiler by itself. On Windows, `scripts\install-tools.ps1` sets up the MSVC build tools and
rustup on a fresh machine ([README](../../README.md), "Build and run").

```sh untested
cargo run --release -p pathcraft                # the desktop app
cargo run --release -p pathcraft-cli -- --help  # the command line
cargo xtask dist                                # the portable zip of this platform, in target/dist/
```

## The first start

The app opens on its start screen. From there you start a job, open one, or open one of the
built-in examples; [From a part to a verified program](first-program.md) goes on from here.

On the command line, check the installation with the version, the machine library and one of
the built-in examples:

```sh
pathcraft-cli --version
pathcraft-cli call machine.list
pathcraft-cli validate builtin:examples/07-pocket-rect/job.json
```

```json output
{
  "ok": true,
  "diagnostics": [],
  "value": { "machine": "generic-grbl-300x300", "operations": 1, "parts": 1, "setups": 1, "tools": 1 }
}
```

`pathcraft-cli --help` lists the commands and the names of the built-in examples.

## Where your settings live

Both programs keep what is yours in one configuration directory, created when something is
first written to it:

| Platform | Directory |
|---|---|
| Windows | `%APPDATA%\pathcraft` |
| macOS | `~/Library/Application Support/pathcraft` |
| Linux | `$XDG_CONFIG_HOME/pathcraft`, else `~/.config/pathcraft` |

It holds your tool libraries (`tool-libraries/*.json`), your own machines (`machines/*.json`,
see [Choosing a machine and controller](machines.md)), the app's preferences, its panel layout,
its list of recent files and its autosave folder (`autosave/`). A fresh installation starts
with a library of demo tools, "My tools"; it is written to `tool-libraries/my-tools.json` when
you first change it. A `tools.json` in the directory is read as a library: the app copies it
into `tool-libraries/` once and leaves the file as it is.
Setting `PATHCRAFT_CONFIG_DIR` moves the directory.

To uninstall, remove the setup's installation in Windows' installed apps, remove the `.deb`
with your package manager, or delete the zip's program folder. Delete the configuration directory too if you do not want to
keep your tools and machines.

If a program ever fails with an `internal_panic` error, it has written a crash report (without
part data, paths reduced to file names) to `pathcraft-crash` in the temporary directory, or to
`PATHCRAFT_CRASH_DIR`. Attach it when you report the problem.
