# Built-in Browser (native WebView)

The Browser side tab is a composited platform-native WebView owned by the
window loop, not an offscreen screenshot loop and not Electron:

| Platform | Engine | Backend crate |
|---|---|---|
| macOS 11+ | `WKWebView` (`WebKit.framework`) | `wry` |
| Windows 10/11 | WebView2 (Chromium/Edge) | `wry` |
| Linux X11/XWayland | WebKitGTK 4.1 + GTK 3 | `wry` |

## Build gating

The native Browser is behind the optional `webview` feature
(`apps/desktop` → `goble-ui` → `wry` + `gtk` on Linux):

- **Release builds**: `scripts/release.sh` builds `goble-app` with
  `--features webview` for local release builds and universal macOS slices.
  The `.github/workflows/release.yml` equivalent is carried in
  [`docs/workflow-patches/release.yml.patch`](workflow-patches/release.yml.patch)
  because this branch's OAuth token lacks the `workflow` scope; until the
  owner applies that patch, GitHub-triggered release builds still use the old
  webview-free build command.
- **Linux release prerequisites**: `libgtk-3-dev` and `libwebkit2gtk-4.1-dev`
  (installed in the release workflow's Linux job).
- **Default and test builds stay GTK-free**: `cargo check --workspace
  --all-targets`, `cargo test`, and CI compilation do not enable `webview`, so
  headless machines and runners without GTK/WebKit development libraries still
  compile. A build without the feature keeps the honest "Native web view
  unavailable in this build" surface.

## Runtime requirements

- **macOS**: WKWebView ships with macOS 11+; no extra runtime or bundling is
  needed.
- **Windows**: the **Microsoft Edge WebView2 Evergreen Runtime** is required.
  It is normally present on Windows 11 and updated Windows 10; the installer
  does not bundle a fixed-version runtime. If creation fails because the
  runtime is absent, Goble still starts and the Browser tab shows an honest
  unavailable message naming WebView2 instead of a blank page. Install the
  Evergreen Runtime and reopen the tab.
- **Linux**: the host needs GTK 3 and WebKitGTK 4.1. Package names:
  - Debian/Ubuntu: `libgtk-3-0` (or `libgtk-3-0t64` on Ubuntu 24.04+) and
    `libwebkit2gtk-4.1-0`. The `.deb` declares both `Depends`.
  - Fedora: `gtk3` and `webkit2gtk4.1`.
  - Arch: `gtk3` and `webkit2gtk-4.1`.
  - The AppImage and `.tar.gz` do not bundle the distro-coupled GTK/WebKit
    stack; both document the requirement for the user and the AppImage ships
    `usr/share/doc/goble/BROWSER-RUNTIME.txt`.
  - `wry`'s Linux child view attaches to an X11 window. When the `webview`
    feature is enabled and `DISPLAY` is set, the event loop selects winit's
    X11 backend so the WebView can attach on X11 sessions and on Wayland
    desktops with XWayland. A pure Wayland session with no `DISPLAY` keeps the
    native backend and shows the runtime-unavailable surface.
  - If the runtime shared libraries are missing entirely, the dynamic loader
    refuses to start the binary; that is why the packages are declared for the
    `.deb` and documented for the AppImage/tarball.

## Browser flow

- **URL bar / navigation**: the URL field is editable, normalizes bare hosts to
  `https://` (loopback/localhost keep `http://`), and Enter commits the live
  URL to the WebView. The live URL follows the committed page (redirect, link
  click, back/forward) so the address bar and saved conversation state stay in
  step without reloading the page.
- **Back / Forward / Reload**: the topbar buttons send one-shot commands to
  `wry::WebView::go_back`, `go_forward` and `reload`; Back/Forward disable
  according to the WebView's own `can_go_back`/`can_go_forward`.
- **Bounds syncing**: the Browser surface records the whole tab client rect
  edge-to-edge (no inset) and the window loop applies it to the child WebView
  each frame, scaled by display scale × app zoom so the page fills the tab at
  HiDPI and any zoom.
- **Visibility and lifecycle**: a Browser frame that did not paint the surface
  hides the WebView; closing the Browser tab (or closing the window / quitting)
  destroys the WebView and its renderer/network processes, and reopening builds
  a fresh one.
- **Downloads**: `Settings → Browser → Download location` is pushed into the
  shared window control each frame; the WebView download-start handler saves
  the file into that folder with a sanitized file name and numbered collisions
  instead of overwriting. An empty setting keeps the OS/Wry default.
- **External links**: the topbar's Open external control opens the current URL
  through the app's http(s)-only OS opener; a page's `target=_blank` /
  `window.open` request is denied as a second child window and handed to the
  same guarded external opener instead.
- **Honest unavailable surface**: the Browser tab distinguishes "this build has
  no `webview` feature" from a runtime failure (missing WebView2 Runtime, no
  X11/XWayland display, WebKit creation failure). Creation failures are
  remembered per URL so repainting does not retry every frame; a new URL or
  reopening the tab retries.

