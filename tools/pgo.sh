#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Profile-guided optimization and BOLT steps of the release pipeline
# (`.github/workflows/release.yml`). Developer builds never call this script.
#
#   tools/pgo.sh train   <binary> <profile-dir>        run the training workload
#   tools/pgo.sh merge   <profile-dir> <out.profdata>  merge the raw profiles
#   tools/pgo.sh bolt    <binary>                      lay out an ELF binary with BOLT
#   tools/pgo.sh compare <baseline> <optimized> [runs] time both on the workload
#
# The training workload is `vlied --oneshot check --no-sync` over the probe projects
# `pmd`, `vavr`, and `jackson-databind`, prepared under
# `$VLIE_PGO_CORPUS` (default `tests/.cache/check-corpus`) by
# `vlie-corpus check-corpus --prepare`. Together they cover the tail (one
# 78K-line file), heavy generics and inference, and a typical classpath-backed
# enterprise shape, which is where Salsa query execution and allocation spend
# their time. A missing project fails the step: a profile from a smaller
# workload would quietly optimize for something else.
#
# Tools come from the environment when set (`LLVM_PROFDATA`, `LLVM_BOLT`,
# `MERGE_FDATA`) and from the Rust toolchain's `llvm-tools` component or the
# `PATH` otherwise.

set -euo pipefail

PROJECTS=(pmd vavr jackson-databind)
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
corpus=${VLIE_PGO_CORPUS:-$root/tests/.cache/check-corpus}

fail() {
  echo "::error::pgo: $*" >&2
  exit 1
}

# Runs `<binary> --oneshot check` once over each training project, then the optional
# `after` function with the project's name. Exit status 1 means the project
# has diagnostics, which every corpus project does; anything else is a crash
# or a failed start and must not feed a profile.
run_workload() {
  local binary=$1 after=${2:-} project status
  for project in "${PROJECTS[@]}"; do
    [ -d "$corpus/$project" ] || fail "training project $project is missing from $corpus"
    status=0
    "$binary" --oneshot check --all --no-sync --project "$corpus/$project" > /dev/null || status=$?
    if [ "$status" -gt 1 ]; then
      fail "$binary --oneshot check exited $status on $project"
    fi
    if [ -n "$after" ]; then
      "$after" "$project"
    fi
  done
}

# The first existing executable among the candidates, or empty.
find_tool() {
  local name=$1 override=$2 candidate
  if [ -n "$override" ]; then
    echo "$override"
    return
  fi
  if command -v "$name" > /dev/null; then
    command -v "$name"
    return
  fi
  for candidate in /usr/lib/llvm-*/bin/"$name"; do
    if [ -x "$candidate" ]; then
      echo "$candidate"
    fi
  done | sort -V | tail -n 1
}

profdata_tool() {
  local sysroot host tool
  sysroot=$(rustc --print sysroot)
  host=$(rustc -vV | sed -n 's/^host: //p')
  tool="$sysroot/lib/rustlib/$host/bin/llvm-profdata"
  if [ -n "${LLVM_PROFDATA:-}" ]; then
    echo "$LLVM_PROFDATA"
  elif [ -x "$tool" ] || [ -x "$tool.exe" ]; then
    echo "$tool"
  else
    fail "llvm-profdata not found: run 'rustup component add llvm-tools'"
  fi
}

# True when the directory holds a raw profile. The path stays out of the
# pattern, which would read the backslashes of a Windows path as escapes.
has_profiles() {
  (cd "$1" && compgen -G '*.profraw' > /dev/null)
}

train() {
  [ "$#" -eq 2 ] || fail "usage: pgo.sh train <binary> <profile-dir>"
  local binary=$1 profiles=$2
  [ -x "$binary" ] || fail "$binary is not an executable"
  rm -rf "$profiles"
  mkdir -p "$profiles"
  # The engine reads this path itself, and a Windows program takes Git Bash's
  # `/d/a` for a folder on the current drive. `pwd -W` prints `D:/a` there.
  profiles=$(cd "$profiles" && { pwd -W 2> /dev/null || pwd; })
  LLVM_PROFILE_FILE="$profiles/vlie-%p-%m.profraw" run_workload "$binary"
  has_profiles "$profiles" || fail "the training run wrote no profile into $profiles"
}

