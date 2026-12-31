#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Puts the Android platform and the build tools that the first-use benchmark
# compiles with into an SDK for Linux, in place of the same ones there.
#
# usage: tools/install-android-sdk.sh SDK
#
# Google's `sdkmanager` checks an archive only by the SHA-1 of a list that it
# downloads too. Take the file of another version from that list, at
# https://dl.google.com/android/repository/repository2-3.xml.

set -euo pipefail

if [ "$#" -ne 1 ] || [ ! -d "$1" ]; then
  echo "usage: tools/install-android-sdk.sh SDK" >&2
  exit 2
fi

sdk=$1
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT

# install PACKAGE SHA256 FILE: each archive holds one folder with the package.
install() {
  local package=$1 checksum=$2 file=$3 target="$sdk/$1"
  "$tools/download.sh" "Android $package" "$checksum" "$work/$file" \
    "https://dl.google.com/android/repository/$file"
  mkdir "$work/$file.d"
  unzip -q "$work/$file" -d "$work/$file.d"
  mkdir -p "$(dirname "$target")"
  rm -rf "${target:?}"
  mv "$work/$file.d"/* "$target"
}

install platforms/android-36 \
  37607369a28c5b640b3a7998868d45898ebcb777565a0e85f9acf36f29631d2e \
  platform-36_r02.zip
install build-tools/36.0.0 \
  5d9ac77fb6ff43d9da518a337b4fcf8f9097113df531d99ccefe80ef7ce8250b \
  build-tools_r36_linux.zip
