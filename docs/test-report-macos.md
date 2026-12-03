# Test report: macOS

Machine: macOS 26 (Darwin 25.6), Apple Silicon, Claude Desktop `7.37095.0` at `/Applications/Claude.app`.
Date: 2026-12-03. CLI checks on `feat/cli`; desktop app checks on `feat/ui`.

## Automated

| Suite | Result |
|---|---|
| `cpm-core` unit tests (50, FakePlatform) | pass |
| `cpm-cli` end-to-end tests (8, real `cpm` binary + fake Claude processes) | pass, 3 consecutive runs, no leftover processes |
| clippy `-D warnings`, rustfmt | clean |
| CI (ubuntu, macos, windows) | green on the core PR; CLI PR pending |

## Real Claude Desktop

All runs used a throwaway `CPM_HOME`/`CPM_APP_DATA_DIR` under `/tmp`. The user's own Claude (pid 19372)
kept running throughout and its data was not touched.

| Check | Result |
|---|---|
| Auto-detects `/Applications/Claude.app` | ✅ |
| `cpm launch a b` starts two extra instances next to the running default one | ✅ three main processes (default + 2 profiles) |
| Each process has its own `--user-data-dir` | ✅ `.../Claude-smoke-a`, `.../Claude-smoke-b` |
| Claude populates the profile folder (Cookies, config.json, caches…) | ✅ |
| New profiles start signed out (no session shared from the default) | ✅ no `lastKnownAccountUuid` in either profile |
| `CLAUDE_CONFIG_DIR` reaches the real process through `open --env` | ✅ (checked with `ps eww`) |
| `cpm status` / `list` identify default and profiles correctly; helpers filtered out | ✅ |
| `cpm delete` refuses while the profile runs | ✅ `profile 'Smoke A' is running (pid …)` |
| Profile quits cleanly on SIGTERM; `delete --purge` then succeeds | ✅ |

## Desktop app

| Check | Result |
|---|---|
| `svelte-check` (0 errors, 0 warnings), Vite build, backend clippy | ✅ |
| Backend tests (4, FakePlatform): CRUD, labels, sign-in session lifecycle, reopening windows on quit | ✅ |
| `tauri build --bundles app` produces `Claude Profile Manager.app`; it starts against a throwaway data folder with no errors in its log | ✅ |
| Built frontend clicked through in a browser with a stand-in backend fed by real `cpm list/status --json`: list, running/not-signed-in states, sign-in flow (confirm → waiting → detected → reopened), create with a duplicate-name error, menu, rename, delete with the permanent-delete guard | ✅ |
| Bugs found and fixed while clicking through: dialogs opened without keyboard focus; the ⋯ menu stayed open behind dialogs | ✅ fixed |
| Clicking through the **native** window (real IPC to the Rust backend) | ⏳ not done: the screen-control permission request got no answer. IPC is covered by the backend tests and the argument names were checked against Tauri's camelCase mapping, but a manual pass is on the checklist |

## Not yet verified on the real app (needs your accounts)

1. `cpm login <profile>` with a real account: link lands in the right window, account detected, other
   windows reopened.
2. Two profiles signed into **two different accounts**, both usable at the same time, still signed in after
   quitting and relaunching.
3. Update relaunch (`--reopened-after-update` detection and `cpm fix`): needs a real Claude update.
4. Delete to the macOS Trash (tests use `--purge` to keep the real Trash clean).

Steps for these are in [manual-testing.md](manual-testing.md#macos).
