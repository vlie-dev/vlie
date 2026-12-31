#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Verify a downloaded macOS release archive on the Mac that runs it:
#
#   tools/verify-macos-release.sh <dir> <version> <platform> [signing-status]
#
# <dir> holds the downloaded `vlie-<version>-<platform>.tar.gz` and SHA256SUMS.
# <signing-status> is the platform's value in build-info.json and defaults to
# `signed and notarized`. `cargo xtask release verify-archive` makes the checks,
# or the binary that VLIE_XTASK names: the checksum, the contents, the Developer
# ID signature, Apple's notarization, the version, the build identity, and the
# smoke test. An `unsigned` pair is reported as not verified. The script prints
# a result line on success, and fails with an `::error::` line.

set -euo pipefail

if [ "$#" -lt 3 ] || [ "$#" -gt 4 ]; then
  echo "usage: $0 <dir> <version> <platform> [signing-status]" >&2
  exit 2
fi
dir=$1
verify=(release verify-archive --signing "${4-signed and notarized}")
if [ -n "${VLIE_XTASK:-}" ]; then
  exec "$VLIE_XTASK" "${verify[@]}" -- "$dir" "$2" "$3"
fi
# Cargo reads the toolchain and the `xtask` alias from the repository.
dir=$(cd "$dir" && pwd)
cd "$(dirname "${BASH_SOURCE[0]}")/.."
exec cargo --locked xtask "${verify[@]}" -- "$dir" "$2" "$3"
