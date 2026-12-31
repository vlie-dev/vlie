#!/bin/sh
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

set -eu
# Compare and sort bytes, whatever the language of the user is.
LC_ALL=C
export LC_ALL
repo=vlie-dev/vlie
dir=
version=
channel=
pinned=false
assets=

fail() { echo "install: $*" >&2; exit 1; }
valid_version() {
    printf '%s\n' "$1" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(pre-alpha|alpha|beta|rc))?$'
}
valid_nightly() {
    printf '%s\n' "$1" | grep -Eq '^nightly-[0-9]{4}(0[1-9]|1[0-2])(0[1-9]|[12][0-9]|3[01])$'
}
# Prints the greatest version of standard input in SemVer precedence. "~" stands
# for the missing stage of a final release, because it sorts after every stage.
# Lines with equal numbers fall back to comparing the whole line, so the stage.
newest_version() {
    sed '/-/!s/$/-~/' | sort -t . -k 1,1n -k 2,2n -k 3,3n | tail -n 1 | sed 's/-~$//'
}
# Prints the tag of each published release in a GitHub release list. Splitting
# at quotes makes records alternate between JSON structure and string text, so
# neither layout, field order nor text inside a release body matters.
published_tags() {
    awk '
        BEGIN { RS = "\"" }
        in_string {
            text = text $0
            match($0, /\\*$/)
            if (RLENGTH % 2) { text = text "\""; next }
            in_string = 0
            if (depth == 2 && key == "tag_name") tag = text
            next
        }
        {
            for (i = 1; i <= length($0); i++) {
                c = substr($0, i, 1)
                if (c ~ /[a-z]/) { word = word c; continue }
                if (depth == 2 && key == "draft" && word != "") draft = word
                word = ""
                if (c == "{" || c == "[") {
                    if (++depth == 2) { key = ""; tag = ""; draft = "" }
                } else if (c == "}" || c == "]") {
                    if (depth-- == 2 && tag != "" && draft != "true") print tag
                } else if (depth == 2 && c == ":") key = text
                else if (depth == 2 && c == ",") key = ""
            }
            in_string = 1
            text = ""
        }
    ' "$1"
}
while [ "$#" -gt 0 ]; do
    case "$1" in
        --version) [ "$#" -ge 2 ] || fail "missing version"
            version=$2; pinned=true; shift 2 ;;
        --channel) [ "$#" -ge 2 ] || fail "missing channel"
            case "$2" in
                release|nightly) channel=$2 ;;
                *) fail "unknown channel: $2; use release or nightly" ;;
            esac
            shift 2 ;;
        --dir) [ "$#" -ge 2 ] && [ -n "$2" ] || fail "missing directory"
            dir=$2; shift 2 ;;
        --assets) [ "$#" -ge 2 ] && [ -d "$2" ] || fail "missing asset directory"
            assets=$2; shift 2 ;;
        --help) cat <<'USAGE'
Usage: install.sh [--channel release|nightly] [--version VERSION]
                  [--dir DIRECTORY] [--assets DIRECTORY]

Without --version, installs the newest build of the channel, by default the
newest release. VERSION is a release such as 0.1.0, or nightly-YYYYMMDD.
USAGE
            exit 0 ;;
        *) fail "unknown argument: $1" ;;
    esac
done
if [ -z "$dir" ]; then
    [ -n "${HOME:-}" ] || fail "HOME is not set; specify --dir DIRECTORY"
    dir=$HOME/.local/bin
fi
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
if $pinned; then
    case "$version" in
        nightly-*)
            valid_nightly "$version" || fail "invalid nightly version: $version; use nightly-YYYYMMDD"
            [ "$channel" != release ] || fail "--channel release contradicts --version $version"
            channel=nightly
            tag=$version ;;
        *)
            valid_version "$version" || fail "invalid release version: $version"
            [ "$channel" != nightly ] || fail "--channel nightly contradicts --version $version"
            channel=release
            tag=v$version ;;
    esac
fi

# Reads the release list into the file $1. GitHub limits the calls without a
# token by address, so the user's token goes first. It reaches curl through
# standard input, where no other user sees it, and curl follows no redirect with
# it, because an old one repeats the header to any host. A token that GitHub
# refuses must not block what everyone can read, so the call without one follows.
# `-q` has to come first: curl then reads no `.curlrc`, whose addresses would get
# the token too.
read_releases() {
    list="https://api.github.com/repos/$repo/releases?per_page=30"
    token=${GH_TOKEN:-${GITHUB_TOKEN:-}}
    case "$token" in
        *[!A-Za-z0-9_.-]*) token= ;;
    esac
    if [ -n "$token" ]; then
        code=$(printf 'header = "Authorization: Bearer %s"\n' "$token" |
            curl -q -fs --no-location --config - -w '%{http_code}' -o "$1" "$list") || code=
        if [ "$code" = 200 ]; then return; fi
    fi
    curl -fsSL -o "$1" "$list"
}

