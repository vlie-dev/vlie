#!/bin/sh
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Runs inside a container for `cargo xtask release verify-linux-packages`:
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
        # No record in any state, such as `unpacked` or `config-files`:
        # `dpkg-query` exits 1 for a package it doesn't know.
        unrecorded() {
            if status=$(dpkg-query --show --showformat='${db:Status-Status}' vlie 2>/dev/null); then
                [ "$status" = not-installed ]
            else
                [ $? -eq 1 ]
            fi
        }
        installed_version() { dpkg-query --show --showformat='${Version}' vlie; }
        owner() {
            found=$(dpkg-query --search "$1") || return 1
            printf '%s\n' "${found%%:*}"
        }
        documents=$root/usr/share/doc/vlie
        license=$documents/copyright
        names_floor() { grep -Fq "libc6 (>= $floor)"; }
        ;;
    rpm)
        install_package() { dnf install --assumeyes "$1"; }
        remove_package() { dnf remove --assumeyes vlie; }
        unrecorded() {
            if record=$(rpm --query vlie 2>&1); then
                return 1
            fi
            [ "$record" = "package vlie is not installed" ]
        }
        installed_version() { rpm --query --queryformat '%{VERSION}' vlie; }
        owner() { rpm --query --queryformat '%{NAME}' --file "$1"; }
        documents=$root/usr/share/licenses/vlie
        license=$documents/LICENSE
        names_floor() {
            grep -Eq "nothing provides glibc >= $(printf '%s' "$floor" | sed 's/\./\\./g')([^0-9.]|\$)"
        }
        ;;
    *) fail "unknown package format: $format" ;;
esac

# Fails unless nothing of the package is left: neither executable, nor the
# directory of its license and notices, not even as a dangling link, nor a
# package record.
absent() {
    for path in "$root/usr/bin/vlie" "$root/usr/bin/vlied" "$documents"; do
        if [ -e "$path" ] || [ -L "$path" ]; then
            fail "$1 left $path"
        fi
    done
    unrecorded || fail "$1 left a package record, or the database cannot be read"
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
