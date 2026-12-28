#!/bin/sh
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Runs inside a container for `tools/verify-linux-packages.sh`:
#
#   check-linux-package.sh <lifecycle|refused> <deb|rpm> <version>
#
# `/packages` holds `vlie.<format>`, the release's package, and
# `previous.<format>`, the same at version 0.0.0.

set -eu

mode=$1
format=$2
version=$3

fail() {
    echo "::error::$*" >&2
    exit 1
}

case "$format" in
    deb)
        export DEBIAN_FRONTEND=noninteractive
        install_package() { apt-get install --yes "$1"; }
        remove_package() { apt-get remove --yes vlie; }
        installed_version() { dpkg-query --show --showformat='${Version}' vlie 2>/dev/null; }
        license=/usr/share/doc/vlie/copyright
        ;;
    rpm)
        install_package() { dnf install --assumeyes "$1"; }
        remove_package() { dnf remove --assumeyes vlie; }
        installed_version() { rpm --query --queryformat '%{VERSION}' vlie; }
        license=/usr/share/licenses/vlie/LICENSE
        ;;
    *) fail "unknown package format: $format" ;;
esac

if [ "$mode" = refused ]; then
    if output=$(install_package "/packages/vlie.$format" 2>&1); then
        fail "a system with an older glibc installed the package"
    fi
    printf '%s\n' "$output"
    # The package manager names the glibc version it could not satisfy.
    printf '%s\n' "$output" | grep -Eq '(libc6|glibc) \(?>= 2\.[0-9]+' ||
        fail "the refusal does not name the required glibc version"
    [ ! -e /usr/bin/vlie ] || fail "the refused package left /usr/bin/vlie"
    exit 0
fi
[ "$mode" = lifecycle ] || fail "unknown mode: $mode"

install_package "/packages/previous.$format"
[ "$(installed_version)" = 0.0.0 ] || fail "the previous package is not installed"

install_package "/packages/vlie.$format"
[ "$(installed_version)" != 0.0.0 ] || fail "the package did not upgrade"
actual=$(vlie version)
[ "$actual" = "vlie $version" ] || fail "vlie version printed '$actual', expected 'vlie $version'"
[ "$(command -v vlie)" = /usr/bin/vlie ] || fail "vlie is not /usr/bin/vlie"
vlied --build-id >/dev/null || fail "vlied does not start"
[ -f "$license" ] || fail "$license is missing"

remove_package
for path in /usr/bin/vlie /usr/bin/vlied "$license"; do
    [ ! -e "$path" ] || fail "removing the package left $path"
done
