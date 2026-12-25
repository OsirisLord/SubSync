# ADR-006: One llvm-mingw Windows toolchain

- **Status:** Accepted
- **Date:** 2026-12-22
- **Updated:** 2026-12-25 (supersedes the earlier LLVM-only Windows target choice)

## Decision

1. Local Windows development and GitHub Actions use the same pinned
   `llvm-mingw` UCRT toolchain (`20261215`), the
   `stable-x86_64-pc-windows-gnu` rustup host toolchain, and the
   `x86_64-pc-windows-gnu` target. Keeping the host on GNU avoids MSVC
   proc-macro/build-script links on hosted runners.
2. LLVM/Clang and LLD from llvm-mingw perform compilation and linking. MSVC,
   `cl.exe`, MSVC `link.exe`, and traditional MinGW GCC are not supported.
3. `.cargo/config.toml` selects `x86_64-w64-mingw32-clang` and `llvm-ar` for
   the target and exports `CC_x86_64_pc_windows_gnu`,
   `CXX_x86_64_pc_windows_gnu`, and `AR_x86_64_pc_windows_gnu` for C
   dependencies.
4. **Runtime library compatibility:** llvm-mingw ships no GCC runtime archives,
   while Rust's `x86_64-pc-windows-gnu` target links `-lgcc` and `-lgcc_eh`.
   Without additional configuration the link fails with
   `lld: error: unable to find library -lgcc_eh` / `-lgcc`. The supported fix is
   to set `LIBRARY_PATH` to Rust's bundled Windows-GNU runtime directory:

   ```powershell
   $sysroot = (rustc --print sysroot)
   $env:LIBRARY_PATH = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
   ```

   This supplies `libgcc.a`, `libgcc_eh.a`, CRT objects, and import libraries
   from the Rust target distribution while llvm-mingw still performs all
   compilation and linking. It works for target artifacts and for host
   proc-macro/build-script links when the rustup host itself is
   `x86_64-pc-windows-gnu`. CI verifies `libgcc.a` exists in that directory and
   exports `LIBRARY_PATH` through `GITHUB_ENV`. The previously attempted
   `[target.x86_64-pc-windows-gnu] rustflags = ["-C",
   "link-self-contained=yes"]` only fixed target artifacts and did not cover
   host build scripts on a GNU host, so it was not sufficient on its own.
5. CI downloads llvm-mingw `20261215` from the official release and verifies
   its SHA-256 before adding its `bin` directory to `PATH`.
6. GitHub Actions uses `x86_64-pc-windows-gnu` for formatting, Clippy, tests,
   release binaries, the updater, and Inno Setup packaging. The installer
   compiler is independent of the application linker.
7. Pure-Rust crates remain preferred for application functionality; a native
   dependency must use the configured llvm-mingw target variables when one is
   unavoidable.

## Consequences

- A Windows developer needs Rust/rustup and the pinned llvm-mingw archive, but
  not Visual Studio or MSVC Build Tools.
- `LIBRARY_PATH` must be set in the build shell (and is set by CI). This is a
  documented prerequisite rather than a hidden fallback.
- Because `--target x86_64-pc-windows-gnu` is explicit, Cargo writes release
  binaries to `target\x86_64-pc-windows-gnu\release\`; the Inno Setup script
  defaults to that directory and can be pointed elsewhere with `MyReleaseDir`.
- The target is UCRT x64 only for the first native Windows release. Additional
  architectures require their own verified llvm-mingw archive and CI matrix
  entry rather than a silent fallback.
