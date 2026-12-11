# Goble product demo

`goble-demo.mp4` is a 24 second, 1600x1000, 30 fps H.264 demo of the real
desktop UI. It was rendered on a headless Linux host, not captured from a Mac
screen:

- `apps/desktop/examples/demo_video.rs` mounts the production `RootView` on an
  in-memory store over a temporary git working tree. It seeds real app state
  (three projects, conversations, a live agent turn, a real Review side tab)
  and rasterizes one state snapshot per frame through the same CPU preview
  rasterizer used by `docs/design/previews`.
- The visible pointer and click pulse are composited by the generator; the
  timeline drives the app's own state builders (conversation selection,
  composer draft/caret, turn status, live tool calls, plan checklist, Review
  tab and diff scroll).
- `scripts/render-demo-video.sh` encodes the frames with
  `ffmpeg -c:v libx264 -pix_fmt yuv420p -movflags +faststart` and writes the
  poster frame.

## Regenerate

```bash
scripts/render-demo-video.sh              # release build + encode
scripts/render-demo-video.sh --no-lto     # optimized, low-memory final link
scripts/render-demo-video.sh --debug      # faster build, slower render
scripts/render-demo-video.sh --skip-render
```

`ffmpeg`/`ffprobe` must be on `PATH` (Debian/Ubuntu: `apt-get install ffmpeg`).
Use `--no-lto` on a low-memory host: the repo's release profile uses fat LTO,
whose final link can exceed 4 GB; turning LTO off for this render does not
change the output. No repository dependency is added: the example uses the
previews' existing dev-dependencies (`fontdue`, `resvg`, `image`, `tempfile`,
`anyhow`).

## Poster

`goble-demo-poster.png` is the frame at 18.2 s, with the Review side panel open
on the real working-tree diff.
