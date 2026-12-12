<script lang="ts">
  // The §12.2 meters, live (`p`): what one frame costs, what evaluating the ships
  // costs, how many are known and drawn, and what the feed is sending. The same
  // numbers are posted to POST /dev/ui-metrics every 10 s, where the engine
  // exports them as hvsim_ui_* beside its own meters.
  import { percentile, type FeedFleet } from './fleet';

  let { fleet, tick }: { fleet: FeedFleet; tick: number } = $props();

  let now = $state(0);
  let lastBytes = 0;
  let lastAt = 0;
  let rate = $state(0);
  $effect(() => {
    const t = setInterval(() => {
      const at = performance.now();
      const m = fleet.feed.meters;
      if (lastAt) rate = ((m.bytes - lastBytes) * 1000) / (at - lastAt);
      lastBytes = m.bytes;
      lastAt = at;
      now = at;
    }, 1000);
    return () => clearInterval(t);
  });

  const kb = (b: number) =>
    b >= 1e6 ? `${(b / 1e6).toFixed(2)} MB` : `${(b / 1e3).toFixed(1)} kB`;
  const rows = $derived.by(() => {
    void tick;
    void now;
    const m = fleet.meter;
    const f = fleet.feed.meters;
    return [
      [
        'frame p50 / p95',
        `${percentile(m.recent, 50).toFixed(2)} / ${percentile(m.recent, 95).toFixed(2)} ms`
      ],
      [
        'eval p50 / p95',
        `${percentile(m.recentEval, 50).toFixed(2)} / ${percentile(m.recentEval, 95).toFixed(2)} ms`
      ],
      ['ships known / drawn', `${fleet.feed.state.ships.size} / ${m.drawn}`],
      ['feed', f.connected ? 'connected' : 'reconnecting'],
      ['feed received', `${kb(f.bytes)} · ${f.messages} msgs`],
      ['feed rate', `${(rate / 1e3).toFixed(2)} kB/s`],
      ['last snapshot', kb(f.lastSnapshotBytes)],
      ['snapshots / reconnects', `${f.snapshots} / ${f.reconnects}`],
      ['log_seq', String(fleet.feed.state.logSeq)]
    ];
  });
</script>

<aside class="overlay meters">
  <div class="title">METERS <span class="muted">(p)</span></div>
  <table>
    <tbody>
      {#each rows as [k, v] (k)}
        <tr><td class="muted">{k}</td><td>{v}</td></tr>
      {/each}
    </tbody>
  </table>
</aside>

<style>
  .meters {
    bottom: 64px;
    left: 50%;
    transform: translateX(-50%);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    min-width: 260px;
  }
  .title {
    font-weight: 600;
    letter-spacing: 0.08em;
    margin-bottom: 4px;
  }
  td {
    padding: 0 6px 0 0;
    white-space: nowrap;
  }
</style>
