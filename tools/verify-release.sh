#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Verify downloaded release assets: the checksums, the build provenance
# attestation of every archive, VSIX and Linux package, and the SBOM
# attestation that must match the published SBOM file.
#
# usage: tools/verify-release.sh <tag-or-ref> <asset-dir> [<owner/repo>]
#
# The asset directory must hold all 8 archives, all 8 VSIX files, their SBOMs,
# the 4 Linux packages (which share the glibc archives' SBOMs) and SHA256SUMS. A bare tag such as v0.0.2 means refs/tags/v0.0.2; a manual
# workflow run is verified with its full ref.
#
# Needs the GitHub CLI (`gh`, 2.68 or later), `jq` and `sha256sum` (or
# `shasum -a 256`). Verification reads the public attestation record, so it
# needs no repository access beyond `gh auth login` for API rate limits.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "usage: $0 <tag-or-ref> <asset-dir> [<owner/repo>]" >&2
  exit 2
fi
case "$1" in
  refs/*) ref=$1 ;;
  *) ref="refs/tags/$1" ;;
esac
dir=$2
repo=${3:-vlie-dev/vlie}
workflow="$repo/.github/workflows/release.yml"
sbom_type=https://cyclonedx.org/bom

cd "$dir"
test -f SHA256SUMS || { echo "::error::$dir has no SHA256SUMS" >&2; exit 1; }
if command -v sha256sum > /dev/null; then
  sha256=(sha256sum)
else
  sha256=(shasum -a 256)
fi
"${sha256[@]}" --check SHA256SUMS

shopt -s nullglob
assets=(vlie-*.tar.gz vlie-*.zip vlie-*.vsix vlie-*.deb vlie-*.rpm)
if [ "${#assets[@]}" -ne 20 ]; then
  echo "::error::expected 8 archives, 8 VSIX files and 4 Linux packages, found ${#assets[@]}" >&2
  exit 1
fi

# Each architecture's packages are named after its glibc archive.
for arch in x64 arm64; do
  glibc=(vlie-*-linux-"$arch"-glibc.tar.gz)
  if [ "${#glibc[@]}" -ne 1 ]; then
    echo "::error::expected one linux-$arch glibc archive, found ${#glibc[@]}" >&2
    exit 1
  fi
  for format in deb rpm; do
    package="${glibc[0]%-glibc.tar.gz}.$format"
    test -f "$package" || { echo "::error::the Linux package $package is missing" >&2; exit 1; }
  done
done

# `--check` passes over a missing or malformed line, so every asset needs the
# exact record that the checksum tool writes for it.
for asset in "${assets[@]}"; do
  record=$("${sha256[@]}" "$asset")
  grep -Fxq -- "$record" SHA256SUMS ||
    { echo "::error::SHA256SUMS has no checksum for $asset" >&2; exit 1; }
done

for asset in "${assets[@]}"; do
  # Each asset is vouched for by this repository's release workflow, run for this tag.
  gh attestation verify "$asset" --repo "$repo" \
    --signer-workflow "$workflow" --source-ref "$ref" > /dev/null
  case "$asset" in
    *.vsix) sbom="$asset.cdx.json" ;;
    *.deb | *.rpm) sbom="${asset%.*}-glibc.cdx.json" ;;
    *) sbom="${asset%.tar.gz}"; sbom="${sbom%.zip}.cdx.json" ;;
  esac
  test -f "$sbom" || { echo "::error::$asset has no SBOM $sbom" >&2; exit 1; }
  attested=$(gh attestation verify "$asset" --repo "$repo" \
    --signer-workflow "$workflow" --source-ref "$ref" \
    --predicate-type "$sbom_type" --format json \
    | jq -S '.[0].verificationResult.statement.predicate')
  published=$(jq -S . "$sbom")
  if [ "$attested" != "$published" ]; then
    echo "::error::$sbom differs from the SBOM attested for $asset" >&2
    exit 1
  fi
  echo "verified $asset"
done
