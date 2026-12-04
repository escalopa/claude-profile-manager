# Manual test checklist

Automated tests cover the logic on all three OSes (CI) using a fake Claude. These checks need the
**real** Claude Desktop and real accounts. Run them with the `cpm` built from the commit under test, and
record results (✅/❌ + notes) in a copy of this file or in the PR.

Use two different Claude accounts, called **A** and **B** below.

## All platforms

| # | Step | Expected |
|---|---|---|
| 1 | `cpm doctor` | `[ok] Claude Desktop found` with the right install kind and path |
| 2 | `cpm create "Test A"` and `cpm create "Test B"` | Two profiles; folders `Claude-test-a`, `Claude-test-b` next to Claude's own data folder |
| 3 | Start your normal Claude. `cpm login test-a` | Asks to quit the default Claude, quits it, opens Test A alone |
| 4 | Sign in to account A in that window (try **email link** first, then **Google**) | Login lands in Test A; cpm prints `Signed in (account …)` and reopens the default Claude |
| 5 | `cpm login test-b`, sign in to account B | Same as above; Test A and default reopened afterwards |
| 6 | `cpm launch test-a test-b default` | Three windows, each on its own account; send a message in each |
| 7 | Quit all; `cpm launch test-a test-b` | Both still signed in to the right accounts |
| 8 | `cpm list` | ACCOUNT column differs for A and B; `cpm doctor` reports no shared account |
| 9 | In Test A, open the **Code** tab and run a session | `~/.claude` is untouched; files appear under the profile's `claude-code` dir (`cpm info test-a`) |
| 10 | `cpm rename test-a "Renamed"` while running, then relaunch | Still signed in; Code tab still signed in |
| 11 | `cpm delete renamed` while running | Refused: `is running` |
| 12 | Quit it; `cpm delete renamed` | Asks; folder moves to the OS trash / Recycle Bin |
| 13 | When a Claude update arrives with profiles open: `cpm status` | Shows `was relaunched by an update` for the affected profile; `cpm fix` restores it |
| 14 | In Test B, connect an MCP connector that uses OAuth | Callback reaches Test B. If it reaches another window, note it (known risk, see design §4) |
| 15 | Signed-in Test A: `cpm run test-a -- claude` | The CLI is signed in as Test A's account without logging in again, and `~/.claude` is untouched |
| 16 | `cpm shell test-a`, then `echo $CPM_PROFILE`, `exit` | Prints `test-a`, and the original shell is unchanged after exit |

## Desktop app (each platform)

| # | Step | Expected |
|---|---|---|
| D1 | Open the app with Claude closed, then with Claude open | The list shows Default plus the profiles; Running state updates within ~3 s |
| D2 | **New profile** → "UI Test" | It appears with "not signed in" and a **Sign in** button |
| D3 | **Sign in** on it with another Claude open | Lists the windows to close; **Close them and continue** closes them, opens UI Test, detects sign-in, reopens them |
| D4 | **Open** on two profiles | Both start; buttons change to **Show**; **Show** brings the window to the front |
| D5 | ⋯ → **Rename / color** | Name and color change; still signed in after relaunch |
| D6 | ⋯ → **Show data folder** | File manager opens the profile folder |
| D7 | ⋯ → **Delete…** while it runs | Button disabled ("Quit it first"); after quitting → **Move to trash** works |
| D8 | **Diagnostics** | Same checks as `cpm doctor` |
| D9 | Quit the app during the "Waiting for sign-in" step | The windows it closed are reopened |
| D10 | Create a profile with `cpm create` while the app is open | Shows up in the app without a restart |
| D11 | (macOS) Give a running profile a colour, bring its window forward | A border and name tag in that colour follow the window when moved, resized, minimised, or covered by another app |
| D12 | Untick **Show each profile's colour…**, or `cpm config set window-frames off` | Frames disappear within ~2 s, ticking it again brings them back |
| D13 | ⋯ → **Copy terminal setup**, paste into a terminal, run `claude` | Toast confirms the copy, `claude` uses that profile's account |
| D14 | Settings → **Show profiles in the menu bar** on, open the menu bar / tray menu | Every profile with its colour, filled dot for running ones. Clicking one opens it. **New profile…** opens the window with the create dialog |
| D15 | Close the window with the tray on | App keeps running in the tray. Clicking the Dock icon (macOS) or **Open Claude Profiles** brings the window back. **Quit** exits |
| D16 | Settings → **Keyboard shortcuts** on, press ⌥⌘2 (Ctrl+Alt+2) in another app | Profile 2 opens or comes forward. Rows show the shortcut, the tray menu lists it |
| D17 | Settings → **Show each profile's colour in its Dock icon** on, open a coloured profile | macOS: its Dock icon is Claude's in the profile colour, sign-in kept. Linux: app menu has "Claude (Name)" with that icon, the dock shows it. Windows: its own taskbar button with the coloured icon |
| D18 | With D17 on, let Claude update, then open the profile again | macOS: the copy is refreshed and still coloured. `cpm status` shows no stray default instance |

## macOS

- [ ] Each profile shows as its own Dock icon (all labelled "Claude").
- [ ] Closing the terminal that ran `cpm launch` does not close Claude.
- [ ] No Keychain prompt appears on launch (the app is never re-signed).
- [ ] Cowork in a profile: the VM bundle downloads into that profile's folder; Cowork works in two profiles at once (record disk use).

## Windows

Test **both** installers if possible: the direct download (Squirrel, `%LOCALAPPDATA%\AnthropicClaude`) and
the Microsoft Store (MSIX).

- [ ] `cpm doctor` shows `WindowsSquirrel` or `WindowsMsix` correctly.
- [ ] Profile data really lands in `%APPDATA%\Claude-<id>`. On MSIX, also look in
      `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\` and note where it ended up.
- [ ] `cpm list` / `status` see running profiles (process detection for `claude.exe` under the install dir or `WindowsApps`).
- [ ] `cpm login` quits other windows. If Claude only hides to the tray instead of quitting, note it: the
      tool then reports "did not quit" (expected fallback: quit from the tray, rerun).
- [ ] Sign-in link with two windows open (without `cpm login`) goes to the default instance; confirm `cpm login` avoids this.
- [ ] Cowork in a profile works (VM path `%APPDATA%\Claude-<id>\vm_bundles`).
- [ ] Delete goes to the Recycle Bin.
- [ ] Paths with spaces or non-Latin characters in the user name work.

## Linux (official beta, Ubuntu 22.04+ / Debian 12+)

- [ ] `cpm doctor` finds `claude-desktop`. If not, run `which claude-desktop` and `readlink -f $(which claude-desktop)`, and report both paths.
- [ ] Profile data lands in `~/.config/Claude-<id>`, and the default data is in `~/.config/Claude` (confirm this default path).
- [ ] `cpm status` sees running profiles. If not, report the output of `ps -eo pid,args | grep -i claude`
      (the real Electron binary may live outside the known roots).
- [ ] `cpm login`: quitting with SIGTERM closes Claude cleanly.
- [ ] Sign-in on X11 and on Wayland.
- [ ] Delete goes to the desktop trash (`~/.local/share/Trash`).
