<script lang="ts">
  import { onMount } from 'svelte';
  import type { WireJunction } from './feed';
  import { etaText } from './format';

  // The queue comes from the push feed (slice 11): the panel reads what the feed
  // holds for this junction and makes no request of its own. A 1 s local refresh
  // re-reads it and moves the countdown.
  let {
    junctionId,
    junction,
    trafficIntensity,
    simNow,
    onclose
  }: {
    junctionId: string;
    junction: () => WireJunction | undefined;
    trafficIntensity: number | null;
    simNow: () => number;
    onclose?: () => void;
  } = $props();

  let queue = $state<WireJunction | undefined>(undefined);
  let nowMs = $state(0);

  function refresh() {
    const j = junction();
    // Copy: the feed mutates its own objects in place.
    queue = j ? { ...j, queue: j.queue.map((e) => ({ ...e })) } : undefined;
    nowMs = simNow();
  }

  onMount(() => {
    refresh();
    const t = setInterval(refresh, 1000);
    return () => clearInterval(t);
  });

  const isPhantom = (entrant: string) => entrant.startsWith('phantom:');
</script>

<aside class="overlay panel">
  <button class="close" onclick={() => onclose?.()} aria-label="close">×</button>
  <div class="title">JUNCTION QUEUE</div>
  <h2>{junctionId}</h2>
  <div class="muted">
    traffic intensity {trafficIntensity ?? '—'}{queue?.paused ? ' · paused' : ''}
  </div>
  {#if !queue || queue.queue.length === 0}
    <div class="muted empty">no transits queued</div>
  {:else}
    <ol class="rows">
      {#each queue.queue as e (e.entrant)}
        <li class:phantom={isPhantom(e.entrant)}>
          <span class="pos">#{e.position}</span>
          <span class="who">{isPhantom(e.entrant) ? '(phantom)' : e.entrant}</span>
          <span class="eta muted"
            >{Number.isFinite(e.forecast_transit_us)
              ? etaText(e.forecast_transit_us / 1000, nowMs)
              : '—'}</span
          >
        </li>
      {/each}
    </ol>
  {/if}
</aside>

<style>
  .panel {
    top: 12px;
    right: 12px;
    width: 280px;
    max-height: 70vh;
    display: flex;
    flex-direction: column;
  }
  .close {
    position: absolute;
    top: 6px;
    right: 8px;
    background: none;
    border: none;
    color: var(--muted);
    font-size: 18px;
    cursor: pointer;
    line-height: 1;
  }
  h2 {
    margin: 2px 0 6px;
    font-size: 15px;
    word-break: break-word;
  }
  .rows {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    overflow-y: auto;
  }
  .rows li {
    display: grid;
    grid-template-columns: auto 1fr auto;
    gap: 8px;
    align-items: baseline;
    padding: 1px 0;
  }
  .pos {
    color: #ff9d4d;
  }
  .who {
    color: #ffb3b3;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .phantom .who {
    color: var(--muted);
  }
  .empty {
    padding: 6px 0;
  }
</style>
