#!/usr/bin/env bash
# Linux X11 visual + virtual PCM smoke test. No physical audio device required.
# Requires xvfb, xauth, xdotool, Mesa GL, Python 3 + Pillow, pulseaudio,
# pulseaudio-utils and libasound2-plugins. Inspect screenshots after running.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
if [[ $# -eq 0 ]]; then
    set -- "$(mktemp -d -t dual-feedback-smoke.XXXXXX)"
fi
if [[ "$1" != "--inside-xvfb" ]]; then
    out="$(realpath -m "$1")"
    mkdir -p "$out"
    cd "$root/rust"
    cargo build --locked -p dual-client --release
    runtime="$(mktemp -d -t dual-pulse.XXXXXX)"
    export XDG_RUNTIME_DIR="$runtime"
    export PULSE_SERVER="unix:$runtime/pulse/native"
    export LIBGL_ALWAYS_SOFTWARE=1
    cleanup_pulse() {
        pactl exit >/dev/null 2>&1 || true
        rm -rf -- "$runtime"
    }
    trap cleanup_pulse EXIT
    pulseaudio -n --daemonize=yes --exit-idle-time=-1 \
        --log-target="file:$out/pulse.log" --load="module-native-protocol-unix" \
        --load="module-null-sink sink_name=dual_test rate=44100 channels=2"
    pactl set-default-sink dual_test
    cat > "$out/asound.conf" <<'ALSA'
pcm.!default {
    type pulse
    device "dual_test"
}
ctl.!default {
    type pulse
}
ALSA
    export ALSA_CONFIG_PATH="$out/asound.conf"
    xvfb-run -a -s '-screen 0 1920x1080x24 +extension GLX' \
        bash "$root/rust/scripts/smoke-feedback-x11.sh" --inside-xvfb "$out"
    /usr/bin/python3 - "$out" <<'PY'
import array
import math
import pathlib
import sys

out = pathlib.Path(sys.argv[1])
for name in ("active", "muted"):
    samples = array.array("h")
    samples.frombytes((out / (name + ".pcm")).read_bytes())
    if sys.byteorder != "little":
        samples.byteswap()
    peak = max((abs(x) for x in samples), default=0)
    rms = math.sqrt(sum(x * x for x in samples) / max(len(samples), 1))
    print(name, "samples", len(samples), "peak", peak, "rms", round(rms, 2))
    assert len(samples) > 44100, "insufficient recorded audio"
    if name == "active":
        assert peak > 100, "no audible signal at enabled volume"
    else:
        assert peak < 10, "unexpected signal during muted period"
PY
    printf 'PCM assertions passed; inspect screenshots in %s.\n' "$out"
    exit
fi

out="$2"
"$root/rust/target/release/dual-client" > "$out/client.log" 2>&1 &
pid=$!
rec=""
cleanup() {
    if [[ -n "$rec" ]]; then
        kill "$rec" 2>/dev/null || true
        wait "$rec" 2>/dev/null || true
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
import sys
from PIL import ImageGrab
ImageGrab.grab(bbox=(0, 0, 1280, 720)).save(sys.argv[1])
PY
    test -s "$out/$1.png"
}
record() {
    parec -d dual_test.monitor --raw --format=s16le --rate=44100 --channels=2 > "$out/$1.pcm" &
    rec=$!
    sleep 0.3
}
stop_record() {
    kill "$rec" 2>/dev/null || true
    wait "$rec" 2>/dev/null || true
    rec=""
}
xdotool key 4
sleep 3.5
record active
xdotool mousemove --window "$wid" 640 100 keydown x
sleep 0.3
snap open-charge
sleep 0.65
snap open-ready
xdotool keyup x
sleep 1.3
stop_record
xdotool key c
sleep 3.5
xdotool mousemove --window "$wid" 640 100 keydown x
sleep 0.9
snap cover-blocked
xdotool mousemove --window "$wid" 1200 620
sleep 0.35
snap cover-manual
xdotool keyup x
sleep 0.7
xdotool key o
sleep 0.3
xdotool key m
sleep 0.3
snap muted
xdotool key Escape
sleep 0.3
xdotool key r
sleep 3.5
record muted
xdotool mousemove --window "$wid" 640 100 keydown x
sleep 1
xdotool keyup x
sleep 1.3
stop_record
kill -0 "$pid"
