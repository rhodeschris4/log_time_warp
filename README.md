# logwarp

`logwarp` replays JSON Lines (JSONL) event logs as a **time‑warped simulation** and renders a live terminal dashboard. It is useful for *watching* a log file as if the events were happening in real time, but at a configurable speed.

In simple terms:
- You give it a JSONL file of timestamped events.
- It replays those events at a configurable speed (e.g. 50x).
- The terminal shows a dashboard with throughput, errors, top routes, and recent events.

The dashboard is a moving **window** over **simulated time** (default: 10s), not the entire file. “Recent events” is a scrollable view of the latest log lines.

![logwarp dashboard](docs/dashboard.png) *(optional)*

## Quick start

```bash
cargo run -- replay examples/sample.jsonl
cargo run -- replay examples/sample.jsonl --speed 10 --window 30s
cargo run -- replay examples/sample_large.jsonl --speed 50 --window 10s
cargo run -- summary examples/sample.jsonl
cat examples/sample.jsonl | cargo run -- replay -
```

Note: when reading from stdin, interactive key controls are disabled (stdin is consumed by the log stream).

## Summary

`summary` prints a non‑interactive report for a log file (useful for quick checks or CI):

```bash
cargo run -- summary examples/sample.jsonl
cargo run -- summary examples/sample.jsonl --window 10s --json
cargo run -- summary examples/sample.jsonl --highlight-list
cargo run -- summary examples/sample.jsonl --json-out ./summary.json
```

Export a replay artifact on exit:

```bash
cargo run -- replay examples/sample.jsonl --export ./replay_artifact.json
```

## Example workflow (real use case)

**Scenario:** you received a JSONL export of API logs from a 30‑minute incident window and want to replay the spike.

1) **Quick scan (summary):**

```bash
cargo run -- summary examples/sample_large.jsonl --window 10s --highlight-list
```

2) **Replay with filters (focus on errors):**

```bash
cargo run -- replay examples/sample_large.jsonl \
  --status-min 400 \
  --window 30s \
  --speed 20
```

3) **Jump between spikes:**
- Use `n` / `p` to move through detected highlights.
- Use `space` to pause, `j/k` to scroll recent events.

4) **Narrow to a route:**

```bash
cargo run -- replay examples/sample_large.jsonl \
  --route-prefix /api/items \
  --window 20s \
  --speed 10
```

## Install / Build

Supported: macOS and Linux. Windows is currently untested.

Build a release binary:

```bash
cargo build --release
```

Run the release binary:

```bash
./target/release/logwarp replay examples/sample.jsonl --speed 50 --window 10s
```

Optional install to your Cargo bin:

```bash
cargo install --path .
```

## Run

```bash
cargo run -- replay examples/sample.jsonl --speed 50 --window 10s
```

Larger dataset for stress testing:

```bash
cargo run -- replay examples/sample_large.jsonl --speed 50 --window 10s
```

## CLI

```text
logwarp replay <FILE> [--speed <FLOAT>] [--window <DURATION>] [--tz <UTC|LOCAL>] [--max-events <N>] [--follow] [--sort]
logwarp summary <FILE> [--window <DURATION>] [--tz <UTC|LOCAL>] [--sort] [--json] [--json-out <PATH>]
```

Common filters (apply to both `replay` and `summary`):
- `--kind <KIND>` (repeatable)
- `--status-min <CODE>`
- `--route-prefix <PREFIX>`
- `--grep <SUBSTRING>`

Parser options (apply to both `replay` and `summary`):
- `--format jsonl|regex` (default: `jsonl`)
- `--regex <PATTERN>` (required for `regex`)
- `--ts-format <FORMAT>` (chrono format string, for `regex`)
- `--kind-default <KIND>` (used when regex has no `kind` capture)

Advanced (replay only):
- `--lateness <DURATION>` reorder window for streaming mode (default 2s)
- `--reorder-buffer <N>` max buffered events for streaming reordering
- `--highlight-window <N>` baseline window (samples)
- `--highlight-sigma <FLOAT>` spike sensitivity (mean + sigma*std)
- `--highlight-error-min <FLOAT>` min errors/sec for error spikes
- `--highlight-cooldown <DURATION>` min time between highlights
- `--export <PATH>` write a JSON artifact on exit

Advanced (summary only):
- `--highlight-window <N>` baseline window (samples)
- `--highlight-sigma <FLOAT>` spike sensitivity (mean + sigma*std)
- `--highlight-error-min <FLOAT>` min errors/sec for error spikes
- `--highlight-cooldown <DURATION>` min time between highlights
- `--json-out <PATH>` write JSON summary to a file

