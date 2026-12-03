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
| 5. Per-window Dock / taskbar icon in the profile colour | no | macOS: not possible without changing Claude. Only an app can set its own Dock tile (`NSDockTile`), and every instance runs from the same signed `Claude.app`, so they all show its icon. The workarounds (a custom icon on the bundle, or a wrapper bundle per profile) modify or re-wrap Claude and are rejected for the same reasons as option 3. Windows: `WM_SETICON` on another process's window probably works for the title bar and taskbar (**assumed**). Linux X11: `_NET_WM_ICON` can be set by any client (**assumed**); not on Wayland. |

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

## Status

Option 4 is built for macOS. Option 5 (taskbar icon) is worth building for Windows and Linux X11 when those ports get
real testing. On macOS the Dock icon stays Claude's.
