# Benchmark quota refresh

Run the opt-in benchmark with one or both registered accounts. It uses the same
profile setup and quota transports as `toly probe` and leaves toly's saved quota
and telemetry state untouched.

```bash
TOLY_BENCH_CODEX_ACCOUNT=codex-work \
TOLY_BENCH_OPENCODE_ACCOUNT=opencode-work \
cargo test --locked -p toly-usage --lib quota_refresh_benchmark -- --ignored --nocapture
```

`TOLY_BENCH_SAMPLES` defaults to five paired samples and accepts 2–30.
`TOLY_BENCH_INTERVAL_SECONDS` inserts up to 120 seconds between Codex pairs.
Use an interval if a quota reset or ordinary activity in another session is
expected during the measurement. The benchmark itself only reads quotas.

- **Codex.** Compare new app-server processes end to end with individual quota
  requests sent over one already initialized app-server. Each warm result is
  followed by a fresh reference reading. Unchanged fresh snapshots cannot
  establish whether the reused process sees a quota change.
- **OpenCode.** Compare `auth list` and `models` sequentially and in parallel,
  alternating which order runs first. Compare the parsed connection lists and
  sorted model listings, and time a full normal quota read separately. A match
  on one profile establishes equivalence only for that sample.

The report shows median and range, snapshot comparisons and how often OpenCode
returned measured integration quota. It omits raw provider replies.

## First sample

One configured account per provider, three pairs each, on one machine
(2026-12-12).

| Measurement | Median | Range |
| --- | ---: | ---: |
| Codex fresh process | 638 ms | 593–874 ms |
| Codex reused process | 470 ms | 460–1,000 ms |
| OpenCode auth and models in sequence | 252 ms | 252–780 ms |
| OpenCode auth and models in parallel | 152 ms | 126–227 ms |
| OpenCode full quota read | 258 ms | 257–285 ms |

Codex returned matching quota readings in one of three pairs. The fresh
reference changed twice, and the pairs were taken in succession. The sample
cannot distinguish a cached reply from a change between the two reads.

OpenCode returned matching connection lists and model catalogs in all three
pairs. The full reads returned no measured integration quota, so the sample
covers catalog and connection discovery only.
