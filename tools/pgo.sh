#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Profile-guided optimization and BOLT steps of the release pipeline
# (`.github/workflows/release.yml`). Developer builds never call this script.
#
#   tools/pgo.sh train   <binary> <profile-dir> [args] run the training workload
#   tools/pgo.sh merge   <profile-dir> <out.profdata>  merge the raw profiles
#   tools/pgo.sh bolt    <binary>                      lay out an ELF binary with BOLT
#   tools/pgo.sh compare <baseline> <optimized> [runs] time both on the workload
#
# `tools/pgo-train.py` is the training workload: ten Java, ten Kotlin and ten
# mixed projects, each used from the command line, through an editor session
# and through an agent's Starlark scripts, with an empty cache and a filled one.
# The projects stand prepared under `$VLIE_PGO_CORPUS` (default
# `tests/.cache/check-corpus`), from `vlie-corpus check-corpus --prepare`. A
# missing project fails the step: a profile from a smaller workload would
# quietly optimize for something else.
#
# Tools come from the environment when set (`LLVM_PROFDATA`, `LLVM_BOLT`,
# `MERGE_FDATA`) and from the Rust toolchain's `llvm-tools` component or the
# `PATH` otherwise.

set -euo pipefail

SCENARIOS=(cli lsp mcp)
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

fail() {
  echo "::error::pgo: $*" >&2
  exit 1
}

# Runs the training workload with a binary. A Windows installation of Python
# has no `python3`, and Windows can have a stub of that name.
run_workload() {
  local python=python3
  [ "${OS:-}" != Windows_NT ] || python=python
  "$python" "$root/tools/pgo-train.py" run "$@"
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
  [ -d "$1" ] && (cd "$1" && compgen -G '*.profraw' > /dev/null)
}

train() {
  [ "$#" -ge 2 ] || fail "usage: pgo.sh train <binary> <profile-dir> [args]"
  local binary=$1 profiles=$2
  shift 2
  [ -x "$binary" ] || fail "$binary is not an executable"
  rm -rf "$profiles"
  mkdir -p "$profiles"
  # The engine reads this path itself, and a Windows program takes Git Bash's
  # `/d/a` for a folder on the current drive. `pwd -W` prints `D:/a` there.
  profiles=$(cd "$profiles" && { pwd -W 2> /dev/null || pwd; })
  run_workload "$binary" --parallel --profiles "$profiles" "$@"
  local scenario
  for scenario in "${SCENARIOS[@]}"; do
    has_profiles "$profiles/$scenario" || fail "the $scenario training wrote no profile into $profiles"
  done
}

# The number of times the code ran in a profile, over all its blocks.
total_count() {
  "$1" show --detailed-summary "$2" | sed -n 's/^Total count: //p'
}

# Merges the raw profiles so that each scenario counts the same. A check of
# whole projects runs many times more code than an editor or an agent session,
# and an unweighted merge would optimize for the check alone.
merge() {
  [ "$#" -eq 2 ] || fail "usage: pgo.sh merge <profile-dir> <out.profdata>"
  local profiles=$1 out=$2 tool scenario count largest=0 weight
  local -a counts=() inputs=()
  tool=$(profdata_tool)
  mkdir -p "$(dirname "$out")"
  for scenario in "${SCENARIOS[@]}"; do
    has_profiles "$profiles/$scenario" || fail "no .profraw files in $profiles/$scenario"
    "$tool" merge --output="$profiles/$scenario.profdata" "$profiles/$scenario"/*.profraw
    count=$(total_count "$tool" "$profiles/$scenario.profdata")
    [ "${count:-0}" -gt 0 ] || fail "the $scenario profile counted nothing"
    counts+=("$count")
    [ "$count" -le "$largest" ] || largest=$count
  done
  for scenario in "${SCENARIOS[@]}"; do
    count=${counts[${#inputs[@]}]}
    weight=$(((largest + count / 2) / count))
    echo "$scenario: $count counts, weight $weight"
    inputs+=("--weighted-input=$weight,$profiles/$scenario.profdata")
  done
  "$tool" merge --output="$out" "${inputs[@]}"
  [ -s "$out" ] || fail "llvm-profdata wrote no profile to $out"
}

# True for an ELF executable with no program interpreter: a static binary.
# BOLT cannot hook the finalization of a static non-PIE binary, which has no
# dynamic segment, so its instrumented copy never writes a profile on exit.
is_static() {
  ! readelf -lW "$1" | grep -qw INTERP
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
  local binary=$1 tool merge_fdata work status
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
    run_workload "$work/vlied.instrumented" --bolt \
      --static-profile "$work/profile.fdata" --merge-fdata "$merge_fdata"
  else
    "$tool" "$binary" -o "$work/vlied.instrumented" \
      -instrument \
      -instrumentation-file="$work/profile.fdata" \
      -instrumentation-file-append-pid
    chmod +x "$work/vlied.instrumented"
    run_workload "$work/vlied.instrumented" --bolt --parallel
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

# The minimum wall time in milliseconds of `runs` runs of BOLT's workload.
best_of() {
  local binary=$1 runs=$2 best='' start elapsed i
  for ((i = 0; i < runs; i++)); do
    start=$(date +%s%N)
    run_workload "$binary" --bolt > /dev/null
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
