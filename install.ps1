# Warlock Toolchain one-command installer.
# Downloads the matching GitHub Release bundle, verifies its SHA-256 digest
# against SHA256SUMS.txt, and runs the bundled install.py.
[CmdletBinding()]
param(
    [string]$Version = "latest",
    [string]$BinDir = "",
    [string]$AdaptersDir = "",
    [string[]]$Component = @(),
    [switch]$SkipSkills,
    [string]$Repo = "Lokee86/warlock-toolchain",
    [string]$BaseUrl = "",
    [switch]$DryRun,
    [switch]$Help
)

$ErrorActionPreference = "Stop"

if ($Help) {
    @'
Usage: install.ps1 [-Version <VER>] [-Repo <OWNER/REPO>] [-BaseUrl <URL>]
                   [-BinDir <DIR>] [-AdaptersDir <DIR>]
                   [-Component <NAME>]... [-SkipSkills] [-DryRun] [-Help]
'@ | Write-Output
    exit 0
}

function Get-Target {
    $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture
    switch ($arch) {
        "X64" { return "windows-x86_64" }
        "AMD64" { return "windows-x86_64" }
        default { throw "install.ps1: unsupported architecture $arch" }
    }
}

$target = Get-Target

if ($Version -eq "latest") {
    $release = Invoke-RestMethod "https://api.github.com/repos/$Repo/releases/latest"
    $Version = "$($release.tag_name)".TrimStart("v")
    if (-not $Version) { throw "install.ps1: cannot parse latest release tag" }
}

$archive = "lexicon-arcana-bundle-$Version-$target.zip"
if ($BaseUrl) {
    $base = $BaseUrl.TrimEnd("/")
} else {
    $base = "https://github.com/$Repo/releases/download/v$Version"
}

if ($DryRun) {
    Write-Output "target:    $target"
    Write-Output "version:   $Version"
    Write-Output "archive:   $base/$archive"
    Write-Output "checksums: $base/SHA256SUMS.txt"
    exit 0
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("warlock-install-" + [System.IO.Path]::GetRandomFileName())
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $archivePath = Join-Path $work $archive
    $sumsPath = Join-Path $work "SHA256SUMS.txt"
    Write-Output "install.ps1: downloading $archive"
    Invoke-WebRequest -Uri "$base/$archive" -OutFile $archivePath
    Invoke-WebRequest -Uri "$base/SHA256SUMS.txt" -OutFile $sumsPath

    $expected = $null
    foreach ($line in Get-Content $sumsPath) {
        $fields = $line.Trim() -split "\s+"
        if ($fields.Count -ge 2 -and $fields[1].TrimStart("*") -eq $archive) {
            $expected = $fields[0].ToLowerInvariant()
        }
    }
    if (-not $expected) { throw "install.ps1: no SHA256SUMS.txt entry for $archive" }
    $actual = (Get-FileHash -Path $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "install.ps1: checksum mismatch for $archive (expected $expected, got $actual)"
    }

    $unpacked = Join-Path $work "unpacked"
    Expand-Archive -Path $archivePath -DestinationPath $unpacked

    $python = Get-Command python -ErrorAction SilentlyContinue
    $installer = Join-Path $unpacked "install.py"
    $argv = @($installer, "--source", $unpacked)
    if ($BinDir) { $argv += @("--bin-dir", $BinDir) }
    if ($AdaptersDir) { $argv += @("--adapters-dir", $AdaptersDir) }
    if ($SkipSkills) { $argv += "--skip-skills" }
    foreach ($name in $Component) { $argv += @("--component", $name) }
    if ($python) {
        & $python.Source @argv
    } else {
        & py -3 @argv
    }
    if ($LASTEXITCODE -ne 0) { throw "install.py exited with code $LASTEXITCODE" }

    Write-Output ""
    Write-Output "Next steps:"
    Write-Output "  warlock-mcp doctor"
    Write-Output "  warlock-mcp init --client <client> --repo <path>"
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
