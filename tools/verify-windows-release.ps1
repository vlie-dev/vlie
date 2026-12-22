# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
<#
.SYNOPSIS
Verifies the Authenticode signature of a published Vlie Windows archive.

.DESCRIPTION
Checks the archive against the `<archive>.sha256` file beside it, extracts
`vlie.exe`, and requires a valid Authenticode signature with a trusted
RFC 3161 timestamp countersignature. Exits non-zero on any failure.

.EXAMPLE
./verify-windows-release.ps1 -Archive vlie-0.1.0-win32-x64.zip
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string[]] $Archive,
    # Require the signer certificate subject to contain this text.
    [string] $Subject
)

$ErrorActionPreference = 'Stop'

foreach ($path in $Archive) {
    $path = (Resolve-Path -LiteralPath $path).Path
    $checksum = "$path.sha256"
    if (Test-Path -LiteralPath $checksum) {
        $expected = ((Get-Content -LiteralPath $checksum -TotalCount 1) -split '\s+')[0]
        $actual = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
        if ($actual -ne $expected) {
            throw "$path: SHA-256 $actual does not match $expected"
        }
    }

    $stage = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
    try {
        Expand-Archive -LiteralPath $path -DestinationPath $stage
        $binary = Join-Path $stage 'vlie.exe'
        $signature = Get-AuthenticodeSignature -LiteralPath $binary
        if ($signature.Status -ne 'Valid') {
            throw "${path}: vlie.exe signature status is $($signature.Status): $($signature.StatusMessage)"
        }
        if (-not $signature.TimeStamperCertificate) {
            throw "${path}: vlie.exe has no trusted timestamp"
        }
        if ($Subject -and $signature.SignerCertificate.Subject -notlike "*$Subject*") {
            throw "${path}: signer '$($signature.SignerCertificate.Subject)' does not match '$Subject'"
        }
        Write-Output "$path : signed by '$($signature.SignerCertificate.Subject)', timestamped by '$($signature.TimeStamperCertificate.Subject)'"
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $stage
    }
}
