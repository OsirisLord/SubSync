# ADR-006: GNU-Local / MSVC-in-CI Windows Toolchain

*(Renumbered from ADR-005 in Rev 3)*

- **Status:** Accepted
- **Date:** 2026-12-19

## Decision
1. Local Windows dev uses `rustup` **minimal** profile + `clippy` + `rustfmt`, default host `x86_64-pc-windows-gnu`, and standalone MinGW-w64 (UCRT x86_64 via Scoop) — **no Visual Studio Build Tools locally**.
2. `rust-toolchain.toml` pins channel only (`stable`), never the MSVC host triple.
3. Official Windows releases are built on `x86_64-pc-windows-msvc` in GitHub Actions; CI builds & tests both GNU and MSVC targets.
4. Dev profile uses `debug = "line-tables-only"`.
5. Prefer pure-Rust crates (`std::thread` + `mpsc` over `tokio`, NDJSON dedup store over C SQLite `bundled`, `native-tls` on Windows, Slint `femtovg`/`software` over Skia).
