# Windows counterpart of install-tools.sh: sets up a fresh Windows machine to build PathCraft and
# run `cargo xtask ci`:
#   1. the MSVC build tools (C++ workload, Windows SDK), which Rust's Windows target links with;
#      installed through winget when missing, or added to an existing Visual Studio or Build
#      Tools installation that lacks them (a large download; Windows asks for administrator
#      rights);
#   2. rustup, when missing (rustup-init.exe from static.rust-lang.org, checked against the
#      checksum published beside it), then the toolchain pinned in rust-toolchain.toml;
#   3. cargo-deny (the `deny` gate) and wasmtime (`cargo xtask golden --wasi`), pinned and
#      checksum-verified.
# Works in Windows PowerShell 5.1 and PowerShell 7; uses the tar.exe that Windows 10 and later
# ship. Running it again skips what is installed.
#
# Usage:  powershell -ExecutionPolicy Bypass -File scripts\install-tools.ps1 [-Prefix <dir>]
#         (default: %LOCALAPPDATA%\pathcraft-tools; binaries go to <prefix>\bin)
#
# Keep the versions in step with install-tools.sh.
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'pathcraft-tools')
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'  # Invoke-WebRequest is very slow with the progress bar

$CargoDenyVersion = '0.20.2'
$WasmtimeVersion = '49.0.4'

# Windows on Arm runs these x86_64 builds through emulation; cargo-deny publishes no Arm build.
$CargoDenySha256 = '975a22143262fd27476d19ee00c7af67978426e40e1dee94eed6bbade1cf87dc'
$WasmtimeSha256 = '00d14880dad5b490fe5f547785a9d6c02d40f24baa289daaf110f35fc0193885'

Set-Location (Split-Path -Parent $PSScriptRoot)
$bin = Join-Path $Prefix 'bin'
New-Item -ItemType Directory -Force -Path $bin | Out-Null

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('pathcraft-tools-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null

# Downloads $Url to $tmp\$File and checks it against the pinned SHA-256.
function Get-Verified([string]$Url, [string]$Sha256, [string]$File) {
    $path = Join-Path $tmp $File
    Invoke-WebRequest -Uri $Url -OutFile $path -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 -Path $path).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) {
        throw "checksum mismatch for ${File}: expected $Sha256, got $actual"
    }
    return $path
}

try {
    # 1. The MSVC build tools: found through vswhere, which every Visual Studio installation ships.
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $msvc = $null
    if (Test-Path $vswhere) {
        $msvc = & $vswhere -products * -latest -property installationPath `
            -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64
    }
    # A Visual Studio or Build Tools installation without the C++ tools gets the workload added
    # (winget would only report it as installed).
    $existing = $null
    if ((-not $msvc) -and (Test-Path $vswhere)) {
        $existing = & $vswhere -products * -latest -property installationPath
    }
    if ((-not $msvc) -and $existing) {
        Write-Host "install-tools: adding the C++ build tools to $existing (Windows asks for administrator rights)"
        $installer = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\setup.exe'
        $p = Start-Process -FilePath $installer -Wait -PassThru -ArgumentList @(
            'modify', '--installPath', "`"$existing`"",
            '--add', 'Microsoft.VisualStudio.Workload.VCTools', '--includeRecommended',
            '--passive', '--norestart')
        if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010) {
            throw "the Visual Studio Installer could not add the C++ build tools (exit code $($p.ExitCode))"
        }
        $msvc = $existing
    }
    if (-not $msvc) {
        if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
            throw ('The MSVC build tools are missing and winget is not available. Install "Build Tools ' +
                'for Visual Studio" with the "Desktop development with C++" workload ' +
                '(https://visualstudio.microsoft.com/visual-cpp-build-tools/), then run this again.')
        }
        Write-Host 'install-tools: installing the MSVC build tools through winget (several GB; Windows asks for administrator rights)'
        winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --accept-source-agreements `
            --accept-package-agreements --override `
            '--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        if ($LASTEXITCODE -ne 0) { throw 'winget could not install the MSVC build tools' }
    }

    # 2. rustup and the pinned toolchain.
    $cargoBin = Join-Path $HOME '.cargo\bin'
    if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) {
        if (Test-Path (Join-Path $cargoBin 'rustup.exe')) {
            $env:Path = "$cargoBin;$env:Path"
        } else {
            Write-Host 'install-tools: installing rustup'
            $url = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
            $init = Join-Path $tmp 'rustup-init.exe'
            Invoke-WebRequest -Uri $url -OutFile $init -UseBasicParsing
            # Saved to a file: PowerShell 5.1 may hand a download's Content back as bytes.
            Invoke-WebRequest -Uri "$url.sha256" -OutFile "$init.sha256" -UseBasicParsing
            $expected = ((Get-Content -Raw "$init.sha256").Trim() -split '\s+')[0]
            $actual = (Get-FileHash -Algorithm SHA256 -Path $init).Hash.ToLowerInvariant()
            if ($actual -ne $expected.ToLowerInvariant()) {
                throw "checksum mismatch for rustup-init.exe: expected $expected, got $actual"
            }
            # No default toolchain: rust-toolchain.toml names the one this repository uses.
            & $init -y --default-toolchain none --profile minimal
            if ($LASTEXITCODE -ne 0) { throw 'rustup-init failed' }
            $env:Path = "$cargoBin;$env:Path"
        }
    }
    # Installs the channel, components and targets from rust-toolchain.toml.
    rustup toolchain install --no-self-update
    if ($LASTEXITCODE -ne 0) { throw 'rustup toolchain install failed' }

    # 3. cargo-deny and wasmtime.
    $name = "cargo-deny-$CargoDenyVersion-x86_64-pc-windows-msvc"
    $archive = Get-Verified `
        "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CargoDenyVersion/$name.tar.gz" `
        $CargoDenySha256 "$name.tar.gz"
    tar -xzf $archive -C $tmp
    if ($LASTEXITCODE -ne 0) { throw "tar failed on $name.tar.gz" }
    Copy-Item -Force (Join-Path $tmp "$name\cargo-deny.exe") (Join-Path $bin 'cargo-deny.exe')

    $name = "wasmtime-v$WasmtimeVersion-x86_64-windows"
    $archive = Get-Verified `
        "https://github.com/bytecodealliance/wasmtime/releases/download/v$WasmtimeVersion/$name.zip" `
        $WasmtimeSha256 "$name.zip"
    Expand-Archive -Force -Path $archive -DestinationPath $tmp
    Copy-Item -Force (Join-Path $tmp "$name\wasmtime.exe") (Join-Path $bin 'wasmtime.exe')
}
finally {
    Remove-Item -Recurse -Force $tmp
}

& (Join-Path $bin 'cargo-deny.exe') --version
& (Join-Path $bin 'wasmtime.exe') --version

cargo --version
Write-Host 'install-tools: done. Open a new terminal so that cargo and rustup are on its PATH.'

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not (($userPath -split ';') -contains $bin)) {
    Write-Host "install-tools: add $bin to your PATH, for example:"
    Write-Host "  [Environment]::SetEnvironmentVariable('Path', `"$bin;`$([Environment]::GetEnvironmentVariable('Path','User'))`", 'User')"
}
