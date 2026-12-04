# UX review: making the desktop app simpler

Reviewed 2026-12-04 on macOS by walking through the running app (main list, New profile dialog, ⋯ menu,
sign-in flow) and reading `apps/desktop/src`. Goal: a first-time user should understand the window in a few seconds
and reach "my second account is open" with as few decisions as possible.

## The main job

Almost every visit is one of two things:

1. **Open** a profile (or bring it to the front).
2. **Set up** a new one: create it, then sign in.

Everything else (rename, colour, data folder, delete, diagnostics, frames) is occasional. The screen should
make the two main jobs obvious and keep the rest one click away.

## Findings

Priority: **P1** = confusing or slows the main job, **P2** = noise, **P3** = polish.
Status: all four P1s (#1–#4) are done, and so are #8, #9 and #13 (Settings dialog, diagnostics moved into it, shortcuts) (2026-12-04).

| # | Where | What a user sees today | Why it hurts | Suggestion | P |
|---|---|---|---|---|---|
| 1 | Profile list | Up to two orange buttons per row ("Sign in" and "Show"), four rows means four orange buttons | Every row shouts. The eye can't find the one thing to do | One button per row, labelled for the next step: **Sign in** when not signed in, otherwise **Open** / **Show**. Only that button is filled, and only the clicked row gets emphasis | P1 ✅ |
| 2 | Profile list | "account 7aba8168" | A random hex string means nothing. Users think in emails or "work / personal" | Show **Signed in** (green) or **Not signed in** (amber). Let users type an optional **account note** (e.g. "me@company.com") stored by cpm, because cpm must not read the email from Claude's files | P1 ✅ |
| 3 | New profile → Sign in | Creating a profile ends with a toast "Sign it in next", the user then has to find the row and click Sign in | Two separate steps for one job | **Create** goes straight into the sign-in flow (with "Skip for now"). The button can read **Create and sign in** | P1 ✅ |
| 4 | Sign-in flow | "These need to close so the link reaches …" with a list of pids | Technical, and closing windows feels risky | Plain language: "To sign in, Claude needs to be the only window open for a moment. We'll close Work and Personal and reopen them afterwards." Hide pids. Longer term the sign-in broker (design §4.2) removes this step on Windows and Linux | P1 ✅ |
| 5 | New profile dialog | Name, Id, Colour, Copy MCP servers all visible | Id and MCP copy are expert options most people never change | Show **Name** and **Colour** only. Put Id and "Copy MCP servers from" under a collapsed **Advanced** section | P2 |
| 6 | New profile dialog | Colour defaults to none | An uncoloured profile gets no window frame and looks like the default profile | Preselect the first colour not used by another profile | P2 |
| 7 | Profile row meta | "Stopped" pill + "not signed in" + id (`test-a`) | Three labels to parse, one of them internal | Keep one status line: "Running" (green dot) or nothing when stopped, plus sign-in state. Move the id into the ⋯ menu / edit dialog | P2 |
| 8 | Header | "Diagnostics" button next to "New profile" | Gives a rarely needed tool equal weight with the main action | Move Diagnostics into a ⚙ menu. Surface it automatically as a banner only when a check fails | P2 |
| 9 | Bottom of list | A lone checkbox for window frames | Settings scattered on the main screen, and more will come (shortcuts, launch at login) | A small **Settings** dialog behind ⚙ in the header, frames toggle moves there | P2 |
| 10 | Default row | "Default" with tag "your normal Claude" | Clear, but "Default" sorts first and takes the same space as real profiles | Keep it, but rename to **Claude (default)** and allow hiding it from the list | P3 |
| 11 | ⋯ menu | "Rename / color", "Show data folder", "Delete…" | Fine. "Show data folder" is expert | Rename the first item to **Edit…** (name, colour, account note). Move "Show data folder" into Edit | P3 |
| 12 | Whole list | Clicking a row does nothing | Users expect the row to be the button | Click anywhere on a row = main action. Double-click name = edit | P3 |
| 13 | Keyboard | No shortcuts | Power users switch often | ⌘1…⌘9 opens profile N, ⌘N new profile, ⌘, settings | P3 |
| 14 | Empty state | "No profiles yet. Create one for each extra Claude account." under the default row | Easy to miss | A centred card with one button **Add your first profile** and a one-line explanation | P3 |
| 15 | Window title | Title bar says "Claude Profile Manager", page says "Claude Profiles" | Two names for one app | Pick one (suggest **Claude Profiles**) for title, Dock and heading | P3 |

## Before / after (main list)

```
Today                                                Proposed
──────────────────────────────────────────────────   ──────────────────────────────────────────
Claude Profiles          [Diagnostics][New profile]  Claude Profiles                 [＋] [⚙]
● Default (your normal Claude)                       ● Claude (default)   Signed in     [Show]
  Running  account 7aba8168          [Show] [⋯]        ● running
● Test A                                             ● Work               me@corp.com   [Open]
  Stopped  not signed in  test-a  [Sign in][Open][⋯] ● Personal           Not signed in [Sign in]
● Test B   ...                                       
☑ Show each profile's colour around ... (i)          
```

One filled button per row, no internal ids, settings behind ⚙.

## How to repeat this review

Run it before each release, or after any UI change:

1. Start from a clean state (`cpm list` shows only the default) and time **"create a profile and open it signed
   in"**. Note every click and every moment of hesitation.
2. Walk each screen and dialog and, for every element, ask: is it needed for the main job? If not, can it move
   one level down (menu, Advanced, Settings)?
3. Read every string aloud. Flag internal words (pid, slug, id, account hash), semicolons, and sentences longer
   than one line.
4. Count filled (primary) buttons per screen. Target: one.
5. Check keyboard only: can you create, open and delete with Tab, Enter and Escape?
6. Record findings in this file with a priority, fix P1s before release.
