#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Installs `musl-gcc` on an Ubuntu runner, for the static Linux binaries.
#
# usage: tools/install-musl.sh
#
# Launchpad keeps every version that Ubuntu has published. Take the checksums
# of another one from the `Packages` file of its suite's `universe` component.

set -euo pipefail

codename=$(lsb_release -cs)
arch=$(dpkg --print-architecture)
case "$codename-$arch" in
  noble-amd64)
    version='1.2.4-2'
    musl=9f0883c20b4b746e05e947bafd99cb933f5494ffaaa6fcd360cbe1fbcf264883
    dev=4b451ecb6a0f8469883058cf22a807f3bd9cc16d115cc08b7efc35fe8eb44db2
    tools=46c01d212d3eb3a1322693089037f0a5c92383a089d39c392db3c86c19ffb229
    ;;
  noble-arm64)
    version='1.2.4-2'
    musl=79a04df7e8f54c74720ad474c04966204c03370654f4a43bec2968e80821e39f
    dev=56e4fa8e6fcd2825ca9e262e8807d2038d4a0e91274bd51fce1653b219f5ae92
    tools=0ecd1f97fd8cf6727d492c6a7515e44a5a905f5af123fc90f35f954cabc50d60
    ;;
  *)
    echo "::error::no musl package is pinned for $codename on $arch" >&2
    exit 1
    ;;
esac

base=https://launchpad.net/ubuntu/+archive/primary/+files
"$(dirname "${BASH_SOURCE[0]}")/install-packages.sh" \
  musl "$musl" "$base/musl_${version}_$arch.deb" \
  musl-dev "$dev" "$base/musl-dev_${version}_$arch.deb" \
  musl-tools "$tools" "$base/musl-tools_${version}_$arch.deb"
