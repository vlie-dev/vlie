#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Repackage a published glibc server archive as a `.deb` and an `.rpm`:
#
#   tools/package-linux.sh <x64|arm64> <version> <archive-dir> <out-dir>
#
# `<archive-dir>` holds `vlie-<version>-linux-<arch>-glibc.tar.gz` and its
# `.sha256` file. The packages are `<out-dir>/vlie-<version>-linux-<arch>.deb`
# and `.rpm`, with the archive's binaries as they are. Nothing is compiled.
#
# Needs `nfpm`, `readelf`, and `cargo` (for the version a package records).

set -euo pipefail

# The oldest glibc the packages install on: the one of the `ubuntu-22.04`
# runners that build the glibc archives (guide/src/supported-platforms.md).
glibc_min=2.35

if [ "$#" -ne 4 ]; then
  echo "usage: $0 <x64|arm64> <version> <archive-dir> <out-dir>" >&2
  exit 2
fi
arch=$1
version=$2
archives=$3
out=$4

fail() {
  echo "::error::$*" >&2
  exit 1
}

case "$arch" in
  x64) package_arch=amd64 ;;
  arm64) package_arch=arm64 ;;
  *) fail "unsupported package architecture: $arch" ;;
esac

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
archive="vlie-$version-linux-$arch-glibc.tar.gz"
[ -f "$archives/$archive" ] || fail "$archives/$archive is missing"
(cd "$archives" && sha256sum --check "$archive.sha256") ||
  fail "$archive does not match its checksum"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
tar -xzf "$archives/$archive" -C "$stage" vlie vlied LICENSE THIRD-PARTY-NOTICES.txt

# The packages declare glibc and the GCC runtime only, so a binary that needs
# anything else would install and then fail to start.
for binary in vlie vlied; do
  dynamic=$(readelf -dW "$stage/$binary") || fail "readelf cannot read $binary"
  while read -r library; do
    case "$library" in
      libc.so.6 | libm.so.6 | libdl.so.2 | libpthread.so.0 | librt.so.1 | libgcc_s.so.1 | ld-linux-*) ;;
      *) fail "$binary needs $library, which the packages do not depend on" ;;
    esac
  done < <(sed -n 's/.*(NEEDED).*\[\(.*\)\].*/\1/p' <<< "$dynamic")
  symbols=$(readelf -VW "$stage/$binary") || fail "readelf cannot read $binary"
  newest=$(grep -o 'GLIBC_[0-9][0-9.]*' <<< "$symbols" | cut -d_ -f2 | sort -V | tail -n 1 || true)
  if [ -n "$newest" ] && [ "$(printf '%s\n' "$newest" "$glibc_min" | sort -V | tail -n 1)" != "$glibc_min" ]; then
    fail "$binary needs glibc $newest, newer than the $glibc_min the packages declare"
  fi
done

package_version=$(cd "$root" && cargo --locked xtask release-version "$version" package)

cat > "$stage/nfpm.yaml" <<YAML
name: vlie
arch: $package_arch
platform: linux
version: "$package_version"
version_schema: none
section: devel
maintainer: Vlie Development Team
vendor: Vlie Development Team
homepage: https://vlie.dev
license: Apache-2.0
description: Java and Kotlin language server and command-line checker
overrides:
  deb:
    depends:
      - libc6 (>= $glibc_min)
      - libgcc-s1
  rpm:
    depends:
      - glibc >= $glibc_min
      - libgcc
contents:
  - src: $stage/vlie
    dst: /usr/bin/vlie
    file_info: { mode: 0755 }
  - src: $stage/vlied
    dst: /usr/bin/vlied
    file_info: { mode: 0755 }
  # Debian keeps a package's license in its \`copyright\` file.
  - src: $stage/LICENSE
    dst: /usr/share/doc/vlie/copyright
    packager: deb
    file_info: { mode: 0644 }
  - src: $stage/THIRD-PARTY-NOTICES.txt
    dst: /usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt
    packager: deb
    file_info: { mode: 0644 }
  - dst: /usr/share/licenses/vlie
    type: dir
    packager: rpm
  - src: $stage/LICENSE
    dst: /usr/share/licenses/vlie/LICENSE
    type: license
    packager: rpm
    file_info: { mode: 0644 }
  - src: $stage/THIRD-PARTY-NOTICES.txt
    dst: /usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt
    type: license
    packager: rpm
    file_info: { mode: 0644 }
YAML

mkdir -p "$out"
for format in deb rpm; do
  nfpm package --config "$stage/nfpm.yaml" --packager "$format" \
    --target "$out/vlie-$version-linux-$arch.$format"
done
