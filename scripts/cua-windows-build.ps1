# cua-windows-build.ps1 - build the Goble Windows CUA helper payload.
#
# Usage (from any directory):
#   ./scripts/cua-windows-build.ps1 [-TargetRelease] [-Arch x64|arm64] [-SkipRust]
#
# Outputs goble-cua-windows.exe beside goble-cua-helper.exe in target/debug or
# target/release. Requires the .NET 10 SDK on PATH and Windows 10 build 19041+.
[CmdletBinding()]
param(
    [switch]$TargetRelease,
    [ValidateSet('x64', 'arm64')]
    [string]$Arch = 'x64',
    [switch]$SkipRust,
    [switch]$FrameworkDependent
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$NativeRoot = Join-Path $RepoRoot 'crates\goble-cua\native\windows'
$Configuration = if ($TargetRelease) { 'Release' } else { 'Debug' }
$Rid = "win-$Arch"
if ($TargetRelease) {
    $OutputDir = Join-Path $RepoRoot 'target\release'
} else {
    $OutputDir = Join-Path $RepoRoot 'target\debug'
}

function Write-Step([string]$Message) { Write-Host "==> $Message" }

if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) {
    throw '.NET 10 SDK is required to build the Windows CUA helper (dotnet not on PATH)'
}
$sdkVersion = (& dotnet --version).Trim()
if (-not $sdkVersion.StartsWith('10.')) {
    throw "The Windows CUA helper requires the .NET 10 SDK; found $sdkVersion"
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

if (-not $SkipRust) {
    Write-Step 'Building goble-cua-helper.exe'
    Push-Location $RepoRoot
    try {
        if ($TargetRelease) { & cargo build --release -p goble-cua } else { & cargo build -p goble-cua }
        if ($LASTEXITCODE -ne 0) { throw 'cargo build -p goble-cua failed' }
    } finally { Pop-Location }
    $rustHelper = Join-Path $OutputDir 'goble-cua-helper.exe'
    if (-not (Test-Path $rustHelper -PathType Leaf)) { throw "Rust helper is missing: $rustHelper" }
}

Write-Step "Ready: $exe"
