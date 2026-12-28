#!/usr/bin/env bash
set -Eeuo pipefail

# Runs an app built with omui's feature `qa` through a QA script, on a broadway display of its own with a private
# HOME and XDG directories and no session bus: no window opens anywhere visible, and nothing of the desktop this is
# run from is read. The app's own stdout and stderr pass through; its answers come on descriptor 3 (OMUI_QA_FD).
# Prints each command of the script with its answer, and exits with the app's status: non-zero when a command
# failed or GLib logged a warning or a critical. The protocol is in README.md, and so is how an app's own runner
# calls this one.
#
#   dev/qa.sh <app-binary> <script.jsonl> [argument...]   the arguments after the script are the app's
#   OMUI_QA_TIMEOUT=120       seconds before the whole run is stopped
#   OMUI_QA_ROOT=<directory>  the private root, the caller's: seeded by it with what the app is to find in its home and
#                             XDG directories, and left as the run left it, for the caller to read and remove
#   OMUI_QA_BACKTRACE=1       the app runs under gdb, which prints the backtrace of every thread of an app that crashes
#                             (a crash a run on CI met, and no other run, is told by its backtrace alone)
(( $# >= 2 )) || { echo "usage: dev/qa.sh <app-binary> <script.jsonl> [argument...]" >&2; exit 2; }
app=$(realpath -- "$1")
script=$(realpath -- "$2")
shift 2
command -v gtk4-broadwayd >/dev/null || { echo "qa: gtk4-broadwayd is required" >&2; exit 1; }
backtrace=${OMUI_QA_BACKTRACE:-}
[[ $backtrace != 1 ]] || command -v gdb >/dev/null || { echo "qa: OMUI_QA_BACKTRACE=1 needs gdb" >&2; exit 1; }

ours=""
if [[ -n ${OMUI_QA_ROOT:-} ]]; then
  mkdir -p -- "$OMUI_QA_ROOT"
  root=$(realpath -- "$OMUI_QA_ROOT")
else
  root=$(mktemp -d /tmp/omui-qa.XXXXXX)
  ours=$root
fi
broadway_pid=""
app_pid=""
# shellcheck disable=SC2329 # invoked by EXIT trap
cleanup() {
  local status=$?
  trap - EXIT INT TERM
  # Only the app and the display this script started.
  local pid
  for pid in "$app_pid" "$broadway_pid"; do
    [[ -z $pid ]] || kill -TERM "$pid" 2>/dev/null || true
  done
  for _ in {1..30}; do
    local alive=0
    for pid in "$app_pid" "$broadway_pid"; do
      [[ -z $pid ]] || ! kill -0 "$pid" 2>/dev/null || alive=1
    done
    (( alive == 0 )) && break
    sleep 0.1
  done
  for pid in "$app_pid" "$broadway_pid"; do
    [[ -z $pid ]] || kill -KILL "$pid" 2>/dev/null || true
  done
  for pid in "$app_pid" "$broadway_pid"; do
    [[ -z $pid ]] || wait "$pid" 2>/dev/null || true
  done
  [[ -z $ours ]] || rm -rf -- "$ours"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -p "$root"/{home,config,state,data,cache,runtime}
chmod 700 "$root/runtime"

# A display number and input port from OMUI_QA_DISPLAY (when a parallel runner assigns one) or this script's PID, so
# that two runs at once do not share one. For the run, broadwayd listens on that TCP port on 127.0.0.1 alone (not on
# another interface), where the app connects to send key presses (`key`, `type`) as broadway's web page would.
if [[ -n ${OMUI_QA_DISPLAY:-} ]]; then
  if [[ ! $OMUI_QA_DISPLAY =~ ^[0-9]+$ ]] || (( OMUI_QA_DISPLAY < 100 || OMUI_QA_DISPLAY >= 900 )); then
    echo "qa: OMUI_QA_DISPLAY must be an integer in 100..899 (got $OMUI_QA_DISPLAY)" >&2
    exit 2
  fi
  display=$OMUI_QA_DISPLAY
else
  display=$(( 100 + $$ % 800 ))
fi
port=$(( 8080 + display ))
# Past a port something else on this computer listens on: broadwayd would start without it, and no key would arrive.
tries=0
while (exec 3<> "/dev/tcp/127.0.0.1/$port") 2>/dev/null; do
  (( ++tries < 800 )) || { echo "qa: no free broadway port in 8180..8979" >&2; exit 1; }
  display=$(( 100 + (display - 99) % 800 ))
  port=$(( 8080 + display ))
done
# A root the caller hands in again may hold the socket of an earlier run's display of the same number.
rm -f -- "$root/runtime/broadway$((display + 1)).socket"
XDG_RUNTIME_DIR=$root/runtime gtk4-broadwayd --address 127.0.0.1 --port "$port" ":$display" \
  >"$root/broadwayd.log" 2>&1 &
broadway_pid=$!
for _ in {1..500}; do
  [[ -S $root/runtime/broadway$((display + 1)).socket ]] && break
  kill -0 "$broadway_pid" 2>/dev/null || { cat "$root/broadwayd.log" >&2; exit 1; }
  sleep 0.01
done
if [[ ! -S $root/runtime/broadway$((display + 1)).socket ]]; then
  echo "qa: broadwayd did not create its socket" >&2
  cat "$root/broadwayd.log" >&2
  exit 1
fi

# Under gdb, a crash stops the app where it happened: the backtrace of every thread is printed, and the run exits
# with the status the crash would have given it, 128 and the signal. Every other signal goes to the app as it would,
# unremarked, and so does its exit. gdb asks no debuginfod server (DEBUGINFOD_URLS unset below): every library's
# symbols would be fetched at each start; the app's own are in its build, and a library's exported ones are enough
# to see where in it the crash was.
under=()
if [[ $backtrace == 1 ]]; then
  cat > "$root/backtrace.gdb" <<'GDB'
set pagination off
set confirm off
set startup-with-shell off
set disable-randomization off
set print thread-events off
set print inferior-events off
handle all nostop noprint pass
handle SIGSEGV SIGBUS SIGILL SIGFPE SIGABRT SIGSYS stop print nopass
run
if $_isvoid($_exitcode) == 0
  quit $_exitcode
end
if $_isvoid($_exitsignal) == 0
  quit 128 + $_exitsignal
end
set $signal = $_siginfo.si_signo
printf "qa: the app crashed with signal %d; the backtrace of every thread:\n", $signal
thread apply all bt
kill
quit 128 + $signal
GDB
  under=(gdb -q -nx -batch -x "$root/backtrace.gdb" --args)
fi

# OMUI_QA_SCRIPT names the script, so that the paths it gives (a catalog, a picker's files) are read beside it.
# In the background, waited for: bash runs a trap only once the foreground command ends, and `timeout` puts the app in
# a process group of its own, which Ctrl-C does not reach. Killing `timeout` stops the app with it.
status=0
env -u WAYLAND_DISPLAY -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS -u GTK_THEME -u HYPRLAND_INSTANCE_SIGNATURE -u DEBUGINFOD_URLS \
  HOME="$root/home" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state" XDG_DATA_HOME="$root/data" \
  XDG_CACHE_HOME="$root/cache" XDG_RUNTIME_DIR="$root/runtime" \
  GDK_BACKEND=broadway BROADWAY_DISPLAY=":$display" OMUI_QA=1 OMUI_QA_INPUT="127.0.0.1:$port" OMUI_QA_FD=3 \
  OMUI_QA_SCRIPT="$script" \
  timeout --kill-after=2 "${OMUI_QA_TIMEOUT:-120}" "${under[@]}" "$app" "$@" <"$script" 3>"$root/answers" &
app_pid=$!
wait "$app_pid" || status=$?
app_pid=""
# A display that died under the app (an assertion of broadwayd's) shows in the app only as its connection lost.
kill -0 "$broadway_pid" 2>/dev/null || { echo "qa: the broadway display ended:" >&2; cat "$root/broadwayd.log" >&2; }

# Each command beside its answer; `quit`'s answer, or the failure that ended the run, comes last.
{ grep -Ev '^[[:space:]]*(#|$)' "$script" || true; } | awk -v answers="$root/answers" '
  { if ((getline answer < answers) > 0) { print "> " $0; print "< " answer } else { print "> " $0 " (not run)" } }
  END { while ((getline answer < answers) > 0) print "< " answer }'
(( status == 0 )) && echo "qa: passed" || echo "qa: failed with status $status"
exit "$status"
