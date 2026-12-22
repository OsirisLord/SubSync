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

@"
PackageIdentifier: OsirisLord.SubSync
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.4.0
"@ | Set-Content -LiteralPath (Join-Path $OutputDirectory "OsirisLord.SubSync.yaml") -Encoding utf8

@"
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
ManifestVersion: 1.4.0
"@ | Set-Content -LiteralPath (Join-Path $OutputDirectory "OsirisLord.SubSync.locale.en-US.yaml") -Encoding utf8

@"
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
  Silent: /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
  SilentWithProgress: /SILENT /SUPPRESSMSGBOXES /NORESTART
Installers:
  - Architecture: x64
    InstallerUrl: $InstallerUrl
    InstallerSha256: $InstallerSha256
ManifestType: installer
ManifestVersion: 1.4.0
"@ | Set-Content -LiteralPath (Join-Path $OutputDirectory "OsirisLord.SubSync.installer.yaml") -Encoding utf8

$required = @("OsirisLord.SubSync.yaml", "OsirisLord.SubSync.locale.en-US.yaml", "OsirisLord.SubSync.installer.yaml")
foreach ($file in $required) {
    $path = Join-Path $OutputDirectory $file
    if (-not (Test-Path -LiteralPath $path)) { throw "Manifest was not generated: $path" }
}
Write-Host "Generated WinGet manifests in $OutputDirectory"
