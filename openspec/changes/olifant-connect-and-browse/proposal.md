# Proposal

## Why

Olifant is a new standalone Rust desktop Postgres client (see `docs/architecture.md`). Milestone 1 proves the two riskiest choices, GPUI as the UI toolkit and a native Cloud SQL connection with IAM login, before any feature work depends on them. The repo is empty, so this change also lays the workspace and CI the later milestones build on.

## What Changes

- Create the Cargo workspace: `olifant-connect`, `olifant-engine`, `olifant-catalog` and the `olifant-app` GPUI app. `olifant-edit`, `olifant-plan` and `olifant-intel` are left for their milestones.
- Add CI that builds the app and runs the core tests on macOS, Linux and Windows from the first commit.
- Add connection profiles: stored in a plain file in the OS config directory, passwords in the OS keychain, optional read-only and production markers.
- Add two connection modes: direct (TCP and TLS, password) and Cloud SQL native (built-in connector, IAM login or database password), behind a `Dialer` trait.
- Add the schema tree: databases and schema names on connect, one schema loaded on expand, cached per connection, refreshable, with the object kinds listed in the architecture doc.
- Add a headless integration test setup against a real Postgres in Docker.
- Record the end-of-milestone decision: if GPUI or the Cloud SQL connector crate fails its check, the UI moves to Tauri or the connector is written in-house.

Not in this change: query console, data editing, DDL generation, EXPLAIN, SQL intelligence, Cloud SQL instance browser, manual IAM and local proxy modes, SSH tunnels.

## Capabilities

### New Capabilities
- `connection-profiles`: creating, editing, listing and deleting connection profiles, with secrets kept in the OS keychain and never in the profile file.
- `database-connections`: opening a Postgres connection from a profile in direct or Cloud SQL native mode, and reporting connection errors.
- `schema-browser`: browsing databases, schemas and their objects in a lazily loaded, cached, refreshable tree.

### Modified Capabilities

None. The project has no existing specs.

## Impact

- New code: the whole Cargo workspace, CI configuration, Docker-based test fixtures.
- New dependencies: GPUI and GPUI Kit, Tokio, `tokio-postgres`, rustls, the `cloud-sql-connector` crate (fallback `google-cloud-sql-v1`), an OS keychain crate.
- External systems: Cloud SQL Admin API, Google Application Default Credentials, OS keychains.
- Needs a Cloud SQL test instance with IAM login to meet the milestone's acceptance condition.
