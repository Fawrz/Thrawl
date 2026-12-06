#!/system/bin/sh
# Persistent logcat service with rotation.
. "$(dirname "$0")/utils.sh"

LOGCAT_FLAG="${MODDIR:-/data/adb/modules/thrawl}/data/flags/logcat.pid"
EFFECTIVE="${MODDIR:-/data/adb/modules/thrawl}/data/config.effective"
LOG_DIR="/data/adb/thrawl/logs"
mkdir -p "$LOG_DIR"
LOG_FILE="$LOG_DIR/logcat.log"

is_running() {
    [ -f "$LOGCAT_FLAG" ] || return 1
    pid="$(cat "$LOGCAT_FLAG" 2>/dev/null)"
    [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null
}

# Rotation limits come from the resolved config snapshot (the same
# file lmkd.sh reads), not from environment variables: the daemon
# never exported LOG_MAX_SIZE_KB / LOG_RETAIN_COUNT, so the values
# users set in config.conf were silently ignored and the defaults
# always applied. Environment variables still win if set, for
# manual invocation.
log_limits() {
    max_kb="${LOG_MAX_SIZE_KB:-}"
    retain="${LOG_RETAIN_COUNT:-}"
    if [ -f "$EFFECTIVE" ]; then
        [ -z "$max_kb" ] && max_kb="$(grep '^LOG_MAX_SIZE_KB=' "$EFFECTIVE" | cut -d= -f2)"
        [ -z "$retain" ] && retain="$(grep '^LOG_RETAIN_COUNT=' "$EFFECTIVE" | cut -d= -f2)"
    fi
    max_kb="${max_kb:-1024}"
    retain="${retain:-3}"
}

start() {
    is_running && { log_info "logcat: already running"; return 0; }
    mkdir -p "$(dirname "$LOGCAT_FLAG")"
    log_limits
    # Native logcat rotation (-f file, -r KB, -n count) instead of
    # moving the file from the shell: logcat keeps writing to the
    # old inode after an mv, so the old rotate_if_needed() only ever
    # took effect at (re)start and the log grew without bound while
    # the daemon was running. With -r/-n, logcat rotates the file
    # itself while running.
    nohup logcat -v threadtime -f "$LOG_FILE" -r "$max_kb" -n "$retain" >/dev/null 2>&1 &
    echo $! > "$LOGCAT_FLAG"
    log_info "logcat: started pid=$! max_kb=$max_kb retain=$retain"
}

stop() {
    if [ -f "$LOGCAT_FLAG" ]; then
        pid="$(cat "$LOGCAT_FLAG" 2>/dev/null)"
        [ -n "$pid" ] && kill "$pid" 2>/dev/null
        rm -f "$LOGCAT_FLAG"
    fi
    log_info "logcat: stopped"
}

restart() { stop; start; }

case "${1:-status}" in
    start) start ;;
    stop) stop ;;
    restart) stop; start ;;
    status) is_running && echo "running" || echo "stopped" ;;
    *) log_err "logging: unknown subcommand $1"; exit 1 ;;
esac
