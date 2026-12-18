# Tasks

## 1. Plan crate (pure)

- [x] 1.1 Create `olifant-plan`: parse `EXPLAIN (FORMAT JSON)` output into a node tree, and verify with saved plans from Postgres 14 and 18
- [x] 1.2 Compute self time, share, estimate error and buffers per node, and verify against hand-computed values for loops and nested children
- [x] 1.3 Raise the four warnings, and verify each with a plan that triggers it and one that does not

## 2. Session engine

- [x] 2.1 Split scripts into statements (`pg_query`), and verify dollar-quoted bodies, quoted semicolons, comments and the statement under a cursor offset
- [x] 2.2 Add console sessions to `olifant-engine` (open, close, run, results as events), and verify two consoles keep separate `SET` state
- [x] 2.3 Decode values into a typed `Value` with a text fallback, and verify a table covering integers, numeric, text, bool, dates and times, interval, uuid, json, arrays, bytea, NULL versus empty string and an unknown type
- [x] 2.4 Page results with portals (500 rows, fetch more, fetch all, close, idle timeout), and verify with a 100000-row query that rows arrive in order and the transaction ends on close
- [x] 2.5 Cancel a running statement through a cancel request, and verify `pg_sleep(60)` stops within 5 seconds and the session still works
- [x] 2.6 Add auto-commit and manual transaction modes with commit and rollback, and verify a rolled-back insert is gone
- [x] 2.7 Stream notices to events, and verify a `RAISE NOTICE` reaches the output
- [x] 2.8 Enforce read-only and production rules in the engine, and verify a read-only profile refuses `DELETE` without sending it
- [x] 2.9 Save statement history locally with search, and verify persistence across restart and a text search

## 3. Editing core

- [x] 3.1 Create `olifant-edit`: detect the row key (primary key, then unique non-null index) and verify a table with a key, a unique index only, and neither
- [x] 3.2 Build the change set (edit, insert, delete, revert) with SQL preview and typed parameters, and verify generated statements and that no value is spliced into text
- [x] 3.3 Implement guarded submit in one transaction with the one-row check and `RETURNING` read-back, and verify success, a concurrent change rolling everything back, and server-assigned defaults appearing
- [x] 3.4 Decide editability of a query result from the reported source table and columns, and verify a single-table result with its key is editable and a join is not
- [x] 3.5 Read table pages with server-side `ORDER BY` and a `WHERE` filter, and verify ordering across pages and an invalid filter error

## 4. DDL

- [x] 4.1 Use the server's definition functions for views, materialized views, functions, procedures, indexes, constraints and triggers, and verify each against the fixture
- [x] 4.2 Generate table DDL (columns, defaults, identity, generated, not null, constraints, indexes, comments, partitioning) and verify a round trip into a scratch database on Postgres 14 and 18 compares equal
- [x] 4.3 Generate DDL for sequences, types (enum, composite, domain), foreign tables and policies, and verify with round trips

## 5. App: console and grid

- [x] 5.1 Add console tabs with the SQL editor (highlighting), run current, run selection, run all and cancel, and verify by driving the window on macOS
- [x] 5.2 Add the results grid (virtualized, paged, NULL styling, row count "500+", fetch all, value viewer for JSON and long text) and verify a 1000000-row result scrolls and pages in the window
- [ ] 5.3 Add the output panel, transaction controls with the in-transaction marker, history panel and the production marker, and verify in the window
- [ ] 5.4 Add table view tabs opened from the tree with sort, filter, pending-change marking, SQL preview, revert, submit and confirmation, and verify an edit, an insert, a delete and a concurrent-change rejection in the window
- [ ] 5.5 Add DDL tabs with Open in console from the tree, and verify for a table, a view and a function
- [ ] 5.6 Add Explain and Explain analyze with the tree-table plan view, node details and raw tabs, and verify in the window with a seq-scan query and a data-changing statement

## 6. Release

- [ ] 6.1 Update the README and `notes.md`, run the whole test suite on the fixtures, rebuild the macOS package and verify the app launches and runs a query
