#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Compiles every corpus file with javac 25 and the reference kotlinc, so a grammar's
# failure on a corpus file is the grammar's and never invalid sample code.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=$(mktemp -d)
trap 'rm -rf -- "$out"' EXIT

cd "$root"
shopt -s nullglob

# A compact source file (JEP 512) declares no class, so javac compiles it on
# its own.
compact=()
regular=()
for file in corpus/java/*.java; do
  if grep -q '^void main()' "$file"; then compact+=("$file"); else regular+=("$file"); fi
done

javac --release 25 -d "$out/java" "${regular[@]}"
for file in "${compact[@]}"; do
  javac --release 25 -d "$out/compact" "$file"
done
kotlinc -language-version 2.4 -api-version 2.4 -nowarn -d "$out/kotlin" corpus/kotlin/*.kt corpus/kotlin/*.kts 2> "$out/kotlinc.log" || {
  cat "$out/kotlinc.log" >&2
  exit 1
}

echo "compile-corpus: ${#regular[@]} Java files, ${#compact[@]} compact source files and $(ls corpus/kotlin | wc -l | tr -d ' ') Kotlin files compile"
