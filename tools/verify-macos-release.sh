#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Verify a downloaded macOS release archive on the Mac that runs it:
#
#   tools/verify-macos-release.sh <dir> <version> <platform>
#
# <dir> holds the downloaded `vlie-<version>-<platform>.tar.gz` and SHA256SUMS.
# The script checks the archive checksum, extracts the binary as a browser
# download would leave it (quarantined), and requires a Developer ID
# Application signature under the hardened runtime that Apple has notarized,
# then runs the binary. It prints one result line on success and exits nonzero
# with a `::error::` line on the first failed check.

set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <dir> <version> <platform>" >&2
  exit 2
fi
dir=$1
version=$2
platform=$3

archive="vlie-$version-$platform.tar.gz"
fail() {
  echo "::error::$platform: $*"
  exit 1
}

cd "$dir"
[ -f "$archive" ] || fail "$archive is missing"
grep -F "  $archive" SHA256SUMS | shasum -a 256 --check --status \
  || fail "$archive does not match SHA256SUMS"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tar -xzf "$archive" -C "$work"
bin="$work/vlie"
[ -x "$bin" ] || fail "$archive holds no executable vlie at its root"

# What Safari, Chrome, and curl-through-a-browser leave on a download.
xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Vlie verification;" "$bin"

arch=$(uname -m)
case "$platform:$arch" in
  darwin-x64:x86_64 | darwin-arm64:arm64) ;;
  *) fail "this $arch Mac can't run a $platform binary" ;;
esac

codesign --verify --strict --verbose=2 "$bin" || fail "the signature does not verify"
details=$(codesign --display --verbose=4 "$bin" 2>&1)
printf '%s\n' "$details"
grep -Eq '^CodeDirectory .*flags=0x[0-9a-f]+\(.*runtime' <<<"$details" \
  || fail "the hardened runtime flag is not set"
grep -q '^Authority=Developer ID Application:' <<<"$details" \
  || fail "the binary is not signed by a Developer ID Application identity"
grep -q '^Timestamp=' <<<"$details" || fail "the signature has no secure timestamp"
# `notarized` makes codesign ask Apple whether it has notarized this binary,
# which is the check Gatekeeper runs on first launch.
codesign --verify --strict --test-requirement='=notarized' "$bin" \
  || fail "Apple has not notarized the binary"

actual=$("$bin" version)
[ "$actual" = "vlie $version" ] || fail "vlie version printed '$actual', expected 'vlie $version'"

team=$(sed -n 's/^TeamIdentifier=//p' <<<"$details")
echo "$platform verified on $arch (macOS $(sw_vers -productVersion)): signed by team $team, hardened runtime, notarized, vlie $version runs"
