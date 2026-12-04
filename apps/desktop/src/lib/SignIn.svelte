<script lang="ts">
  // The safe sign-in flow: confirm closing other windows → open only this
  // profile → wait for sign-in → reopen. Same core steps as `cpm login`.
  import { onDestroy, onMount } from "svelte";
  import Modal from "./Modal.svelte";
  import { api, errText, type InstanceRow, type SignInResult } from "./api";

  let {
    ident,
    name,
    note = null,
    onclose,
  }: {
    ident: string;
    name: string;
    /** Current account note, or null when this profile can't have one (the default). */
    note?: string | null;
    onclose: () => void;
  } = $props();

  type Step = "loading" | "confirm" | "closing" | "waiting" | "done" | "error";
  let step: Step = $state("loading");
  let blockers: InstanceRow[] = $state([]);
  let slug = $state("");
  let result: SignInResult | null = $state(null);
  let error = $state("");
  // svelte-ignore state_referenced_locally
  let noteText = $state(note ?? "");
  let noteError = $state("");
  let timer: ReturnType<typeof setInterval> | undefined;

  onMount(async () => {
    try {
      blockers = await api.signInBlockers(ident);
      if (blockers.length === 0) await begin();
      else step = "confirm";
    } catch (e) {
      fail(e);
    }
  });

  onDestroy(() => clearInterval(timer));

  function fail(e: unknown) {
    clearInterval(timer);
    error = errText(e);
    step = "error";
  }

  async function begin() {
    step = "closing";
    try {
      slug = await api.signInBegin(ident);
      step = "waiting";
      timer = setInterval(poll, 1500);
    } catch (e) {
      fail(e);
    }
  }

  async function poll() {
    try {
      if (await api.signInPoll(slug)) await finish(false);
    } catch (e) {
      fail(e);
    }
  }

  async function finish(confirmed: boolean) {
    clearInterval(timer);
    try {
      result = await api.signInFinish(slug, confirmed);
      step = "done";
    } catch (e) {
      fail(e);
    }
  }

  // Saves the note (if it changed) and closes.
  async function done() {
    if (note !== null && result?.signed_in && noteText.trim() !== note) {
      try {
        await api.setNote(slug || ident, noteText.trim() || null);
      } catch (e) {
        noteError = errText(e);
        return;
      }
    }
    onclose();
  }

  async function cancel() {
    clearInterval(timer);
    if (step === "waiting" && slug) {
      try {
        await api.signInCancel(slug);
      } catch {
        /* closing anyway */
      }
    }
    onclose();
  }
</script>

<Modal title={`Sign in: ${name}`} onclose={cancel}>
  {#if step === "loading"}
    <p class="muted">Checking open Claude windows…</p>
  {:else if step === "confirm"}
    <p>To sign in, <b>{name}</b> needs to be the only Claude open for a moment. These will close now:</p>
    <ul>
      {#each blockers as b (b.pid)}<li>{b.label}</li>{/each}
    </ul>
    <p class="muted">They open again by themselves once you're signed in.</p>
  {:else if step === "closing"}
    <p class="muted">Opening {name}…</p>
  {:else if step === "waiting"}
    <p>Sign in to the account you want for <b>{name}</b> in the Claude window that just opened.</p>
    <p class="muted waiting"><span class="spinner"></span> Waiting for sign-in to finish…</p>
  {:else if step === "done" && result}
    {#if result.signed_in}
      <p>✅ <b>{name}</b> is signed in.</p>
      {#if note !== null}
        <label class="note"
          >Account note <span class="muted">(optional, to tell accounts apart)</span>
          <input bind:value={noteText} maxlength="80" placeholder="e.g. me@company.com" />
        </label>
        {#if noteError}<p class="warn">{noteError}</p>{/if}
      {/if}
    {:else}
      <p>Claude didn't report a sign-in for <b>{name}</b>. Try again, or open it and check.</p>
    {/if}
    {#if result.reopened.length}<p class="muted">Opened again: {result.reopened.join(", ")}</p>{/if}
    {#each result.reopen_errors as err}<p class="warn">Could not reopen {err}</p>{/each}
    {#if result.same_account_as.length}
      <p class="warn">
        This is the same account as {result.same_account_as.join(", ")}. If you meant a different account, sign out
        in this profile and sign in again.
      </p>
    {/if}
  {:else if step === "error"}
    <p class="warn">{error}</p>
  {/if}

  {#snippet actions()}
    {#if step === "confirm"}
      <button onclick={cancel}>Cancel</button>
      <button class="primary" onclick={begin}>Close them and continue</button>
    {:else if step === "waiting"}
      <button onclick={cancel}>Cancel</button>
      <button class="primary" onclick={() => finish(true)}>I'm signed in</button>
    {:else if step === "done"}
      <button class="primary" onclick={done}>Done</button>
    {:else if step === "error"}
      <button class="primary" onclick={onclose}>Close</button>
    {/if}
  {/snippet}
</Modal>

<style>
  ul {
    margin: 8px 0;
    padding-left: 20px;
  }
  .note {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 10px;
  }
  .waiting {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid var(--border);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
