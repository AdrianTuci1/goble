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

- **Release builds**: `.github/workflows/release.yml` builds `goble-app` with
  `--features webview`, and `scripts/release.sh` does the same for local
  release builds and universal macOS slices.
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

| Platform / configuration | Qualification | Evidence |
|---|---|---|
| Linux x86_64, `--features webview` compile | _to be filled by the verification run_ | `cargo check -p goble-app --features webview` |
| Linux x86_64 default build (GTK-free) | _to be filled_ | `cargo check -p goble-app` / tests without feature |
| Linux x86_64 runtime WebView creation | _to be filled_ | Xvfb/X11 preview / screenshot |
| Windows x86_64 | _to be filled_ | compile-only / not runtime-qualified here |
| macOS arm64/x86_64 | _to be filled_ | same |

Tests: feature-gated fallback copy, URL normalization/commit, committed URL
sync, navigation request state, frame-scoped visibility, close/destroy signal,
download destination sanitization/collision, external-open handler wiring,
runtime status propagation, and edge-to-edge surface bounds.
