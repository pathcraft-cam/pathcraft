# upgrade-nsis.ps1 -New <setup.exe> -Version <version> [-Previous <setup.exe>]: installs the
# previous release's setup silently (when given), installs the new one over it, checks the
# installed version, and uninstalls (the release workflow's upgrade test, M5.30). Without a
# previous setup the new one is installed twice: a fresh installation, then over itself.
# The setup is per user and needs no administrator rights. A silent run installs the default
# components (the program and the Start menu entry); the PATH option is not exercised here.
param(
  [Parameter(Mandatory = $true)][string]$New,
  [Parameter(Mandatory = $true)][string]$Version,
  [string]$Previous = ""
)
$ErrorActionPreference = "Stop"

$dir = Join-Path $env:LOCALAPPDATA "Programs\PathCraft"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.p3rd1x.pathcraft"
$link = Join-Path ([Environment]::GetFolderPath("Programs")) "PathCraft.lnk"

function Install([string]$setup) {
  $p = Start-Process -FilePath $setup -ArgumentList "/S" -Wait -PassThru
  if ($p.ExitCode -ne 0) { throw "upgrade: $setup /S ended with $($p.ExitCode)" }
}

function Installed() {
  (Get-ItemProperty -Path $key -Name DisplayVersion).DisplayVersion
}

if ($Previous -ne "") {
  Install $Previous
  Write-Host "upgrade: installed the previous release, $(Installed)"
  if ((Installed) -eq $Version) { throw "upgrade: the previous release is already at $Version" }
  & (Join-Path $dir "pathcraft-cli.exe") --version
} else {
  Install $New
  Write-Host "upgrade: no previous release: installed $(Installed) fresh, now over itself"
}

Install $New

if ((Installed) -ne $Version) { throw "upgrade: the registry names $(Installed), expected $Version" }
$cli = & (Join-Path $dir "pathcraft-cli.exe") --version
if ($LASTEXITCODE -ne 0 -or $cli -ne "pathcraft-cli $Version") {
  throw "upgrade: the installed pathcraft-cli prints '$cli', expected $Version"
}
foreach ($f in @("pathcraft.exe", "uninstall.exe", "licences\ATTRIBUTION.md")) {
  if (-not (Test-Path (Join-Path $dir $f))) { throw "upgrade: $f is not installed" }
}
if (-not (Test-Path $link)) { throw "upgrade: no Start menu entry" }
# The installed CLI works from an empty directory: it lists the built-in machines.
$empty = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP "pathcraft-empty") -Force
Push-Location $empty
try {
  & (Join-Path $dir "pathcraft-cli.exe") call machine.list | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "upgrade: the installed pathcraft-cli cannot list machines" }
} finally { Pop-Location }

# `_?=` keeps the uninstaller in place, so that it can be waited for; it then cannot delete
# itself or the folder, which are removed here and must be all that is left.
$p = Start-Process -FilePath (Join-Path $dir "uninstall.exe") -ArgumentList "/S", "_?=$dir" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "upgrade: the uninstaller ended with $($p.ExitCode)" }
$left = @(Get-ChildItem -Path $dir -Recurse -File | Where-Object { $_.Name -ne "uninstall.exe" })
if ($left.Count -ne 0) { throw "upgrade: the uninstaller left $($left.FullName -join ', ')" }
if (Test-Path $key) { throw "upgrade: the uninstall entry is still in the registry" }
if (Test-Path $link) { throw "upgrade: the Start menu entry is still there" }
Remove-Item -Recurse -Force $dir
Write-Host "upgrade: PathCraft $Version installed over $(if ($Previous) { $Previous } else { 'itself' }), checked and uninstalled"
