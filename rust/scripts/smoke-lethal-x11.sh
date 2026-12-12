#!/usr/bin/env bash
# Linux X11 lethal-hit presentation smoke test. Captures actual window frames.
# Requires Xvfb, xauth, xdotool, Mesa GL, and Python 3 + Pillow.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
if [[ $# -eq 0 ]]; then
    set -- "$(mktemp -d -t dual-lethal-smoke.XXXXXX)"
fi
export LIBGL_ALWAYS_SOFTWARE=1
if [[ "$1" != "--inside-xvfb" ]]; then
    out="$(realpath -m "$1")"
    mkdir -p "$out"
    cd "$root/rust"
    cargo build --locked -p dual-client --release
    exec xvfb-run -a -s '-screen 0 1920x1080x24 +extension GLX' \
        bash "$root/rust/scripts/smoke-lethal-x11.sh" --inside-xvfb "$out"
fi
out="$2"
"$root/rust/target/release/dual-client" >"$out/client.log" 2>&1 &
pid=$!
cleanup() {
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
}
trap cleanup EXIT
wid="$(timeout 12 xdotool search --sync --onlyvisible --name '^Dual$' | head -n1)"
xdotool windowsize "$wid" 1280 720
xdotool windowmove "$wid" 0 0
xdotool windowfocus "$wid"
sleep 0.45
xdotool key 4
sleep 3.5
xdotool mousemove --window "$wid" 640 100 keydown x
sleep 1
/usr/bin/python3 - "$out" <<'PY'
from PIL import ImageGrab
import pathlib
import subprocess
import sys
import time

out = pathlib.Path(sys.argv[1])
subprocess.run(["xdotool", "keyup", "x"], check=True)
start = time.monotonic()
for index in range(35):
    image = ImageGrab.grab(bbox=(0, 0, 1280, 720))
    elapsed = time.monotonic() - start
    image.save(out / f"frame-{index:02d}-{elapsed:.3f}.png")
    time.sleep(0.025)
PY
xdotool key r
sleep 0.35
/usr/bin/python3 - "$out" <<'PY'
from PIL import ImageGrab
import pathlib
import sys
ImageGrab.grab(bbox=(0, 0, 1280, 720)).save(pathlib.Path(sys.argv[1]) / "next-round.png")
PY
kill -0 "$pid"
printf 'Captured lethal transition in %s. Review images for freeze, score, fade and next round.\n' "$out"
