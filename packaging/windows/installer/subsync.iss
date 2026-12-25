; SPDX-License-Identifier: GPL-3.0-or-later
; Copyright (c) 2026 SubSync Contributors
; SubSync Packaging — Windows Inno Setup Script (ADR-004 & ADR-005)
; Built in GitHub Actions against x86_64-pc-windows-gnu release artifacts
; produced with the pinned LLVM-MinGW toolchain.
; Pass /DMyAppVersion=<semver> (without leading "v") when invoking ISCC.

#ifndef MyAppVersion
#define MyAppVersion "0.1.3"
#endif

; `cargo build --release --target x86_64-pc-windows-gnu` writes to
; target\x86_64-pc-windows-gnu\release. Pass /DMyReleaseDir=<path> if artifacts
; were built into a different directory.
#ifndef MyReleaseDir
#define MyReleaseDir "..\..\..\target\x86_64-pc-windows-gnu\release"
#endif

[Setup]
AppId={{7B6B0B9E-4B0E-4A67-9D0E-3D0A6D4A9C11}
AppName=SubSync
AppVersion={#MyAppVersion}
AppVerName=SubSync {#MyAppVersion}
AppPublisher=SubSync Contributors
AppPublisherURL=https://github.com/OsirisLord/SubSync
AppSupportURL=https://github.com/OsirisLord/SubSync/issues
AppUpdatesURL=https://github.com/OsirisLord/SubSync/releases
DefaultDirName={autopf}\SubSync
DefaultGroupName=SubSync
LicenseFile=..\..\..\LICENSE
InfoBeforeFile=..\..\..\NOTICE
SetupIconFile=..\..\..\apps\desktop\ui\assets\icons\subsync.ico
UninstallDisplayIcon={app}\subsync-desktop.exe
UninstallDisplayName=SubSync
VersionInfoVersion={#MyAppVersion}
VersionInfoCompany=SubSync Contributors
VersionInfoDescription=SubSync Windows Installer
VersionInfoProductName=SubSync
OutputDir=..\..\..\dist
OutputBaseFilename=SubSync-{#MyAppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
; Avoid Restart Manager terminating subsync-updater.exe while it waits on the silent install.
CloseApplicationsFilter=subsync-desktop.exe,subsync-cli.exe
RestartApplications=yes

[Files]
Source: "{#MyReleaseDir}\subsync-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyReleaseDir}\subsync-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyReleaseDir}\subsync-updater.exe"; DestDir: "{app}"; Flags: ignoreversion restartreplace
Source: "..\..\..\resources\alass-bin\alass-cli.exe"; DestDir: "{app}\resources\alass-bin"; Flags: ignoreversion
Source: "..\..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\THIRD_PARTY_LICENSES"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\SubSync"; Filename: "{app}\subsync-desktop.exe"
Name: "{group}\SubSync CLI"; Filename: "{app}\subsync-cli.exe"
Name: "{group}\Uninstall SubSync"; Filename: "{uninstallexe}"
Name: "{autodesktop}\SubSync"; Filename: "{app}\subsync-desktop.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Run]
Filename: "{app}\subsync-desktop.exe"; Description: "Launch SubSync"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\.subsync-update.lock"
