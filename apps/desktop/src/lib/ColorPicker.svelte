<script lang="ts">
  import { COLORS } from "./api";

  // "" means no color.
  let { value = $bindable("") }: { value?: string } = $props();
</script>

<div class="picker" role="radiogroup" aria-label="Color">
  {#each ["", ...COLORS] as c (c)}
    <button
      type="button"
      role="radio"
      aria-checked={value === c}
      aria-label={c || "none"}
      title={c || "none"}
      class="swatch c-{c || 'default'}"
      class:none={!c}
      class:on={value === c}
      onclick={() => (value = c)}
    ></button>
  {/each}
  <span class="label" class:muted={!value}>{value || "none"}</span>
</div>

<style>
  .picker {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 4px;
  }
  .swatch {
    width: 22px;
    height: 22px;
    padding: 2px;
    border-radius: 50%;
    border: 2px solid transparent;
    background: var(--c) content-box;
    outline: none;
    cursor: pointer;
  }
  .swatch.none {
    background: linear-gradient(135deg, transparent 45%, var(--muted) 45% 55%, transparent 55%) content-box;
    box-shadow: inset 0 0 0 1px var(--muted);
  }
  .swatch.on,
  .swatch:focus-visible {
    border-color: var(--text);
  }
  .label {
    margin-left: 4px;
    text-transform: capitalize;
  }
</style>
