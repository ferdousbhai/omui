#!/usr/bin/env bash
set -Eeuo pipefail

# Runs omui's full local and CI verification suite: format, clippy, unit tests, GTK broadway tests, and all five
# gallery QA scripts (the GTK tests and QA scripts in parallel, each on its own private broadway display).
#
#   dev/check.sh           full suite (fmt, clippy, unit tests, GTK tests + gallery QA)
#   dev/check.sh --gtk-qa  only build gallery and run GTK tests + gallery QA in parallel (for CI step separation)
here=$(CDPATH='' cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
cd "$here/.."

gtk_qa_only=0
if [[ ${1:-} == --gtk-qa ]]; then
  gtk_qa_only=1
  shift
fi
(( $# == 0 )) || { echo "usage: dev/check.sh [--gtk-qa]" >&2; exit 2; }

export LANG=${LANG:-en_US.UTF-8}

if (( ! gtk_qa_only )); then
  bash -n dev/check-deps.sh
  dev/check-deps.sh
  cargo fmt --check
  cargo clippy --locked --all-targets --all-features -- -D warnings
  cargo test --locked --all-features
fi

# Build the gallery example before fanning out; `target/` must also exist for relative `shot` paths in QA scripts.
cargo build --locked --example gallery --features qa
mkdir -p target
gallery="${CARGO_TARGET_DIR:-target}/debug/examples/gallery"

logs=$(mktemp -d /tmp/omui-check.XXXXXX)
pids=()
# shellcheck disable=SC2329 # invoked by EXIT trap
cleanup() {
  local status=$?
  trap - EXIT INT TERM
  local pid
  for pid in "${pids[@]}"; do
    kill -TERM "$pid" 2>/dev/null || true
  done
  for _ in {1..50}; do
    local alive=0
    for pid in "${pids[@]}"; do
      ! kill -0 "$pid" 2>/dev/null || alive=1
    done
    (( alive == 0 )) && break
    sleep 0.1
  done
  for pid in "${pids[@]}"; do
    kill -KILL "$pid" 2>/dev/null || true
  done
  for pid in "${pids[@]}"; do
    wait "$pid" 2>/dev/null || true
  done
  rm -rf -- "$logs"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Assign distinct display numbers across the 5 QA scripts (seeded from our PID so concurrent check.sh runs do not
# collide either); gtk-tests.sh binds no TCP port at all.
base=$(( 100 + ($$ * 7) % 790 ))

dev/gtk-tests.sh --locked >"$logs/gtk-tests.log" 2>&1 &
pids+=($!)

OMUI_QA_DISPLAY=$((base + 0)) dev/qa.sh "$gallery" dev/qa/gallery.jsonl >"$logs/gallery.log" 2>&1 &
pids+=($!)

OMUI_QA_DISPLAY=$((base + 1)) dev/qa.sh "$gallery" dev/qa/icons.jsonl >"$logs/icons.log" 2>&1 &
pids+=($!)

OMUI_QA_DISPLAY=$((base + 2)) dev/qa.sh "$gallery" dev/qa/close.jsonl >"$logs/close.log" 2>&1 &
pids+=($!)

OMUI_QA_DISPLAY=$((base + 3)) dev/qa.sh "$gallery" dev/qa/critical.jsonl >"$logs/critical.log" 2>&1 &
pids+=($!)

OMUI_QA_DISPLAY=$((base + 4)) OMUI_QA_BACKTRACE=1 dev/qa.sh "$gallery" dev/qa/crash.jsonl >"$logs/crash.log" 2>&1 &
pids+=($!)

names=(gtk-tests gallery icons close critical crash)
failed=0
for i in "${!pids[@]}"; do
  rc=0
  wait "${pids[$i]}" || rc=$?
  name=${names[$i]}
  case "$name" in
    critical)
      if (( rc == 0 )); then
        echo "a GLib critical did not fail the run" >>"$logs/critical.log"
        rc=1
      else
        rc=0
      fi
      ;;
    crash)
      if [[ $rc == 134 ]] && grep -q ' in gallery::' "$logs/crash.log"; then
        rc=0
      else
        echo "a crash under OMUI_QA_BACKTRACE=1 did not end with status 134 and gallery:: backtrace (status $rc)" \
          >>"$logs/crash.log"
        rc=1
      fi
      ;;
  esac
  if (( rc != 0 )); then
    echo "=== FAILED: $name (status $rc) ===" >&2
    cat "$logs/$name.log" >&2
    failed=1
  else
    echo "=== ok: $name ==="
  fi
done
pids=()

exit "$failed"
