# AutoSubSyncRust Packaging — Windows Inno Setup Script (ADR-004 & ADR-005)
# Built in GitHub Actions against x86_64-pc-windows-msvc release artifacts.
# Pass /DMyAppVersion=<semver> (without leading "v") when invoking ISCC.

#ifndef MyAppVersion
#define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{7B6B0B9E-4B0E-4A67-9D0E-3D0A6D4A9C11}
AppName=AutoSubSyncRust
AppVersion={#MyAppVersion}
AppVerName=AutoSubSyncRust {#MyAppVersion}
AppPublisher=AutoSubSyncRust Contributors
DefaultDirName={autopf}\AutoSubSyncRust
DefaultGroupName=AutoSubSyncRust
LicenseFile=..\..\..\LICENSE
InfoBeforeFile=..\..\..\NOTICE
OutputDir=..\..\..\dist
OutputBaseFilename=AutoSubSyncRust-{#MyAppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Files]
Source: "..\..\..\target\x86_64-pc-windows-msvc\release\autosubsync-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\target\x86_64-pc-windows-msvc\release\assy-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\..\THIRD_PARTY_LICENSES"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\AutoSubSyncRust"; Filename: "{app}\autosubsync-desktop.exe"
Name: "{group}\AutoSubSyncRust CLI"; Filename: "{app}\assy-cli.exe"
Name: "{group}\Uninstall AutoSubSyncRust"; Filename: "{uninstallexe}"
Name: "{autodesktop}\AutoSubSyncRust"; Filename: "{app}\autosubsync-desktop.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Run]
Filename: "{app}\autosubsync-desktop.exe"; Description: "Launch AutoSubSyncRust"; Flags: nowait postinstall skipifsilent
