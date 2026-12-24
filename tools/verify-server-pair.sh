#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Check the editor-facing version lines and the exact client/engine build ID.
set -euo pipefail

client=$1
engine=$2
version=$3

fail() {
  echo "::error::$*" >&2
  exit 1
}

for arg in version --version; do
  actual=$("$client" "$arg") || fail "$client $arg failed"
  [ "${actual%$'\r'}" = "vlie $version" ] ||
    fail "$client $arg printed '$actual', expected 'vlie $version'"
done

json=$("$client" version --json) || fail "$client version --json failed"
client_id=$(jq -er '.build_id | strings | select(length > 0)' <<< "$json") ||
  fail "$client reported no build ID"
engine_id=$("$engine" --build-id) || fail "$engine --build-id failed"
# Native Windows commands can use CRLF, and substitution strips only the LF.
client_id=${client_id%$'\r'}
engine_id=${engine_id%$'\r'}
[ "$client_id" = "$engine_id" ] ||
  fail "$engine reported build '$engine_id', expected '$client_id'"
