# WinGet packaging

The release workflow generates the three-file WinGet manifest set after the
Inno Setup installer has been built and its SHA-256 is known. It validates the
generated directory with `winget validate` when `winget.exe` is available on
the hosted runner, then publishes the YAML files alongside the release assets.

To generate the same manifest locally after building an installer:

```powershell
$version = "0.1.0"
$installer = "dist/SubSync-$version-windows-x64-setup.exe"
$hash = (Get-FileHash -Algorithm SHA256 $installer).Hash
& .\packaging\winget\New-Manifest.ps1 `
  -Version $version `
  -InstallerUrl "https://github.com/OsirisLord/SubSync/releases/download/v$version/SubSync-$version-windows-x64-setup.exe" `
  -InstallerSha256 $hash `
  -OutputDirectory dist/winget
winget validate --manifest dist/winget
```

The generated package ID is `OsirisLord.SubSync`. Publishing to the community
WinGet source still requires submitting the generated version directory to
[`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs); a release
asset alone does not make a package discoverable in WinGet.
