# Telling profile windows apart by colour

Request (2026-12-04): each Claude window should show its profile's colour, for example a yellow
profile gets yellow instead of Claude's orange, so the windows can be told apart at a glance.

Tags: **verified** = checked on this machine (macOS, Claude 7.37095), **assumed** = not tested yet.

## Options

| Option | Touches Claude? | Verdict |
|---|---|---|
| 1. Claude's own theme setting | no | Only `system` / `light` / `dark` (`userThemeMode`, stored per profile). No accent colour. **verified** |
| 2. Recolour Claude's UI by injecting CSS through `--remote-debugging-port` | runtime injection | **Rejected.** Claude checks for `--remote-debugging-port`, `--remote-debugging-pipe` and the Node inspector and treats them as a risk signal (strings found in `app.asar`). An open debug port would also let any local process read the signed-in sessions. **verified** (guard present) |
| 3. Patch `app.asar` or copy and re-sign the app with a recoloured theme | yes | **Rejected.** Breaks the code signature and auto-update, and it's what the existing tools do wrong (see [existing-solutions.md](existing-solutions.md)). Violates rule F1. |
| 4. **Coloured frame overlay** drawn by Claude Profile Manager around each profile's windows | no | **Built** (macOS), on by default, can be turned off. See below |
| 5. Coloured Dock / taskbar icon per profile | macOS: an unmodified APFS clone, opt-in | **Built**, off by default (`dock-icons`). See below |

## Option 4: frame overlay (built)

The desktop app follows each running profile's front window and draws a click-through border and a
name tag in the profile's colour directly above it. Claude itself is untouched.

- Setting: **Show each profile's colour around its Claude windows** in the app, or
  `cpm config set window-frames off|on` (unset means on). Profiles without a colour are not framed, and neither is
  the default profile.
- Code: `crates/core` decides which processes get a frame (`Manager::frame_targets`), and
  `apps/desktop/src-tauri/src/frames.rs` draws them.
- Window positions come from `CGWindowListCopyWindowInfo`, which needs **no** Screen Recording or Accessibility
  permission. **verified**
- A background thread polls every 100 ms and refreshes the list of profiles every 2 s. It only wakes the main thread
  when a window moved or Claude was raised above its frame. CPU use stays at about 2 to 4% with frames on, the
  same as with them off. **verified**
- The frame is ordered directly above the Claude window, not "always on top", so other apps still cover it.
  It hides when the window is minimised or on another Space. **verified**

Known limits:
- During a fast drag the frame can trail by one poll interval.
- Frames only show while the desktop app is running.
- Only the front window of each Claude process is framed.
- Full-screen Claude windows are not tested yet.
- Windows and Linux X11: same idea is possible (**assumed**), not built yet. Wayland: not possible.

## Option 5: coloured Dock and taskbar icons (built, opt-in)

Requested 2026-12-04 after seeing [claude-desktop-profiles](https://github.com/odahcam/claude-desktop-profiles) do it on macOS.
Code: `crates/core/src/dock.rs` (when and where), `crates/core/src/icon.rs` (recolouring), platform hooks in
`platform/system.rs`. Claude's icon is read from the user's own install and recoloured locally: only the coloured
parts take the profile's hue, saturation and lightness, white and grey stay. No Claude artwork ships with cpm. If the
icon can't be read, a plain badge in the profile colour is used.

**macOS.** The Dock takes the icon from the bundle a process runs from.
- Tried first: a wrapper folder whose `Contents` is a symlink to the real app. **Doesn't work**: macOS resolves the
  link and the process runs as `/Applications/Claude.app`. **verified**
- Built: `cp -c` (APFS clone) of `Claude.app` into `<cpm>/profiles/<id>/dock/Claude <Name>.app`, plus a Finder custom
  icon via `NSWorkspace.setIcon`. Nothing inside the bundle changes. `codesign --verify --deep` passes, team id
  unchanged. `--strict` reports the `Icon\r` file at the bundle root, the same as for cdp's clones. **verified**
- About a second to make. The profile is then started with `open -n -a <clone>`. cpm recognises Claude running from
  a clone as that profile. **verified** (Test B, 2026-12-04)
- Updates: Claude itself updates `/Applications/Claude.app`. At the profile's next launch, if Claude's
  `CFBundleVersion` changed since the copy and differs from the copy's own, the copy is made again. If the copy
  updated itself, it is kept and its icon set again, because the update wipes it. A copy that relaunched itself
  without `--user-data-dir` is reported as a certain relaunch for `cpm fix`. No background watcher. **assumed**
  until a real update is seen.
- Turning the setting off, or removing a profile's colour, deletes the copies that aren't running.

**Linux.** Claude starts with `--class=cpm-<id>` (X11 `WM_CLASS`) and `CHROME_DESKTOP=cpm-<id>.desktop` (Wayland app
id), and `~/.local/share/applications/cpm-<id>.desktop` has `StartupWMClass=cpm-<id>` and the coloured icon. Docks
match the window to that entry, which also puts "Claude (Name)" in the app menu. **assumed**, needs a Linux test.

**Windows.** The desktop app's 2-second poll sets a window-level AppUserModelID (`cpm.<id>`), a relaunch icon and name,
and turns pinning off (a pin would start Claude without the profile), then sends `WM_SETICON` with the coloured
`.ico`. **assumed**: setting the property store of another process's window needs a Windows test.

## Status

Option 4 is built for macOS. Option 5 is built for all three, verified on macOS, not yet tested on Windows or Linux.
