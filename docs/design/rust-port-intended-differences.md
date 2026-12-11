# Rust port — intended differences from the Python engine

The Rust engine (`crates/`) is held to the Python engine by the golden-state
dump (`engine/tests/golden/parity.json`) and, from slice 10, by a shadow run
beside the deployed Python service. This file is the list of places where the
two are **meant** to differ. The shadow comparison reads it: a difference listed
here is reported, not failed. A difference that is not listed is a port bug
until shown otherwise.

Add an entry in the same change that introduces the difference, with the slice
that made it and the ruling that accepted it.

| # | Where | Python | Rust | Since | Ruling |
|---|---|---|---|---|---|
| 1 | Junction queue depth | per-ship phantom draw | junction-owned arrival process (spec §6.6) | slice 9 | spec 043; golden marks it `intended-break` |
| 2 | Junction fairness | filing-order reservation calendar | comm-range arrival order (spec §6.2) | slice 9 | spec 043; golden marks it `intended-break` |
| 3 | A moon whose artifact row precedes its parent's | skipped (row-order loop in `body_positions`) | placed (parent-chain walk in hv-universe) | slice 7 (sprint 051) | overseer, korg:5307 comment 5536 — correctness fix; no such moon in the artifact as of contract 0.9.0 |
| 4 | `inter_system_distance` (frame method) | rounded to 3 dp inside the universe layer | unrounded in hv-universe; rounding belongs at the API boundary | slice 7 (sprint 051) | overseer, korg:5307 comment 5536 — carried to korg:5317, which must round at the boundary so the wire value matches |

## Not differences

- **Float results.** On kai every golden float is bit-exact. The parity test
  allows relative 1e-12 only for a host whose libm differs in the last bit.
- **wasm32 (the UI).** hv-core's trig and `ln` come from Rust's own libm there,
  so the browser may differ from the server in the last bit. The rule, from the
  same ruling (carried to korg:5318): **the client never originates a draw or a
  committed value**; anything that must match the server exactly is sent by the
  server.
