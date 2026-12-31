#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Downloads a file and checks its SHA-256, through tools/attempt.sh. A file
# with another checksum counts as a failed download and is never kept.
#
# usage: tools/download.sh NAME SHA256 FILE URL...
#
# Each attempt asks the URLs in turn, so a mirror helps when the first one is
# down or refuses the runner's address. They share the time of the attempt.

set -euo pipefail

if [ "$#" -lt 4 ]; then
  echo "usage: tools/download.sh NAME SHA256 FILE URL..." >&2
  exit 2
fi

fetch() {
  local expected=$1 file=$2 actual url
  shift 2
  expected=$(printf '%s' "$expected" | tr 'A-F' 'a-f')
  local seconds=$((${ATTEMPT_LIMIT:-170} / $#))
  # curl takes 0 for no limit.
  if [ "$seconds" -lt 1 ]; then seconds=1; fi
  for url in "$@"; do
    curl --fail --silent --show-error --location --connect-timeout 20 \
      --max-time "$seconds" --output "$file.part" "$url" || continue
    if command -v sha256sum > /dev/null; then
      actual=$(sha256sum < "$file.part")
    else
      actual=$(shasum -a 256 < "$file.part")
    fi
    if [ "${actual%% *}" = "$expected" ]; then
      mv "$file.part" "$file"
      return 0
    fi
    echo "$url has the SHA-256 ${actual%% *}, not $expected" >&2
  done
  rm -f "$file.part"
  return 1
}
export -f fetch

name=$1
shift
# The inner shell expands its arguments.
# shellcheck disable=SC2016
exec "$(dirname "${BASH_SOURCE[0]}")/attempt.sh" "$name" bash -c 'fetch "$@"' fetch "$@"