Defaults:
- `--speed` = 50.0
- `--window` = 10s
- `--tz` = LOCAL

## How time‑warp replay works

- Events are ordered by timestamp (or explicitly with `--sort`).
- The replay delays based on:

  `real_sleep = (next_event_ts - current_event_ts) / speed`

- The UI updates on a regular tick and may process multiple events per tick to keep up, rather than sleeping for every single event.

Example: if events are 5s apart and `--speed 50`, it waits about **100ms** of real time between those events.

## Windowed metrics

Throughput, error count, and top routes are computed over a sliding **window of simulated time** (default: 10s). This is **not** a rolling window over wall‑clock time.

When paused, simulated time does not advance, so windowed metrics stop advancing as well.

Latency quantiles (p50/p95/p99) are computed from `ms` values in the current window.

## Using your own logs

Each line must be a JSON object with:

Required:
- `ts` — timestamp string in RFC3339 (recommended)
- `kind` — event type string (e.g. `"request"`, `"job_start"`)

Optional (used by the dashboard when present):
- `route` — string (used for top routes)
- `status` — number (errors are `>= 400`)
- `ms` — number (response time)
- `msg` — string (shown in recent events)

Example (web request):

```json
{"ts":"2024-01-01T00:00:00Z","kind":"request","route":"/","status":200,"ms":12.3,"msg":"ok"}
```

Example (non‑web job log):

```json
{"ts":"2024-01-01T00:00:05Z","kind":"job_start","msg":"reindex users"}
{"ts":"2024-01-01T00:00:12Z","kind":"job_end","status":200,"ms":7023}
```

Tip: if you have existing logs, a short script can emit JSONL with `ts` and `kind` fields. Keep it simple—one JSON object per line.

If your logs are **not JSONL**, you can use `--format regex` with named capture groups. The only required group is `ts`:

```bash
cargo run -- replay /var/log/app.log \
  --format regex \
  --regex '^\[(?P<ts>[^\]]+)\] (?P<kind>\w+) (?P<msg>.+)$' \
  --ts-format '%Y-%m-%d %H:%M:%S'
```

Example file and command:

```bash
cargo run -- replay examples/sample_regex.log \
  --format regex \
  --regex '^\[(?P<ts>[^\]]+)\] (?P<kind>\w+)(?: route=(?P<route>\S+))?(?: status=(?P<status>\d+))?(?: ms=(?P<ms>[\d.]+))?(?: msg=(?P<msg>.+))?$' \
  --ts-format '%Y-%m-%d %H:%M:%S'
```

## Performance & big files

By default (no `--sort`), `logwarp` **streams** events line‑by‑line and keeps only a small reorder buffer in memory. With `--sort`, it loads all events into memory and sorts them.

For very large files:
- Avoid `--sort` if you can pre‑sort externally.
- Consider sampling or splitting logs into smaller time ranges.
- `examples/sample_large.jsonl` is included as a stress‑test dataset.

## Controls

| Key | Action |
| --- | --- |
| `q` | Quit |
| `space` | Pause / resume |
| `+` / `-` | Speed up / down (x2 / ÷2) |
| `r` | Reset to start |
| `n` / `p` | Next / previous highlight |
| `b` | Add bookmark |
| `B` | Toggle bookmarks |
| `↑/↓` (in bookmarks) | Select bookmark |
| `enter` (in bookmarks) | Jump to bookmark |
| `d` (in bookmarks) | Delete bookmark |
| `j` / `k` or arrows | Scroll recent events |
| `PgUp` / `PgDn` | Scroll faster |
| `End` | Jump to latest |
| `h` | Toggle help |

## Limitations

- `--sort` loads all events in memory and sorts after the initial read; appended events in `--follow` mode are not re‑sorted.
- Input timestamps should be RFC3339; malformed lines are skipped and counted as parse errors.
- `--follow` relies on periodic reads at EOF; file rotation is not supported.

## Troubleshooting

- **Nothing shows up**: the file may be empty, or `ts` values are missing/unparsable.
- **Errors always zero**: `status` is missing or not numeric.
- **Routes panel empty**: `route` field is missing.
- **Weird dates (2023 vs 2024)**: you are viewing local time; use `--tz UTC` to match log timestamps.
- **Terminal looks broken after exit**: run `reset` in your shell.
