#!/usr/bin/env bash
# Manual visual smoke test of the actual Linux Macroquad window under Xvfb.
# Requires cargo, Xvfb, xauth, xdotool, Python 3 + Pillow (ImageGrab), and Mesa GL.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
export LIBGL_ALWAYS_SOFTWARE=1
if [[ $# -eq 0 ]]; then
    set -- "$(mktemp -d -t dual-x11-smoke.XXXXXX)"
fi
if [[ "$1" != "--inside-xvfb" ]]; then
    out="$(realpath -m "$1")"
    mkdir -p "$out"
    cd "$root/rust"
    cargo build --locked -p dual-client --release
    exec xvfb-run -a -s '-screen 0 1920x1080x24 +extension GLX' \
        bash "$root/rust/scripts/smoke-local-x11.sh" --inside-xvfb "$out"
fi
out="$2"
client="$root/rust/target/release/dual-client"
pid=""
cleanup() {
    if [[ -n "$pid" ]]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        pid=""
    fi
}
trap cleanup EXIT
start_client() {
    "$client" > "$out/$1.log" 2>&1 &
    pid=$!
    wid="$(timeout 12 xdotool search --sync --onlyvisible --name '^Dual$' | head -n1)"
    xdotool windowsize "$wid" 1280 720
    xdotool windowmove "$wid" 0 0
    xdotool windowfocus "$wid"
    sleep 0.5
    xdotool getwindowgeometry "$wid"
    kill -0 "$pid"
}
snap() {
    /usr/bin/python3 - "$out/$1.png" <<'PY'
import sys
from PIL import ImageGrab
ImageGrab.grab(bbox=(0, 0, 1280, 720)).save(sys.argv[1])
PY
    test -s "$out/$1.png"
}
click() {
    xdotool mousemove --window "$wid" "$1" "$2" click 1
    sleep 0.35
}
start_client mode
snap startup
click 1008 44
snap menu
click 520 304
click 760 420
snap draft
click 760 548
snap cancelled
xdotool key Tab
sleep 0.35
snap reopened
click 520 304
click 760 420
click 520 548
snap confirmed
sleep 3.5
snap combat
xdotool key p
sleep 0.35
snap paused
xdotool key Tab
sleep 0.35
snap paused_menu
xdotool key Escape
sleep 0.35
snap paused_return
kill -0 "$pid"
cleanup

start_client match
xdotool key 4
for round in 1 2 3; do
    sleep 3.35
    xdotool mousemove --window "$wid" 640 100
    xdotool keydown x
    sleep 1
    xdotool keyup x
    sleep 0.65
    snap "round-$round"
    if [[ "$round" != 3 ]]; then
        xdotool key r
    fi
done
xdotool key r
sleep 0.35
snap rematch
kill -0 "$pid"
printf 'Captured screenshots in %s. Inspect images to verify state; capture alone is not a pass.\n' "$out"
