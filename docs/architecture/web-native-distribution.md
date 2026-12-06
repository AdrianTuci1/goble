# Web distribution of the native desktop UI

Status: proposal, 2026-12-07.

## Problem

`apps/desktop` is the product UI: Rust + wgpu + winit, drawing an
immediate-mode tree and owning the real `DesktopState` (files, PTY, store,
models). `apps/web` is a separate Expo/React Native reimplementation, so every
UI change has to be made twice and the two products drift. `apps/mobile` is
intentionally independent and stays out of this plan.

The goal is to ship the *actual* Rust desktop UI in a browser, without keeping
a second web UI, while keeping the first load and the frame cost small.

## Options

### A. WASM client reusing `goble-ui` (recommended)

Compile the UI tree and painter to `wasm32-unknown-unknown`, render into a
canvas through wgpu (WebGPU, WebGL2 fallback), and move every native operation
behind the existing daemon protocol. The browser becomes a UI client of a
`goble-daemon` (local or remote) instead of a second product.

Pros: one UI implementation; pixel-identical components; no server-side
rendering cost; works with the existing remote-workspace model.
Cons: needs a backend boundary and a wasm platform layer; browser has no
arbitrary FS/PTY; parity takes weeks.

### B. Stream the native window

Run the native binary on a server and stream damage-encoded frames
(WebRTC/H.264 or WebP) into a canvas, with input forwarded to winit.

Pros: pixel-identical from day one and every feature works; fastest MVP.
Cons: a server session per user, 30–80 ms latency, offline is impossible,
and the browser is only a viewer.

### C. Hybrid

A small WASM shell for chat/read-only plus streaming for Files/Terminal/
Browser. Best perceived startup, worst maintenance; only worth it if A's
startup budget cannot be met.

**Recommendation: A.** It is the only option that removes the duplicate web
product while preserving the native UI as the single source of truth. B is the
fallback if full parity is needed before A reaches it.

## Target architecture

```
browser
  apps/desktop-web (new, wasm)
    winit web canvas + wgpu WebGPU/WebGL2
    goble-shell (RootView, actions, snapshots)   <- shared with apps/desktop
    Backend trait
        |  WebSocket (goble-daemon-protocol)
        v
  goble-daemon (native, local or remote)
        files, git, PTY, store, models, workflows, artifacts
```

1. **Extract the shell from the platform.** Move `RootView` and the action
   layer out of `apps/desktop` into a `goble-shell` crate that depends only on
   `goble-ui`, `goble-core` and a narrow `Backend` trait. `apps/desktop`
   keeps the native window, PTY, store and clipboard and implements the trait
   over `DesktopState`.
2. **Browser backend.** A second implementation speaks `goble-daemon-protocol`
   over WebSocket (the protocol and client already exist for remote
   workspaces), streams state snapshots/events and sends commands. No browser
   storage is treated as the source of truth.
3. **Web platform layer in `goble-ui`.** Add a `web` backend: canvas surface,
   pointer/keyboard/wheel events, clipboard, fonts; gate the mac/windows/linux
   modules with `cfg`. winit 0.30 and wgpu 25 support this, but the tree is
   currently native-only (`cargo check -p goble-ui --target
   wasm32-unknown-unknown` fails first at `getrandom`, then at the platform
   modules — a wasm feature set and `js` entropy source are required).
4. **`apps/web` becomes the host page**, not a second app: static HTML/JS that
   loads the wasm bundle, service worker, cache headers and the daemon URL.
   `apps/mobile` is untouched.

## Optimisation plan

- **Payload**: `wasm-opt -O3`, Brotli/gzip, per-panel dynamic imports
  (review, files, terminal, browser, markdown renderer), no duplicated RN
  runtime. Budget: ≤ 2.5 MB Brotli initial UI, ≤ 4 MB after opening Files.
- **Runtime**: render on demand (no idle 60 fps), cap DPR at 2, one canvas,
  damage-based redraw, text atlas reuse, suspend when the tab is hidden,
  keep input latency under one frame.
- **Startup**: shell + last conversation snapshot first, panels lazily;
  cache wasm/assets immutably; IndexedDB only for cold-start hints, never as
  truth.
- **Backend**: batch RPC by frame, binary snapshots where possible, subscribe
  to daemon events instead of polling, compress large diffs.
- **Quality gates**: Lighthouse/perf budget in CI, wasm size check, a
  Playwright smoke test that opens a conversation, sends a prompt, opens
  Review/File/Terminal.

## Phases

1. **Boundary (1–2 weeks)**: `goble-shell` + `Backend` trait; native app still
   green; no behaviour change.
2. **WASM shell (2–3 weeks)**: canvas renderer + web platform layer; chat list,
   transcript and composer against a read-only daemon; first real browser build.
3. **Panels (2–3 weeks)**: Overview/Review/Files/Find/markdown, context menus,
   side-panel chrome, all through the daemon.
4. **Terminal + browser (2 weeks)**: PTY stream through the daemon; browser tab
   keeps its native webview in desktop and uses an iframe/WebSocket bridge in web.
5. **Parity + optimisation (2 weeks)**: settings, menus, popovers, perf budgets,
   retire the React web app, deploy static hosting.

Estimated **9–12 weeks** for parity; a chat-only proof of concept is **3–4
weeks**. Streaming (option B) is **2–3 weeks** for a pixel-identical MVP but
keeps a server in the loop.

## Decision

Adopt A, with B as the documented fallback. Mobile remains a separate Expo app
that shares only design tokens and protocol types, never UI code.
