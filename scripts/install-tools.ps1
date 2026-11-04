# Windows counterpart of install-tools.sh: installs the tools `cargo xtask ci` needs beyond Rust
# itself, pinned and checksum-verified: cargo-deny (the `deny` gate) and wasmtime
# (`cargo xtask golden --wasi`). Also installs the toolchain pinned in rust-toolchain.toml when
# rustup is present. Works in Windows PowerShell 5.1 and PowerShell 7; uses the tar.exe that
# Windows 10 and later ship.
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

if (Get-Command rustup -ErrorAction SilentlyContinue) {
    # Installs the channel, components and targets from rust-toolchain.toml.
    rustup toolchain install --no-self-update
    if ($LASTEXITCODE -ne 0) { throw 'rustup toolchain install failed' }
}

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

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not (($userPath -split ';') -contains $bin)) {
    Write-Host "install-tools: add $bin to your PATH, for example:"
    Write-Host "  [Environment]::SetEnvironmentVariable('Path', `"$bin;`$([Environment]::GetEnvironmentVariable('Path','User'))`", 'User')"
}
