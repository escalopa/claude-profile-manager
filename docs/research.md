# Research: how Claude Desktop stores data and how to isolate it

Status: research for the design phase. Each claim is tagged with how it was established:

- **[verified]**: checked on this machine (macOS 26, Claude Desktop `7.37095.0`,
  bundle id `com.anthropic.claudefordesktop`) by reading the shipped `app.asar` or the filesystem.
- **[reported]**: documented by an existing third-party tool or article (linked).
- **[assumed]**: follows from Electron defaults; must be checked on that platform during implementation.

## 1. What Claude Desktop is

Claude Desktop is an Electron app **[verified]** (`Contents/Frameworks/Electron Framework.framework`,
`Contents/Resources/app.asar`). Electron keeps all per-user state in one directory,
`app.getPath("userData")`. Everything that makes a "session" lives there: cookies (the
claude.ai session cookie), Local Storage, IndexedDB, `config.json`,
`claude_desktop_config.json` (MCP servers), extensions, caches, and the Cowork/Code VM bundles.

## 2. Default data locations

| Platform | Default `userData` | App binary | Tag |
|---|---|---|---|
| macOS | `~/Library/Application Support/Claude` | `/Applications/Claude.app/Contents/MacOS/Claude` | verified |
| Windows (Squirrel installer, legacy) | `%APPDATA%\Claude` | `%LOCALAPPDATA%\AnthropicClaude\claude.exe` (stub that launches `app-<ver>\claude.exe`) | reported |
| Windows (MSIX / Microsoft Store) | `%APPDATA%\Claude`, virtualized by MSIX to `%LOCALAPPDATA%\Packages\<PackageFamilyName>\LocalCache\Roaming\Claude` | execution alias `%LOCALAPPDATA%\Microsoft\WindowsApps\claude-desktop.exe` | reported ([Claude Multi][multi]); the app has an `isMsix` code path **[verified]** |
| Linux (official beta, apt, Ubuntu 22.04+/Debian 12+, since 2026-06-30) | `$XDG_CONFIG_HOME/Claude` (`~/.config/Claude`) | `claude-desktop` on `PATH` | assumed ([announcement coverage][linux]) |

### What is inside (macOS sample, this machine)

| Item | Size | Notes |
|---|---|---|
| whole `Claude/` | 16 GB | |
| `vm_bundles/` | 11 GB | Cowork VM image. Each profile gets its own copy once Cowork is used. |
| `Cache/` | 1.3 GB | Disposable |
| `claude-code-vm/`, `claude-code/` | ~0.8 GB | Embedded Claude Code runtime |
| `Cookies`, `Local Storage`, `IndexedDB` | small | **Auth session lives here** |

Encryption key: cookies are encrypted with a key from the OS keystore (macOS Keychain
item "Claude Safe Storage"; Windows DPAPI; Linux libsecret). The key is **shared by all
instances of the same app**, but the encrypted data is per directory, so sharing the key
does not leak sessions between profiles **[assumed, standard Chromium behaviour]**.

## 3. Ways to point Claude at another data directory

### 3.1 `--user-data-dir=<path>`: works, and the app knows about it

- The app reads the switch itself: `app.isPackaged && !app.commandLine.hasSwitch("user-data-dir")`
  appears in the startup code **[verified]**. Chromium/Electron then uses `<path>` as `userData`.
- The single-instance lock is taken per data folder (`requestSingleInstanceLock()` after
  resolving `getPath("userData")`) **[verified]**. A different directory means a different lock, so a
  second instance starts instead of forwarding to the first.
- On macOS, a second process of the same bundle needs `open -n -a Claude --args --user-data-dir=…`
  or a direct exec of `Contents/MacOS/Claude --user-data-dir=…` **[reported, all macOS tools]**.

### 3.2 `CLAUDE_USER_DATA_DIR` env var: ignored by signed builds

The code does `app.setPath("userData", process.env.CLAUDE_USER_DATA_DIR)`, but another code path
logs **"CLAUDE_USER_DATA_DIR is set and signed builds ignore it … this launch uses the default
data folder"** **[verified]**. Any tool that relies on this variable silently runs every
"profile" in the default folder. **Do not use it.**

### 3.3 `CLAUDE_CONFIG_DIR`: needed for the embedded Claude Code

Desktop's Code tab runs Claude Code, which keeps its state and its credentials (keychain item derived
from the config path) in `~/.claude` unless `CLAUDE_CONFIG_DIR` is set **[verified, the env var is
read in app.asar; reported by jerots/claude-multiprofile]**. Without it, every profile's
Code tab shares one Claude Code login and history. Full isolation therefore needs
**both** `--user-data-dir` and `CLAUDE_CONFIG_DIR`.

## 4. The hard parts

### 4.1 Sign-in links go to the wrong instance

Sign-in completes through URLs the OS routes to "the Claude app", not to a specific process:
magic links (`/magic-link/`), Google (`/login/app-google-auth/`), Apple (`/login/apple-callback/`)
and `claude://` deep links all appear in the URL allow-lists **[verified]**.

- **macOS**: Launch Services delivers `open-url` / universal links to *one* running process of the
  bundle id (in practice the first one). The token lands in whichever profile that is.
- **Windows / Linux**: the OS starts `claude.exe <url>` (or `claude-desktop <url>`) with **no**
  `--user-data-dir`. The new process takes the lock of the **default** folder and forwards the URL
  to the default instance. A profile window never sees it.

Every tool reviewed either tells the user to "quit all other Claude windows before signing in" or
registers its own protocol handler (Windows only).

### 4.2 Auto-update relaunch drops the profile

After an update the app is relaunched by the updater (Squirrel/ShipIt on macOS, Squirrel/MSIX on
Windows, apt on Linux). Several tools report that the relaunched process comes up **without**
`--user-data-dir`, so the window reopens on the default account **[reported]**. The app does
carry `--reopened-after-update` and keeps flag-style argv in one relaunch path **[verified]**, so
the exact behaviour per platform must be tested.

### 4.3 Windows Cowork VM path

On Windows the Cowork VM service resolves `%APPDATA%\<folder-name>\vm_bundles` and ignores
`--user-data-dir`. A profile folder outside `%APPDATA%` fails with "VHDX file not found"
**[reported]**.

### 4.4 Same server-side account state

Chats and Projects live on the server per account. Two profiles signed into the **same** account
are possible by mistake (see 4.1). The tool should detect and warn about it. It should not
read tokens to do so.

[multi]: https://github.com/Markwork51020/claude-desktop-multi-account
[linux]: https://basic-tutorials.com/news/claude-desktop-for-linux-anthropic-launches-the-official-beta/
