<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Modal from "./lib/Modal.svelte";
  import SignIn from "./lib/SignIn.svelte";
  import ColorPicker from "./lib/ColorPicker.svelte";
  import {
    api,
    errText,
    nameOf,
    slugOf,
    type Check,
    type ExistingFolder,
    type ProfileRow,
    type Settings,
    type SettingKey,
    type StatusView,
  } from "./lib/api";

  let profiles: ProfileRow[] = $state([]);
  let status: StatusView | null = $state(null);
  let loaded = $state(false);
  let toast = $state("");
  let toastKind: "info" | "error" = $state("info");
  let busy: Record<string, boolean> = $state({});

  type Dialog =
    | { kind: "create" }
    | { kind: "edit"; row: ProfileRow }
    | { kind: "delete"; row: ProfileRow }
    | { kind: "signin"; ident: string; name: string; note: string | null }
    | { kind: "doctor"; checks: Check[] | null }
    | { kind: "settings" }
    | null;
  let dialog: Dialog = $state(null);

  // form state
  let fName = $state("");
  let fSlug = $state("");
  let fColor = $state("");
  let fNote = $state("");
  let fCopy = $state("");
  let fPurge = $state(false);
  let fConfirm = $state("");
  let fError = $state("");
  // The id follows the name until the user edits it; clearing it hands it back.
  let slugEdited = false;
  let suggestSeq = 0;

  // A folder another tool already made for this name or id, offered for reuse.
  let existing = $state<ExistingFolder | null>(null);
  let fAdopt = $state(false);
  let existingInfo = $state(false);
  let existingSeq = 0;

  const folderName = (path: string) => path.split(/[\\/]/).pop() ?? path;

  async function checkExisting() {
    const seq = ++existingSeq;
    try {
      const found = await api.existingFolder(fName, slugEdited ? fSlug : "");
      if (seq !== existingSeq) return;
      if (found?.path !== existing?.path && fAdopt) {
        fAdopt = false;
        onAdoptChange();
      }
      existing = found;
    } catch {
      if (seq === existingSeq) existing = null;
    }
  }

  // Ticking the box shows the folder's id, unticking brings back the one there before.
  let slugBeforeAdopt = "";
  function onAdoptChange() {
    if (fAdopt && existing) {
      slugBeforeAdopt = fSlug;
      fSlug = existing.slug;
    } else {
      fSlug = slugBeforeAdopt;
      if (!slugEdited) onNameInput();
    }
  }

  async function onNameInput() {
    checkExisting();
    if (slugEdited) return;
    const seq = ++suggestSeq;
    try {
      const s = await api.suggestSlug(fName);
      if (seq === suggestSeq && !slugEdited && !fAdopt) fSlug = s;
    } catch {
      // Leave the field as is, create reports any real problem.
    }
  }
  function onSlugInput() {
    fSlug = fSlug.toLowerCase().replace(/[\s_]+/g, "-");
    slugEdited = fSlug !== "";
    if (!slugEdited) onNameInput();
    else checkExisting();
  }

  let settings = $state<Settings | null>(null);
  // Which setting's explanation is open in the Settings dialog.
  let infoOpen: SettingKey | null = $state(null);
  let timer: ReturnType<typeof setInterval> | undefined;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  let unlisten: UnlistenFn[] = [];

  async function toggleSetting(key: SettingKey, e: Event) {
    const box = e.currentTarget as HTMLInputElement;
    try {
      settings = await api.setSetting(key, box.checked);
    } catch (err) {
      box.checked = !box.checked;
      show(errText(err), "error");
      settings = await api.settings();
    }
  }

  async function refresh() {
    try {
      [profiles, status, settings] = await Promise.all([api.list(), api.status(), api.settings()]);
      loaded = true;
    } catch (e) {
      show(errText(e), "error");
    }
  }

  onMount(async () => {
    refresh();
    timer = setInterval(refresh, 2500);
    // From the tray menu.
    unlisten.push(await listen("new-profile", () => openCreate()));
    unlisten.push(await listen<string>("app-error", (e) => show(e.payload, "error")));
  });
  onDestroy(() => {
    clearInterval(timer);
    unlisten.forEach((u) => u());
  });

  function show(msg: string, kind: "info" | "error" = "info") {
    toast = msg;
    toastKind = kind;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = ""), kind === "error" ? 8000 : 3500);
  }

  async function act(key: string, f: () => Promise<unknown>, ok?: string) {
    busy[key] = true;
    try {
      await f();
      if (ok) show(ok);
    } catch (e) {
      show(errText(e), "error");
    } finally {
      busy[key] = false;
      refresh();
    }
  }

  function openCreate() {
    fName = fSlug = fColor = fCopy = fError = "";
    slugEdited = false;
    existing = null;
    fAdopt = existingInfo = false;
    dialog = { kind: "create" };
  }
  function openEdit(row: ProfileRow) {
    if (row.target.kind !== "profile") return;
    fName = row.target.name;
    fColor = row.target.color ?? "";
    fNote = row.target.note ?? "";
    fError = "";
    dialog = { kind: "edit", row };
  }
  function openDelete(row: ProfileRow) {
    fPurge = false;
    fConfirm = fError = "";
    dialog = { kind: "delete", row };
  }
  // Copies the lines that make `claude` in a terminal use this profile's account.
  async function copyTerminalSetup(slug: string, name: string) {
    try {
      await navigator.clipboard.writeText(await api.terminalSetup(slug));
      show(`Copied. Paste it into a terminal so the claude command there uses ${name}.`);
    } catch (e) {
      show(errText(e), "error");
    }
  }

  function openSignIn(row: ProfileRow) {
    // The default profile can't carry a note, so it gets none (null).
    const note = row.target.kind === "profile" ? (row.target.note ?? "") : null;
    dialog = { kind: "signin", ident: slugOf(row.target), name: nameOf(row.target), note };
  }
  async function openDoctor() {
    dialog = { kind: "doctor", checks: null };
    try {
      const checks = await api.doctor();
      if (dialog?.kind === "doctor") dialog = { kind: "doctor", checks };
    } catch (e) {
      show(errText(e), "error");
      dialog = null;
    }
  }

  async function submitCreate(e: SubmitEvent) {
    e.preventDefault();
    try {
      const adopt = fAdopt && existing !== null;
      const p = await api.create(fName, adopt ? existing!.slug : fSlug, fColor, fCopy, adopt);
      if (adopt && existing!.signed_in) {
        // The folder brought its sign-in with it.
        dialog = null;
        show(`${p.name} is ready and already signed in`);
      } else {
        // Setting up a profile is one job: go straight on to signing it in.
        dialog = { kind: "signin", ident: p.slug, name: p.name, note: "" };
      }
      refresh();
    } catch (err) {
      fError = errText(err);
    }
  }

  async function submitEdit(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== "edit" || dialog.row.target.kind !== "profile") return;
    const t = dialog.row.target;
    try {
      if (fName.trim() !== t.name) await api.rename(t.slug, fName);
      if (fColor !== (t.color ?? "")) await api.setColor(t.slug, fColor || null);
      if (fNote.trim() !== (t.note ?? "")) await api.setNote(t.slug, fNote.trim() || null);
      dialog = null;
      refresh();
    } catch (err) {
      fError = errText(err);
    }
  }

  async function submitDelete() {
    if (dialog?.kind !== "delete") return;
    const t = dialog.row.target;
    try {
      const p = await api.delete(slugOf(t), fPurge);
      dialog = null;
      show(fPurge ? `Deleted “${p.name}” permanently.` : `Deleted “${p.name}”. Its data is in the trash.`);
      refresh();
    } catch (err) {
      fError = errText(err);
    }
  }

  // A menu closes once an item is chosen or the user clicks elsewhere.
  function closeMenus(e: MouseEvent) {
    for (const d of document.querySelectorAll<HTMLDetailsElement>("details.menu[open]")) {
      const summary = d.querySelector("summary");
      if (!(e.target instanceof Node && summary?.contains(e.target))) d.open = false;
    }
  }

  const noteOf = (r: ProfileRow) => (r.target.kind === "profile" && r.target.note) || "";
  const colorOf = (r: ProfileRow) => (r.target.kind === "profile" && r.target.color) || "default";
  let others = $derived(profiles);