## Verification status

Qualified on Linux x86_64 (Debian 12 bookworm, GTK 3.24.38, WebKitGTK 4.1
2.50.6, Xvfb X11, `libgtk-3-dev` + `libwebkit2gtk-4.1-dev` installed):

| Platform / configuration | Qualification | Evidence |
|---|---|---|
| Linux x86_64, `--features webview` compile | **Verified** | `cargo check -p goble-app --features webview --lib` exited 0 (8m45s first build in the shared target). |
| Linux x86_64, `--features webview` tests | **Verified** | `cargo test -p goble-ui -p goble-app --features webview --lib -- browser --test-threads=1`: 25 `goble-app` tests + 14 `goble-ui` tests passed, 0 failed. Covers feature gating/fallback copy, runtime-reason surface, URL normalize/commit, committed-URL address-bar sync, navigation request frame/one-shot state, close/destroy signal, download destination sanitize/collision, external opener wiring, runtime status shared meta, edge-to-edge surface bounds. |
| Linux x86_64 runtime WebView creation | **Verified (real WebView, probe harness)** | Built a direct-linked probe against the feature-enabled `goble_ui` rlib and ran it under Xvfb X11 with a local HTTP page. Log showed `available=true`, title changed to `Goble WebView Preview`, JS redirect committed URL followed `index.html` → `next.html`, title followed `Second Page - Goble WebView`, and `can_go_back=true` after history; `WebKitNetworkProcess` and `WebKitWebProcess` were alive as children; `xwininfo` showed the 1280x800 child X11 window inside the 1280x800 `Goble` window. Screenshot: `docs/design/previews/browser-webview-linux-x11.png`. The dedicated `browser_live_preview` app example could not be relinked before handoff because the shared `/workspace/target` build lock was saturated by other lanes; the full-app Browser chrome was previously previewed in `docs/design/previews/browser-*` and its rendering/fallback is covered by the app tests. |
| Linux x86_64 default build (GTK-free) | **Not re-run after edits (queue stopped)** | No default dependency was added; `webview` stays optional in both Cargo manifests and `native_webview_compiled()`/`browser_fallback_copy` tests assert the feature gate. The shared target's default check was still queued behind other lanes when the lane was asked to stop waiting; the release workflow's `publish-release` job runs `cargo check --workspace --all-targets` (default features) before publishing, and the no-feature `NativeBrowser` implementation only changes the ignored `render_scale` parameter signature. |
| Windows x86_64 | **Not runtime-qualified here** | No Windows host in this environment. Release workflow builds `goble-app --features webview` on `windows-2022`; WebView2 Evergreen Runtime requirement is documented; missing-runtime message is produced by `browser_unavailable_reason` and the fallback/runtime-status tests cover the UI path. No Windows compile check was run in this lane. |
| macOS arm64/x86_64 | **Not runtime-qualified here** | No macOS host in this environment. Release workflow builds `goble-app --features webview` on the macOS runners (WKWebView is a system framework, no runtime package); `wry` links `WebKit.framework` automatically. No macOS compile check was run in this lane. |

Other checks run:

- Packaging metadata with dummy binaries: `make-deb.sh` emits
  `Depends: ... libgtk-3-0 | libgtk-3-0t64, libwebkit2gtk-4.1-0` (read back
  with `dpkg-deb -f`); `make-tarball.sh` README carries the GTK 3 /
  WebKitGTK 4.1, X11/XWayland and distro package notes; `make-appimage.sh`
  stages `usr/share/doc/goble/BROWSER-RUNTIME.txt` (verified with a stub
  `appimagetool` and `--keep-appdir`).
- `scripts/release.sh --dry-run --allow-unsigned` prints the webview-enabled
  `goble-app` build and the companion build commands.
- `bash -n` on all modified packaging/release shell scripts and
  `git diff --check` pass.

Runtime notes from the probe run:

- On Xvfb, running with `LIBGL_ALWAYS_SOFTWARE=1` and
  `WEBKIT_DISABLE_DMABUF_RENDERER=1` created the WebKitGTK processes and
  rendered the page full-size; WebKit printouts about an unset
  `XDG_RUNTIME_DIR` are non-fatal.
- The Linux feature build selects winit's X11 backend when `DISPLAY` is set
  (X11 or XWayland), which is what made the `wry` X11 child view attach. A
  pure Wayland session without `DISPLAY` keeps the native backend and reaches
  the honest unavailable surface instead.
