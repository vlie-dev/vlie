#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Downloads Ubuntu packages, checks the SHA-256 of each, and installs them
# together.
#
# usage: tools/install-packages.sh NAME SHA256 URL [NAME SHA256 URL...]
#
# dpkg installs them, not apt: it downloads nothing, so a dependency that is
# neither named here nor installed fails the run instead of coming in without a
# checksum.

set -euo pipefail

if [ "$#" -eq 0 ] || [ $(($# % 3)) -ne 0 ]; then
  echo "usage: tools/install-packages.sh NAME SHA256 URL [NAME SHA256 URL...]" >&2
  exit 2
fi

tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
directory=$(mktemp -d)
trap 'rm -rf "${directory:?}"' EXIT
names=()
files=()
while [ "$#" -gt 0 ]; do
  "$tools/download.sh" "$1" "$2" "$directory/$1.deb" "$3"
  names+=("$1")
  files+=("$directory/$1.deb")
  shift 3
done
sudo "$tools/attempt.sh" "Install ${names[*]}" dpkg --install "${files[@]}"