stage=$(mktemp -d)
transaction=
trap 'rm -rf "$stage"; if [ -n "$transaction" ]; then rm -rf "$transaction"; fi' 0
trap 'exit 1' HUP INT TERM
if ! $pinned; then
    # The list has prereleases, unlike /releases/latest. At most a few nightly
    # builds are kept, so one page always reaches the newest release.
    read_releases "$stage/releases.json" || fail "cannot read the release list"
    published_tags "$stage/releases.json" > "$stage/tags"
    if [ "$channel" = nightly ]; then
        tag=$(while IFS= read -r name; do
            if valid_nightly "$name"; then printf '%s\n' "$name"; fi
        done < "$stage/tags" | sort | tail -n 1)
        [ -n "$tag" ] || fail "no nightly build is published"
    else
        channel=release
        version=$(while IFS= read -r name; do
            # The opening parenthesis is for the shell of macOS, bash 3.2: without
            # it, that shell ends the command substitution at the pattern.
            case "$name" in
                (v*) if valid_version "${name#v}"; then printf '%s\n' "${name#v}"; fi ;;
            esac
        done < "$stage/tags" | newest_version)
        [ -n "$version" ] || fail "no release is published"
        tag=v$version
    fi
fi

# Only `gh` can read a draft. When it fails, as with a token that GitHub
# refuses, the public address still has the files of a published release.
download() {
    if [ -n "$assets" ]; then
        cp "$assets/$1" "$stage/$1"
    elif [ -n "${GH_TOKEN:-${GITHUB_TOKEN:-}}" ] && command -v gh >/dev/null 2>&1 &&
        gh release download "$tag" --repo "$repo" --pattern "$1" --dir "$stage"; then
        return
    else
        curl -fsSL -o "$stage/$1" "https://github.com/$repo/releases/download/$tag/$1"
    fi || fail "cannot download $1 of $tag"
}
download SHA256SUMS
if [ "$channel" = nightly ]; then
    # A nightly tag names a date, so the version comes from the archive's name.
    version=$(awk -v prefix=vlie- -v suffix="-$platform.tar.gz" '
        substr($0, 65, 2) == "  " {
            name = substr($0, 67)
            end = length(name) - length(suffix)
            if (index(name, prefix) != 1 || end <= length(prefix)) next
            if (substr(name, end + 1) != suffix) next
            version = substr(name, length(prefix) + 1, end - length(prefix))
            found++
        }
        END { if (found == 1) print version }
    ' "$stage/SHA256SUMS")
    valid_version "$version" || fail "$tag has no archive for $platform"
fi

if ! $pinned && [ -f "$dir/vlie" ] && [ -x "$dir/vlie" ]; then
    installed=$("$dir/vlie" version) || installed=
    installed=${installed#vlie }
    valid_version "$installed" ||
        fail "cannot identify installed version of $dir/vlie; specify --version ${tag#v} to replace it"
    if [ "$installed" != "$version" ] &&
        [ "$(printf '%s\n' "$installed" "$version" | newest_version)" = "$installed" ]; then
        fail "refusing downgrade from $installed to $version; specify --version ${tag#v}"
    fi
fi

archive=vlie-$version-$platform.tar.gz
download "$archive"
# The record is exactly what sha256sum writes: the digest, two spaces, the name.
expected=$(awk -v name="$archive" '
    substr($0, 65) == "  " name { digest = substr($0, 1, 64); found++ }
    END { if (found == 1) print digest }
' "$stage/SHA256SUMS")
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
    # A nightly build is attested by its workflow's run on the main branch.
    signer=release.yml
    ref=refs/tags/$tag
    if [ "$channel" = nightly ]; then
        signer=nightly.yml
        ref=refs/heads/main
    fi
    gh attestation verify "$stage/$archive" --repo "$repo" \
        --signer-workflow "$repo/.github/workflows/$signer" --source-ref "$ref" \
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
build=$version
if [ "$channel" = nightly ]; then build="$version ($tag)"; fi
echo "Installed Vlie $build in $dir. Add this directory to PATH."
