# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0
<#
.SYNOPSIS
Verifies the Authenticode signature of a published Vlie Windows archive.

.DESCRIPTION
Requires and checks the `<archive>.sha256` file beside the archive, extracts
`vlie.exe` and `vlied.exe`, and requires each to have a valid Authenticode signature with a trusted
RFC 3161 timestamp countersignature from the named signer. Exits non-zero on any failure.

.EXAMPLE
./verify-windows-release.ps1 -Archive vlie-0.1.0-win32-x64.zip -Subject 'Example Publisher'
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string[]] $Archive,
    # The signer certificate subject must contain this text.
    [Parameter(Mandatory = $true)]
    [string] $Subject
)

$ErrorActionPreference = 'Stop'

foreach ($path in $Archive) {
    $path = (Resolve-Path -LiteralPath $path).Path
    $checksum = "$path.sha256"
    if (-not (Test-Path -LiteralPath $checksum)) {
        throw "${path}: the checksum file $checksum is missing"
    }
    $expected = ((Get-Content -LiteralPath $checksum -TotalCount 1) -split '\s+')[0]
    $actual = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    if ($actual -ne $expected) {
        throw "${path}: SHA-256 $actual does not match $expected"
    }

    $stage = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
    try {
        Expand-Archive -LiteralPath $path -DestinationPath $stage
        foreach ($name in 'vlie.exe', 'vlied.exe') {
            $binary = Join-Path $stage $name
            $signature = Get-AuthenticodeSignature -LiteralPath $binary
            if ($signature.Status -ne 'Valid') {
                throw "${path}: $name signature status is $($signature.Status): $($signature.StatusMessage)"
            }
            if (-not $signature.TimeStamperCertificate) {
                throw "${path}: $name has no trusted timestamp"
            }
            if ($signature.SignerCertificate.Subject -notlike "*$Subject*") {
                throw "${path}: $name signer '$($signature.SignerCertificate.Subject)' does not match '$Subject'"
            }
            Write-Output "$path : $name signed by '$($signature.SignerCertificate.Subject)', timestamped by '$($signature.TimeStamperCertificate.Subject)'"
        }
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $stage
    }
}
