# Design

## Context

Greenfield repo. The full architecture is in `docs/architecture.md` and the UI prototype in `docs/design/ui-screens.html`; this document covers only what milestone 1 builds. See proposal.md for motivation.

Constraints from the architecture doc: the core knows nothing about the UI; `olifant-connect` is the only crate that opens sockets, reads credentials or talks to Google; database and network work never runs on the UI thread; macOS, Linux and Windows from the first commit.

## Goals / Non-Goals

**Goals:**
- A workspace where the UI toolkit can be swapped without touching core crates.
- A Cloud SQL IAM connection that works on all three systems, to settle the GPUI and connector decisions.
- A schema tree that stays responsive on large databases.

**Non-Goals:**
- Query execution, paging, editing, DDL text generation, plans, language server.
- Manual IAM, local proxy and SSH tunnel modes (the `Dialer` trait leaves room for them).
- Postgres versions below the one chosen in the open question below.

## Decisions

**Crates.** Milestone 1 creates `olifant-connect`, `olifant-engine`, `olifant-catalog`, `olifant-app`. `olifant-engine` is included now because the catalog and the app need sessions and a command and event handle. Alternative of creating all seven crates up front was rejected: empty crates add noise.

**Dialer trait.** `olifant-connect` exposes `Dialer`, returning an encrypted byte stream that `tokio-postgres` runs the Postgres protocol over. Implementations: `DirectDialer`, and `CloudSqlDialer` built on the community `cloud-sql-connector` crate. Alternative: depend on the crate directly, rejected because the crate is 0.x and unverified for IAM and Windows. Fallback: a second `CloudSqlDialer` on Google's `google-cloud-sql-v1` client.

**Core runtime and UI bridge.** The core runs on its own Tokio runtime. The UI holds a handle that sends commands and receives events on a channel, and holds only ids for sessions, never connections. GPUI and Tokio schedulers stay separate.

**Secrets.** Profiles are a TOML file in the OS config directory with a schema version field. Passwords go through a keychain crate (`keyring`) behind a small trait so tests use an in-memory fake. Tokens and certificate keys stay in memory only.

**Catalog loading.** `olifant-catalog` reads `pg_catalog` directly, one batched set of queries per schema, on a dedicated background connection per profile and database. Results are cached in a map keyed by connection and node. Quick open searches the cache with a fuzzy matcher. Alternative of `information_schema`, rejected: it hides Postgres-specific objects and is slower.

**Testing.** Core crates are tested headless against Postgres in Docker (`testcontainers` or a compose file). CI matrix: macOS, Linux, Windows build plus unit tests; Docker integration tests on Linux only. Cloud SQL is verified manually against a real instance, because it cannot run in CI without credentials.

**Milestone gate.** The last task group records whether GPUI and the connector passed on all three systems and either confirms the stack or names the fallback.

## Risks / Trade-offs

- GPUI API churn → pin versions, keep all GPUI code in `olifant-app`.
- Connector crate lacks IAM or Windows support → `Dialer` trait plus the Google-client fallback; check on Windows early.
- Windows and Linux Cloud SQL checks need machines and a test instance → use the Windows Arm64 VM described in the user's global instructions for Windows runs; Linux via the existing Linux VM.
- Docker integration tests are not run on macOS and Windows CI → accepted, since the code is platform-neutral except `olifant-connect`.
- Linux without Secret Service → prompt at connect time, store nothing.

## Open Questions

- Oldest supported Postgres version: affects catalog queries only; milestone 1 targets Postgres 14 and later and the catalog queries will be version-gated, so changing it later costs little.
- Open source and licence: does not change behavior; decide before the first public release.