</script>

<svelte:document onclick={closeMenus} />

<main>
  <header>
    <div>
      <h1>Claude Profiles</h1>
      <p class="muted sub">Each profile is a separate Claude with its own account, settings and data.</p>
    </div>
    <div class="row">
      <button onclick={() => ((infoOpen = null), (dialog = { kind: "settings" }))}>Settings</button>
      <button class="primary" onclick={openCreate}>New profile</button>
    </div>
  </header>

  {#if status && !status.install}
    <div class="banner error">
      Claude Desktop was not found. Install it, or set its path with
      <code>cpm config set claude-path &lt;path&gt;</code>.
    </div>
  {/if}

  {#each status?.suspects ?? [] as s (s.slug + s.pid)}
    <div class="banner">
      <span>
        <b>{s.name}</b>
        {s.certain ? "was" : "may have been"} reopened by a Claude update as the default profile.
      </span>
      <button
        class="primary"
        disabled={busy["fix"]}
        onclick={() => act("fix", () => api.fix(!s.certain), `Restored ${s.name}.`)}>Restore</button
      >
    </div>
  {/each}

  {#if !loaded}
    <p class="muted">Loading…</p>
  {:else}
    <ul class="list">
      {#each profiles as row, i (slugOf(row.target))}
        {@const slug = slugOf(row.target)}
        {@const running = row.running.length > 0}
        <li class="card">
          <span class="dot c-{colorOf(row)}" aria-hidden="true"></span>
          <div class="info">
            <div class="name">
              {nameOf(row.target)}
              {#if row.target.kind === "default"}<span class="tag">your normal Claude</span>{/if}
              {#if settings?.shortcuts && i < 9}
                <kbd title="Opens this profile from anywhere">{settings.shortcut_label}{i + 1}</kbd>
              {/if}
            </div>
            <div class="meta muted">
              {#if running}<span class="pill on">Running</span>{/if}
              {#if row.needs_sign_in}
                <span class="warn">Not signed in</span>
              {:else if !noteOf(row)}
                <span>Signed in</span>
              {/if}
              {#if noteOf(row)}<span class="note" title="Your note for this profile">{noteOf(row)}</span>{/if}
            </div>
          </div>
          <div class="row actions">
            {#if row.needs_sign_in}
              <button class="primary" onclick={() => openSignIn(row)}>Sign in</button>
            {:else}
              <button class="primary" disabled={busy[slug]} onclick={() => act(slug, () => api.launch(slug))}
                >{running ? "Show" : "Open"}</button
              >
            {/if}
            <details class="menu">
              <summary aria-label="More actions">⋯</summary>
              <div class="menu-items">
                {#if row.needs_sign_in}
                  <button disabled={busy[slug]} onclick={() => act(slug, () => api.launch(slug))}
                    >{running ? "Show" : "Open"} without signing in</button
                  >
                {:else}
                  <button onclick={() => openSignIn(row)}>Sign in again</button>
                {/if}
                {#if row.target.kind === "profile"}
                  <button onclick={() => openEdit(row)}>Edit…</button>
                {/if}
                <button onclick={() => copyTerminalSetup(slug, nameOf(row.target))}>Copy terminal setup</button>
                <button onclick={() => act("open-" + slug, () => api.openFolder(slug))}>Show data folder</button>
                {#if row.target.kind === "profile"}
                  <button class="danger" onclick={() => openDelete(row)}>Delete…</button>
                {/if}
              </div>
            </details>
          </div>
        </li>
      {/each}
    </ul>
    {#if profiles.length === 1}
      <p class="muted empty">No profiles yet. Create one for each extra Claude account.</p>
    {/if}
  {/if}

  {#if toast}
    <div class="toast" class:error={toastKind === "error"} role="status">{toast}</div>
  {/if}
</main>

  {#snippet setting(key: SettingKey, on: boolean, label: string, info: string, disabled = false)}
    <div class="setting">
      <label class="check">
        <input type="checkbox" checked={on && !disabled} {disabled} onchange={(e) => toggleSetting(key, e)} />
        {label}
      </label>
      <button
        class="info-btn"
        type="button"
        aria-label="About this setting"
        aria-expanded={infoOpen === key}
        onclick={() => (infoOpen = infoOpen === key ? null : key)}>i</button
      >
    </div>
    {#if infoOpen === key}<p class="muted hint">{info}</p>{/if}
  {/snippet}

{#if dialog?.kind === "create"}
  <Modal title="New profile" onclose={() => (dialog = null)}>
    <form id="create" onsubmit={submitCreate}>
      <label
        >Name
        <span class="named">
          <span class="dot c-{fColor || 'default'}" aria-hidden="true"></span>
          <input bind:value={fName} oninput={onNameInput} placeholder="e.g. Work" required />
        </span>
      </label>
      <label
        >Id <span class="muted">(used in folder names, can't be changed later)</span>
        <input
          class="mono"
          bind:value={fSlug}
          oninput={onSlugInput}
          placeholder="filled in from the name"
          disabled={fAdopt && existing !== null}
        />
      </label>
      {#if existing}
        <div class="setting">
          <label class="check">
            <input type="checkbox" bind:checked={fAdopt} onchange={onAdoptChange} />
            Use the existing <code>{folderName(existing.path)}</code> folder
          </label>
          <button
            class="info-btn"
            type="button"
            aria-label="About the existing folder"
            aria-expanded={existingInfo}
            onclick={() => (existingInfo = !existingInfo)}>i</button
          >
        </div>
        <p class="muted hint">
          Another tool already made this folder. Its chats and settings carry over{existing.signed_in
            ? ", and it's already signed in"
            : ""}.
        </p>
        {#if existingInfo}
          <p class="muted hint">
            The profile's id becomes <code>{existing.slug}</code> and Claude opens with
            <code class="wrap">{existing.path}</code>. Deleting the profile later with its data also deletes this folder.
          </p>
        {/if}
      {/if}
      <div class="field">Color <ColorPicker bind:value={fColor} /></div>
      <label
        >Copy MCP servers from
        <select bind:value={fCopy}>
          <option value="">nothing (start empty)</option>
          {#each others as r (slugOf(r.target))}
            <option value={slugOf(r.target)}>{nameOf(r.target)}</option>
          {/each}
        </select>
      </label>
      {#if fError}<p class="warn">{fError}</p>{/if}
    </form>
    {#snippet actions()}
      <button onclick={() => (dialog = null)}>Cancel</button>
      <button class="primary" type="submit" form="create"
        >{fAdopt && existing?.signed_in ? "Create" : "Create and sign in"}</button
      >
    {/snippet}
  </Modal>
{:else if dialog?.kind === "edit"}
  <Modal title="Edit profile" onclose={() => (dialog = null)}>
    <form id="edit" onsubmit={submitEdit}>
      <label
        >Name
        <span class="named">
          <span class="dot c-{fColor || 'default'}" aria-hidden="true"></span>
          <input bind:value={fName} required />
        </span>
      </label>
      <div class="field">Color <ColorPicker bind:value={fColor} /></div>
      <label
        >Account note <span class="muted">(optional, to tell accounts apart)</span>
        <input bind:value={fNote} maxlength="80" placeholder="e.g. me@company.com" />
      </label>
      <p class="muted">Renaming keeps the sign-in and data, only the display name changes.</p>
      {#if fError}<p class="warn">{fError}</p>{/if}
    </form>
    {#snippet actions()}
      <button onclick={() => (dialog = null)}>Cancel</button>
      <button class="primary" type="submit" form="edit">Save</button>
    {/snippet}
  </Modal>
{:else if dialog?.kind === "delete"}
  {@const name = nameOf(dialog.row.target)}
  <Modal title={`Delete “${name}”?`} onclose={() => (dialog = null)}>
    <p>This removes the profile's sign-in, settings and local data:</p>
    <p class="mono path">{dialog.row.data_dir}</p>
    {#if dialog.row.running.length}
      <p class="warn">It is running. Quit it first.</p>
    {/if}
    <label class="check"><input type="checkbox" bind:checked={fPurge} /> Delete permanently (skip the trash)</label>
    {#if fPurge}
      <label>Type <b>{name}</b> to confirm <input bind:value={fConfirm} /></label>
    {/if}
    {#if fError}<p class="warn">{fError}</p>{/if}
    {#snippet actions()}
      <button onclick={() => (dialog = null)}>Cancel</button>
      <button
        class="danger"
        disabled={dialog?.kind === "delete" && (dialog.row.running.length > 0 || (fPurge && fConfirm !== name))}
        onclick={submitDelete}>{fPurge ? "Delete permanently" : "Move to trash"}</button
      >
    {/snippet}
  </Modal>
{:else if dialog?.kind === "signin"}
  <SignIn
    ident={dialog.ident}
    name={dialog.name}
    note={dialog.note}
    onclose={() => {
      dialog = null;
      refresh();
    }}
  />
{:else if dialog?.kind === "settings" && settings}
  {@const s = settings}
  <Modal title="Settings" onclose={() => (dialog = null)}>
    {@render setting(
      "tray",
      s.tray,
      `Show profiles in the ${s.tray_place}`,
      `Open any profile from the ${s.tray_place} with one click. Closing this window keeps the app running there, so shortcuts and colour frames keep working. Choose Quit in that menu to stop it.`,
    )}
    {@render setting(
      "shortcuts",
      s.shortcuts,
      `Keyboard shortcuts ${s.shortcut_label}1 to ${s.shortcut_label}9`,
      "Press them anywhere to open or bring forward profile 1 to 9, in the order of the list. The default profile is 1. They work while this app is running.",
    )}
    {@render setting(
      "window-frames",
      s.window_frames,
      "Show each profile's colour around its Claude windows",
      s.window_frames_supported
        ? "Draws a thin border and a name tag in the profile's colour around its Claude windows. Profiles without a colour are not framed, and frames only show while this app is running. Claude itself is not changed."
        : "Available on macOS only for now.",
      !s.window_frames_supported,
    )}
    {@render setting(
      "dock-icons",
      s.dock_icons,
      `Show each profile's colour in its ${s.dock_place} icon`,
      s.dock_info,
    )}
    {@render setting(
      "launchers",
      s.launchers,
      `Add each profile to ${s.launchers_place}`,
      s.launchers_info,
    )}
    {#snippet actions()}
      <button onclick={openDoctor}>Run diagnostics…</button>
      <button class="primary" onclick={() => (dialog = null)}>Done</button>
    {/snippet}
  </Modal>
{:else if dialog?.kind === "doctor"}
  <Modal title="Diagnostics" onclose={() => (dialog = null)}>
    {#if !dialog.checks}
      <p class="muted">Checking…</p>
    {:else}
      <ul class="checks">
        {#each dialog.checks as c}
          <li><span class="lvl {c.level}">{c.level}</span><b>{c.title}</b><br /><span class="muted">{c.detail}</span></li>
        {/each}
      </ul>
      {#if status?.instances.length}
        <h3>Running Claude windows</h3>
        <ul class="checks">
          {#each status.instances as i (i.pid)}<li>{i.label} <span class="muted">(pid {i.pid})</span></li>{/each}
        </ul>
      {/if}
    {/if}
    {#snippet actions()}<button class="primary" onclick={() => (dialog = null)}>Close</button>{/snippet}
  </Modal>
{/if}

<style>
  main {
    max-width: 760px;
    margin: 0 auto;
    padding: 24px 20px 64px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 16px;
    margin-bottom: 16px;
  }
  h1 {
    margin: 0;
    font-size: 22px;
  }
  .sub {
    margin: 4px 0 0;
  }
  .list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 8px;
  }
  .card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 10px;
  }
  .named {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .named input {
    flex: 1;
  }
  .field {
    display: grid;
    gap: 4px;
    font-size: 13px;
  }
  .dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    flex: none;
    background: var(--c, var(--muted));
  }
  .info {
    flex: 1;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .tag {
    font-weight: 400;
    font-size: 11px;
    color: var(--muted);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 0 6px;
  }
  .meta {
    display: flex;
    gap: 10px;
    font-size: 12px;
    margin-top: 3px;
    align-items: center;
    flex-wrap: wrap;
  }
  .pill {
    border-radius: 999px;
    padding: 0 7px;
    background: var(--chip);
  }
  .note {
    color: var(--text);
  }
  .pill.on {
    background: var(--ok-bg);
    color: var(--ok);
  }
  .actions {
    flex: none;
  }
  .menu {
    position: relative;
  }
  .menu summary {
    list-style: none;
    cursor: pointer;
    padding: 5px 9px;
    border-radius: 7px;
    border: 1px solid var(--border);
    user-select: none;
  }
  .menu summary::-webkit-details-marker {
    display: none;
  }
  .menu-items {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 5;
    display: grid;
    min-width: 180px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 4px;
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.2);
  }
  .menu-items button {
    border: 0;
    text-align: left;
    background: transparent;
  }
  .menu-items button:hover {
    background: var(--chip);
  }
  .banner {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
    margin-bottom: 12px;
    border-radius: 10px;
    background: var(--warn-bg);
    border: 1px solid var(--warn-border);
  }
  .banner.error {
    background: var(--err-bg);
    border-color: var(--err-border);
  }
  .empty {
    margin-top: 16px;
    text-align: center;
  }
  .toast {
    position: fixed;
    bottom: 16px;
    left: 50%;
    transform: translateX(-50%);
    background: var(--text);
    color: var(--bg);
    padding: 9px 14px;
    border-radius: 8px;
    max-width: calc(100vw - 32px);
    box-shadow: 0 6px 20px rgb(0 0 0 / 0.25);
  }
  .toast.error {
    background: var(--err);
    color: white;
  }
  form {
    display: grid;
    gap: 12px;
  }
  label {
    display: grid;
    gap: 4px;
    font-size: 13px;
  }
  label.check {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 10px 0;
  }
  .setting {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 18px;
  }
  .setting label.check {
    margin: 0;
  }
  kbd {
    font: 500 11px/1 ui-monospace, SFMono-Regular, Menlo, monospace;
    color: var(--muted);
    border: 1px solid var(--border);
    border-bottom-width: 2px;
    border-radius: 5px;
    padding: 2px 5px;
  }
  .info-btn {
    width: 20px;
    height: 20px;
    padding: 0;
    border-radius: 50%;
    font: italic 600 12px/1 Georgia, serif;
    color: var(--muted);
  }
  .info-btn[aria-expanded="true"] {
    color: var(--text);
    border-color: var(--text);
  }
  .hint {
    margin: 6px 0 0 26px;
    font-size: 12px;
    max-width: 560px;
  }
  .wrap {
    word-break: break-all;
  }
  .path {
    font-size: 12px;
    word-break: break-all;
    background: var(--chip);
    padding: 6px 8px;
    border-radius: 6px;
  }
  .checks {
    list-style: none;
    padding: 0;
    display: grid;
    gap: 10px;
    font-size: 13px;
  }
  .lvl {
    display: inline-block;
    min-width: 40px;
    margin-right: 8px;
    font-size: 11px;
    text-transform: uppercase;
    font-weight: 700;
  }
  .lvl.ok {
    color: var(--ok);
  }
  .lvl.warn {
    color: var(--warn);
  }
  .lvl.fail {
    color: var(--err);
  }
  h3 {
    font-size: 14px;
    margin: 16px 0 8px;
  }
</style>
