#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Verify a downloaded macOS release archive on the Mac that runs it:
#
#   tools/verify-macos-release.sh <dir> <version> <platform> [signing-status]
#
# <dir> holds the downloaded `vlie-<version>-<platform>.tar.gz` and SHA256SUMS.
# The script checks the archive checksum, extracts both binaries as a browser
# download would leave it (quarantined), and requires a Developer ID
# Application signature under the hardened runtime that Apple has notarized,
# then checks the version and build identity with jq and runs the CLI and LSP
# smoke test using `tools/release-smoke.sh`.
# <signing-status> is the platform's value in
# build-info.json and defaults to `signed and notarized`. For `unsigned` there
# is no signature to check, so the script leaves the binaries unquarantined,
# checks its checksum, architecture, version, and smoke behavior, and reports
# the pair as not verified. It prints a final result line on success and exits
# nonzero with an `::error::` line on the first failed check.

set -euo pipefail

if [ "$#" -lt 3 ] || [ "$#" -gt 4 ]; then
  echo "usage: $0 <dir> <version> <platform> [signing-status]" >&2
  exit 2
fi
tools_dir=$(cd "$(dirname "$0")" && pwd)
dir=$1
version=$2
platform=$3
status=${4-signed and notarized}

archive="vlie-$version-$platform.tar.gz"
fail() {
  echo "::error::$platform: $*"
  exit 1
}

case "$status" in
  "signed and notarized") signed=true ;;
  unsigned) signed=false ;;
  *) fail "unknown signing status '$status'" ;;
esac

cd "$dir" || fail "can't enter $dir"
[ -f "$archive" ] || fail "$archive is missing"
grep -F "  $archive" SHA256SUMS | shasum -a 256 --check --status \
  || fail "$archive does not match SHA256SUMS"

work=$(mktemp -d) || fail "can't create a temporary directory"
trap 'rm -rf "$work"' EXIT
entries=$(tar -tzf "$archive" | LC_ALL=C sort)
[ "$entries" = "$(printf '%s\n' LICENSE THIRD-PARTY-NOTICES.txt vlie vlied)" ] ||
  fail "$archive has unexpected root contents: $entries"
tar -xzf "$archive" -C "$work" || fail "$archive can't be extracted"

arch=$(uname -m)
case "$platform:$arch" in
  darwin-x64:x86_64 | darwin-arm64:arm64) ;;
  *) fail "this $arch Mac can't run a $platform binary" ;;
esac

for bin in "$work/vlie" "$work/vlied"; do
  [ -x "$bin" ] || fail "$archive holds no executable $(basename "$bin") at its root"
  [ "$(lipo -archs "$bin")" = "$arch" ] || fail "$(basename "$bin") is not built for $arch"
  if [ "$signed" = false ]; then
    continue
  fi
  # What Safari, Chrome, and curl-through-a-browser leave on a download.
  xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Vlie verification;" "$bin" \
    || fail "can't quarantine $bin"
  codesign --verify --strict --verbose=2 "$bin" || fail "$bin: the signature does not verify"
  details=$(codesign --display --verbose=4 "$bin" 2>&1) || fail "$bin: can't read the signature: $details"
  printf '%s\n' "$details"
  grep -Eq '^CodeDirectory .*flags=0x[0-9a-f]+\(.*runtime' <<<"$details" \
    || fail "$bin: the hardened runtime flag is not set"
  grep -q '^Authority=Developer ID Application:' <<<"$details" \
    || fail "$bin: the binary is not signed by a Developer ID Application identity"
  grep -q '^Timestamp=' <<<"$details" || fail "$bin: the signature has no secure timestamp"
  # A bare binary holds no stapled ticket, so this also checks for revocation.
  codesign --verify --strict --check-notarization --test-requirement='=notarized' "$bin" \
    || fail "$bin: Apple has not notarized the binary"
done

"$tools_dir/verify-server-pair.sh" "$work/vlie" "$work/vlied" "$version"
"$tools_dir/release-smoke.sh" "$work/vlie" || fail "release smoke test failed"

if [ "$signed" = false ]; then
  echo "$platform not verified: the pair is unsigned; its checksum matches and vlie $version runs"
else
  echo "$platform verified on $arch (macOS $(sw_vers -productVersion)): both binaries are signed, hardened, notarized, and report the same build"
fi
