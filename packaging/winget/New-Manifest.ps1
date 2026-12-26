# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (c) 2026 SubSync Contributors
# Generate a complete, versioned WinGet manifest set from a finished release.

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)] [string] $Version,
    [Parameter(Mandatory = $true)] [string] $InstallerUrl,
    [Parameter(Mandatory = $true)] [string] $InstallerSha256,
    [string] $OutputDirectory = "dist/winget"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be semantic x.y.z: $Version" }
$expectedInstallerUrl = "https://github.com/OsirisLord/SubSync/releases/download/v$Version/SubSync-$Version-windows-x64-setup.exe"
if ($InstallerUrl -ne $expectedInstallerUrl) {
    throw "Installer URL must point to the official SubSync GitHub release asset"
}
$InstallerSha256 = $InstallerSha256.Trim().ToLowerInvariant()
if ($InstallerSha256 -notmatch '^[0-9a-f]{64}$') { throw "InstallerSha256 must be a 64-character SHA-256 value" }

New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

$versionManifest = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.1.12.0.schema.json

PackageIdentifier: OsirisLord.SubSync
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.12.0
"@
[System.IO.File]::WriteAllText((Join-Path $OutputDirectory "OsirisLord.SubSync.yaml"), $versionManifest + "`r`n", $utf8NoBom)

$localeManifest = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.1.12.0.schema.json

PackageIdentifier: OsirisLord.SubSync
PackageVersion: $Version
PackageLocale: en-US
Publisher: SubSync Contributors
PublisherUrl: https://github.com/OsirisLord
PackageName: SubSync
PackageUrl: https://github.com/OsirisLord/SubSync
License: GPL-3.0-or-later
LicenseUrl: https://github.com/OsirisLord/SubSync/blob/main/LICENSE
ShortDescription: Native subtitle synchronization for Windows.
Description: SubSync synchronizes subtitle files against video, audio, or subtitle references with a native Rust CLI and desktop GUI.
Tags:
  - subtitles
  - synchronization
  - video
  - audio
  - rust
ManifestType: defaultLocale
ManifestVersion: 1.12.0
"@
[System.IO.File]::WriteAllText((Join-Path $OutputDirectory "OsirisLord.SubSync.locale.en-US.yaml"), $localeManifest + "`r`n", $utf8NoBom)

$installerManifest = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.1.12.0.schema.json

PackageIdentifier: OsirisLord.SubSync
PackageVersion: $Version
Platform:
  - Windows.Desktop
MinimumOSVersion: 10.0.17763.0
InstallerType: inno
InstallModes:
  - silent
  - silentWithProgress
InstallerSwitches:
  Silent: /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS
  SilentWithProgress: /SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS
UpgradeBehavior: install
AppsAndFeaturesEntries:
  - DisplayName: SubSync
    Publisher: SubSync Contributors
    DisplayVersion: $Version
    ProductCode: '{7B6B0B9E-4B0E-4A67-9D0E-3D0A6D4A9C11}_is1'
    InstallerType: inno
Installers:
  - Architecture: x64
    InstallerUrl: $InstallerUrl
    InstallerSha256: $InstallerSha256
ManifestType: installer
ManifestVersion: 1.12.0
"@
[System.IO.File]::WriteAllText((Join-Path $OutputDirectory "OsirisLord.SubSync.installer.yaml"), $installerManifest + "`r`n", $utf8NoBom)

$required = @("OsirisLord.SubSync.yaml", "OsirisLord.SubSync.locale.en-US.yaml", "OsirisLord.SubSync.installer.yaml")
foreach ($file in $required) {
    $path = Join-Path $OutputDirectory $file
    if (-not (Test-Path -LiteralPath $path)) { throw "Manifest was not generated: $path" }
    if ((Get-Item -LiteralPath $path).Length -eq 0) { throw "Manifest is empty: $path" }
}

# Self-validate the generated identity, version, URL, architecture, hash and
# silent-install switches before the manifests are handed to `winget validate`.
$versionText = Get-Content -Raw -LiteralPath (Join-Path $OutputDirectory "OsirisLord.SubSync.yaml")
if ($versionText -notmatch "(?m)^PackageIdentifier: OsirisLord\.SubSync\r?$") { throw "Version manifest package identity mismatch" }
if ($versionText -notmatch "(?m)^PackageVersion: $([regex]::Escape($Version))\r?$") { throw "Version manifest version mismatch" }
$installerText = Get-Content -Raw -LiteralPath (Join-Path $OutputDirectory "OsirisLord.SubSync.installer.yaml")
foreach ($needle in @(
    "PackageIdentifier: OsirisLord.SubSync",
    "PackageVersion: $Version",
    "InstallerType: inno",
    "UpgradeBehavior: install",
    "Architecture: x64",
    "InstallerUrl: $InstallerUrl",
    "InstallerSha256: $InstallerSha256",
    "Silent: /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS"
)) {
    if (-not $installerText.Contains($needle)) { throw "Installer manifest is missing expected entry: $needle" }
}
Write-Host "Generated and self-validated WinGet manifests for OsirisLord.SubSync $Version in $OutputDirectory"
