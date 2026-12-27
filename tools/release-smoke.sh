#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail
if [ -n "${VLIE_XTASK:-}" ]; then
  exec "$VLIE_XTASK" release-smoke "$@"
fi
repo=$(cd "$(dirname "$0")/.." && pwd)
if [ "$#" -ge 1 ] && [[ "$1" != -* ]]; then
  binary=$1
  shift
  if [[ "$binary" != /* ]]; then
    binary="$PWD/$binary"
  fi
  set -- "$binary" "$@"
fi
cd "$repo"
exec cargo --locked xtask release-smoke "$@"
