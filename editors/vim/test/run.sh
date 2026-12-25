#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Runs every headless Vim test against a real server: both ALE modes, then the
# packed coc-vlie in coc.nvim. ALE and coc.nvim are fetched at pinned releases
# into the repository's target/vim-test/.
#
#   test/run.sh <vlie> [<coc-vlie tarball>]
#
# Without a tarball the extension is packed from its current build.
# VLIE_VIM_BIN overrides the `vim` command.

set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "usage: $0 <vlie> [<coc-vlie tarball>]" >&2
  exit 2
fi
vlie=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
tarball=
if [ "$#" -eq 2 ]; then
  tarball=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
fi
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cache="$root/../../target/vim-test"
vim=${VLIE_VIM_BIN:-vim}

# True when the directory is a clone at the commit. `--git-dir` keeps Git from
# taking the commit of the repository around it.
at_commit() {
  [ "$(git --git-dir="$1/.git" rev-parse HEAD 2>/dev/null)" = "$2" ]
}

# fetch <directory> <repository> <tag> <commit>
#
# CI's Rust cache restores the clone as empty folders, `.git` among them, so a
# copy at another commit is fetched again.
fetch() {
  if ! at_commit "$cache/$1" "$4"; then
    rm -rf "${cache:?}/$1"
    git clone -q --depth 1 --branch "$3" "https://github.com/$2" "$cache/$1"
  fi
  if ! at_commit "$cache/$1" "$4"; then
    echo "$2 at $3 isn't $4." >&2
    exit 1
  fi
}
mkdir -p "$cache"
fetch ale-4.0.0 dense-analysis/ale v4.0.0 1c91102112ac5addbdbf178268c61a2ead64fb2a
fetch coc-0.0.82 neoclide/coc.nvim v0.0.82 1d3c525e2d6af0c07ed19fa7a5016ffc6a9e8421

result="$cache/result.txt"
# A copy of the fixture project outside the repository, so the server roots
# itself there and writes its index there.
scratch=$(mktemp -d)
trap 'rm -rf "${scratch:?}"' EXIT
cp -R "$root/test/fixtures/my project" "$scratch/"
export VLIE_FIXTURE="$scratch/my project"
for mode in check lsp; do
  echo "ALE: $mode"
  status=0
  VLIE_BIN="$vlie" VLIE_VIM_ALE="$cache/ale-4.0.0" VLIE_ALE_MODE="$mode" VLIE_VIM_RESULT="$result" \
    "$vim" -Nu "$root/test/vimrc" -es -S "$root/test/ale.vim" </dev/null || status=$?
  cat "$result"
  [ "$status" -eq 0 ] || exit "$status"
done

echo "coc.nvim"
if [ -z "$tarball" ]; then
  rm -f "$cache"/coc-vlie-*.tgz
  tarball="$cache/$(cd "$root/coc-vlie" && npm pack --silent --pack-destination "$cache" | tail -n 1)"
fi
VLIE_VIM_BIN="$vim" "$root/test/coc.sh" "$vlie" "$cache/coc-0.0.82" "$tarball" </dev/null
