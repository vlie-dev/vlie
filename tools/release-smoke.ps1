# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

param([Parameter(Mandatory = $true)][string]$Binary)

$ErrorActionPreference = 'Stop'
& python (Join-Path $PSScriptRoot 'release-smoke.py') $Binary
exit $LASTEXITCODE
