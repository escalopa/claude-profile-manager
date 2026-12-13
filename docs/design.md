# Design: Claude Profile Manager (`cpm`)

Status: **approved 2026-12-03** (decisions recorded in [PLAN.md](PLAN.md)). Inputs: [research.md](research.md) and
[existing-solutions.md](existing-solutions.md). Design rules F1–F10 come from the failure analysis.

## 1. Goals and non-goals

**Goals**
- Run several Claude Desktop instances side by side, one per account, on macOS, Windows, Linux.
- Each profile fully isolated: auth session, settings, cache, data dir, and the embedded Claude Code config.
- One shared core; two front-ends (CLI and desktop UI) with the same operations:
  `create`, `list`, `rename`, `delete`, `launch`, plus `login` (safe first sign-in) and `status`/`doctor`.

**Non-goals**
- Modifying, re-signing, or patching Claude Desktop (rule F1). The one exception is opt-in: with coloured
  Dock icons on, macOS runs each coloured profile from an APFS clone of Claude.app, unmodified, with a Finder icon
  outside the code seal (see [recolouring.md](recolouring.md)).
- Reading or moving auth tokens, cookies, or passwords. The tool only manages directories and processes.
- Syncing chats/projects between accounts (they are server-side).

## 2. How a profile works

```
profile "work"  (slug: work, immutable)
├── Claude data dir   <appData>/Claude-work/            ← --user-data-dir   (rule F7)
└── Claude Code dir   <cpmData>/profiles/work/claude-code/  ← CLAUDE_CONFIG_DIR (rule F5)
```

| | macOS | Windows | Linux |
|---|---|---|---|
| `<appData>` | `~/Library/Application Support` | `%APPDATA%` (MSIX: see §6) | `$XDG_CONFIG_HOME` (`~/.config`) |
| `<cpmData>` (registry, state) | `~/Library/Application Support/claude-profile-manager` | `%APPDATA%\claude-profile-manager` | `$XDG_CONFIG_HOME/claude-profile-manager` |

Launch command (built by the core, run by a per-OS adapter):

| OS | Command |
|---|---|
| macOS | `open -n -a <Claude.app> --env CLAUDE_CONFIG_DIR=<code dir> --args --user-data-dir=<data dir>` (launchd owns the process, so the Dock and permission prompts are attributed to Claude, not to the terminal) |
| Windows | `<claude.exe or Store alias> --user-data-dir=<data dir>`, detached, env `CLAUDE_CONFIG_DIR` |
| Linux | `claude-desktop --user-data-dir=<data dir>`, detached (`setsid`), env `CLAUDE_CONFIG_DIR` |

The Claude binary is auto-detected (known install paths per OS, Squirrel vs MSIX on Windows) and can
be overridden with `cpm config set claude-path <path>`.

The user's existing install appears as a built-in **`default`** profile: it can be listed and launched,
but not renamed or deleted, and its data is never touched.

### Registry

`<cpmData>/profiles.json`, versioned and written atomically (write to a temp file, then rename), guarded by a file lock so the CLI and UI can run together:

```json
{ "version": 1,
  "profiles": [
    { "slug": "work", "name": "Work (Acme)", "color": "blue",
      "created_at": "2026-12-03T10:00:00Z", "signed_in_at": null } ] }
```

- **Rename** changes `name` only. Paths stay stable, so Code keychain entries and Cowork VM paths don't break (F6).
- **Delete** refuses while the profile is running, then moves both dirs to the OS trash (`--purge` to
  delete permanently, with confirmation) (F10).
- **Create** makes empty dirs. It shares nothing (F8). `--copy-mcp-from <profile>` optionally copies `claude_desktop_config.json` once.

## 3. Running-state detection

The core enumerates processes (same user only), matches the Claude executable, and parses
`--user-data-dir=` from the command line:

- argv contains `--user-data-dir=<profile dir>` → profile is **running** (pid, start time).
- Claude process with no `--user-data-dir` → the **default** instance.
- Electron helper processes (`--type=renderer|gpu|utility`) are ignored.

No lock-file heuristics are needed. On macOS 7.37095 there is no `SingletonLock` in the data dir **[verified]**.

