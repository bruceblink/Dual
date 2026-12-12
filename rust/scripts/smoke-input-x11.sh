#!/usr/bin/env bash
# Linux X11 smoke test for concurrent local input and focus transitions.
# Requires Xvfb, xauth, xdotool, xmessage, Mesa GL and Python 3 + Pillow.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
if [[ $# -eq 0 ]]; then
    set -- "$(mktemp -d -t dual-input-smoke.XXXXXX)"
fi
export LIBGL_ALWAYS_SOFTWARE=1
if [[ "$1" != "--inside-xvfb" ]]; then
    out="$(realpath -m "$1")"
    mkdir -p "$out"
    cd "$root/rust"
    cargo build --locked -p dual-client --release
    exec xvfb-run -a -s '-screen 0 1920x1080x24 +extension GLX' \
        bash "$root/rust/scripts/smoke-input-x11.sh" --inside-xvfb "$out"
fi

out="$2"
"$root/rust/target/release/dual-client" >"$out/client.log" 2>&1 &
pid=$!
probe=""
cleanup() {
    xdotool keyup d keyup j keyup z keyup b 2>/dev/null || true
    if [[ -n "$probe" ]]; then
        kill "$probe" 2>/dev/null || true
        wait "$probe" 2>/dev/null || true
    fi
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
}
trap cleanup EXIT
wid="$(timeout 12 xdotool search --sync --onlyvisible --name '^Dual$' | head -n1)"
xdotool windowsize "$wid" 1280 720
xdotool windowmove "$wid" 0 0
xdotool windowfocus "$wid"
sleep 0.5
snap() {
    /usr/bin/python3 - "$out/$1.png" <<'PY'
from PIL import ImageGrab
import sys
ImageGrab.grab(bbox=(0, 0, 1280, 720)).save(sys.argv[1])
PY
}
xdotool key 4
sleep 3.5
snap initial
xdotool keydown d keydown j
sleep 0.32
xdotool keyup d keyup j
sleep 0.6
snap moved
xdotool keydown z keydown b
sleep 0.12
xdotool keyup z keyup b
snap both-shots

# Reset to stationary players before testing focus: residual movement inertia
# would otherwise be confused with stale keyboard input.
xdotool key r
sleep 3.5
xmessage -name DualFocusProbe -geometry 240x120+1450+120 -buttons OK:0 "Focus probe" >/dev/null 2>&1 &
probe=$!
pw="$(timeout 10 xdotool search --sync --onlyvisible --class '^Xmessage$' | head -n1)"
xdotool windowfocus "$wid"
sleep 0.25
snap before-focus
xdotool windowfocus "$pw"
sleep 0.25
snap focus-lost
xdotool keydown d keydown j
sleep 0.7
snap still-paused
xdotool windowfocus "$wid"
sleep 0.7
xdotool key p
sleep 0.85
snap resumed-held
xdotool keyup d keyup j
sleep 0.25
snap released
xdotool keydown d keydown j
sleep 0.3
xdotool keyup d keyup j
sleep 0.6
snap fresh-press
kill -0 "$pid"

/usr/bin/python3 - "$out" <<'PY'
from PIL import Image
import pathlib
import sys

out = pathlib.Path(sys.argv[1])

def load(name):
    return Image.open(out / (name + ".png")).convert("RGB")

def centers(name):
    image = load(name)
    def center(y0, y1, color):
        xs = [x for y in range(y0, y1) for x in range(20, 1260)
              if image.getpixel((x, y)) == color]
        assert len(xs) >= 300, (name, color, len(xs))
        return (min(xs) + max(xs)) / 2
    return center(600, 640, (244, 244, 244)), center(80, 120, (20, 20, 24))

def ammo(name):
    image = load(name)
    return tuple(sum(image.getpixel((x, y)) == (240, 240, 240)
                     for x in (center - 14, center, center + 14))
                 for y, center in [(652, 82), (148, 1198)])

names = ["initial", "moved", "before-focus", "resumed-held", "fresh-press"]
a, b, c, d, e = map(centers, names)
for name, value in zip(names, [a, b, c, d, e]):
    print(name, value)
assert b[0] > a[0] + 50 and b[1] < a[1] - 50, "two local movement channels"
assert ammo("initial") == (3, 3), "initial shortbow ammo"
assert ammo("both-shots") == (2, 2), "each side fired exactly once"
assert c == d == centers("released"), "held input after refocus must not move stationary players"
assert e[0] > d[0] + 50 and e[1] < d[1] - 50, "fresh input after release"
assert load("focus-lost").tobytes() == load("still-paused").tobytes(), "paused frame stable"
assert load("focus-lost").getpixel((640, 250)) != load("before-focus").getpixel((640, 250)), "pause layer rendered"
print("Focus, concurrent movement, ammo and paused-frame pixel assertions passed.")
PY
printf 'Captured input smoke evidence in %s. Inspect screenshots for visible pause and movement.\n' "$out"
