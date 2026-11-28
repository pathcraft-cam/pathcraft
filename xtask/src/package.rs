//! `cargo xtask package [--format <f>[,<f>...]] [--binaries <dir>]`: the installers (M5.29).
//!
//! - **Formats:** `deb` and `appimage` (Linux), `nsis` (the per-user Windows setup), `zip` (the
//!   portable zip of `cargo xtask dist`). Without `--format`, what the host builds: on Linux
//!   `deb,appimage,zip`, on Windows `nsis,zip`. `app` and `dmg` (macOS) are refused until the
//!   owner's licence review of the objc2 crates and `dispatch` (docs/roadmap.md, "Open"); their
//!   configuration is prepared.
//! - **Building:** both executables in release mode, or the ones in `--binaries <dir>` (Windows
//!   executables for `nsis` on another host, say), then cargo-packager (a build tool, pinned to
//!   [`PACKAGER_VERSION`], not shipped; ATTRIBUTION.md, "Build tools") on a staging directory
//!   `<target>/package/stage`: the icons rendered from the app's icon drawn in code
//!   ([`icons`]), the licence texts ([`licences`]), the job MIME type and the NSIS template
//!   from `apps/pathcraft/packaging/`, and `packager.json`, the `[package.metadata.packager]` of
//!   `apps/pathcraft` with what is known only now (name, version, directories, the `.deb`'s
//!   `libc6` version read from the executables). The packages go to `<target>/package/out`.
//! - **Checks:** each package is read back ([`listing`]): it must hold both executables and
//!   every licence text; the `.deb` its desktop entry with the job type, the MIME type and
//!   the icons. The CLI packed in the `.deb` and in the AppImage runs from an empty directory
//!   with no `PATHCRAFT_*` variable (version and built-in machines, as `dist` checks), and
//!   the packed desktop app prints its version. The file lists are printed with each
//!   package's size and SHA-256.
//! - **Reproducible:** with `SOURCE_DATE_EPOCH` set (the release workflow sets the time of the
//!   tagged commit), the `.deb` is rewritten to depend only on its files and that time, and the
//!   files the NSIS setup installs carry it ([`stamp`]); the zip never holds a build time
//!   (`dist`). Without it the `.deb` and the setup carry the build time, and the run says so.

mod icons;
pub mod licences;
mod listing;
mod stamp;

use serde_json::Value;
use serde_json::json;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// The cargo-packager release the configuration is written for.
pub const PACKAGER_VERSION: &str = "0.11.8";

/// How to install it: native TLS instead of rustls keeps its own graph on the licence allowlist
/// (ATTRIBUTION.md, "Build tools").
const PACKAGER_INSTALL: &str = "cargo install cargo-packager --version 0.11.8 --locked \
                                --no-default-features --features cli,native-tls,native-tls/alpn";

/// The package whose `[package.metadata.packager]` holds the configuration.
const APP: &str = "pathcraft";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Deb,
    AppImage,
    Nsis,
    Zip,
    App,
    Dmg,
}

impl Format {
    fn parse(s: &str) -> Result<Format, String> {
        Ok(match s {
            "deb" => Format::Deb,
            "appimage" => Format::AppImage,
            "nsis" => Format::Nsis,
            "zip" => Format::Zip,
            "app" => Format::App,
            "dmg" => Format::Dmg,
            other => {
                return Err(format!(
                    "unknown format {other:?}: deb, appimage, nsis, zip (app and dmg wait)"
                ));
            }
        })
    }

