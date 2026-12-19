# Packaging AutoSubSyncRust — Windows Inno Setup Script (ADR-004 & ADR-005)
# Built in GitHub Actions against x86_64-pc-windows-msvc release artifacts.

[Setup]
AppName=AutoSubSyncRust
AppVersion=0.1.0
DefaultDirName={autopf}\AutoSubSyncRust
DefaultGroupName=AutoSubSyncRust
LicenseFile=..\..\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=AutoSubSyncRust-Setup-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest

[Files]
Source: "..\..\target\x86_64-pc-windows-msvc\release\assy-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\AutoSubSyncRust"; Filename: "{app}\assy-cli.exe"
