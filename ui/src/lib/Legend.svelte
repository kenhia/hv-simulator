<script lang="ts">
  import { SPOT } from './theme';
</script>

<div class="overlay legend" style:--spot={SPOT}>
  <div class="title">LEGEND</div>
  <div class="row"><span class="dot star"></span> system</div>
  <div class="row"><span class="dot binary"></span> binary system</div>
  <div class="row"><span class="dot host"></span> junction host</div>
  <div class="row"><span class="dot spot"></span> selected system</div>
  <div class="row"><span class="line"></span> wormhole link</div>
  <div class="row">
    <span class="zone"><span class="dot dim"></span></span> zone (click to open)
  </div>
  <div class="row"><span class="pill">4</span> ships in system</div>
</div>

<style>
  .legend {
    right: 12px;
    bottom: 12px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 2px 0;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    display: inline-block;
  }
  .star {
    background: #dfe6f0;
  }
  .binary {
    background: #9fd0ff;
  }
  .host {
    background: transparent;
    border: 1.5px solid #caa64a;
  }
  .spot {
    background: #dfe6f0;
    outline: 2px solid var(--spot);
    outline-offset: 2px;
    width: 6px;
    height: 6px;
    margin: 0 1px;
  }
  .line {
    width: 16px;
    height: 0;
    border-top: 1px solid #33476b;
    display: inline-block;
  }
  .zone {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 12px;
    border-radius: 6px;
    background: #0e1524;
    border: 1px solid #22304d;
  }
  .dim {
    width: 4px;
    height: 4px;
    background: #7c889f;
  }
  .pill {
    display: inline-block;
    min-width: 16px;
    padding: 0 4px;
    border-radius: 7px;
    background: #26324a;
    border: 1px solid #6f86ad;
    color: #dbe6f7;
    font:
      9px system-ui,
      sans-serif;
    line-height: 12px;
    text-align: center;
  }
</style>
