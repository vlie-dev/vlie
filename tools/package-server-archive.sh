#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Build one server release archive from the final binary pair on any host:
#
#   tools/package-server-archive.sh <platform> <version> <binary-dir> <signing-status-file> <out-dir> <rust-target>
#
# The archive is `<out-dir>/vlie-<version>-<platform>.zip` for a `win32-*`
# platform and `.tar.gz` for the others, with `vlie` and `vlied` (with `.exe` on Windows),
# `LICENSE`, and `THIRD-PARTY-NOTICES.txt` at its root. The executable bit is set on both binaries in a
# `.tar.gz`, because an artifact download drops the mode. The script also
# copies the signing status to `<out-dir>/<platform>.signing` and writes
# the CycloneDX inventory beside the archive.

set -euo pipefail

if [ "$#" -ne 6 ]; then
  echo "usage: $0 <platform> <version> <binary-dir> <signing-status-file> <out-dir> <rust-target>" >&2
  exit 2
fi
platform=$1
version=$2
binary_dir=$3
status_file=$4
out=$5
target=$6

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
suffix=
if [[ "$platform" == win32-* ]]; then suffix=.exe; fi
for binary in "vlie$suffix" "vlied$suffix"; do
  [ -f "$binary_dir/$binary" ] || { echo "::error::$platform: $binary_dir/$binary is missing" >&2; exit 1; }
done
[ -f "$status_file" ] || { echo "::error::$platform: signing status $status_file is missing" >&2; exit 1; }

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
(cd "$root" && cargo --locked xtask server-notices --target "$target") > "$stage/THIRD-PARTY-NOTICES.txt"
cp "$root/LICENSE" "$stage/LICENSE"
name="vlie-$version-$platform"
(cd "$root" && cargo --locked xtask release-sbom server --target "$target" --version "$version" --out "$stage/$name.cdx.json")
mkdir -p "$out"
out=$(cd "$out" && pwd)

if [[ "$platform" == win32-* ]]; then
  cp "$binary_dir/vlie.exe" "$binary_dir/vlied.exe" "$stage/"
  rm -f "$out/$name.zip"
  (cd "$stage" && python3 -I -c '
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in ("vlie.exe", "vlied.exe", "LICENSE", "THIRD-PARTY-NOTICES.txt"):
        archive.write(entry)
' "$out/$name.zip")
else
  cp "$binary_dir/vlie" "$binary_dir/vlied" "$stage/"
  chmod 0755 "$stage/vlie" "$stage/vlied"
  tar --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" -C "$stage" vlie vlied LICENSE THIRD-PARTY-NOTICES.txt
fi
cp "$status_file" "$out/$platform.signing"
cp "$stage/$name.cdx.json" "$out/$name.cdx.json"
