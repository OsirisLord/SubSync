# WinGet packaging

The release workflow generates the three-file WinGet manifest set after the
Inno Setup installer has been built (and Authenticode-signed, if signing secrets
are configured) and its SHA-256 is known. It validates the generated directory
with `winget validate` when `winget.exe` is available on the hosted runner,
then publishes the YAML files alongside the release assets. Generated manifests use
WinGet manifest schema `1.12.0` with matching YAML language-server schema headers
(accepted by `microsoft/winget-pkgs` and compatible with older winget clients).
The package `OsirisLord.SubSync` is published in
[`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs/tree/master/manifests/o/OsirisLord/SubSync);
submit an update PR for each new release.

## Generate and validate locally

```powershell
$version = "0.1.5"
$installer = "dist/SubSync-$version-windows-x64-setup.exe"
$hash = (Get-FileHash -Algorithm SHA256 $installer).Hash
& .\packaging\winget\New-Manifest.ps1 `
  -Version $version `
  -InstallerUrl "https://github.com/OsirisLord/SubSync/releases/download/v$version/SubSync-$version-windows-x64-setup.exe" `
  -InstallerSha256 $hash `
  -OutputDirectory dist/winget
winget validate --manifest dist/winget
```

## Submit to `microsoft/winget-pkgs`

The generated package ID is `OsirisLord.SubSync`. Publishing to the community
WinGet source requires submitting the generated version directory to
[`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs); a release
asset alone does not make a package version discoverable in WinGet. The
existing package manifests use schema `1.28.0`, so match that schema (or the
latest schema required by validation) when opening an update PR manually.

Install the official manifest creator once:

```powershell
winget install --id Microsoft.WingetCreate --source winget
```

### First-time submission

After generating and validating `dist/winget` (or downloading the three YAML
files from the GitHub Release into a folder):

```powershell
wingetcreate submit `
  --prtitle "New package: OsirisLord.SubSync version 0.1.5" `
  --token <GITHUB_PAT> `
  dist/winget
```

Omit `--token` to sign in interactively. The PAT needs `public_repo` scope on
a GitHub account that can fork and open PRs against `microsoft/winget-pkgs`.

### Subsequent releases

`OsirisLord.SubSync` is published in `microsoft/winget-pkgs`; submit
updates for new releases with:

```powershell
$version = "0.1.5"
wingetcreate update OsirisLord.SubSync `
  -v $version `
  -u "https://github.com/OsirisLord/SubSync/releases/download/v$version/SubSync-$version-windows-x64-setup.exe" `
  -t <GITHUB_PAT>
```

> **Note:** `microsoft/winget-pkgs` accepts unsigned installers for many
> community packages, but Authenticode signing reduces SmartScreen warnings
> and automated validation friction. See [`SECURITY.md`](../../SECURITY.md) and
> [`docs/BUILDING.md`](../../docs/BUILDING.md) to enable optional CI signing.
