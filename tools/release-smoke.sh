#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail
exec python3 "$(dirname "$0")/release-smoke.py" "$@"