    /// The name cargo-packager knows it by, for the formats it builds here.
    fn packager(self) -> Option<&'static str> {
        match self {
            Format::Deb => Some("deb"),
            Format::AppImage => Some("appimage"),
            Format::Nsis => Some("nsis"),
            Format::Zip | Format::App | Format::Dmg => None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Options {
    pub formats: Vec<Format>,
    pub binaries: Option<PathBuf>,
}

/// The formats a host builds when none is named.
fn default_formats(os: &str) -> Result<Vec<Format>, String> {
    match os {
        "linux" => Ok(vec![Format::Deb, Format::AppImage, Format::Zip]),
        "windows" => Ok(vec![Format::Nsis, Format::Zip]),
        "macos" => Err(MACOS_WAITS.to_owned()),
        other => Err(format!("no packages are defined for {other}")),
    }
}

const MACOS_WAITS: &str = "the macOS packages (app, dmg) are not built: they wait for the owner's \
                           licence review of the objc2 crates and `dispatch` (docs/roadmap.md, \
                           \"Open\"); [package.metadata.packager.macos] of apps/pathcraft is \
                           prepared";

/// `--format a,b` (also repeated) and `--binaries <dir>`, checked against the host `os`.
pub fn parse_args(args: &[String], os: &str) -> Result<Options, String> {
    let mut formats = Vec::new();
    let mut binaries = None;
    let mut rest = args;
    loop {
        match rest {
            [] => break,
            [flag, value, tail @ ..] if flag == "--format" => {
                for f in value.split(',').filter(|f| !f.is_empty()) {
                    let f = Format::parse(f)?;
                    if !formats.contains(&f) {
                        formats.push(f);
                    }
                }
                rest = tail;
            }
            [flag, value, tail @ ..] if flag == "--binaries" && binaries.is_none() => {
                binaries = Some(PathBuf::from(value));
                rest = tail;
            }
            [flag] if flag == "--format" || flag == "--binaries" => {
                return Err(format!("{flag} needs a value"));
            }
            [other, ..] => return Err(format!("package: unexpected argument {other:?}")),
        }
    }
    if formats.is_empty() {
        formats = default_formats(os)?;
    }
    for f in &formats {
        match f {
            Format::App | Format::Dmg => return Err(MACOS_WAITS.to_owned()),
            Format::Deb | Format::AppImage if os != "linux" => {
                return Err(format!(
                    "{f:?}: built on Linux only (linuxdeploy, Linux executables)"
                ));
            }
            Format::Nsis if os != "windows" && binaries.is_none() => {
                return Err(
                    "nsis on this host needs --binaries <dir> with pathcraft.exe and \
                            pathcraft-cli.exe built for Windows"
                        .to_owned(),
                );
            }
            Format::Zip if binaries.is_some() => {
                return Err(
                    "zip packs this host's own release build; leave out --binaries".to_owned(),
                );
            }
            _ => {}
        }
    }
    Ok(Options { formats, binaries })
}

/// cargo-packager: `$CARGO_PACKAGER`, else `cargo-packager` on the PATH, at [`PACKAGER_VERSION`].
fn packager(root: &Path) -> Result<PathBuf, String> {
    let exe = std::env::var_os("CARGO_PACKAGER")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cargo-packager"));
    let mut cmd = Command::new(&exe);
    cmd.arg("--version");
    let shown = super::output(root, cmd).map_err(|e| {
        format!("cargo-packager {PACKAGER_VERSION} is needed ({e}); install it with\n  {PACKAGER_INSTALL}\nor name it in CARGO_PACKAGER")
    })?;
    if shown.split_whitespace().nth(1) != Some(PACKAGER_VERSION) {
        return Err(format!(
            "{} printed {:?}; the configuration is written for cargo-packager \
             {PACKAGER_VERSION}:\n  {PACKAGER_INSTALL}",
            exe.display(),
            shown.trim()
        ));
    }
    Ok(exe)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn clear(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// Fills the staging directory with what the configuration names.
fn stage(root: &Path, meta: &Value, dir: &Path) -> Result<(), String> {
    for &s in icons::PNG_SIZES {
        let rgba = super::app_icon::rgba(s).ok_or_else(|| format!("icon: no {s} px icon"))?;
        write(
            &dir.join(format!("icons/{s}x{s}.png")),
            &icons::png(s, &rgba)?,
        )?;
    }
    let ico = icons::ico(icons::ICO_SIZES, &super::app_icon::rgba)?;
    write(&dir.join("icons/pathcraft.ico"), &ico)?;
    for (path, bytes) in licences::files(root, meta)? {
        write(&dir.join("licences").join(path), &bytes)?;
    }
    let packaging = root.join("apps/pathcraft/packaging");
    write(
        &dir.join("mime/pathcraft.xml"),
        &read(&packaging.join("pathcraft.xml"))?,
    )?;
    write(
        &dir.join("installer.nsi"),
        &read(&packaging.join("installer.nsi"))?,
    )?;
    Ok(())
}

/// The `.deb`'s dependencies read from the executables: `libc6` at the newest glibc version
/// they need, `libgcc-s1` when they link `libgcc_s`.
fn deb_depends(executables: &[Vec<u8>]) -> Vec<String> {
    let glibc = executables
        .iter()
        .filter_map(|b| listing::glibc_needed(b))
        .max();
    let mut out = Vec::new();
    if let Some((major, minor)) = glibc {
        out.push(format!("libc6 (>= {major}.{minor})"));
    }
    if executables
        .iter()
        .any(|b| b.windows(13).any(|w| w == b"libgcc_s.so.1"))
    {
        out.push("libgcc-s1".to_owned());
    }
    out
}

/// cargo-packager's configuration: `[package.metadata.packager]` of [`APP`] with the values
/// known only at packaging time.
fn config(
    meta: &Value,
    version: &str,
    binaries: &Path,
    out: &Path,
    depends: &[String],
) -> Result<Value, String> {
    let mut c = meta["packages"]
        .as_array()
        .and_then(|ps| ps.iter().find(|p| p["name"] == APP))
        .map(|p| p["metadata"]["packager"].clone())
        .filter(Value::is_object)
        .ok_or("cargo metadata: apps/pathcraft has no [package.metadata.packager]")?;
    let path = |p: &Path| {
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{}: the path is not valid text", p.display()))
    };
    c["name"] = json!(APP);
    c["version"] = json!(version);
    c["binariesDir"] = json!(path(binaries)?);
    c["outDir"] = json!(path(out)?);
    if !depends.is_empty() {
        if !c["deb"].is_object() {
            c["deb"] = json!({});
        }
        c["deb"]["depends"] = json!(depends);
    }
    Ok(c)
}

/// A package read back: its file list.
struct Built {
    path: PathBuf,
    files: Vec<String>,
}

fn require(what: &str, files: &[String], wanted: &[String]) -> Result<(), String> {
    let mut gone: Vec<String> = licences::missing(files.iter().map(String::as_str))
        .into_iter()
        .map(|l| format!("licences/{l}"))
        .collect();
    gone.extend(wanted.iter().filter(|w| !files.contains(w)).cloned());
    if gone.is_empty() {
        Ok(())
    } else {
        Err(format!("{what} lacks {}", gone.join(", ")))
    }
}

fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Runs the packed desktop app with `--version`: it must name `version` (no window opens).
fn app_version(app: &Path, version: &str) -> Result<(), String> {
    let out = Command::new(app)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run {}: {e}", app.display()))?;
    let shown = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || shown.trim() != format!("pathcraft {version}") {
        return Err(format!(
            "{} --version: {} {shown:?} {}",
            app.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    println!(
        "package: the packed {} prints {}",
        app.display(),
        shown.trim()
    );
    Ok(())
}

fn one_file(dir: &Path, suffix: &str) -> Result<PathBuf, String> {
    let mut found = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        if e.file_name().to_string_lossy().ends_with(suffix) {
            found.push(e.path());
        }
    }
    match found.as_slice() {
        [one] => Ok(one.clone()),
        _ => Err(format!(
            "{}: expected one *{suffix}, found {}",
            dir.display(),
            found.len()
        )),
    }
}

fn check_deb(out: &Path, scratch: &Path, version: &str) -> Result<Built, String> {
    let path = one_file(out, ".deb")?;
    let deb = read(&path)?;
    let control = listing::deb_control(&deb)?;
    println!(
        "package: {} control:\n{}",
        path.display(),
        control.trim_end()
    );
    if !control.lines().any(|l| l == format!("Package: {APP}")) {
        return Err(format!(
            "{}: the package is not named {APP}",
            path.display()
        ));
    }
    let data = listing::deb_data(&deb)?;
    let entries = listing::tar_entries(&data)?;
    let mut files: Vec<String> = entries
        .iter()
        .filter(|e| e.is_file)
        .map(|e| e.name.clone())
        .collect();
    files.sort();
    let mut wanted: Vec<String> = [
        "usr/bin/pathcraft",
        "usr/bin/pathcraft-cli",
        "usr/share/applications/pathcraft.desktop",
        "usr/share/mime/packages/pathcraft.xml",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    wanted.extend(
        icons::PNG_SIZES
            .iter()
            .map(|s| format!("usr/share/icons/hicolor/{s}x{s}/apps/pathcraft.png")),
    );
    require(&path.display().to_string(), &files, &wanted)?;
    let bytes_of = |name: &str| {
        entries
            .iter()
            .find(|e| e.name == name)
            .and_then(|e| data.get(e.data.clone()))
            .ok_or_else(|| format!("{}: no {name}", path.display()))
    };
    let desktop = String::from_utf8_lossy(bytes_of("usr/share/applications/pathcraft.desktop")?);
    for line in [
        "Exec=pathcraft %F",
        "MimeType=application/x-pathcraft-job",
        "Icon=pathcraft",
    ] {
        if !desktop.lines().any(|l| l == line) {
            return Err(format!(
                "{}: the desktop entry lacks {line:?}:\n{desktop}",
                path.display()
            ));
        }
    }
    let dir = scratch.join("deb");
    for (name, file) in [
        ("usr/bin/pathcraft-cli", "pathcraft-cli"),
        ("usr/bin/pathcraft", "pathcraft"),
    ] {
        let p = dir.join(file);
        write(&p, bytes_of(name)?)?;
        make_executable(&p)?;
    }
    super::dist::smoke_test(&dir.join("pathcraft-cli"), &dir, version)?;
    app_version(&dir.join("pathcraft"), version)?;
    Ok(Built { path, files })
}

fn check_appimage(out: &Path, scratch: &Path, version: &str) -> Result<Built, String> {
    let path = one_file(out, ".AppImage")?;
    let dir = scratch.join("appimage");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cmd = Command::new(&path);
    cmd.arg("--appimage-extract");
    super::output(&dir, cmd)?;
    let root = dir.join("squashfs-root");
    let files = listing::walk(&root)?;
    let wanted: Vec<String> = [
        "AppRun",
        "pathcraft.desktop",
        "usr/bin/pathcraft",
        "usr/bin/pathcraft-cli",
        "usr/share/mime/packages/pathcraft.xml",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    require(&path.display().to_string(), &files, &wanted)?;
    super::dist::smoke_test(&root.join("usr/bin/pathcraft-cli"), &dir, version)?;
    app_version(&root.join("AppRun"), version)?;
    Ok(Built { path, files })
}

fn check_nsis(out: &Path) -> Result<Built, String> {
    let path = one_file(out, "-setup.exe")?;
    let scripts = out.join(".cargo-packager/nsis");
    let mut files = Vec::new();
    for arch in std::fs::read_dir(&scripts).map_err(|e| format!("{}: {e}", scripts.display()))? {
        let arch = arch.map_err(|e| format!("{}: {e}", scripts.display()))?;
        files.extend(listing::nsis_files(&read(
            &arch.path().join("installer.nsi"),
        )?)?);
    }
    files.sort();
    let wanted = vec!["pathcraft.exe".to_owned(), "pathcraft-cli.exe".to_owned()];
    require(&path.display().to_string(), &files, &wanted)?;
    Ok(Built { path, files })
}

fn report(b: &Built) -> Result<(), String> {
    let bytes = read(&b.path)?;
    println!(
        "package: {} ({} bytes, SHA-256 {}), {} files:",
        b.path.display(),
        bytes.len(),
        super::sha256::hex(&bytes),
        b.files.len()
    );
    for f in &b.files {
        println!("  {f}");
    }
    Ok(())
}

pub fn run(root: &Path, meta: &Value, opts: &Options) -> Result<(), String> {
    let wanted: Vec<&str> = opts.formats.iter().filter_map(|f| f.packager()).collect();
    if !wanted.is_empty() {
        let exe = packager(root)?;
        let target = meta["target_directory"]
            .as_str()
            .map(PathBuf::from)
            .ok_or("cargo metadata: no target_directory")?;
        let base = target.join("package");
        let (stage_dir, out, scratch) = (base.join("stage"), base.join("out"), base.join("check"));
        for d in [&stage_dir, &out, &scratch] {
            clear(d)?;
        }
        let binaries = match &opts.binaries {
            Some(b) => std::path::absolute(b).map_err(|e| format!("{}: {e}", b.display()))?,
            None => {
                let mut cmd = super::cargo();
                cmd.args([
                    "build",
                    "--release",
                    "--locked",
                    "-p",
                    "pathcraft",
                    "-p",
                    "pathcraft-cli",
                ]);
                super::run(root, cmd)?;
                target.join("release")
            }
        };
        stage(root, meta, &stage_dir)?;
        let epoch = stamp::source_date_epoch(std::env::var("SOURCE_DATE_EPOCH").ok().as_deref())?;
        // The setup stores each file's modification time: the staged files and a copy of the
        // executables get the epoch (the build's own files keep their times for cargo).
        let binaries = match epoch {
            Some(epoch) => {
                let copy = base.join("bin");
                clear(&copy)?;
                for name in ["pathcraft", "pathcraft-cli"] {
                    for file in [name.to_owned(), format!("{name}.exe")] {
                        if binaries.join(&file).is_file() {
                            write(&copy.join(&file), &read(&binaries.join(&file))?)?;
                            make_executable(&copy.join(&file))?;
                        }
                    }
                }
                stamp::settle_times(&copy, epoch)?;
                stamp::settle_times(&stage_dir, epoch)?;
                copy
            }
            None => binaries,
        };
        let depends = if opts.formats.contains(&Format::Deb) {
            deb_depends(&[
                read(&binaries.join("pathcraft"))?,
                read(&binaries.join("pathcraft-cli"))?,
            ])
        } else {
            Vec::new()
        };
        let version = super::dist::version(meta)?;
        let c = config(meta, &version, &binaries, &out, &depends)?;
        let config_path = stage_dir.join("packager.json");
        let text = serde_json::to_string_pretty(&c).map_err(|e| format!("packager.json: {e}"))?;
        write(&config_path, text.as_bytes())?;
        let mut cmd = Command::new(exe);
        cmd.arg("--config")
            .arg(&config_path)
            .arg("--formats")
            .arg(wanted.join(","));
        super::run(&stage_dir, cmd)?;
        if opts.formats.contains(&Format::Deb) {
            let path = one_file(&out, ".deb")?;
            match epoch {
                Some(epoch) => {
                    write(&path, &stamp::deb(&read(&path)?, epoch)?)?;
                    println!(
                        "package: {} rewritten for SOURCE_DATE_EPOCH={epoch}: every time is \
                         the epoch, entries in name order",
                        path.display()
                    );
                }
                None => println!(
                    "package: SOURCE_DATE_EPOCH is not set: {} carries the build time and \
                     this file system's order, so another build gives other bytes",
                    path.display()
                ),
            }
        }
        if opts.formats.contains(&Format::Nsis) && epoch.is_none() {
            println!(
                "package: SOURCE_DATE_EPOCH is not set: the setup stores the build's file times"
            );
        }
        for f in &opts.formats {
            let built = match f {
                Format::Deb => check_deb(&out, &scratch, &version)?,
                Format::AppImage => check_appimage(&out, &scratch, &version)?,
                Format::Nsis => check_nsis(&out)?,
                _ => continue,
            };
            report(&built)?;
        }
        clear(&scratch)?;
    }
    if opts.formats.contains(&Format::Zip) {
        super::dist::run(root, meta)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str], os: &str) -> Result<Options, String> {
        parse_args(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), os)
    }

    #[test]
    fn formats_default_to_the_host_and_are_checked_against_it() {
        assert_eq!(
            args(&[], "linux").unwrap().formats,
            [Format::Deb, Format::AppImage, Format::Zip]
        );
        assert_eq!(
            args(&[], "windows").unwrap().formats,
            [Format::Nsis, Format::Zip]
        );
        assert!(
            args(&[], "macos")
                .unwrap_err()
                .contains("owner's licence review")
        );
        assert!(
            args(&["--format", "dmg"], "linux")
                .unwrap_err()
                .contains("objc2")
        );
        assert_eq!(
            args(&["--format", "deb,deb", "--format", "zip"], "linux")
                .unwrap()
                .formats,
            [Format::Deb, Format::Zip]
        );
        assert!(args(&["--format", "deb"], "windows").is_err());
        assert!(
            args(&["--format", "nsis"], "linux")
                .unwrap_err()
                .contains("--binaries")
        );
        let o = args(&["--format", "nsis", "--binaries", "w"], "linux").unwrap();
        assert_eq!(o.binaries, Some(PathBuf::from("w")));
        assert!(args(&["--format", "zip", "--binaries", "w"], "linux").is_err());
        assert!(
            args(&["--format", "rpm"], "linux")
                .unwrap_err()
                .contains("unknown format")
        );
        assert!(
            args(&["--format"], "linux")
                .unwrap_err()
                .contains("needs a value")
        );
        assert!(args(&["x"], "linux").is_err());
    }

    #[test]
    fn the_deb_depends_on_the_newest_glibc_and_libgcc_when_linked() {
        let a = b"\0libgcc_s.so.1\0GLIBC_2.34\0".to_vec();
        let b = b"\0GLIBC_2.39\0GLIBC_2.2.5\0".to_vec();
        assert_eq!(
            deb_depends(&[a, b.clone()]),
            ["libc6 (>= 2.39)", "libgcc-s1"]
        );
        assert_eq!(deb_depends(&[b]), ["libc6 (>= 2.39)"]);
        assert!(deb_depends(&[b"PE".to_vec()]).is_empty());
    }

    /// The configuration of apps/pathcraft: what the staging directory provides, the computed
    /// values added, and the per-user NSIS setup on zlib with PathCraft's template.
    #[test]
    fn the_configuration_is_the_metadata_with_the_computed_values() {
        let root = crate::workspace_root().unwrap();
        let mut cmd = crate::cargo();
        cmd.args(["metadata", "--format-version", "1", "--no-deps", "--locked"]);
        let meta: Value = serde_json::from_str(&crate::output(&root, cmd).unwrap()).unwrap();
        let deps = vec!["libc6 (>= 2.35)".to_owned()];
        let c = config(&meta, "1.2.3", Path::new("/b"), Path::new("/o"), &deps).unwrap();
        assert_eq!(c["name"], "pathcraft");
        assert_eq!(c["productName"], "PathCraft");
        assert_eq!(c["version"], "1.2.3");
        assert_eq!(c["binariesDir"], "/b");
        assert_eq!(c["outDir"], "/o");
        assert_eq!(c["deb"]["depends"], json!(deps));
        assert_eq!(c["deb"]["section"], "graphics");
        assert_eq!(c["nsis"]["installMode"], "currentUser");
        assert_eq!(c["nsis"]["compression"], "zlib");
        assert_eq!(c["nsis"]["template"], "installer.nsi");
        assert_eq!(c["icons"], json!(["icons/*.png"]));
        assert_eq!(c["resources"], json!(["licences"]));
        assert_eq!(
            c["fileAssociations"][0]["mimeType"],
            "application/x-pathcraft-job"
        );
        let bins: Vec<&str> = c["binaries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["path"].as_str().unwrap())
            .collect();
        assert_eq!(bins, ["pathcraft", "pathcraft-cli"]);
        // The paths it names are the ones `stage` writes.
        for p in [
            c["nsis"]["installerIcon"].as_str().unwrap(),
            "mime/pathcraft.xml",
        ] {
            assert!(
                ["icons/pathcraft.ico", "mime/pathcraft.xml"].contains(&p),
                "{p}"
            );
        }
        assert_eq!(
            c["deb"]["files"]["mime/pathcraft.xml"],
            "/usr/share/mime/packages/pathcraft.xml"
        );
    }

    /// The NSIS template keeps the setup to NSIS's zlib-licensed parts: zlib only, no plugin
    /// call (`name::function`), no administrator rights, and no file type (Windows would see
    /// `.json`).
    #[test]
    fn the_nsis_template_stays_on_zlib_and_needs_no_plugin() {
        let root = crate::workspace_root().unwrap();
        let t =
            std::fs::read_to_string(root.join("apps/pathcraft/packaging/installer.nsi")).unwrap();
        let code: Vec<&str> = t
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with(';') && !l.is_empty())
            .collect();
        assert!(code.contains(&"SetCompressor /SOLID zlib"));
        assert!(code.contains(&"RequestExecutionLevel user"));
        assert!(
            !code
                .iter()
                .any(|l| l.contains("SetCompressor") && !l.ends_with("zlib"))
        );
        assert!(
            !code.iter().any(|l| l.contains("::")),
            "a plugin call would put a DLL into the setup"
        );
        assert!(
            !code
                .iter()
                .any(|l| l.contains("HKLM") || l.contains("HKCR"))
        );
        assert!(
            code.iter()
                .any(|l| l.starts_with("Section /o \"pathcraft-cli on the PATH\""))
        );
        assert!(code.iter().any(|l| l.contains("$SMPROGRAMS")));
    }
}
