#!/bin/sh
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Runs inside a container for `tools/verify-linux-packages.sh`:
#
#   check-linux-package.sh <lifecycle|refused> <deb|rpm> <version> <package-version> <glibc-floor>
#
# `/packages` holds `vlie.<format>`, the release's package, and
# `previous.<format>`, the same at version 0.0.0. `<package-version>` is the
# version the release's package records, and `<glibc-floor>` the oldest glibc it
# declares. `PACKAGE_ROOT` moves the checked paths, for the tests.

set -eu

mode=$1
format=$2
version=$3
package_version=$4
floor=$5
root=${PACKAGE_ROOT:-}

fail() {
    echo "::error::$*" >&2
    exit 1
}

case "$format" in
    deb)
        export DEBIAN_FRONTEND=noninteractive
        install_package() { apt-get install --yes "$1"; }
        remove_package() { apt-get remove --yes vlie; }
        installed() {
            [ "$(dpkg-query --show --showformat='${db:Status-Status}' vlie 2>/dev/null)" = installed ]
        }
        installed_version() { dpkg-query --show --showformat='${Version}' vlie; }
        owner() {
            found=$(dpkg-query --search "$1") || return 1
            printf '%s\n' "${found%%:*}"
        }
        license=$root/usr/share/doc/vlie/copyright
        names_floor() { grep -Fq "libc6 (>= $floor)"; }
        ;;
    rpm)
        install_package() { dnf install --assumeyes "$1"; }
        remove_package() { dnf remove --assumeyes vlie; }
        installed() { rpm --query vlie >/dev/null 2>&1; }
        installed_version() { rpm --query --queryformat '%{VERSION}' vlie; }
        owner() { rpm --query --queryformat '%{NAME}' --file "$1"; }
        license=$root/usr/share/licenses/vlie/LICENSE
        names_floor() {
            grep -Eq "nothing provides glibc >= $(printf '%s' "$floor" | sed 's/\./\\./g')([^0-9.]|\$)"
        }
        ;;
    *) fail "unknown package format: $format" ;;
esac

# Fails unless neither an executable, nor the license, nor a package record is
# left.
absent() {
    for path in "$root/usr/bin/vlie" "$root/usr/bin/vlied" "$license"; do
        [ ! -e "$path" ] || fail "$1 left $path"
    done
    ! installed || fail "$1 left the package installed"
}

expect_version() {
    actual=$(installed_version) || fail "cannot query the installed package"
    [ "$actual" = "$1" ] || fail "the installed package is '$actual', expected '$1'"
}

if [ "$mode" = refused ]; then
    glibc=$(getconf GNU_LIBC_VERSION) || fail "cannot read the glibc version"
    glibc=${glibc#glibc }
    if [ "$glibc" = "$floor" ] ||
        [ "$(printf '%s\n' "$glibc" "$floor" | sort -V | head -n 1)" != "$glibc" ]; then
        fail "glibc $glibc is not older than $floor"
    fi
    if output=$(install_package "/packages/vlie.$format" 2>&1); then
        fail "a system with glibc $glibc installed the package"
    fi
    printf '%s\n' "$output"
    printf '%s\n' "$output" | names_floor ||
        fail "the refusal does not name the required glibc $floor"
    absent "the refused package"
    exit 0
fi
[ "$mode" = lifecycle ] || fail "unknown mode: $mode"

install_package "/packages/previous.$format"
expect_version 0.0.0

install_package "/packages/vlie.$format"
expect_version "$package_version"
for binary in vlie vlied; do
    path=$root/usr/bin/$binary
    [ -x "$path" ] || fail "$path is not installed"
    [ "$(owner "$path")" = vlie ] || fail "$path does not belong to the package"
done
# By file, not by name: where `/usr/sbin` links to `bin`, as on Fedora, PATH
# can name the same file through it.
found=$(command -v vlie) || fail "vlie is not on PATH"
[ "$found" -ef "$root/usr/bin/vlie" ] || fail "vlie on PATH is $found, not $root/usr/bin/vlie"
actual=$(vlie version) || fail "vlie version failed"
[ "$actual" = "vlie $version" ] || fail "vlie version printed '$actual', expected 'vlie $version'"
vlied --build-id >/dev/null || fail "vlied does not start"
[ -f "$license" ] || fail "$license is missing"

remove_package
absent "removing the package"
