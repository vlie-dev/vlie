#!/bin/sh
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

set -eu
repo=vlie-dev/vlie
dir=${HOME}/.local/bin
version=
pinned=false
assets=

fail() { echo "install: $*" >&2; exit 1; }
valid_version() {
    printf '%s\n' "$1" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(pre-alpha|alpha|beta|rc))?$'
}
while [ "$#" -gt 0 ]; do
    case "$1" in
        --version) [ "$#" -ge 2 ] || fail "missing version"
            version=$2; pinned=true; shift 2 ;;
        --dir) [ "$#" -ge 2 ] && [ -n "$2" ] || fail "missing directory"
            dir=$2; shift 2 ;;
        --assets) [ "$#" -ge 2 ] && [ -d "$2" ] || fail "missing asset directory"
            assets=$2; shift 2 ;;
        --help) echo "Usage: install.sh [--version VERSION] [--dir DIRECTORY] [--assets DIRECTORY]"; exit 0 ;;
        *) fail "unknown argument: $1" ;;
    esac
done
case "$(uname -m)" in
    x86_64|amd64) arch=x64 ;;
    aarch64|arm64) arch=arm64 ;;
    *) fail "unsupported architecture" ;;
esac
case "$(uname -s)" in
    Linux)
        if getconf GNU_LIBC_VERSION >/dev/null 2>&1; then libc=glibc
        elif [ -f /etc/alpine-release ] || (ldd --version 2>&1 || true) | grep -qi musl; then libc=musl
        else fail "unsupported Linux C library"; fi
        platform=linux-$arch-$libc ;;
    Darwin) platform=darwin-$arch ;;
    *) fail "unsupported operating system" ;;
esac

if [ -n "$assets" ] && ! $pinned; then fail "--assets requires --version"; fi
if ! $pinned; then
    # The first published release includes prereleases, unlike /releases/latest.
    releases=$(curl -fsSL "https://api.github.com/repos/$repo/releases?per_page=1")
    version=$(printf '%s\n' "$releases" | sed -n 's/^[[:space:]]*"tag_name": "v\([^"]*\)".*/\1/p')
fi
valid_version "$version" || fail "invalid release version: $version"

# The released version format has three numeric components and a stage suffix.
if ! $pinned && [ -x "$dir/vlie" ]; then
    installed=$("$dir/vlie" version)
    installed=${installed#vlie }
    valid_version "$installed" || fail "cannot identify installed version"
    if awk -v old="$installed" -v new="$version" 'BEGIN {
        split(old,a,/[.-]/); split(new,b,/[.-]/)
        sub(/^[0-9.]+-?/, "", old); sub(/^[0-9.]+-?/, "", new)
        for(i=1;i<=3;i++) {
            if(a[i]+0>b[i]+0) exit 0
            if(a[i]+0<b[i]+0) exit 1
        }
        if(old=="") exit !(new!="")
        if(new=="") exit 1
        exit !(old>new)
    }'; then
        fail "refusing downgrade from $installed to $version; specify --version"
    fi
fi

stage=$(mktemp -d)
transaction=
trap 'rm -rf "$stage"; if [ -n "$transaction" ]; then rm -rf "$transaction"; fi' 0
trap 'exit 1' HUP INT TERM
archive=vlie-$version-$platform.tar.gz
download() {
    if [ -n "$assets" ]; then
        cp "$assets/$1" "$stage/$1"
    elif [ -n "${GH_TOKEN:-${GITHUB_TOKEN:-}}" ] && command -v gh >/dev/null 2>&1; then
        gh release download "v$version" --repo "$repo" --pattern "$1" --dir "$stage"
    else
        curl -fsSL "https://github.com/$repo/releases/download/v$version/$1" -o "$stage/$1"
    fi
}
download "$archive"
download SHA256SUMS
expected=$(awk -v name="$archive" '$2 == name {print $1}' "$stage/SHA256SUMS")
printf '%s\n' "$expected" | grep -Eq '^[0-9a-fA-F]{64}$' || fail "missing or invalid checksum for $archive"
if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$stage/$archive")
else
    actual=$(shasum -a 256 "$stage/$archive")
fi
[ "${actual%% *}" = "$(printf '%s' "$expected" | tr A-F a-f)" ] || fail "$archive does not match SHA256SUMS"
if [ -n "$assets" ]; then
    echo "Local release assets: verified checksum; verify provenance separately." >&2
elif ! command -v gh >/dev/null 2>&1; then
    echo "GitHub CLI unavailable; verified checksum only." >&2
elif ! gh --version | awk '$1 == "gh" && $2 == "version" {
    split($3, version, ".")
    supported = version[1]+0 > 2 || (version[1]+0 == 2 && version[2]+0 >= 68)
} END { exit !supported }'; then
    echo "GitHub CLI 2.68 or later is required for attestations; verified checksum only." >&2
elif ! gh auth token --hostname github.com >/dev/null 2>&1; then
    echo "GitHub CLI is not authenticated; run gh auth login to verify attestations. Verified checksum only." >&2
else
    gh attestation verify "$stage/$archive" --repo "$repo" \
        --signer-workflow "$repo/.github/workflows/release.yml" --source-ref "refs/tags/v$version" \
        || fail "attestation verification failed"
fi
tar -xzf "$stage/$archive" -C "$stage" vlie vlied
[ -f "$stage/vlie" ] && [ -f "$stage/vlied" ] || fail "archive lacks the executable pair"
mkdir -p "$dir"
# Stage both replacements on the destination filesystem before touching the pair.
transaction=$(mktemp -d "$dir/.vlie-install.XXXXXX")
for binary in vlie vlied; do
    [ ! -d "$dir/$binary" ] || fail "installation target is a directory: $dir/$binary"
    cp "$stage/$binary" "$transaction/$binary" &&
        chmod 755 "$transaction/$binary" || fail "cannot stage $binary"
done
had_client=false
if [ -e "$dir/vlie" ] || [ -L "$dir/vlie" ]; then
    cp -Pp "$dir/vlie" "$transaction/previous-vlie" || fail "cannot back up vlie"
    had_client=true
fi
# Rename the client first and restore it if replacing the engine fails.
mv -f "$transaction/vlie" "$dir/vlie" || fail "cannot install vlie"
if ! mv -f "$transaction/vlied" "$dir/vlied"; then
    if $had_client; then
        if ! mv -f "$transaction/previous-vlie" "$dir/vlie"; then
            recovery=$transaction
            transaction=
            fail "cannot restore vlie; backup retained in $recovery"
        fi
    else
        rm -f "$dir/vlie" || fail "cannot remove incomplete installation"
    fi
    fail "cannot install vlied"
fi
echo "Installed Vlie $version in $dir. Add this directory to PATH."
