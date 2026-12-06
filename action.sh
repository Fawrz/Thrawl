#!/system/bin/sh
# Magisk action button. Restarts thrawld.
MODDIR="${0%/*}"
. "$MODDIR/scripts/utils.sh"
ensure_runtime_dirs
if [ -f "$MODDIR/data/flags/thrawld.pid" ]; then
    pid="$(cat "$MODDIR/data/flags/thrawld.pid" 2>/dev/null)"
    if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid" 2>/dev/null
        # Bounded wait for the old daemon to exit instead of a fixed
        # sleep: it may be inside a helper subprocess timeout (up to
        # 5-10 s). Starting a new instance while the old one still
        # holds the PID lock makes the new daemon exit (code 2).
        i=0
        while [ "$i" -lt 25 ] && kill -0 "$pid" 2>/dev/null; do
            sleep 0.2
            i=$((i + 1))
        done
        if kill -0 "$pid" 2>/dev/null; then
            kill -KILL "$pid" 2>/dev/null
            sleep 0.2
        fi
    fi
fi
sh "$MODDIR/service.sh" &
echo "Thrawl toggled."
