<script lang="ts">
  // The pinned-systems control (Sprint 060, korg #5362). Collapsed by default. The
  // checked systems are the ones the galaxy map names even inside a crowded zone;
  // "reset" returns to the default few (Sol and the junction hosts).
  import type { System } from './api';
  import { mapName } from './pinned';
  import { SPOT, SPOT_TEXT } from './theme';

  let {
    systems,
    pinned,
    selectedId = null,
    isDefault,
    open,
    ontoggleopen,
    ontoggle,
    onreset,
    onpick
  }: {
    systems: System[];
    pinned: Set<string>;
    selectedId?: string | null; // the system spotted on the map: its row is marked
    isDefault: boolean;
    open: boolean;
    ontoggleopen?: () => void;
    ontoggle?: (id: string) => void;
    onreset?: () => void;
    onpick?: (s: System) => void; // click a name: select it on the map
  } = $props();

  let query = $state('');
  const rows = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return systems
      .filter((s) => s.coordinates !== null)
      .map((s) => ({ s, name: mapName(s.name) }))
      .filter((r) => !q || r.name.toLowerCase().includes(q))
      .sort(
        (a, b) =>
          Number(pinned.has(b.s.id)) - Number(pinned.has(a.s.id)) || a.name.localeCompare(b.name)
      );
  });
</script>

<div class="overlay systems" style:--spot={SPOT} style:--spot-text={SPOT_TEXT}>
  <button class="head" onclick={() => ontoggleopen?.()} aria-expanded={open}>
    <span class="caret">{open ? '▾' : '▸'}</span>
    <span class="title">SYSTEMS</span>
    <span class="n">{pinned.size} pinned{isDefault ? '' : ' *'}</span>
  </button>
  {#if open}
    <div class="hint">checked systems are always named, even in a zone</div>
    <input class="find" placeholder="find system…" bind:value={query} />
    <div class="list">
      {#each rows as r (r.s.id)}
        <div class="row">
          <input
            type="checkbox"
            checked={pinned.has(r.s.id)}
            onchange={() => ontoggle?.(r.s.id)}
            aria-label={`pin ${r.name}`}
          />
          <button
            class="name"
            class:spotted={r.s.id === selectedId}
            aria-current={r.s.id === selectedId ? 'true' : undefined}
            onclick={() => onpick?.(r.s)}>{r.name}</button
          >
        </div>
      {/each}
      {#if rows.length === 0}
        <div class="muted">no match</div>
      {/if}
    </div>
    <button class="reset" disabled={isDefault} onclick={() => onreset?.()}>
      reset to default
    </button>
  {/if}
</div>

<style>
  .systems {
    width: 232px;
    padding: 6px 10px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    background: none;
    border: 0;
    padding: 2px 0;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .head .title {
    margin: 0;
    color: var(--muted);
    letter-spacing: 0.12em;
    font-size: 11px;
  }
  .caret {
    color: var(--muted);
    width: 10px;
  }
  .n {
    margin-left: auto;
    color: var(--muted);
    font-size: 11px;
  }
  .hint {
    color: var(--muted);
    font-size: 10px;
    margin: 2px 0 6px;
  }
  .find {
    width: 100%;
    background: #0d1422;
    border: 1px solid var(--panel-border);
    border-radius: 4px;
    color: var(--text);
    font: inherit;
    font-size: 12px;
    padding: 3px 6px;
  }
  .list {
    max-height: min(38vh, 320px);
    overflow-y: auto;
    margin: 6px 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 20px;
  }
  .name {
    background: none;
    border: 0;
    padding: 0;
    color: var(--text);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* The spotted system's row, and the row about to be: the map's spot green. */
  .name:hover {
    color: var(--spot-text);
  }
  .name.spotted {
    color: var(--spot);
  }
  .reset {
    width: 100%;
    background: #1d2940;
    border: 1px solid var(--panel-border);
    border-radius: 4px;
    color: var(--text);
    font: inherit;
    font-size: 11px;
    padding: 3px 6px;
    cursor: pointer;
  }
  .reset:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
