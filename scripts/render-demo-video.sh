#!/usr/bin/env bash
# Render the Goble product demo on a headless Linux host.
#
# The frames are NOT a screen recording. `apps/desktop/examples/demo_video.rs`
# mounts the real `RootView` on an in-memory store over a temporary git working
# tree, seeds the app's own state, and rasterizes one state snapshot per frame
# at 1600x1000. This script encodes those frames to H.264 and keeps the poster
# frame.
#
#   scripts/render-demo-video.sh [--debug] [--no-lto] [--skip-render]
#
# Outputs:
#   docs/design/demo/goble-demo.mp4
#   docs/design/demo/goble-demo-poster.png
#
# ffmpeg is required (`apt-get install ffmpeg` on Debian/Ubuntu). Nothing else
# is installed and no capture device or display server is used.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

profile=(--release)
skip_render=false
no_lto=false
for arg in "$@"; do
  case "$arg" in
    --debug) profile=() ;;
    --skip-render) skip_render=true ;;
    --no-lto) no_lto=true ;;
    *)
      echo "render-demo-video: unknown option $arg" >&2
      exit 2
      ;;
  esac
done
# The repository's release profile enables fat LTO. That needs several GB of
# memory for the final link; a small headless worker can run out. `--no-lto`
# keeps the optimized build and renders at the same speed without the LTO peak.
if [[ "$no_lto" == true ]]; then
  export CARGO_PROFILE_RELEASE_LTO=false
  export CARGO_PROFILE_RELEASE_DEBUG=0
fi

frames="${GOBLE_DEMO_FRAMES:-/tmp/goble-demo/frames}"
poster_src="${GOBLE_DEMO_POSTER:-/tmp/goble-demo/goble-demo-poster.png}"
out_dir="$root/docs/design/demo"
out="$out_dir/goble-demo.mp4"
poster="$out_dir/goble-demo-poster.png"

if ! command -v ffmpeg >/dev/null 2>&1 || ! command -v ffprobe >/dev/null 2>&1; then
  echo "render-demo-video: ffmpeg/ffprobe are required (apt-get install ffmpeg)" >&2
  exit 2
fi

if [[ "$skip_render" == false ]]; then
  echo "==> rendering real RootView frames"
  cargo run "${profile[@]}" -p goble-app --example demo_video -- \
    --frames "$frames" --poster "$poster_src"
fi

mkdir -p "$out_dir"
echo "==> encoding $out"
ffmpeg -hide_banner -loglevel error -y \
  -framerate 30 -i "$frames/frame-%05d.png" \
  -c:v libx264 -preset slow -crf 18 \
  -profile:v high -pix_fmt yuv420p \
  -movflags +faststart -r 30 \
  "$out"

cp "$poster_src" "$poster"

echo
echo "==> ffprobe"
ffprobe -v error \
  -show_entries stream=codec_name,profile,width,height,pix_fmt,r_frame_rate,avg_frame_rate,nb_frames \
  -show_entries format=duration,size,format_name \
  -of default=noprint_wrappers=1 "$out"
echo
ls -lh "$out" "$poster"
