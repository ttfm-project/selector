#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -eq 0 ]; then
    exit 1
fi

# Opt-out or non-WSLg environments run directly without weston.
if [ "${SELECTOR_DIRECT_DISPLAY:-0}" = "1" ]; then
    exec "$@"
fi
case "${GDK_BACKEND:-}" in
    x11|broadway)
        exec "$@"
        ;;
esac
if [ -z "${WSL_DISTRO_NAME:-}" ] && [ ! -d /mnt/wslg ]; then
    exec "$@"
fi
if ! command -v weston >/dev/null 2>&1; then
    exec "$@"
fi

bin="$1"
base="${bin##*/}"
is_test=0
case "$bin" in
    */deps/*)
        is_test=1
        ;;
    */examples/*)
        if [[ "$base" =~ -[0-9a-f]{16}$ ]]; then
            is_test=1
        fi
        ;;
esac

if [ "$is_test" -eq 1 ]; then
    rt="/tmp/selector-weston-test-$$"
    mkdir -p "$rt"
    chmod 700 "$rt"
    trap 'rm -rf "$rt"' EXIT

    SELECTOR_WESTON_RC="$rt/rc" \
    XDG_RUNTIME_DIR="$rt" \
    WAYLAND_DISPLAY= \
    DISPLAY= \
    GDK_BACKEND=wayland \
        weston -B headless --renderer=pixman --no-config \
        --width=1400 --height=960 --fake-seat \
        -S "wayland-test-$$" --log="$rt/weston.log" \
        -- sh -c '"$@"; printf "%s" "$?" > "$SELECTOR_WESTON_RC"' _ "$@" || true

    if [ -f "$rt/rc" ]; then
        rc="$(cat "$rt/rc")"
        exit "${rc:-1}"
    fi
    if [ -f "$rt/weston.log" ]; then
        cat "$rt/weston.log" >&2
    fi
    exit 1
fi

# Interactive app run: launch directly on the current display without nesting.
exec "$@"
