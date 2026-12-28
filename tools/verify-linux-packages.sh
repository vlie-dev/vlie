#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Install, upgrade, and remove the release's Linux packages in containers of
# the host's architecture, and check that a system with an older glibc refuses
# them:
#
#   tools/verify-linux-packages.sh <x64|arm64> <version> <package-dir> <previous-dir>
#
# `<previous-dir>` holds the same packages at version 0.0.0, which the upgrade
# starts from. Needs Docker, network access to the images, and `VLIE_XTASK`, an
# `xtask` binary (for the version a package records).

set -euo pipefail

if [ "$#" -ne 4 ]; then
  echo "usage: $0 <x64|arm64> <version> <package-dir> <previous-dir>" >&2
  exit 2
fi
arch=$1
version=$2
packages=$(cd "$3" && pwd)
previous=$(cd "$4" && pwd)
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=tools/linux-package.env
. "$tools/linux-package.env"
package_version=$("${VLIE_XTASK:?set VLIE_XTASK to an xtask binary}" release-version "$version" package)

# The current releases, which their floating tags name, then the newest
# releases with a glibc older than the packages require.
current=(debian:stable ubuntu:latest fedora:latest)
older=(debian:11 almalinux:9)

check() {
  local image=$1 mode=$2 format=deb
  case "$image" in
    fedora:* | almalinux:*) format=rpm ;;
  esac
  echo "::group::$mode $format on $image"
  docker run --rm \
    --volume "$packages/vlie-$version-linux-$arch.$format:/packages/vlie.$format:ro" \
    --volume "$previous/vlie-0.0.0-linux-$arch.$format:/packages/previous.$format:ro" \
    --volume "$tools/check-linux-package.sh:/check-linux-package.sh:ro" \
    "$image" sh /check-linux-package.sh "$mode" "$format" "$version" "$package_version" "$glibc_min"
  echo "::endgroup::"
}

for image in "${current[@]}"; do check "$image" lifecycle; done
for image in "${older[@]}"; do check "$image" refused; done
