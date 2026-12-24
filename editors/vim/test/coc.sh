#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
#
# Runs the coc.nvim tests: installs the packed coc-vlie into a scratch coc data
# directory, as `:CocInstall coc-vlie` would, and drives it in headless Vim
# against a real server on the Java and Kotlin fixtures.
#
#   test/coc.sh <vlie> <coc.nvim checkout> <coc-vlie tarball>
#
# VLIE_VIM_BIN overrides the `vim` command. The result lines are printed, and the exit
# status is Vim's.

set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <vlie> <coc.nvim checkout> <coc-vlie tarball>" >&2
  exit 2
fi
vlie=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
coc=$(cd "$2" && pwd)
tarball=$(cd "$(dirname "$3")" && pwd)/$(basename "$3")
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/config" "$scratch/data/extensions"

# Release testing uses the shipped archive. Local testing supplies its build.
if [ "${VLIE_COC_USE_BUNDLE:-0}" = 1 ]; then
  vlie=
fi
cat > "$scratch/config/coc-settings.json" <<JSON
{
  "vlie.server.path": "$vlie",
  "vlie.server.download": false,
  "coc.preferences.useQuickfixForLocations": true,
  "suggest.autoTrigger": "none"
}
JSON

cat > "$scratch/data/extensions/package.json" <<JSON
{ "dependencies": { "coc-vlie": "file:$tarball" } }
JSON
(cd "$scratch/data/extensions" && npm install --omit=dev --no-audit --no-fund --ignore-scripts --loglevel=error)

export VLIE_COC="$coc"
export VLIE_COC_CONFIG="$scratch/config"
export VLIE_COC_DATA="$scratch/data"
export VLIE_VIM_RESULT="$scratch/result.txt"
status=0
"${VLIE_VIM_BIN:-vim}" -Nu "$here/vimrc" -es -S "$here/coc.vim" || status=$?
cat "$VLIE_VIM_RESULT" 2>/dev/null || echo "no result: vim exited with $status"
exit "$status"
