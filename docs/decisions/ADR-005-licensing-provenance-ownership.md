# ADR-005: Licensing, Provenance and Ownership

- **Status:** Accepted
- **Date:** 2026-12-19

> **Disclaimer:** This ADR is **engineering due diligence, not legal advice**. Consult a qualified software-licensing attorney before any relicensing, dual-licensing, or commercial distribution decision.

## Key Rules
1. **Derivative Work:** Translating upstream Python (`denizsafak/AutoSubSync`) to Rust is a derivative work; it does not reset the license.
2. **Upstream License:** The legacy Python project declared `GPL-3.0-or-later`; `LICENSE` is GPLv3. Every `Cargo.toml` uses `GPL-3.0-or-later`.
3. **Owner Rights:** Owns copyright in new Rust code written (licensed GPL); acts as maintainer/publisher; may rebrand after checking trademark claims; may detach GitHub fork link while preserving Git history; may write independent crates from scratch under MIT/Apache-2.0 (combined app binary remains GPL).
4. **Owner Limits:** Cannot remove upstream copyright notices, claim sole authorship of derived work, or relicense/dual-license without written permission from upstream and all contributors.
5. **Provenance Headers:** Every file in `crates/engines/*` specifies `original` or `ported from <project, license>`.
6. **Housekeeping:** `NOTICE`, `THIRD_PARTY_LICENSES` (via `cargo-about`), `cargo-deny` allowlist in CI, SPDX headers (REUSE-compatible), and license notice in both installer and About dialog.