That also means Claude on macOS does **not** hand a second start over to the running one: `open -n` with the
same `--user-data-dir` runs a second full copy on the same folder **[verified 2026-12-13]**. So opening a profile
that is already open never starts Claude again on macOS. The running process is brought forward by its pid
(`NSRunningApplication`), or, if macOS refuses, its own app is opened with `open -a`. Windows raises the
process's own windows. Linux starts Claude again and relies on its single-instance lock. `cpm doctor` warns
when a profile is open more than once.

## 4. Sign-in that lands in the right profile (F3)

The OS routes sign-in links to "the Claude app", not to a profile ([research §4.1](research.md#41-sign-in-links-go-to-the-wrong-instance)). Two mechanisms:

**4.1 Exclusive sign-in mode (all OSes, ships in v1).** `cpm login <profile>` (UI: "Sign in" button):
1. Lists other running Claude instances and asks to quit them (graceful quit, not kill).
2. Launches only the target profile and marks it `awaiting-sign-in`.
3. Waits until the user confirms sign-in (UI button / CLI prompt), then records `signed_in_at`.
4. Relaunches the instances it quit, each with its own profile.

Sign-in happens once per profile (sessions persist), so this one-time cost buys guaranteed
correctness. `cpm launch` warns when it starts a never-signed-in profile while others are running.

**4.2 Sign-in broker (Windows/Linux, experimental, after v1).** On these OSes a sign-in link
starts a *new* process with the URL in argv. A handler `cpm route-url <url>` could forward it to the
awaiting profile by running `claude --user-data-dir=<that dir> <url>`. Claude's own single-instance
lock then hands the URL to the right window. Risk: Claude re-registers itself as the `claude://`
handler on every launch (`setAsDefaultProtocolClient` when it is not the default **[verified]**), so the
broker would be overwritten. It stays opt-in until tested. macOS has no equivalent: universal links
are delivered by bundle id.

**Duplicate-account check (best effort).** `cpm doctor` warns if two profiles look signed into the same
account, using only non-secret metadata Claude writes in plain files. It never reads cookies or tokens.
If no such metadata exists, the check is skipped and the result says so.

## 5. Updates (F4)

- The tool never updates Claude. The official updater updates the single installed app in place.
  By default there are no clones, so no drift (F1). With coloured Dock icons on (macOS), a profile's clone is
  copied again at its next launch once Claude has updated past it. A clone that updated itself and relaunched
  without its profile is recognised by its path and reported as a certain relaunch, so `cpm fix` repairs it.
- When an update relaunch brings a profile back as the default instance, `cpm status` shows it:
  the core remembers which profiles it launched (pid + start time in `<cpmData>/state.json`). A
  profile that disappeared while a new flagless Claude started within a short window is reported as a
  **probable update relaunch**. `cpm fix` quits it and relaunches the affected profiles.
- No background daemon. The exact relaunch behaviour per OS is an explicit test item (§9).

## 6. Platform specifics

- **macOS**: launch with `open -n`. Never re-sign anything. Profile dirs sit beside `Claude/` so Claude's
  sandbox-free file access behaves the same as for the default profile.
- **Windows**: detect Squirrel (`%LOCALAPPDATA%\AnthropicClaude`) vs MSIX (Store alias in
  `%LOCALAPPDATA%\Microsoft\WindowsApps`). Profile dirs under `%APPDATA%\Claude-<slug>` so Cowork's
  `%APPDATA%\<name>\vm_bundles` lookup works. With MSIX, writes to `%APPDATA%` from inside the
  package may be virtualized, so `doctor` checks both the real and the virtualized locations.
- **Linux**: official apt build (`claude-desktop`). Profile dirs under `~/.config/Claude-<slug>`.
  Wayland/X11 needs nothing special.
- **Disk**: each profile that uses Cowork downloads its own VM bundle (~11 GB here). `list --size` shows
  per-profile usage. Sharing VM bundles is out of scope for v1 because two VMs on one image could corrupt it.

## 7. Architecture

```
┌────────────┐   ┌──────────────────┐
│  cpm (CLI) │   │ Desktop UI (Tauri)│
│   clap     │   │  Svelte + TS      │
└─────┬──────┘   └────────┬─────────┘
      │  Rust calls        │ Tauri commands (thin)
      └─────────┬──────────┘
          ┌─────▼──────┐
          │  cpm-core  │  ProfileStore · Launcher · ProcessScanner · SignInFlow · Doctor
          └─────┬──────┘
                │ trait Platform  (paths, find_claude, spawn, list_processes, quit, trash)
     ┌──────────┼───────────┐
   macos      windows      linux        + FakePlatform for tests
```

All logic lives in `cpm-core`. The CLI and UI only parse input and format output. The `Platform` trait is
the only place OS differences exist. A `FakePlatform` (temp dirs, recorded spawns, scripted process
list) lets every core behaviour be unit-tested on any OS.

### Repository layout

```
crates/core      cpm-core library
crates/cli       `cpm` binary
apps/desktop     Tauri 2 app (src-tauri depends on cpm-core; ui/ is Svelte + Vite)
docs/            research, design, plan, manual test checklists
.github/workflows  CI: fmt, clippy, tests on macos/windows/ubuntu; release bundles
```

## 8. Tech stack: options and recommendation

| Option | Core / CLI | UI | Pros | Cons |
|---|---|---|---|---|
| **A. Rust + Tauri 2 (recommended)** | Rust lib + `clap` | Tauri 2 (system webview) + Svelte | One language and one Cargo workspace; the UI calls the core with no IPC layer of its own; small binaries (~5–10 MB); `sysinfo`, `trash`, `directories` crates cover the per-OS needs; Tauri bundler produces `.dmg`/`.msi`/`.deb`/AppImage; strong typing for a tool that manages user data | Slower to compile; Linux UI needs `webkit2gtk`; Rust is more verbose for quick changes |
| B. Go + Wails | Go lib + `cobra` | Wails v2 (webview) | Fastest to write; trivial CLI cross-compile; `gopsutil` | Wails packaging and Linux support are weaker than Tauri's; UI still needs per-OS CI builds, so Go's cross-compile advantage mostly disappears |
| C. TypeScript + Electron | Node lib + `commander` | Electron | Same stack as Claude; one language for UI and core | 150 MB+ app to manage another Electron app; the CLI needs Node installed or a bundled runtime |
| D. Rust + native GUI (egui/iced/Slint) | Rust | Immediate/retained-mode Rust GUI | No webview dependency | Less native look; slower UI iteration; weaker accessibility |

**Recommendation: A.** The CLI ships as a single static binary per OS. The UI is a small native app that links the
same `cpm-core` crate, so the "two interfaces over one core" requirement holds by construction.

## 9. Testing strategy

- **Unit (core, every OS in CI)**: registry CRUD, slug rules, atomic writes, rename/delete invariants,
  argv/env construction, process classification, sign-in state machine, update-relaunch detection,
  all against `FakePlatform`.
- **Integration (CLI, every OS in CI)**: `assert_cmd` tests with `CPM_HOME` pointing to a temp dir and a
  **fake Claude binary** (a tiny test program that records its argv/env and stays alive). These tests
  check, on real macOS/Windows/Linux runners, that launch passes the right flags, two profiles run at once, and
  status/delete see the right processes.
- **Real app (manual, on macOS here)**: create two profiles, launch both, sign each into a different
  account via `cpm login`, restart both, confirm both stay signed in, check that data dirs differ, test
  delete and rename while running and while stopped.
- **Other OSes**: a manual checklist in `docs/manual-testing.md` (Windows Squirrel and MSIX, Linux apt),
  including update relaunch and Cowork VM path.

## 10. Open questions for you

1. **Name**: repo `claude-profile-manager`, binary `cpm`. OK?
2. **Visibility**: the GitHub repo is created **private**. Make it public now or later?
3. **v1 scope**: exclusive sign-in mode in v1, broker later (§4.2). Agree?
4. **Extras** (not in the original requirements, off by default): per-profile OS shortcuts
   (`cpm shortcut work`, which makes a launcher that runs `cpm launch work`, not an app clone) and a tray menu. Add them to v1 or skip?
