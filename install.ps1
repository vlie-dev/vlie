# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Accept the same option spelling as install.sh, including PowerShell's native spelling.
$ErrorActionPreference = 'Stop'
# Native command failures are handled explicitly using their exit status.
$PSNativeCommandUseErrorActionPreference = $false
if ($PSVersionTable.PSVersion.Major -lt 7) { throw 'PowerShell 7 or later is required' }
$repository = 'vlie-dev/vlie'
$windows = [System.Environment]::OSVersion.Platform -eq 'Win32NT'
$directory = $null
$version = $null
$channel = $null
$pinned = $false
$assets = $null
$versionPattern = '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(pre-alpha|alpha|beta|rc))?$'
$nightlyPattern = '^nightly-[0-9]{4}(0[1-9]|1[0-2])(0[1-9]|[12][0-9]|3[01])$'
# Whether $Left comes after $Right in SemVer precedence.
function Test-LaterVersion([string]$Left, [string]$Right) {
    $leftNumbers, $leftStage = $Left -split '-', 2
    $rightNumbers, $rightStage = $Right -split '-', 2
    if ([version]$leftNumbers -ne [version]$rightNumbers) { return [version]$leftNumbers -gt [version]$rightNumbers }
    if (!$leftStage -or !$rightStage) { return !$leftStage -and !!$rightStage }
    return [string]::CompareOrdinal($leftStage, $rightStage) -gt 0
}
for ($index = 0; $index -lt $args.Count; $index++) {
    switch -Regex ($args[$index]) {
        '^--?version$' {
            if (++$index -ge $args.Count) { throw 'Missing version' }
            $version = $args[$index]
            $pinned = $true
        }
        '^--?channel$' {
            if (++$index -ge $args.Count) { throw 'Missing channel' }
            $channel = "$($args[$index])".ToLowerInvariant()
            if ($channel -notin @('release', 'nightly')) { throw "Unknown channel: $($args[$index]); use release or nightly" }
        }
        '^--?dir$' {
            if (++$index -ge $args.Count -or !$args[$index]) { throw 'Missing directory' }
            $directory = $args[$index]
        }
        '^--?assets$' {
            if (++$index -ge $args.Count -or !(Test-Path -LiteralPath $args[$index] -PathType Container)) { throw 'Missing asset directory' }
            $assets = $args[$index]
        }
        '^--?help$' {
            Write-Output 'Usage: install.ps1 [--channel release|nightly] [--version VERSION]'
            Write-Output '                   [--dir DIRECTORY] [--assets DIRECTORY]'
            Write-Output ''
            Write-Output 'Without --version, installs the newest build of the channel, by default the'
            Write-Output 'newest release. VERSION is a release such as 0.1.0, or nightly-YYYYMMDD.'
            exit 0
        }
        default { throw "Unknown argument: $($args[$index])" }
    }
}
if (!$directory) {
    $variable, $parent, $child = if ($windows) { 'LOCALAPPDATA', $env:LOCALAPPDATA, 'Programs/vlie' } else { 'HOME', $env:HOME, '.local/bin' }
    if (!$parent) { throw "$variable is not set; specify --dir DIRECTORY" }
    $directory = Join-Path $parent $child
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
if ($pinned) {
    if ($version -clike 'nightly-*') {
        if ($version -cnotmatch $nightlyPattern) { throw "Invalid nightly version: $version; use nightly-YYYYMMDD" }
        if ($channel -eq 'release') { throw "--channel release contradicts --version $version" }
        $channel = 'nightly'
        $tag = $version
    } else {
        if ($version -cnotmatch $versionPattern) { throw "Invalid release version: $version" }
        if ($channel -eq 'nightly') { throw "--channel nightly contradicts --version $version" }
        $channel = 'release'
        $tag = "v$version"
    }
} else {
    # The list has prereleases, unlike /releases/latest. At most a few nightly
    # builds are kept, so one page always reaches the newest release.
    $list = "https://api.github.com/repos/$repository/releases?per_page=30"
    $releases = $null
    # GitHub limits the calls without a token by address, so the user's token
    # goes first, and to no address that a redirect names. A token that GitHub
    # refuses must not block what everyone can read.
    $token = if ($env:GH_TOKEN) { $env:GH_TOKEN } else { $env:GITHUB_TOKEN }
    if ($token) {
        try {
            $releases = Invoke-RestMethod $list -Headers @{ Authorization = "Bearer $token" } -MaximumRedirection 0
        } catch {
            $releases = $null
        }
    }
    if ($null -eq $releases) { $releases = Invoke-RestMethod $list }
    $published = @($releases | Where-Object { !$_.draft } | ForEach-Object { $_.tag_name })
    if ($channel -eq 'nightly') {
        $tag = $published | Where-Object { $_ -cmatch $nightlyPattern } | Sort-Object | Select-Object -Last 1
        if (!$tag) { throw 'No nightly build is published' }
    } else {
        $channel = 'release'
        foreach ($name in $published) {
            if ($name -cnotlike 'v*' -or $name.Substring(1) -cnotmatch $versionPattern) { continue }
            if (!$version -or (Test-LaterVersion $name.Substring(1) $version)) { $version = $name.Substring(1) }
        }
        if (!$version) { throw 'No release is published' }
        $tag = "v$version"
    }
}
$installed = Join-Path $directory $binaries[0]

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $stage | Out-Null
function Save-Asset([string]$Asset) {
    if ($assets) {
        Copy-Item -LiteralPath (Join-Path $assets $Asset) -Destination (Join-Path $stage $Asset)
        return
    }
    # Only `gh` can read a draft. When it fails, as with a token that GitHub
    # refuses, the public address still has the files of a published release.
    if (($env:GH_TOKEN -or $env:GITHUB_TOKEN) -and (Get-Command gh -ErrorAction SilentlyContinue)) {
        try { & gh release download $tag --repo $repository --pattern $Asset --dir $stage } catch { $global:LASTEXITCODE = 1 }
        if ($LASTEXITCODE -eq 0) { return }
    }
    Invoke-WebRequest "https://github.com/$repository/releases/download/$tag/$Asset" -OutFile (Join-Path $stage $Asset)
}
try {
    Save-Asset 'SHA256SUMS'
    # A record is exactly what sha256sum writes: the digest, two spaces, the name.
    $records = @(Get-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') | Where-Object { $_ -match '^[0-9a-fA-F]{64}  ' })
    if ($channel -eq 'nightly') {
        # A nightly tag names a date, so the version comes from the archive's name.
        $suffix = "-$platform.$extension"
        $versions = @(foreach ($record in $records) {
            $name = $record.Substring(66)
            if ($name -clike "vlie-*$suffix" -and $name.Length -gt 5 + $suffix.Length) {
                $name.Substring(5, $name.Length - 5 - $suffix.Length)
            }
        })
        if ($versions.Count -ne 1 -or $versions[0] -cnotmatch $versionPattern) { throw "$tag has no archive for $platform" }
        $version = $versions[0]
    }
    if (!$pinned -and (Test-Path -LiteralPath $installed -PathType Leaf)) {
        # A file that this system can't run makes the call itself throw.
        try { $old = "$(& $installed version)" -replace '^vlie ', '' } catch { $old = $null }
        if (!$old -or $LASTEXITCODE -ne 0 -or $old -cnotmatch $versionPattern) {
            throw "Cannot identify installed version of $installed; specify --version $($tag -creplace '^v', '') to replace it"
        }
        if (Test-LaterVersion $old $version) {
            throw "Refusing downgrade from $old to $version; specify --version $($tag -creplace '^v', '')"
        }
    }
    $archive = "vlie-$version-$platform.$extension"
    Save-Asset $archive
    $archivePath = Join-Path $stage $archive
    $checksums = @($records | Where-Object { $_.Substring(66) -ceq $archive })
    if ($checksums.Count -ne 1) { throw "Missing or invalid checksum for $archive" }
    if ((Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash -ne $checksums[0].Substring(0, 64)) {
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
                # A nightly build is attested by its workflow's run on the main branch.
                $signer, $ref = if ($channel -eq 'nightly') { 'nightly.yml', 'refs/heads/main' } else { 'release.yml', "refs/tags/$tag" }
                & gh attestation verify $archivePath --repo $repository --signer-workflow "$repository/.github/workflows/$signer" --source-ref $ref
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
    $build = if ($channel -eq 'nightly') { "$version ($tag)" } else { $version }
    Write-Output "Installed Vlie $build in $directory. Add this directory to PATH."
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
