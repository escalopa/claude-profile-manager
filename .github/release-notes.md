The first release of Claude Profile Manager: run several Claude Desktop accounts side by side, each in its own
isolated profile, from a desktop app or the `cpm` CLI.

**Highlights**
- Profiles with their own sign-in, settings, chats and Claude Code config, using the official, unmodified Claude app.
- A safe sign-in flow, so the sign-in link reaches the right profile.
- Repairs profiles that a Claude update reopened as your normal Claude (`cpm fix`, or **Restore** in the app).
- Menu bar / tray switcher with shortcuts, coloured window frames (macOS) and optional coloured Dock and taskbar icons.
- `cpm env`, `cpm shell` and `cpm run` to use a profile's account with Claude Code in the terminal.
- Reuses a `Claude-<id>` folder left by another profile tool.

**Downloads.** Pick the desktop app or the CLI for your system below. The builds aren't signed with an Apple
Developer ID or a Windows code-signing certificate yet: see
[Install](https://github.com/escalopa/claude-profile-manager#install) for the one-time step on first launch.
`SHA256SUMS.txt` lists every file's checksum.

Tested day to day on macOS. Windows and Linux have had less real-world testing, so please report anything that
doesn't work.
