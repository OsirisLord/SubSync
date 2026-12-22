# ADR-006: One llvm-mingw Windows toolchain

- **Status:** Accepted
- **Date:** 2026-12-22

## Decision

1. Local Windows development and GitHub Actions use the same pinned
   `llvm-mingw` UCRT toolchain, Rust gnullvm host toolchain, and target:
   `stable-x86_64-pc-windows-gnullvm` with
   `x86_64-pc-windows-gnullvm`.
2. LLVM/Clang, LLD, compiler-rt, and the llvm-mingw Windows headers/libraries
   are the only Windows C/C++ toolchain inputs. MSVC, `cl.exe`, MSVC `link.exe`,
   and traditional MinGW GCC are not supported.
3. `.cargo/config.toml` selects `x86_64-w64-mingw32-clang` and `llvm-ar` for
   the target. CI additionally sets `CC`, `CXX`, and `AR` target variables and
   records the verbose build log so an accidental compiler switch fails the
   job.
4. CI downloads llvm-mingw `20261215` from the official release and verifies
   its SHA-256 before adding its `bin` directory to `PATH`.
5. GitHub Actions uses the same target for formatting, Clippy, tests, release
   binaries, the updater, and Inno Setup packaging. The installer compiler is
   independent of the application linker.
6. Pure-Rust crates remain preferred for application functionality; a native
   dependency must use the configured llvm-mingw target variables when one is
   unavoidable.

## Consequences

- A Windows developer needs Rust/rustup and the pinned llvm-mingw archive, but
  not Visual Studio or MSVC Build Tools.
- Cargo, proc-macros, and build scripts run on the gnullvm host toolchain, while
  target-native C/C++ compilation is explicitly routed through llvm-mingw.
- The target is UCRT x64 only for the first native Windows release. Additional
  architectures require their own verified llvm-mingw archive and CI matrix
  entry rather than a silent fallback.
