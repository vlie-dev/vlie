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
attempt="$root/../../tools/attempt.sh"
vim=${VLIE_VIM_BIN:-vim}

# True when the directory is a clone at the commit. `--git-dir` keeps Git from
# taking the commit of the repository around it.
at_commit() {
  [ "$(git --git-dir="$1/.git" rev-parse HEAD 2>/dev/null)" = "$2" ]
}

# fetch <directory> <repository> <commit>
#
# A copy at another commit, such as one whose fetch was stopped, is fetched
# again.
fetch() {
  if at_commit "$cache/$1" "$3"; then return; fi
  rm -rf "${cache:?}/$1"
  git init -q "$cache/$1"
  "$attempt" "$2" git -C "$cache/$1" fetch -q --depth 1 "https://github.com/$2" "$3"
  git -C "$cache/$1" checkout -q FETCH_HEAD
}
mkdir -p "$cache"
# The commits of the releases v4.0.0 and v0.0.82.
fetch ale-4.0.0 dense-analysis/ale 1c91102112ac5addbdbf178268c61a2ead64fb2a
fetch coc-0.0.82 neoclide/coc.nvim 1d3c525e2d6af0c07ed19fa7a5016ffc6a9e8421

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
  # A Vim that writes no result must not pass with that of the last mode.
  rm -f "$result"
  VLIE_BIN="$vlie" VLIE_VIM_ALE="$cache/ale-4.0.0" VLIE_ALE_MODE="$mode" VLIE_VIM_RESULT="$result" \
    "$vim" -Nu "$root/test/vimrc" -es -S "$root/test/ale.vim" </dev/null || status=$?
  if [ -f "$result" ]; then
    cat "$result"
  else
    echo "no result: vim exited with $status" >&2
    [ "$status" -ne 0 ] || status=1
  fi
  [ "$status" -eq 0 ] || exit "$status"
done

echo "coc.nvim"
if [ -z "$tarball" ]; then
  rm -f "$cache"/coc-vlie-*.tgz
  tarball="$cache/$(cd "$root/coc-vlie" && npm pack --silent --pack-destination "$cache" | tail -n 1)"
fi
VLIE_VIM_BIN="$vim" "$root/test/coc.sh" "$vlie" "$cache/coc-0.0.82" "$tarball" </dev/null
