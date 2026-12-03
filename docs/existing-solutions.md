# Existing solutions and why they fail

All reviewed tools use the same basic mechanism (`--user-data-dir`). They differ in packaging and
in how they handle the hard parts listed in [research.md](research.md#4-the-hard-parts).
Their failures come from those hard parts, not from the basic mechanism.

## macOS

| Tool | Approach | Failure modes |
|---|---|---|
| **cdp / "Claude Profiles"** ([odahcam/claude-desktop-profiles][odahcam], v0.4.3, installed on this Mac) | 1,091-line zsh script. Each profile gets an **APFS clone of Claude.app** (`cp -Rc`), ad-hoc re-signed and launched with `open -n --env CLAUDE_CONFIG_DIR=… --args --user-data-dir=…`. A **LaunchAgent watcher** (`cdp watch`) "re-homes" clones that restart without their flags. AppleScript launchers. | (1) macOS only. (2) Clones self-update via Squirrel, so the script needs version-drift logic, "never downgrade" rules, and recovery when the **root-owned updater** replaces a clone (`sudo rm -rf` is the documented fix). (3) Ad-hoc re-signing invalidates Anthropic's signature (Gatekeeper/TCC/Keychain prompts can reappear). (4) After an update the app restarts without its profile; a background daemon has to poll and fix it. (5) Sign-in: "quit every other Claude window first". |
| **jerots/claude-multiprofile** ([repo][jerots]) | Node CLI. Script launchers `open -n -a Claude --args --user-data-dir`, optional coloured APFS clones, `CLAUDE_CONFIG_DIR`, per-profile `permissions.deny` for Code. Disables clone self-update via a `Claude-NAME-3p/` config. | (1) Desktop profiles are macOS only. (2) Clones fail `codesign --verify --strict`. (3) Sign-in token "can land in the wrong data folder"; recovery is manual. (4) Pinning a running Dock tile opens the **default** profile. (5) Renaming a profile signs Code out (keychain key derived from path). (6) Many migration paths (`doctor --fix`) for earlier launcher formats show how brittle the generated launchers are. |
| jyito/Claude-Profiles, others | SwiftUI wrapper apps around the same flag | Same sign-in and update issues; macOS only. |

## Windows

| Tool | Approach | Failure modes |
|---|---|---|
| **Claude Multi** ([Markwork51020/claude-desktop-multi-account][multi]) | Electron launcher. Runs the Store app's alias with `--user-data-dir` under `%USERPROFILE%\.claude-multi`. **Registers itself as the `claude://` handler (HKCU)** and routes sign-in links to "the most recently opened copy still waiting for login". | (1) Windows + Store build only, tested on one machine. (2) Profile dirs outside `%APPDATA%` break Cowork (VHDX path). (3) Junctions and copies **share** session history and MCP config, secrets included, by default. That is not isolation. (4) Connector OAuth callbacks still go to the main Claude. (5) Unsigned. |
| JayceeB1/claude-windows-multiprofile, vodongha/claude-desktop-clone, twindesk | PowerShell/shortcut wrappers around `--user-data-dir` | No sign-in routing, no update handling, Squirrel vs MSIX path confusion. |

## Linux

No dedicated tool exists. The official app shipped as a beta on 2026-06-30, and earlier community
repackagings (`aaddrick/claude-desktop-debian`) had different paths.

## Failure patterns → design rules

| # | Observed failure | Rule for this project |
|---|---|---|
| F1 | Cloning and re-signing the app bundle causes update drift, root-owned files, broken signatures, and Keychain prompts | **Never copy, patch, or re-sign Claude.** Always exec the official, signed binary. |
| F2 | Relying on `CLAUDE_USER_DATA_DIR` (ignored by signed builds) | Use only `--user-data-dir` and **verify after launch** that the profile dir is actually used. |
| F3 | Sign-in token lands in the wrong profile | Route sign-in explicitly: a **sign-in broker** (Windows/Linux protocol handler) plus a guarded **exclusive sign-in mode** (all platforms). Detect duplicate accounts afterwards. |
| F4 | Update relaunch comes back without the profile | **Launch every profile through our launcher** and detect "stray" instances (Claude processes without `--user-data-dir` while profiles were running). Report them in `status`, fix with one command. No polling daemon. |
| F5 | Embedded Claude Code shares `~/.claude` | Always set `CLAUDE_CONFIG_DIR` per profile. |
| F6 | Renaming changes paths, which signs out Code (keychain key from path) and breaks Cowork names | **Rename changes the display name only.** Directories are keyed by an immutable slug fixed at creation. |
| F7 | Profile dir outside `%APPDATA%` breaks Windows Cowork | Put profile data dirs **next to the default one** (`<appData>/Claude-<slug>`) on every OS. |
| F8 | "Sharing" history/MCP via junctions leaks data | Profiles share nothing by default. Copying MCP config is an explicit, one-time `--from` option. |
| F9 | One-OS shell scripts, many launcher formats to migrate | One core library, typed, tested, with per-OS adapters behind one interface. |
| F10 | Hard delete with no safety net | Delete refuses while the profile is running and moves data to the OS trash by default. |

[odahcam]: https://github.com/odahcam/claude-desktop-profiles
[jerots]: https://github.com/jerots/claude-multiprofile
[multi]: https://github.com/Markwork51020/claude-desktop-multi-account
