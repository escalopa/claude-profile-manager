# Feature ideas, based on how people use multiple Claude accounts

Researched 2026-12-04. Sources are listed at the end.

## Who needs this, and why

The main request on Anthropic's tracker, [anthropics/claude-code#18435][i18435] ("manage multiple Claude
accounts within the Claude Desktop app"), is open with about 1,150 👍 and roughly 260 comments. Similar
requests ([#36821][i36821], [#60607][i60607], [#68441][i68441]) were closed as duplicates or "not planned". As of
late 2026 the desktop app still keeps **one account signed in at a time** ([AgentsRoom][agentsroom]), while the
mobile apps reportedly hold up to three.

| # | Use case | Who | What they need from cpm |
|---|---|---|---|
| U1 | **Work and personal**: a company Team/Enterprise seat plus a personal Pro/Max plan | Most commenters | Both open side by side, impossible to mix up, fast to switch |
| U2 | **Clients**: consultants, agencies, MSP technicians with one account per client | Consultants | Strict separation (chats, MCP servers, connectors, files), clear labelling, maybe many profiles |
| U3 | **Several organisations** behind one email | Members of more than one org | Same as U1, plus a label telling which org a window belongs to |
| U4 | **Different tools per account**: e.g. two GitHub accounts, since connectors allow only one at a time | Developers | Per-profile MCP servers and connectors, copying setups between profiles |
| U5 | **Long-running work in parallel**: a `/loop` or background task in one org must keep running while using another | Claude Code users | Real simultaneous instances (cpm already does this), plus the terminal `claude` CLI using the same account |
| U6 | **More capacity**: a second account to keep working after hitting a limit | Heavy users | ⚠ Anthropic's terms are reported to forbid extra accounts **created to get around limits** ([Usagebar][usagebar], [SaneCode][sanecode]). cpm should not market or automate this |

## What competing tools offer

| Tool | Model | Notable features |
|---|---|---|
| [Relaycat][relaycat] (macOS) | One account at a time, swaps folders, Claude restarts | Menu bar switching, per-account session and weekly usage, chat sync |
| [Shiftlet][shiftlet] (macOS, SwiftBar) | One at a time, swaps the data folder | Menu bar, one click, MCP config follows you |
| [claude-desktop-twins][twins] (macOS) | Side by side, **clones Claude.app** | Own Dock icon and notifications per account, ⌥1…⌥9 switching, usage per account, move Claude Code sessions between accounts (paid) |
| cpm | Side by side, **official app untouched** | Windows/macOS/Linux, safe sign-in, update recovery, colour frames, CLI |

cpm's edge is **side by side without cloning, on three OSes**. The gaps are **speed of switching** (menu bar,
shortcuts), **knowing which account is which**, and **Claude Code integration**.

## Proposed features

Effort: S (days), M (a week or so), L (more). Fit: how well it matches the rules in CLAUDE.md and design.md.

### Tier 1: build next

| Feature | Use cases | What it does | Effort | Notes |
|---|---|---|---|---|
| **Terminal integration**: `cpm shell work`, `cpm env work`, `cpm run work -- claude` | U5, U1 | Opens a shell (or prints `export CLAUDE_CONFIG_DIR=…`) so the `claude` CLI uses the same account as the Work profile. Competitors explicitly don't do this | S | Core already knows each profile's Code dir (`cpm info`) |
| **Menu bar / tray quick switcher** | U1–U3 | Profiles listed with colour dot and running state, click to open or show, "New profile…", "Open manager". Works while the main window is closed | M | Was a deferred extra in design.md. Tauri has a tray API on all three OSes |
| **Global shortcuts** ⌥⌘1…9 | U1–U3 | Open or bring to front profile N from anywhere | S | Opt-in in Settings. Pairs with the tray |
| **Account note** | U1–U3 | User-entered label such as "me@company.com" or "Client A", shown in the list, tray and frame tag | S | Replaces the meaningless account hash. Must be typed by the user, cpm never reads the email from Claude's files |
| **Create and sign in in one flow** | all | See [ux-review.md](ux-review.md) #3 | S | |

### Tier 2: valuable, more work

| Feature | Use cases | What it does | Effort | Notes |
|---|---|---|---|---|
| **Sign-in broker** (Windows/Linux) | all | Route the sign-in link to the right profile without closing the others | M | Already designed (design.md §4.2), deferred from v1 |
| **Taskbar icon in profile colour** (Windows, Linux X11) | U1–U3 | Set each Claude window's icon to a tinted version | M | `WM_SETICON` / `_NET_WM_ICON` (assumed possible, see recolouring.md). Not possible on macOS without cloning |
| **Window frames on Windows and Linux X11** | U1–U3 | Port the macOS overlay | M | Same idea as macOS, different APIs |
| **Launch at login / open together** | U1, U5 | "Open these profiles when I log in", or a named set ("Work day: Work + Client A") | S–M | Tauri autostart plugin |
| **MCP setup sync** | U4 | Copy or keep in sync selected MCP servers between profiles (today: one-time copy at creation) | M | Must stay explicit per server, secrets in env blocks need a warning (rule F8) |
| **Move a Claude Code session to another profile** | U5, U1 | Copy a session transcript from one profile's Code dir to another so `claude --resume` works there | M | Files are local. Desktop chats are server-side and can't be moved |
| **Deep links / launcher integrations** | U1 | `cpm://open/work`, Raycast/Alfred/PowerToys extension, macOS Shortcuts action | S each | Calls existing `cpm launch` |

### Tier 3: later or only on request

| Feature | Notes |
|---|---|
| Hide the default profile from the list | Small, from the UX review |
| Profile export/import to move to a new machine | Data dirs contain sign-in tokens. Would need clear warnings, or export settings only |
| Profile groups / folders | Only useful for U2 users with many clients |
| Per-profile notification badge in the tray | Depends on what Claude exposes without injection, probably nothing |

### Not doing (and why)

| Idea | Reason |
|---|---|
| Per-account **usage limits** display (Relaycat, twins) | Needs reading tokens or Claude's private data. CLAUDE.md allows reading only `lastKnownAccountUuid` |
| **Auto-switch** to another account when a limit is hit | Reported to break Anthropic's terms (accounts used to get around limits), see U6 |
| Separate **Dock icon** per profile on macOS | Only possible by cloning or wrapping Claude.app, which rule F1 forbids (see [recolouring.md](recolouring.md)) |
| Recolouring Claude's own UI | Needs injection or patching, rejected in recolouring.md |
| Shared chat history across profiles | Desktop chats live on Anthropic's servers per account. Nothing local to sync |

## Suggested order

1. UX P1 fixes from [ux-review.md](ux-review.md) (one PR).
2. Terminal integration + account note (small, high value, mostly core and CLI).
3. Tray + global shortcuts (one PR, adds a Settings dialog).
4. Release workflow (phase 6), so people can actually install it.
5. Windows/Linux parity: sign-in broker, frames, taskbar icon.

## Sources

- [anthropics/claude-code#18435][i18435], [#36821][i36821], [#60607][i60607], [#68441][i68441], [#30565][i30565]
- [AgentsRoom: Multiple accounts in the Claude app][agentsroom]
- [Relaycat][relaycat], [Shiftlet][shiftlet], [claude-desktop-twins][twins]
- On terms of service: [Usagebar][usagebar], [SaneCode][sanecode], [Shuriken][shuriken] (sources disagree, none quotes the terms directly)

[i18435]: https://github.com/anthropics/claude-code/issues/18435
[i36821]: https://github.com/anthropics/claude-code/issues/36821
[i60607]: https://github.com/anthropics/claude-code/issues/60607
[i68441]: https://github.com/anthropics/claude-code/issues/68441
[i30565]: https://github.com/anthropics/claude-code/issues/30565
[agentsroom]: https://agentsroom.dev/blog/multiple-accounts-in-the-claude-desktop-app
[relaycat]: https://github.com/krutikJain/relaycat
[shiftlet]: https://github.com/shubhamssinghs/shiftlet
[twins]: https://github.com/dakiquang/claude-desktop-twins
[usagebar]: https://usagebar.com/blog/can-i-have-two-claude-pro-accounts
[sanecode]: https://sanecode.co/blog/are-multiple-claude-accounts-allowed/
[shuriken]: https://shuriken.sh/guides/claude-team-vs-multiple-pro-accounts
