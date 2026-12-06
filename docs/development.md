# Development

Project conventions, including the Git flow and Rust rules, are in
[AGENTS.md](../AGENTS.md). Open pull requests against `develop`.

## Setup and checks

The Rust toolchain is pinned in [rust-toolchain.toml](../rust-toolchain.toml).
Tests use [cargo-nextest](https://nexte.st/).

```bash
git config core.hooksPath .githooks
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --locked --workspace
```

CI also runs `shellcheck` on the installer and packaging scripts, and
`bash tools/test-install.sh`.

## Workspace layout

| Path | Contents |
| --- | --- |
| `apps/toly` | Command-line application. |
| `crates/toly-core` | Domain model, cooldown tracking and account selection. |
| `crates/toly-macros` | Derive macro used by the domain types. |
| `crates/toly-mascot` | The armadillo mascot: sprites, colours, animation and the widget the dashboard draws. |
| `crates/toly-providers` | Provider adapters, their optional capabilities, and Linux profile isolation. |
| `crates/toly-store` | Configuration, state and XDG paths. |
| `crates/toly-usage` | Reading how much of each account's plan is left. |
| `tools` | Packaging, installer tests and asset generators. |
| `tools/mascot-preview` | Developer-only preview of the mascot, never shipped. See [AGENTS.md](../AGENTS.md#mascot-preview) to run it. |

## Screen snapshots

Whole dashboard screens are compared with the text files in
`apps/toly/src/tui/snapshots/`. After an intended change, rewrite them and
review the difference:

```bash
UPDATE_SNAPSHOTS=1 cargo nextest run --locked -p toly snapshots
```

## Documentation

User documentation lives in [docs](README.md). Check flags against the `--help`
output of a binary built from your branch, and mark behaviour that is not in the
latest release as **Unreleased**. At release time, remove those marks and update
the version in the [documentation index](README.md#versions).

The README animation is generated, not edited by hand. It needs Python 3 and
`ffmpeg`:

```bash
tools/generate-mascot-gif.py
```

## CI

CI runs for pushes to `develop` and `main` and for pull requests against them.
A draft pull request skips its jobs; marking it ready runs them. GitHub counts a
skipped job as a passed required check, so before merging, wait until the run that
started when the pull request became ready has finished. A branch pushed without a
pull request runs nothing.

## Releases

After promoting `develop` to `main` through a pull request, tag the release
commit. The tag must match the workspace version in `Cargo.toml`, and the lockfile
must be up to date. The tag workflow reruns CI, builds and smoke-tests Linux
binaries for x86_64 and ARM64, then publishes both archives with their SHA-256
checksums to GitHub Releases.

## Release and telemetry server

The `toly-server` crate serves the release mirror and the Toly quota
dashboard. For a local run, set writable data paths and a loopback bind address.

```sh
TOLY_SERVER_BIND=127.0.0.1:3000 TOLY_MIRROR_DATA=/tmp/toly-releases \
  TOLY_TELEMETRY_DB=/tmp/toly-telemetry.db cargo run --locked -p toly-server
```

The landing page is at `/` and the quota dashboard is at `/quota`. Telemetry uses `POST /v1/samples`,
`GET /v1/report.json`, and `GET /v1/weights.json`. The installer and release
publishing routes use the existing `TOLY_MIRROR_PUBLIC_URL` and
`TOLY_MIRROR_TOKEN` settings. `GET /health` is the shared health endpoint.

Build and publish the multi-stage image from a workstation or CI runner.
Run these commands from the repository root after signing in to Docker Hub.

```sh
image="lucasbrt/toly-server:$(git rev-parse --short=12 HEAD)"
git archive HEAD | docker build --platform linux/amd64 \
  --file apps/toly-server/Dockerfile --tag "$image" -
docker push "$image"
```

Configure Dokploy's Docker image provider with the pushed image digest.
Route traffic to port 3000 and mount persistent storage at `/data`. The
runtime image serves releases from `/data/releases` and quota samples from
`/data/toly-metrics.db`. On startup, if `/data/toly-metrics.db` does not exist
and a legacy `/data/carcara.db` is present, the server runs a SQLite
`PRAGMA wal_checkpoint(TRUNCATE)` and renames it to `/data/toly-metrics.db`
automatically. Before upgrading an existing Dokploy deployment, take a backup
copy of `/data/carcara.db` and remove any explicit `TOLY_TELEMETRY_DB=/data/carcara.db`
override so the new default path takes effect.

Uploads are anonymous: a request without an `Authorization` header is accepted.
`TOLY_TELEMETRY_UPLOAD_TOKEN` is optional. When it is set, uploads that present
the matching token (the client's
[token file](configuration.md#top-level-keys)) are stored as authenticated, and a
wrong token is refused. Authenticated and anonymous samples both count in the
report and the downloadable weights; the flag is kept as provenance only,
because a token shipped with an open-source client cannot stay secret.

Each client IP may add 1,000 accepted samples per day
(`TOLY_RATE_LIMIT_SAMPLES_PER_DAY`). Duplicates and rejected samples do not
count; the rest are reported in the upload response's `over_daily_limit` field,
and clients send them again later. Requests are also limited per minute
(`TOLY_RATE_LIMIT_SAMPLES_PER_MIN`, `TOLY_RATE_LIMIT_REPORT_PER_MIN`).

The API caches reports for 60 seconds and uses up to the latest 1,000 eligible
samples per report. Uploads cannot grow the database past 10,000 sample rows.
At capacity, new rows are counted in the upload response's `at_capacity` field.
Existing rows remain available for review or archiving. Window names are
stored in canonical form (`5h`, `weekly`, `weekly-<model>` for Claude's
per-model weeks), and existing rows are renamed at startup.
