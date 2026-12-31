#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Installs BOLT 20.1.8 on an Ubuntu runner, for the layout of the release
# engine, and names its tools in LLVM_BOLT and MERGE_FDATA for the next steps.
#
# usage: tools/install-bolt.sh
#
# The two packages come from apt.llvm.org by their checksums, so that archive's
# key and its package list are not needed. Its `Packages` file names the
# checksums of another version.

set -euo pipefail

codename=$(lsb_release -cs)
arch=$(dpkg --print-architecture)
case "$codename-$arch" in
  jammy-amd64)
    version='20.1.8~++20250708082409+6fb913d3e2ec-1~exp1~20250708202428.132'
    bolt=9d9c5d36dfb74b1bd6fe8ca6d735b9e98e050d68599ba084037b0afbe87059d1
    runtime=b5c434bb5b62e995d48affd0af1adeb52bc5d0f1a4e8774e398adda17179aebf
    ;;
  jammy-arm64)
    version='20.1.8~++20250708123929+0de59a293f7a-1~exp1~20250708003944.130'
    bolt=4af57997ee5977f43003e9c6b1a7e0f86fcb849b5fd217f11a55bfa66af0f554
    runtime=5d95dd238ff9b9cc2f425477b81333bf84e5516fd3dfb7407ffb59e7b02b31f8
    ;;
  noble-arm64)
    version='20.1.8~++20250804090239+87f0227cb601-1~exp1~20250804210352.139'
    bolt=1599ab1287738b7af5062f67f61ef7335c234f2d3c5a904d33f55d8e98649e91
    runtime=b0186618f51c761bbad11453481a8eca319e1d5ae416eceb3957cd840ad40a41
    ;;
  *)
    echo "::error::no BOLT package is pinned for $codename on $arch" >&2
    exit 1
    ;;
esac

tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
packages=$(mktemp -d)
trap 'rm -rf "$packages"' EXIT
base="https://apt.llvm.org/$codename/pool/main/l/llvm-toolchain-20"
"$tools/download.sh" bolt-20 "$bolt" "$packages/bolt.deb" "$base/bolt-20_${version}_$arch.deb"
"$tools/download.sh" libbolt-20-dev "$runtime" "$packages/runtime.deb" "$base/libbolt-20-dev_${version}_$arch.deb"
# apt reads the files as its own user.
chmod 0755 "$packages"
sudo "$tools/attempt.sh" "apt package lists" apt-get update
sudo "$tools/attempt.sh" "BOLT" apt-get install --yes "$packages/bolt.deb" "$packages/runtime.deb"

llvm=/usr/lib/llvm-20/bin
for tool in llvm-bolt merge-fdata; do
  test -x "$llvm/$tool" || { echo "::error::$llvm/$tool is missing" >&2; exit 1; }
done
{
  echo "LLVM_BOLT=$llvm/llvm-bolt"
  echo "MERGE_FDATA=$llvm/merge-fdata"
} >> "${GITHUB_ENV:-/dev/stdout}"
