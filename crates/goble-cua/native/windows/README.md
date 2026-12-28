# Windows CUA native helper (`goble-cua-windows.exe`)

This is the Goble-packaged Windows `.NET`/UIA helper, derived with attribution
from the MIT-licensed DSH `cua-windows` native helper (see `NOTICE.md` and
`LICENSE-DSH-MIT`). It is a separate helper process spawned by the Rust
`goble-cua-helper.exe` Windows backend; the host always speaks the same Goble
JSONL protocol (`method`/`params` → `result`/`error`) on every OS.

## Building on Windows

Requirements: Windows 10 2004 (build 19041) or newer, .NET 10 SDK, Rust stable.

From the repository root (PowerShell):

```powershell
./scripts/cua-windows-build.ps1 -TargetRelease
# builds target/release/goble-cua-helper.exe and publishes the self-contained
# .NET helper (goble-cua-windows.exe plus its runtime files) beside it

# For release installer packaging, publish into a dedicated directory so the
# installer stages the whole publish output without mixing it with app files:
./scripts/cua-windows-build.ps1 -TargetRelease -SkipRust -SkipFixture `
  -OutputDirectory target/release/cua-windows
```

Manual equivalent:

```powershell
dotnet restore crates/goble-cua/native/windows/cua-windows.slnx --locked-mode
dotnet run --project crates/goble-cua/native/windows/tests/Protocol.Tests.csproj --configuration Release --no-restore
dotnet publish crates/goble-cua/native/windows/entry/CuaWindows.csproj `
  --configuration Release --runtime win-x64 --self-contained true `
  --no-restore --output target/release
cargo build --release -p goble-cua
```

The Rust Windows backend locates `goble-cua-windows.exe` via
`GOBLE_CUA_WINDOWS_HELPER`, or beside `goble-cua-helper.exe`.

## Protocol

`goble-cua-windows.exe --goble-stdio [--allow-system-input]
[--input-gap-ms N] [--text-event-interval-ms MS]`

The helper accepts the shared Goble methods and emits the shared envelopes;
`getCapabilities` advertises the four disruption levels, level-1 system input
remains gated by `--allow-system-input`, and background input uses Win32
window messages (`PostMessage`) without moving the cursor. Explicit system
input uses `SendInput` and requires the intended foreground window.

See `docs/computer-use.md` for the full Windows semantics, security notes, and
the Linux/Windows CI and local Windows VM verification plan.


## Qualification entry point

On an unlocked interactive Windows 10 19041+/11 desktop:

```powershell
./scripts/verify-windows-cua.ps1 -TargetRelease -RunDesktopFixture
```

This builds the .NET/UIA helper, Rust helper and WinForms desktop fixture,
checks the packaged layout, runs the portable protocol tests and Rust CUA
contract/policy tests, then runs `tests/windows_smoke.rs` against the fixture
(discovery, UIA tree, screenshots, background window-message input without
cursor movement, held-input release and the explicit SendInput gate) and
writes `target/release/cua-windows-qualification.json`. The active
`desktop-platform-unit-windows` job in `.github/workflows/ci.yml` runs the
portable C# tests and Rust CUA/updater tests on `windows-latest`; the full
fixture qualification template is in `docs/cua-windows-ci.yml` and is opt-in
with `qualify_desktop=true`. A live-desktop run has not been recorded in this
repository yet, so Windows parity is not claimed beyond the implemented
contract and opt-in fixture.
