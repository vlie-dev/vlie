# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

param([Parameter(Mandatory = $true)][string]$Binary)

$ErrorActionPreference = 'Stop'
if ($env:VLIE_XTASK) {
  & $env:VLIE_XTASK release-smoke $Binary
} else {
  $resolved = [System.IO.Path]::GetFullPath($Binary, (Get-Location).ProviderPath)
  $repo = Split-Path -Parent $PSScriptRoot
  Push-Location $repo
  try {
    & cargo --locked xtask release-smoke $resolved
  } finally {
    Pop-Location
  }
}
exit $LASTEXITCODE
