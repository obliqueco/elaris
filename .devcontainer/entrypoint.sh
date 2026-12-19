#!/bin/sh
# Start a virtual desktop and a VNC server that noVNC serves to a browser, then run the command given to the
# container, so the container stops when Elaris exits. The desktop is X11 (Xvfb and openbox) by default, or Wayland
# (a headless sway) when ELARIS_DESKTOP_SESSION=wayland.
set -eu

size=${ELARIS_DESKTOP_SIZE:-1600x1000}

# Waits up to ten seconds for `check` to succeed, printing `log` if it never does.
wait_for() {
    check=$1
    log=$2
    attempts=0
    until sh -c "$check" >/dev/null 2>&1; do
        attempts=$((attempts + 1))
        if [ "$attempts" -ge 100 ]; then
            echo "elaris-desktop: the display server did not start" >&2
            cat "$log" >&2
            exit 1
        fi
        sleep 0.1
    done
}

if [ "${ELARIS_DESKTOP_SESSION:-x11}" = wayland ]; then
    unset DISPLAY
    export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/tmp/elaris-runtime}"
    mkdir -p "$XDG_RUNTIME_DIR"
    chmod 0700 "$XDG_RUNTIME_DIR"
    export WAYLAND_DISPLAY=wayland-1
    # No GPU or input devices in a container: a headless output drawn on the CPU.
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
        sway --config /etc/elaris-desktop/sway.conf >/tmp/sway.log 2>&1 &
    wait_for "test -S '$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY'" /tmp/sway.log
    swaymsg output HEADLESS-1 mode "$size" >/dev/null 2>&1 || true
    wayvnc 127.0.0.1 5900 >/tmp/wayvnc.log 2>&1 &
else
    export DISPLAY=:99
    Xvfb "$DISPLAY" -screen 0 "${size}x24" -nolisten tcp >/tmp/xvfb.log 2>&1 &
    wait_for xdpyinfo /tmp/xvfb.log
    openbox --config-file /etc/elaris-desktop/openbox.xml >/tmp/openbox.log 2>&1 &
    x11vnc -display "$DISPLAY" -forever -shared -nopw -quiet -rfbport 5900 >/tmp/x11vnc.log 2>&1 &
fi
websockify --web /usr/share/novnc 6080 localhost:5900 >/tmp/websockify.log 2>&1 &

echo "elaris-desktop: open http://127.0.0.1:6080/vnc.html?autoconnect=1&resize=scale" >&2
exec "$@"
