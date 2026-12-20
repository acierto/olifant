# Olifant

A standalone desktop Postgres client written in Rust. Website: <https://acierto.github.io/olifant/>. Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). See `docs/architecture.md` for the design and
`docs/design/ui-screens.html` for the UI prototype. Planning lives in `openspec/`.

Milestone 1 (connect and browse) is in this repository: connection profiles with keychain storage,
direct and Cloud SQL connections, and the schema tree.

## Layout

| Crate | What it does |
| --- | --- |
| `olifant-connect` | Profiles, secrets, TLS, the dialers (direct, Cloud SQL). The only crate that opens sockets. |
| `olifant-engine` | The core's runtime. Commands in, events out. |
| `olifant-catalog` | Reads and caches the Postgres system catalogs, fuzzy quick open. |
| `olifant-app` | The GPUI app. All UI code lives here. |

## Build and run

The UI toolkit (GPUI) needs a nightly Rust, so `rust-toolchain.toml` pins one; `rustup` installs it on
the first `cargo` call. The three core crates also build on stable.

```sh
cargo build --workspace
cargo run -p olifant-app          # starts the app
cargo +stable check -p olifant-connect -p olifant-catalog -p olifant-engine
```

On Linux install GPUI's build dependencies first (see `.github/workflows/ci.yml`).

## Test

Tests that need no database:

```sh
cargo test --workspace
```

Tests against real Postgres 14 and 18 (plain and TLS) in Docker. Needs Docker with Compose:

```sh
./scripts/fixture-up.sh                      # starts the fixtures on ports 55432, 55433 (TLS), 55414
cargo test --workspace --all-features
./scripts/fixture-down.sh
```

The fixtures hold a small schema (`docker/initdb/01-fixture.sql`): several schemas, a partitioned table,
views, functions, a foreign table, a role with limited rights, and a second database. The user is
`olifant`, password `olifant`.

One test talks to the real OS keychain and is ignored by default:

```sh
cargo test -p olifant-connect --test profiles -- --ignored
```

Cloud SQL cannot be tested in CI. It needs a real instance and Google credentials
(`gcloud auth application-default login`); see `openspec/changes/olifant-connect-and-browse/notes.md`.

## Debug-build hooks

For scripted runs that must not touch your real profiles or keychain (debug builds only):

| Variable | Effect |
| --- | --- |
| `OLIFANT_PROFILES` | Path of the profile file to use. |
| `OLIFANT_DEV_PASSWORD` | Password used when none is typed or remembered. |
| `OLIFANT_DEV_AUTOCONNECT` | Name of a profile to connect to at start-up. |
| `OLIFANT_DEV_EXPAND` | Comma-separated tree labels to open in order after connecting. |

Profiles are stored in the OS config directory (`profiles.toml`); passwords only ever go to the OS keychain.

## Licence

MIT. See [LICENSE](LICENSE).
