# cua-windows-build.ps1 - build the Goble Windows CUA helper payload.
#
# Usage (from any directory):
#   ./scripts/cua-windows-build.ps1 [-TargetRelease] [-Arch x64|arm64] [-SkipRust]
#                                   [-OutputDirectory DIR] [-SkipFixture]
#
# Outputs goble-cua-windows.exe (plus its self-contained .NET runtime files
# beside it) and goble-cua-helper.exe in target/debug or target/release (or
# -OutputDirectory). Release packaging uses
#   -TargetRelease -SkipRust -SkipFixture -OutputDirectory target/release/cua-windows
# so the installer can copy the whole publish directory without mixing it with
# the app binaries. Requires the .NET 10 SDK (or a newer SDK able to target
# net10.0, e.g. runners that also preinstall a newer preview) on PATH and
# Windows 10 build 19041+.
[CmdletBinding()]
param(
    [switch]$TargetRelease,
    [ValidateSet('x64', 'arm64')]
    [string]$Arch = 'x64',
    [switch]$SkipRust,
    [switch]$SkipFixture,
    [switch]$FrameworkDependent,
    [string]$OutputDirectory
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$NativeRoot = Join-Path $RepoRoot 'crates\goble-cua\native\windows'
$Configuration = if ($TargetRelease) { 'Release' } else { 'Debug' }
$Rid = "win-$Arch"
if ($OutputDirectory) {
    $OutputDir = $OutputDirectory
} elseif ($TargetRelease) {
    $OutputDir = Join-Path $RepoRoot 'target\release'
} else {
    $OutputDir = Join-Path $RepoRoot 'target\debug'
}

function Write-Step([string]$Message) { Write-Host "==> $Message" }

if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) {
    throw '.NET 10 SDK is required to build the Windows CUA helper (dotnet not on PATH)'
}
$sdkVersion = (& dotnet --version).Trim()
# Accept .NET 10 and newer SDKs: newer runners install a preview/next major as
# the default `dotnet --version` while still carrying the net10.0 targeting
# packs, and CI has already proven those SDKs build and test the helper. Only
# reject SDKs older than 10 (which cannot target net10.0).
$sdkMajor = 0
if ($sdkVersion -match '^(\d+)\.') { $sdkMajor = [int]$Matches[1] }
if ($sdkMajor -lt 10) {
    throw "The Windows CUA helper requires the .NET 10 (or newer) SDK; found $sdkVersion"
}

Write-Step 'Restoring locked Windows helper solution'
& dotnet restore (Join-Path $NativeRoot 'cua-windows.slnx') --locked-mode
if ($LASTEXITCODE -ne 0) { throw 'dotnet restore failed' }

Write-Step 'Running portable Windows protocol tests'
& dotnet run --project (Join-Path $NativeRoot 'tests\Protocol.Tests.csproj') --configuration Release --no-restore
if ($LASTEXITCODE -ne 0) { throw 'Windows protocol tests failed' }

Write-Step "Publishing goble-cua-windows.exe ($Rid)"
if (-not (Test-Path $OutputDir)) { New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null }
$publishArgs = @(
    'publish', (Join-Path $NativeRoot 'entry\CuaWindows.csproj'),
    '--configuration', $Configuration,
    '--runtime', $Rid,
    '--no-restore',
    '--output', $OutputDir
)
if (-not $FrameworkDependent) { $publishArgs += @('--self-contained', 'true') }
& dotnet @publishArgs
if ($LASTEXITCODE -ne 0) { throw 'dotnet publish failed' }
$exe = Join-Path $OutputDir 'goble-cua-windows.exe'
if (-not (Test-Path $exe -PathType Leaf)) { throw "Published helper is missing: $exe" }

if (-not $SkipFixture) {
    Write-Step 'Publishing the private Windows desktop fixture'
    $fixtureArgs = @(
        'publish', (Join-Path $NativeRoot 'desktop-tests\DesktopFixture.csproj'),
        '--configuration', $Configuration,
        '--runtime', $Rid,
        '--no-restore',
        '--output', $OutputDir
    )
    if (-not $FrameworkDependent) { $fixtureArgs += @('--self-contained', 'true') }
    & dotnet @fixtureArgs
    if ($LASTEXITCODE -ne 0) { throw 'dotnet publish desktop fixture failed' }
    $fixtureExe = Join-Path $OutputDir 'goble-cua-desktop-fixture.exe'
    if (-not (Test-Path $fixtureExe -PathType Leaf)) { throw "Desktop fixture is missing: $fixtureExe" }
}

if (-not $SkipRust) {
    Write-Step 'Building goble-cua-helper.exe'
    Push-Location $RepoRoot
    try {
        if ($TargetRelease) { & cargo build --release -p goble-cua } else { & cargo build -p goble-cua }
        if ($LASTEXITCODE -ne 0) { throw 'cargo build -p goble-cua failed' }
    } finally { Pop-Location }
    $defaultRustDir = if ($TargetRelease) { Join-Path $RepoRoot 'target\release' } else { Join-Path $RepoRoot 'target\debug' }
    $rustHelper = Join-Path $defaultRustDir 'goble-cua-helper.exe'
    if (-not (Test-Path $rustHelper -PathType Leaf)) { throw "Rust helper is missing: $rustHelper" }
    $resolvedOut = (Resolve-Path $OutputDir).Path
    $resolvedDefault = (Resolve-Path $defaultRustDir).Path
    if ($resolvedOut -ne $resolvedDefault) {
        Copy-Item $rustHelper (Join-Path $OutputDir 'goble-cua-helper.exe') -Force
    }
}

Write-Step "Ready: $exe"
