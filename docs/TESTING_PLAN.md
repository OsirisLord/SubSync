# SubSync Testing Plan

This plan is the release checklist for the pure-Rust Windows rewrite. The
authoritative post-migration gates are Rust, packaging, and CI; the legacy
Python run is retained only as a recorded migration baseline.

## 1. Local Rust gates

Run from a Windows checkout with the pinned `llvm-mingw` toolchain configured as
described in [BUILDING.md](BUILDING.md):

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
$llvm = "C:\rust\llvm-mingw-20261215-ucrt-x86_64"
$env:Path = "$llvm\bin;$env:Path"
$sysroot = (rustc --print sysroot)
$env:LIBRARY_PATH = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnu --locked
cargo build --release --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater
```

The tests must cover subtitle parsing and conversion, pairing and shift logic,
encoding detection/override, cancellation, engine availability, updater URL
allowlisting and checksum verification, and the checked-in golden fixtures in
`tests/fixtures`.

## 1.1 Desktop GUI acceptance

Run the built desktop executable from a clean or portable data directory and
verify the following user-visible flows:

- Sync, Shift, Convert, and Batch tabs show the correct branded navigation
  icons, actionable browse controls, useful empty-state guidance, and a clear
  primary action.
- File and folder pickers update the selected path and status text; invalid
  input produces an error state rather than a silent no-op.
- A running job disables conflicting controls, updates progress/status, permits
  cancellation, and restores the idle state on success, failure, or cancel.
- Settings persist theme, output, engine, encoding, timing, update, and audio
  options; the settings dialog closes through Save, Cancel, Escape, and the
  backdrop without accidentally starting work.
- The About dialog, update action, session log, Clear log action, theme toggle,
  and always-on-top control work without placeholder buttons or dead menu items.
- The embedded logo and SVG action/navigation assets load from the packaged
  executable, with no dependency on the source checkout or Python assets.

Record the executable version, selected workflow, result state, and any
environment-dependent limitation in the release evidence.

## 2. Windows packaging gates

For a release candidate:

1. Build the three release executables for `x86_64-pc-windows-gnu`.
2. Build the portable ZIP and verify it contains the three executables,
   license files, and `resources/alass-bin/alass-cli.exe`.
3. Compile the Inno Setup installer with the version matching `Cargo.toml`.
4. Install into a clean per-user location, launch the desktop app, run the CLI
   smoke command, and confirm the bundled `alass` resource is discoverable.
5. Uninstall and verify the installed application files and uninstall entry are
   removed. Repeat installation over the previous version for upgrade coverage.
6. Generate SHA-256 files and run `winget validate --manifest dist/winget`.

The installer remains per-user and unsigned until a signing certificate is
configured. A public release should add Authenticode signing and verify the
signature before publication.

## 3. CI and release gates

The Windows workflow must pass on the branch and on the release tag. It checks
the pinned toolchain, formatting, clippy, workspace tests, release binaries,
CLI/updater smoke tests, license generation, portable ZIP, Inno installer,
checksums, and WinGet manifests. The Docker workflow must build both Docker
images on its Ubuntu runner, run the CLI image's version/engine smoke tests,
and probe the desktop image's noVNC endpoint. A tag release is published only
after the Windows job succeeds and must contain the installer, portable ZIP,
checksums, and WinGet YAML files.

## 4. Legacy baseline and removal acceptance

Before removing the Python implementation, the explicit Python 3.13 baseline
was run:

```powershell
C:\Users\Ahmed Mekawi\AppData\Local\Programs\Python\Python313\python.exe -m pytest tests -q
```

It produced `74 passed, 178 failed, 22 skipped, 34 errors, 15 warnings`.
Failures were primarily caused by missing PyQt6 and optional Python media/sync
dependencies, Windows permission behavior, and platform-specific assumptions;
this was documented during Phase 0 migration triage (now removed from the tree;
see git history) and was not a release gate.

Removal is accepted only when:

- no tracked Python implementation or Python-only build file remains;
- `tests/fixtures` remains and is consumed by Rust parity tests;
- the Rust gates above pass after removal;
- the bundled `alass` resource is still present in both installer and portable
  outputs; and
- `rg --files -g '*.py' -g 'pyproject.toml'` returns no files.

## 5. Release evidence

Record the commit, tag, CI run, artifact checksums, installer install/upgrade/
uninstall result, and any known limitations in the release notes. Do not claim
the legacy Python suite is green; report its recorded baseline separately from
the passing Rust release gates.
