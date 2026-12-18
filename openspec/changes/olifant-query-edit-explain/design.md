# Design

## Context

Builds on `olifant-connect-and-browse`: profiles, dialers, `olifant-engine` (Tokio runtime, command handle, event channel), `olifant-catalog`, the GPUI app. The architecture is in `docs/architecture.md` ("Query execution and results", "Editing table data", "EXPLAIN plans", "Schema browsing and DDL"). The UI only talks to the engine.

## Decisions

- **Sessions in the engine.** `Engine` gains `open_console(profile)`, `run(console, statements)`, `cancel(console)`, `fetch_more`, `commit`/`rollback`, `close_console`. A console owns one `tokio_postgres::Client` plus a cancel token; events carry a console id. The cancel request goes through the same dialer.
- **Statement splitting with `pg_query`** (libpg_query bindings), as the architecture states. If it does not build on a platform, fall back to a hand-written splitter that understands quotes, dollar quotes and comments, and record the limitation.
- **Paging with portals.** A paged `SELECT` is run with `bind` + `execute(max_rows=500)` inside a transaction held until the result closes; in auto-commit mode the engine opens an implicit transaction for the portal and ends it on close or after an idle timeout.
- **Values.** `Value` enum in the engine; decoded through a `FromSql` implementation per type; unknown types fall back to a text cast (`col::text`) by selecting through a wrapping query only when the column OID has no decoder, otherwise via the text-format result.
- **Editing in `olifant-edit`.** A pure crate: `ChangeSet`, key detection from catalog data, SQL generation with typed parameters, and the guarded-submit algorithm expressed against a small trait so it is testable without a UI. Source-column detection uses the table OID and column number Postgres reports for each result column.
- **DDL in `olifant-catalog`.** `pg_get_*def` functions where they exist; table, sequence, type and policy DDL assembled from catalog rows. Verified by round-trip tests (generate, recreate in a scratch database, compare catalogs).
- **Plans in `olifant-plan`.** Pure crate: JSON string in, model out, tested with saved plans from Postgres 14 and 18.
- **UI.** The GPUI Kit code editor for SQL, its virtualized `Table` for grids, tabs for consoles, table views, DDL and plans. All GPUI code stays in `olifant-app`.
- **Order of work.** Core crates first with tests against the Docker fixtures, then UI, so each layer is verified before the next depends on it.

## Risks / Trade-offs

- The editor may lack features a SQL console wants (multiple cursors). Accepted for now; noted in the notes file if hit.
- Portal paging holds a transaction open. Mitigated with an idle timeout and a visible marker.
- Generated table DDL can be subtly wrong. Mitigated with round-trip tests and by preferring server functions.
- Large work packages: each task group is verified before the next starts.

## Open Questions

None blocking. Language-server intelligence is deferred to its own change.
