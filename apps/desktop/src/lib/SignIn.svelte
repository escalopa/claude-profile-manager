<script lang="ts">
  // The safe sign-in flow: confirm closing other windows → open only this
  // profile → wait for sign-in → reopen. Same core steps as `cpm login`.
  import { onDestroy, onMount } from "svelte";
  import Modal from "./Modal.svelte";
  import { api, errText, type InstanceRow, type SignInResult } from "./api";

  let { ident, name, onclose }: { ident: string; name: string; onclose: () => void } = $props();

  type Step = "loading" | "confirm" | "closing" | "waiting" | "done" | "error";
  let step: Step = $state("loading");
  let blockers: InstanceRow[] = $state([]);
  let slug = $state("");
  let result: SignInResult | null = $state(null);
  let error = $state("");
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
    <p>
      Claude's sign-in link is delivered to only <b>one</b> open Claude window. These need to close so the link
      reaches <b>{name}</b>:
    </p>
    <ul>
      {#each blockers as b (b.pid)}<li>{b.label} <span class="muted">(pid {b.pid})</span></li>{/each}
    </ul>
    <p class="muted">They reopen automatically when you're done.</p>
  {:else if step === "closing"}
    <p class="muted">Closing other windows and opening {name}…</p>
  {:else if step === "waiting"}
    <p>Sign in to the account you want for <b>{name}</b> in the Claude window that just opened.</p>
    <p class="muted waiting"><span class="spinner"></span> Waiting for sign-in to finish…</p>
  {:else if step === "done" && result}
    {#if result.signed_in}
      <p>
        ✅ <b>{name}</b> is signed in{result.account_id ? ` (account ${result.account_id.slice(0, 8)})` : ""}.
      </p>
    {:else}
      <p>Sign-in was not recorded.</p>
    {/if}
    {#if result.reopened.length}<p class="muted">Reopened: {result.reopened.join(", ")}</p>{/if}
    {#each result.reopen_errors as err}<p class="warn">Could not reopen {err}</p>{/each}
    {#if result.same_account_as.length}
      <p class="warn">
        This is the same account as {result.same_account_as.join(", ")}. If that's not intended, sign out there.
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
    {:else if step === "done" || step === "error"}
      <button class="primary" onclick={onclose}>Done</button>
    {/if}
  {/snippet}
</Modal>

<style>
  ul {
    margin: 8px 0;
    padding-left: 20px;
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
