#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Publishes the tested coc-vlie tarball to npm and checks that the registry
# serves it. A stable version (an even minor after pre-alpha) goes under
# `latest`, which `:CocInstall coc-vlie` installs; a pre-release (0.0.N or an
# odd minor) goes under `next` (REQ-6064, REQ-0957). npm authenticates the
# workflow run by OIDC trusted publishing, so no token is read (REQ-0956).
#
#   tools/publish-coc-vlie.sh <version> <tarball>
#
# PUBLISH_RETRY_SECONDS is the wait between registry checks (default 15).

set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <version> <tarball>" >&2
  exit 2
fi
version=$1
tarball=$2
if ! [[ "$version" =~ ^([0-9]+)\.([0-9]+)\.[0-9]+$ ]]; then
  echo "::error::version $version isn't a plain X.Y.Z" >&2
  exit 1
fi
tag=latest
if [[ "$version" == 0.0.* ]] || [ $((BASH_REMATCH[2] % 2)) -eq 1 ]; then
  tag=next
fi

scratch=$(mktemp -d)
trap 'rm -rf "${scratch:?}"' EXIT

# Only "not found" means unpublished; any other failure stops the job.
if ! found=$(npm view "coc-vlie@$version" version 2>"$scratch/error"); then
  if ! grep -q E404 "$scratch/error"; then
    cat "$scratch/error" >&2
    exit 1
  fi
  found=
fi

published=false
if [ "$found" = "$version" ]; then
  echo "coc-vlie@$version is already published."
else
  npm publish "$tarball" --tag "$tag" --access public --provenance
  published=true
fi

# A new version takes a moment to appear.
retry() {
  local attempt
  for attempt in 1 2 3 4 5 6 7 8 9 10; do
    if "$@"; then
      return 0
    fi
    echo "The registry isn't ready (attempt $attempt)." >&2
    sleep "${PUBLISH_RETRY_SECONDS:-15}"
  done
  return 1
}

install() {
  npm install --prefix "$scratch/install" --omit=dev --no-audit --no-fund \
    --ignore-scripts --legacy-peer-deps "coc-vlie@$version"
}
if ! retry install; then
  echo "::error::coc-vlie@$version doesn't install from the registry" >&2
  exit 1
fi

served=$(npm pack "coc-vlie@$version" --silent --pack-destination "$scratch" | tail -n 1)
if ! cmp -s "$scratch/$served" "$tarball"; then
  echo "::error::the registry's coc-vlie@$version differs from the tested tarball" >&2
  exit 1
fi

# A rerun may follow a newer release, which then holds the dist-tag.
tagged() {
  [ "$(npm view coc-vlie "dist-tags.$tag")" = "$version" ]
}
if "$published" && ! retry tagged; then
  echo "::error::the $tag dist-tag doesn't name $version" >&2
  exit 1
fi
echo "coc-vlie@$version installs from the registry."