merge() {
  [ "$#" -eq 2 ] || fail "usage: pgo.sh merge <profile-dir> <out.profdata>"
  local profiles=$1 out=$2 tool
  has_profiles "$profiles" || fail "no .profraw files in $profiles"
  tool=$(profdata_tool)
  mkdir -p "$(dirname "$out")"
  "$tool" merge --output="$out" "$profiles"/*.profraw
  [ -s "$out" ] || fail "llvm-profdata wrote no profile to $out"
}

# True for an ELF executable with no program interpreter: a static binary.
# BOLT cannot hook the finalization of a static non-PIE binary, which has no
# dynamic segment, so its instrumented copy never writes a profile on exit.
is_static() {
  ! readelf -lW "$1" | grep -qw INTERP
}

# Waits for the process that writes a static binary's profile. The BOLT runtime
# forks it from the instrumented binary, and it writes the complete profile
# after the binary exits, then exits too. A profile taken earlier is cut off.
await_watcher() {
  local binary=$1 waited=0
  while pgrep -f "$binary" > /dev/null; do
    [ "$waited" -lt 600 ] || fail "the BOLT profile writer still runs after 60 s"
    sleep 0.1
    waited=$((waited + 1))
  done
}

# Moves the profile a static instrumented run left behind to a per-project
# name. The runtime writes one fixed path, so the next project would overwrite
# it. A run that leaves a file `merge-fdata` rejects is repeated, up to three
# times.
collect_static_profile() {
  local binary=$1 work=$2 project=$3 attempt
  for attempt in 1 2 3; do
    await_watcher "$binary"
    if [ -s "$work/profile.fdata" ] \
      && "$merge_fdata" "$work/profile.fdata" > /dev/null 2>&1; then
      mv "$work/profile.fdata" "$work/profile.fdata.$project"
      return
    fi
    rm -f "$work/profile.fdata"
    [ "$attempt" -lt 3 ] || break
    "$binary" --oneshot check --all --no-sync --project "$corpus/$project" > /dev/null || [ "$?" -le 1 ] \
      || fail "$binary --oneshot check crashed on $project"
  done
  fail "the BOLT training run wrote no usable profile for $project"
}

# BOLT rewrites the PGO-optimized binary in place. The binary must have been
# linked with `--emit-relocs`. The profile comes from an instrumented copy run
# on the training workload, because hosted runners expose no branch records
# for sampling. A static binary (the musl targets) is instrumented to dump its
# profile every second instead, because `aarch64-unknown-linux-musl` links
# non-PIE and has no finalization hook. The runtime clears its counters after
# each dump unless told not to, which would leave only the last second's work.
bolt() {
  [ "$#" -eq 1 ] || fail "usage: pgo.sh bolt <binary>"
  local binary=$1 tool work status
  # `merge_fdata` is read by collect_static_profile.
  local merge_fdata
  [ -x "$binary" ] || fail "$binary is not an executable"
  [ "$(head -c 4 "$binary" | od -An -c | tr -d ' ')" = '177ELF' ] \
    || fail "$binary is not an ELF binary: BOLT applies to ELF targets only"
  tool=$(find_tool llvm-bolt "${LLVM_BOLT:-}")
  [ -n "$tool" ] || fail "llvm-bolt not found"
  merge_fdata=$(find_tool merge-fdata "${MERGE_FDATA:-}")
  [ -n "$merge_fdata" ] || fail "merge-fdata not found"
  work=$(mktemp -d)
  trap 'rm -rf "$work"' RETURN
  if is_static "$binary"; then
    "$tool" "$binary" -o "$work/vlied.instrumented" \
      -instrument \
      -instrumentation-file="$work/profile.fdata" \
      -instrumentation-sleep-time=1 \
      -instrumentation-no-counters-clear
    chmod +x "$work/vlied.instrumented"
    collect() { collect_static_profile "$work/vlied.instrumented" "$work" "$1"; }
    run_workload "$work/vlied.instrumented" collect
  else
    "$tool" "$binary" -o "$work/vlied.instrumented" \
      -instrument \
      -instrumentation-file="$work/profile.fdata" \
      -instrumentation-file-append-pid
    chmod +x "$work/vlied.instrumented"
    run_workload "$work/vlied.instrumented"
  fi
  compgen -G "$work/profile.fdata*" > /dev/null || fail "the BOLT training run wrote no profile"
  "$merge_fdata" "$work"/profile.fdata* > "$work/merged.fdata"
  "$tool" "$binary" -o "$work/vlied.bolted" \
    -data="$work/merged.fdata" \
    -reorder-blocks=ext-tsp \
    -reorder-functions=cdsort \
    -split-functions \
    -split-all-cold \
    -split-eh \
    -dyno-stats
  # A BOLTed binary that cannot start must not replace the working one.
  status=0
  "$work/vlied.bolted" --build-id > /dev/null || status=$?
  [ "$status" -eq 0 ] || fail "the BOLTed binary exited $status on 'vlied --build-id'"
  cp "$work/vlied.bolted" "$binary"
  chmod +x "$binary"
}

# The minimum wall time in milliseconds of `runs` whole-workload runs.
best_of() {
  local binary=$1 runs=$2 best='' start elapsed i
  for ((i = 0; i < runs; i++)); do
    start=$(date +%s%N)
    run_workload "$binary"
    elapsed=$(( ($(date +%s%N) - start) / 1000000 ))
    if [ -z "$best" ] || [ "$elapsed" -lt "$best" ]; then
      best=$elapsed
    fi
  done
  echo "$best"
}

# Prints a Markdown table of the best-of-`runs` workload time for each binary
# and the optimized binary's ratio to the baseline. Runs are interleaved by
# pairs so drift on a shared runner hits both.
compare() {
  [ "$#" -ge 2 ] && [ "$#" -le 3 ] || fail "usage: pgo.sh compare <baseline> <optimized> [runs]"
  local baseline=$1 optimized=$2 runs=${3:-5} i base_best='' opt_best='' base opt
  [ -x "$baseline" ] || fail "$baseline is not an executable"
  [ -x "$optimized" ] || fail "$optimized is not an executable"
  for ((i = 0; i < runs; i++)); do
    base=$(best_of "$baseline" 1)
    opt=$(best_of "$optimized" 1)
    if [ -z "$base_best" ] || [ "$base" -lt "$base_best" ]; then base_best=$base; fi
    if [ -z "$opt_best" ] || [ "$opt" -lt "$opt_best" ]; then opt_best=$opt; fi
  done
  printf '| binary | best of %s (ms) |\n| --- | --- |\n' "$runs"
  printf '| baseline `dist` | %s |\n| PGO and BOLT | %s |\n' "$base_best" "$opt_best"
  awk -v b="$base_best" -v o="$opt_best" \
    'BEGIN { printf "\nOptimized / baseline wall time: %.3f\n", o / b }'
}

[ "$#" -ge 1 ] || fail "usage: pgo.sh train|merge|bolt|compare ..."
command=$1
shift
case "$command" in
  train) train "$@" ;;
  merge) merge "$@" ;;
  bolt) bolt "$@" ;;
  compare) compare "$@" ;;
  *) fail "unknown command $command" ;;
esac
