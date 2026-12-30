# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Accept the same option spelling as install.sh, including PowerShell's native spelling.
$ErrorActionPreference = 'Stop'
# Native command failures are handled explicitly using their exit status.
$PSNativeCommandUseErrorActionPreference = $false
if ($PSVersionTable.PSVersion.Major -lt 7) { throw 'PowerShell 7 or later is required' }
$repository = 'vlie-dev/vlie'
$windows = [System.Environment]::OSVersion.Platform -eq 'Win32NT'
$directory = if ($windows) { Join-Path $env:LOCALAPPDATA 'Programs/vlie' } else { Join-Path $HOME '.local/bin' }
$version = $null
$pinned = $false
$assets = $null
for ($index = 0; $index -lt $args.Count; $index++) {
    switch -Regex ($args[$index]) {
        '^--?version$' {
            if (++$index -ge $args.Count) { throw 'Missing version' }
            $version = $args[$index]
            $pinned = $true
        }
        '^--?dir$' {
            if (++$index -ge $args.Count -or !$args[$index]) { throw 'Missing directory' }
            $directory = $args[$index]
        }
        '^--?assets$' {
            if (++$index -ge $args.Count -or !(Test-Path -LiteralPath $args[$index] -PathType Container)) { throw 'Missing asset directory' }
            $assets = $args[$index]
        }
        '^--?help$' { Write-Output 'Usage: install.ps1 [--version VERSION] [--dir DIRECTORY] [--assets DIRECTORY]'; exit 0 }
        default { throw "Unknown argument: $($args[$index])" }
    }
}
$architecture = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
    'X64' { 'x64' }
    'Arm64' { 'arm64' }
    default { throw 'Unsupported architecture' }
}
if ($windows) {
    $platform = "win32-$architecture"
    $extension = 'zip'
    $binaries = @('vlie.exe', 'vlied.exe')
} else {
    $extension = 'tar.gz'
    $binaries = @('vlie', 'vlied')
    if ($IsMacOS) { $platform = "darwin-$architecture" }
    elseif ($IsLinux) {
        $glibc = $false
        if (Get-Command getconf -ErrorAction SilentlyContinue) {
            & getconf GNU_LIBC_VERSION 2>$null | Out-Null
            $glibc = $LASTEXITCODE -eq 0
        }
        if ($glibc) { $libc = 'glibc' }
        elseif ((Test-Path /etc/alpine-release) -or ((& ldd --version 2>&1 | Out-String) -match 'musl')) { $libc = 'musl' }
        else { throw 'Unsupported Linux C library' }
        $platform = "linux-$architecture-$libc"
    } else { throw 'Unsupported operating system' }
}
if ($assets -and !$pinned) { throw '--assets requires --version' }
if (!$pinned) {
    $releases = Invoke-RestMethod "https://api.github.com/repos/$repository/releases?per_page=1"
    $version = $releases[0].tag_name -replace '^v', ''
}
$pattern = '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(pre-alpha|alpha|beta|rc))?$'
if ($version -cnotmatch $pattern) { throw "Invalid release version: $version" }
$installed = Join-Path $directory $binaries[0]
if (!$pinned -and (Test-Path -LiteralPath $installed)) {
    $old = (& $installed version) -replace '^vlie ', ''
    if ($LASTEXITCODE -ne 0 -or $old -cnotmatch $pattern) { throw 'Cannot identify installed version' }
    $oldNumber = [version]($old -split '-', 2)[0]
    $newNumber = [version]($version -split '-', 2)[0]
    $oldStage = ($old -split '-', 2)[1]
    $newStage = ($version -split '-', 2)[1]
    $stageDowngrade = $newStage -and (!$oldStage -or [string]::CompareOrdinal($oldStage, $newStage) -gt 0)
    if ($oldNumber -gt $newNumber -or ($oldNumber -eq $newNumber -and $stageDowngrade)) {
        throw "Refusing downgrade from $old to $version; specify --version"
    }
}

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $stage | Out-Null
$archive = "vlie-$version-$platform.$extension"
try {
    foreach ($asset in @($archive, 'SHA256SUMS')) {
        if ($assets) {
            Copy-Item -LiteralPath (Join-Path $assets $asset) -Destination (Join-Path $stage $asset)
        } elseif (($env:GH_TOKEN -or $env:GITHUB_TOKEN) -and (Get-Command gh -ErrorAction SilentlyContinue)) {
            & gh release download "v$version" --repo $repository --pattern $asset --dir $stage
            if ($LASTEXITCODE -ne 0) { throw "Download failed: $asset" }
        } else {
            Invoke-WebRequest "https://github.com/$repository/releases/download/v$version/$asset" -OutFile (Join-Path $stage $asset)
        }
    }
    $archivePath = Join-Path $stage $archive
    $escaped = [regex]::Escape($archive)
    $checksums = @(Get-Content (Join-Path $stage 'SHA256SUMS') | Where-Object { $_ -match "^[0-9a-fA-F]{64}  $escaped$" })
    if ($checksums.Count -ne 1 -or (Get-FileHash $archivePath -Algorithm SHA256).Hash -ne ($checksums[0] -split ' ')[0]) {
        throw "$archive does not match SHA256SUMS"
    }
    if ($assets) {
        Write-Warning 'Local release assets: verified checksum; verify provenance separately.'
    } elseif (!(Get-Command gh -ErrorAction SilentlyContinue)) {
        Write-Warning 'GitHub CLI unavailable; verified checksum only.'
    } else {
        $ghVersion = & gh --version
        if ($LASTEXITCODE -ne 0 -or ($ghVersion | Select-Object -First 1) -notmatch '^gh version (\d+\.\d+\.\d+)') {
            Write-Warning 'GitHub CLI version unavailable; verified checksum only.'
        } elseif ([version]$Matches[1] -lt [version]'2.68.0') {
            Write-Warning 'GitHub CLI 2.68 or later is required for attestations; verified checksum only.'
        } else {
            & gh auth token --hostname github.com 2>$null | Out-Null
            if ($LASTEXITCODE -ne 0) {
                Write-Warning 'GitHub CLI is not authenticated; run gh auth login to verify attestations. Verified checksum only.'
            } else {
                & gh attestation verify $archivePath --repo $repository --signer-workflow "$repository/.github/workflows/release.yml" --source-ref "refs/tags/v$version"
                if ($LASTEXITCODE -ne 0) { throw 'Attestation verification failed' }
            }
        }
    }
    if ($windows) {
        Expand-Archive -LiteralPath $archivePath -DestinationPath $stage
    } else {
        & tar -xzf $archivePath -C $stage vlie vlied
        if ($LASTEXITCODE -ne 0) { throw 'Archive extraction failed' }
    }
    foreach ($binary in $binaries) {
        if (!(Test-Path -LiteralPath (Join-Path $stage $binary) -PathType Leaf)) { throw "Missing $binary" }
    }
    New-Item -ItemType Directory -Force -Path $directory | Out-Null
    $transaction = Join-Path $directory ('.vlie-install.' + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $transaction | Out-Null
    try {
        foreach ($binary in $binaries) {
            $target = Join-Path $directory $binary
            if (Test-Path -LiteralPath $target -PathType Container) { throw "Installation target is a directory: $target" }
            $temporary = Join-Path $transaction $binary
            Copy-Item -LiteralPath (Join-Path $stage $binary) -Destination $temporary
            if (!$windows) {
                & chmod 755 $temporary
                if ($LASTEXITCODE -ne 0) { throw "Cannot make $binary executable" }
            }
        }
        $backup = Join-Path $transaction 'previous-vlie'
        $hadClient = Test-Path -LiteralPath $installed
        if ($hadClient) { Copy-Item -LiteralPath $installed -Destination $backup }
        Move-Item -LiteralPath (Join-Path $transaction $binaries[0]) -Destination $installed -Force
        try {
            Move-Item -LiteralPath (Join-Path $transaction $binaries[1]) -Destination (Join-Path $directory $binaries[1]) -Force
        } catch {
            try {
                if ($hadClient) {
                    Move-Item -LiteralPath $backup -Destination $installed -Force
                } else {
                    Remove-Item -LiteralPath $installed -Force
                }
            } catch {
                $recovery = $transaction
                $transaction = $null
                throw "Cannot restore vlie; backup retained in $recovery"
            }
            throw
        }
    } finally {
        if ($transaction) { Remove-Item -LiteralPath $transaction -Recurse -Force }
    }
    Write-Output "Installed Vlie $version in $directory. Add this directory to PATH."
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
