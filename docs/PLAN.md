# Plan

Each phase lands as its own pull request. Phase 1 is the approval gate: no code before the design is approved.

- [x] **0. Research**: [research.md](research.md), [existing-solutions.md](existing-solutions.md)
- [x] **1. Design approval**: [design.md](design.md). Approved 2026-12-03: name `cpm`, public repo, exclusive sign-in in v1 (broker later), no extras in v1.
- [x] **2. Core** (`crates/core`): `Platform` trait + macOS/Windows/Linux adapters + `FakePlatform`;
      registry; launch; process scanner; delete-to-trash; sign-in flow; status/doctor. Unit tests.
- [x] **3. CLI** (`crates/cli`): `cpm create|list|rename|delete|launch|login|status|doctor|fix|config`.
      Integration tests with a fake Claude binary. CI matrix on macos/windows/ubuntu.
- [ ] **4. Desktop UI** (`apps/desktop`): Tauri 2 + Svelte. Same operations, live running status.
- [ ] **5. Verification** (partly done: real-app checks on macOS without accounts): real-app test on macOS (results recorded in `docs/test-report-macos.md`);
      `docs/manual-testing.md` checklist for Windows and Linux.
- [ ] **6. Docs & release**: README install/usage; release workflow building CLI binaries and UI bundles.
