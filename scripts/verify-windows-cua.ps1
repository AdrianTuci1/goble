# verify-windows-cua.ps1 - Windows CUA qualification entry point (TODO 2153).
#
# Builds the MIT-DSH-derived .NET/UIA helper + desktop fixture + Rust helper,
# runs the portable protocol tests, checks the packaging/discovery layout, and
# (when an unlocked interactive desktop is available) runs the opt-in live
# windows_smoke fixture test covering background window-message input and the
# explicit SendInput system-input gate. No release is signed or published.
#
# Usage:
#   ./scripts/verify-windows-cua.ps1 -TargetRelease
#   $env:GOBLE_CUA_WINDOWS_DESKTOP_QUALIFY = '1'
#   ./scripts/verify-windows-cua.ps1 -TargetRelease -RunDesktopFixture
[CmdletBinding()]
param(
    [switch]$TargetRelease,
    [ValidateSet('x64', 'arm64')]
    [string]$Arch = 'x64',
    [switch]$SkipBuild,
    [switch]$SkipRustTests,
    [switch]$RunDesktopFixture,
    [string]$EvidencePath = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$OutputDir = if ($TargetRelease) { Join-Path $RepoRoot 'target\release' } else { Join-Path $RepoRoot 'target\debug' }
$Configuration = if ($TargetRelease) { 'Release' } else { 'Debug' }
if ($env:GOBLE_CUA_WINDOWS_DESKTOP_QUALIFY -eq '1') { $RunDesktopFixture = $true }
if ([string]::IsNullOrWhiteSpace($EvidencePath)) {
    $EvidencePath = Join-Path $OutputDir 'cua-windows-qualification.json'
}

$evidence = [ordered]@{
    platform = 'windows'
    architecture = $Arch
    configuration = $Configuration
    timestampUtc = [DateTime]::UtcNow.ToString('o')
    os = [System.Environment]::OSVersion.VersionString
    interactive = [System.Environment]::UserInteractive
    steps = @()
    artifacts = @{}
    ok = $false
}
function Add-Step([string]$Name, [bool]$Ok, [string]$Detail = '') {
    $script:evidence.steps += [ordered]@{ name = $Name; ok = $Ok; detail = $Detail }
    $mark = if ($Ok) { 'PASS' } else { 'FAIL' }
    Write-Host "$mark`: $Name $Detail"
    if (-not $Ok) { throw "$Name failed: $Detail" }
}
function Save-Evidence {
    $dir = Split-Path -Parent $script:EvidencePath
    if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
    $script:evidence | ConvertTo-Json -Depth 8 | Set-Content -Path $script:EvidencePath -Encoding UTF8
    Write-Host "evidence: $script:EvidencePath"
}

try {
    if (-not $SkipBuild) {
        $buildArgs = @{}
        if ($TargetRelease) { $buildArgs['TargetRelease'] = $true }
        $buildArgs['Arch'] = $Arch
        & (Join-Path $PSScriptRoot 'cua-windows-build.ps1') @buildArgs
        if ($LASTEXITCODE -ne 0) { throw "cua-windows-build.ps1 failed with exit code $LASTEXITCODE" }
        Add-Step 'build helper, fixture and Rust processes' $true $OutputDir
    }

    $windowsHelper = Join-Path $OutputDir 'goble-cua-windows.exe'
    $desktopFixture = Join-Path $OutputDir 'goble-cua-desktop-fixture.exe'
    $rustHelper = Join-Path $OutputDir 'goble-cua-helper.exe'
    foreach ($artifact in @($windowsHelper, $desktopFixture, $rustHelper)) {
        $exists = Test-Path $artifact -PathType Leaf
        if ($exists) { $evidence.artifacts[[System.IO.Path]::GetFileName($artifact)] = $artifact }
        Add-Step "artifact $([System.IO.Path]::GetFileName($artifact)) exists" $exists $artifact
    }

    # Packaging/discovery contract: the Rust helper finds goble-cua-windows.exe
    # beside itself or through GOBLE_CUA_WINDOWS_HELPER; the portable protocol
    # tests do not need a desktop.
    & dotnet run --project (Join-Path $RepoRoot 'crates\goble-cua\native\windows\tests\Protocol.Tests.csproj') --configuration Release
    Add-Step 'portable Windows helper protocol tests' ($LASTEXITCODE -eq 0) ''

    if (-not $SkipRustTests) {
        & cargo test --manifest-path (Join-Path $RepoRoot 'Cargo.toml') -p goble-cua --release
        Add-Step 'cargo test -p goble-cua (contract + helper process)' ($LASTEXITCODE -eq 0) ''
        & cargo test --manifest-path (Join-Path $RepoRoot 'Cargo.toml') -p goble-core --lib harness::tests::cua
        Add-Step 'host CUA policy/consent/attachment tests' ($LASTEXITCODE -eq 0) ''
    }

    if ($RunDesktopFixture) {
        if (-not [System.Environment]::UserInteractive) {
            throw 'live desktop fixture requires an interactive Windows desktop session (not a service session)'
        }
        $env:GOBLE_CUA_WINDOWS_DESKTOP_TEST = '1'
        $env:GOBLE_CUA_WINDOWS_FIXTURE = $desktopFixture
        & cargo test --manifest-path (Join-Path $RepoRoot 'Cargo.toml') -p goble-cua --release --test windows_smoke -- --nocapture
        Add-Step 'live UIA fixture: discovery, screenshot, background input, system-input gate' ($LASTEXITCODE -eq 0) ''
    } else {
        Add-Step 'live UIA fixture qualification skipped (run with -RunDesktopFixture on an unlocked interactive desktop)' $true 'opt-in'
    }

    $evidence.ok = $true
    Save-Evidence
    Write-Host 'PASS: Windows CUA qualification steps completed'
    exit 0
}
catch {
    $evidence.ok = $false
    $evidence.error = $_.Exception.Message
    Save-Evidence
    Write-Error $_
    exit 1
}
