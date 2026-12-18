# Proposal

## Why

Milestone 1 (`olifant-connect-and-browse`) only connects and browses. Version 1 of Olifant must also run queries, edit table data, show DDL and show EXPLAIN plans (`docs/architecture.md`, "Goals and scope"). Without them the app cannot be used for daily work, so this change completes the four things version 1 must do, on macOS first.

## What Changes

- Add a query console: an SQL editor with highlighting, one database session per console tab, run statement under the cursor, selection or whole script, cancel, paged results grid, value rendering, notices output, auto-commit and manual transaction mode, statement history.
- Add table data viewing and editing: opening a table shows an editable grid with server-side sort and filter, pending changes held in a change set, an SQL preview, and a guarded submit that rolls back unless every change hits exactly one row.
- Add DDL viewing for every object kind in the tree, in a read-only tab with "Open in console".
- Add EXPLAIN plans: Explain and Explain analyze, a plan model with self time, share, estimate error, buffers and warnings, a tree-table view and raw views.
- Add the production-profile safeguards (marker in every tab, confirmation before submit and before running data-changing statements).
- Add the `olifant-edit` and `olifant-plan` crates; extend `olifant-engine` with sessions.

Not in this change: SQL intelligence through the Postgres Language Server (milestone 3, needs a bundled binary), Cloud SQL instance browser, export to files beyond CSV copy, live activity and lock views, graph view of plans, Linux and Windows packaging.

## Capabilities

### New Capabilities
- `query-console`: running SQL in console tabs with sessions, paging, cancel, transactions and history.
- `data-editing`: viewing a table or an eligible result as an editable grid and applying changes safely.
- `ddl-viewer`: generating and showing DDL for catalog objects.
- `explain-plans`: running EXPLAIN and presenting the plan with computed hints.

### Modified Capabilities

None. The specs of `olifant-connect-and-browse` are not changed.

## Impact

- New crates `olifant-edit` and `olifant-plan`; `olifant-engine` gains session commands and events; `olifant-catalog` gains DDL generation; `olifant-app` gains the console, grid, table view, DDL tab and plan view.
- New dependencies: `pg_query` (libpg_query) for statement splitting, `rust_decimal`, `serde_json`.
- Tests run against the existing Docker fixtures (Postgres 14 and 18).
