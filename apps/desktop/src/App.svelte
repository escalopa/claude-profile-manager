<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import Modal from "./lib/Modal.svelte";
  import SignIn from "./lib/SignIn.svelte";
  import ColorPicker from "./lib/ColorPicker.svelte";
  import {
    api,
    errText,
    nameOf,
    slugOf,
    type Check,
    type ProfileRow,
    type Settings,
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

  async function onNameInput() {
    if (slugEdited) return;
    const seq = ++suggestSeq;
    try {
      const s = await api.suggestSlug(fName);
      if (seq === suggestSeq && !slugEdited) fSlug = s;
    } catch {
      // Leave the field as is; create reports any real problem.
    }
  }
  function onSlugInput() {
    fSlug = fSlug.toLowerCase().replace(/[\s_]+/g, "-");
    slugEdited = fSlug !== "";
    if (!slugEdited) onNameInput();
  }

  let settings = $state<Settings | null>(null);
  let showFramesInfo = $state(false);
  let timer: ReturnType<typeof setInterval> | undefined;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  async function toggleFrames(e: Event) {
    const on = (e.currentTarget as HTMLInputElement).checked;
    try {
      settings = await api.setWindowFrames(on);
    } catch (err) {
      show(errText(err), "error");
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

  onMount(() => {
    refresh();
    timer = setInterval(refresh, 2500);
  });
  onDestroy(() => clearInterval(timer));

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
      const p = await api.create(fName, fSlug, fColor, fCopy);
      // Setting up a profile is one job: go straight on to signing it in.
      dialog = { kind: "signin", ident: p.slug, name: p.name, note: "" };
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
      <button onclick={openDoctor}>Diagnostics</button>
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
      {#each profiles as row (slugOf(row.target))}
        {@const slug = slugOf(row.target)}
        {@const running = row.running.length > 0}
        <li class="card">
          <span class="dot c-{colorOf(row)}" aria-hidden="true"></span>
          <div class="info">
            <div class="name">
              {nameOf(row.target)}
              {#if row.target.kind === "default"}<span class="tag">your normal Claude</span>{/if}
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
    {#if settings}
      <div class="setting">
        <label class="check">
          <input
            type="checkbox"
            checked={settings.window_frames && settings.window_frames_supported}
            disabled={!settings.window_frames_supported}
            onchange={toggleFrames}
          />
          Show each profile's colour around its Claude windows
        </label>
        <button
          class="info-btn"
          type="button"
          aria-label="About this setting"
          aria-expanded={showFramesInfo}
          onclick={() => (showFramesInfo = !showFramesInfo)}>i</button
        >
      </div>
      {#if showFramesInfo}
        <p class="muted hint">
          {#if settings.window_frames_supported}
            Draws a thin border and a name tag in the profile's colour around its Claude windows. Profiles without a
            colour are not framed, and frames only show while this app is running. Claude itself is not changed.
          {:else}
            Available on macOS only for now.
          {/if}
        </p>
      {/if}
    {/if}
  {/if}

  {#if toast}
    <div class="toast" class:error={toastKind === "error"} role="status">{toast}</div>
  {/if}
</main>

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
        <input class="mono" bind:value={fSlug} oninput={onSlugInput} placeholder="filled in from the name" />
      </label>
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
      <button class="primary" type="submit" form="create">Create and sign in</button>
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
