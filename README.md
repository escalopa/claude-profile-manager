# Claude Profile Manager

Run several Claude Desktop instances side by side, one per account, each fully isolated:
its own sign-in, settings, cache, and data. Works on macOS, Windows, and Linux, with a CLI (`cpm`) and a desktop UI
over one shared core.

![The desktop app with four profiles: Default, Work and Personal running, Client Acme not signed in yet](docs/images/desktop-app.png)

> **Status: first release (v0.1.0).** Tested day to day on macOS. Windows and Linux builds are included but have had
> less real-world testing, so please [open an issue](https://github.com/escalopa/claude-profile-manager/issues) if
> something doesn't work. See the [plan](docs/PLAN.md).

## How it works

Each profile is a separate Claude data folder, passed to the **official, unmodified** Claude app with
`--user-data-dir`, plus a separate Claude Code config dir (`CLAUDE_CONFIG_DIR`) so the Code tab is isolated
too. Nothing is copied, patched or re-signed, so Claude's own updates keep working.

| | macOS | Windows | Linux |
|---|---|---|---|
| Profile data | `~/Library/Application Support/Claude-<id>` | `%APPDATA%\Claude-<id>` | `~/.config/Claude-<id>` |
| Tool data | `~/Library/Application Support/claude-profile-manager` | `%APPDATA%\claude-profile-manager` | `~/.config/claude-profile-manager` |

Your existing Claude install is the built-in `default` profile and is never modified.

**Coming from another profile tool?** If a `Claude-<id>` folder already exists, for example `Claude-Dev`, **New
profile** offers **Use the existing folder**, which keeps its chats, settings and sign-in. In the terminal it's
`cpm create "Dev" --id dev --adopt`.

## Install

Download the desktop app or the `cpm` CLI from the
[latest release](https://github.com/escalopa/claude-profile-manager/releases/latest). The official Claude Desktop
app must already be installed.

| | Desktop app | CLI |
|---|---|---|
| macOS (Apple Silicon and Intel) | `Claude.Profile.Manager_<version>_universal.dmg` | `cpm-aarch64-apple-darwin.tar.gz` or `cpm-x86_64-apple-darwin.tar.gz` |
| Windows 10/11 | `..._x64-setup.exe` or `..._x64_en-US.msi` | `cpm-x86_64-pc-windows-msvc.zip` |
| Linux (x86-64) | `.AppImage`, `.deb` or `.rpm` | `cpm-x86_64-unknown-linux-gnu.tar.gz` |

`SHA256SUMS.txt` in the release lists every file's checksum.

**macOS: the first launch.** The app isn't signed with an Apple Developer ID yet, so macOS blocks it the first time.
Open it once, then go to **System Settings → Privacy & Security** and click **Open Anyway**. Or remove the download
flag in Terminal:

```bash
xattr -dr com.apple.quarantine "/Applications/Claude Profile Manager.app"
```

The CLI from a `.tar.gz` downloaded in a browser needs the same, `xattr -d com.apple.quarantine cpm`, then move
`cpm` somewhere on your `PATH`, for example `/usr/local/bin`.

**Windows: SmartScreen.** The installer isn't code-signed either. Choose **More info → Run anyway**.

**From source** (needs [Rust](https://rustup.rs) 1.89+):

```bash
cargo install --git https://github.com/escalopa/claude-profile-manager cpm-cli
```

This installs the `cpm` binary into `~/.cargo/bin`.

## Usage

```bash
cpm create "Work"            # new empty profile, id "work"
cpm login work               # sign it in safely (see below)
cpm launch work personal     # start several at once
cpm list                     # profiles, running state, account
cpm status                   # running instances and problems
cpm rename work "Acme"       # display name only; data stays put
cpm delete acme              # asks first; data goes to the trash (--purge to erase)
cpm doctor                   # check the setup
```

What it looks like with three profiles, two of them running:

```console
$ cpm create "Client Acme" --color purple
Created profile 'Client Acme' (id: client-acme).
Next: `cpm login client-acme` to sign it in.
$ cpm launch work personal
Started 'Work'.
Started 'Personal'.
$ cpm list
ID           NAME         STATUS               ACCOUNT   NOTE
default      Default      stopped              06b168e7
work         Work         running (pid 14527)  f4814b98  me@acme-corp.example
personal     Personal     running (pid 14528)  c22e74fe  me@mail.example
client-acme  Client Acme  stopped              -
$ cpm status
Claude: /Applications/Claude.app
Running:
  pid 14527   Work (work)
  pid 14528   Personal (personal)
$ cpm run work -- claude      # Claude Code in the terminal, signed in as Work
```

Profiles can be referred to by id (`work`) or by name (`"Acme"`). Use `--json` on `list`, `info`, `status` and
`doctor` for scripting.

### Signing in: use `cpm login`

The operating system delivers Claude's sign-in link to **one** running Claude, not to the window that
asked for it. `cpm login <profile>`:

1. closes the other Claude windows (after asking),
2. opens only this profile and waits until the sign-in is detected (or you press Enter),
3. reopens the windows it closed, each with its own profile.

You only need this once per profile; sessions persist afterwards.

### After a Claude update

Claude restarts itself after an update, and that restart forgets which profile it was. `cpm status` shows
when this happened, and `cpm fix` puts the window back on its profile.

### Use a profile's account in the terminal

The `claude` command in a terminal uses `~/.claude` unless told otherwise. Point it at a profile's account:

```bash
cpm shell work                 # opens a shell where `claude` uses Work. Type `exit` to leave
cpm run work -- claude         # runs one command with Work's account
eval "$(cpm env work)"         # switches the current shell (fish: cpm env work | source)
```

These set `CLAUDE_CONFIG_DIR` to the same folder the Work profile's Code tab uses, plus `CPM_PROFILE=work` for your
prompt. `cpm env default` switches back to `~/.claude`. In the desktop app, **⋯ → Copy terminal setup** copies the
same lines for pasting.

## Desktop app

The desktop app does the same things with buttons: a list of profiles with live running state, **New profile**,
**Open / Show**, **Sign in** (the same safe flow as `cpm login`), edit (name, colour, account note), copy terminal
setup, show data folder, delete (to the trash, or permanently after typing the profile's name), and **Settings**
(including **Run diagnostics**, the same as `cpm doctor`). When an update reopens a
profile as the default profile, a banner offers **Restore**.

Build it from source (needs Node 20+ and Rust; on Linux also the
[Tauri system packages](https://v2.tauri.app/start/prerequisites/#linux)):

```bash
cd apps/desktop
npm ci
npx tauri build          # bundle in target/release/bundle/
npx tauri dev            # or run it in development mode
```

The CLI and the app share the same files, so you can use both at once.

**Coloured window frames (macOS).** While the app runs, it draws a thin border and a name tag in each profile's
colour around that profile's Claude windows, so you can tell them apart. Claude itself is not changed. Turn it off
in **Settings**, or `cpm config set window-frames off`.

**Coloured Dock and taskbar icons.** Turn on **Show each profile's colour in its Dock icon** in **Settings** (or
`cpm config set dock-icons on`) and each coloured profile shows Claude's icon in its own colour. Off by default.
Claude is never patched or re-signed. How it works on each system ([details](docs/recolouring.md)):
- **macOS:** the profile runs from its own copy of Claude.app with a custom Finder icon. The copy is an APFS clone, so
  it takes almost no disk space. It keeps Claude's signature and your sign-in, and is refreshed when Claude updates.
- **Linux:** each profile gets an app menu entry with the coloured icon, and its windows are matched to it.
- **Windows:** while the app runs, each profile's windows get their own taskbar button and the coloured icon.

**Open a profile from Spotlight or the Start menu.** Turn on **Add each profile to Spotlight** in **Settings** (or
`cpm config set launchers on`) and each profile gets a **Claude (Work)** entry where your system lists apps. Off by
default because it adds files outside the app's own folder.
- **macOS:** a small app per profile in `~/Applications/Claude Profile Manager/`, found by Spotlight.
- **Windows:** a shortcut per profile in the Start menu's **Claude Profile Manager** folder.
- **Linux:** an entry per profile in your app menu.

An entry runs `launch <profile>` with the program that made it (the desktop app or `cpm`), so the profile opens the
same way as from the app. If it's already open, its window comes forward. Renaming, recolouring or deleting a profile
updates its entry. Turning the setting off removes them. Only entries this tool made are ever changed, so launchers
from other profile tools are left alone.

**Menu bar / system tray.** Every profile is listed with its colour (a filled dot while it runs), one click opens it.
The menu also has **New profile…**, **Open Claude Profiles** and **Quit**. With it on, closing the window keeps the
app running in the menu bar, so shortcuts and frames keep working. Turn it off in **Settings** or with
`cpm config set tray off`. On a MacBook with a notch, macOS hides menu bar icons that don't fit beside it. If you
don't see the icon, quit a few other menu bar apps or hold ⌘ and drag icons to make room.

**Keyboard shortcuts.** Turn on in **Settings** (or `cpm config set shortcuts on`): ⌥⌘1 to ⌥⌘9 on macOS, Ctrl+Alt+1 to
9 on Windows and Linux, open profile 1 to 9 in the order of the list, from any app. The default profile is 1. Off by
default because they can clash with other apps. If one is taken, the app says which.

### Other settings

```bash
cpm config set claude-path "/Applications/Claude.app"   # if auto-detection fails
cpm config set window-frames off                         # no coloured frames around Claude windows
cpm config set tray off                                  # no menu bar / tray icon, closing the window quits
cpm config set shortcuts on                              # global shortcuts for profiles 1 to 9
cpm config set dock-icons on                             # each profile's colour in its Dock / taskbar icon
cpm config set launchers on                              # each profile in Spotlight / the Start menu / app menu
cpm color work blue
cpm note work "me@company.com"                          # your own label, shown in the list (cpm never reads the email)
cpm create "Client" --copy-mcp-from default             # copy MCP servers once
```

## Docs

- [Research: how Claude Desktop stores data](docs/research.md)
- [Existing solutions and why they fail](docs/existing-solutions.md)
- [UX review](docs/ux-review.md) and [feature ideas from real use cases](docs/feature-ideas.md)
- [Design](docs/design.md) · [Plan](docs/PLAN.md)
- [Telling profile windows apart by colour](docs/recolouring.md)
- [macOS test report](docs/test-report-macos.md) · [Manual test checklist (Windows, Linux)](docs/manual-testing.md)

## Development

```bash
cargo test                   # core unit tests + CLI end-to-end tests with a fake Claude
cargo run -p cpm-cli -- list
cd apps/desktop && npm ci && npm run check && cargo test -p cpm-desktop   # desktop app
```

Unofficial. Not affiliated with Anthropic.
