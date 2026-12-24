# Tasks

Source of truth: `docs/design/ui-implementation-spec.md` (section names below match it). Each task is verified in the running app in light and dark unless it is pure logic (unit test).

## 1. Foundations

- [ ] 1.1 Full token palette (base, object kind, data type, connection colours, scrim, shadow) in both themes; remove toolkit default colours; verify no black button in either theme
- [x] 1.2 Bundle Inter and JetBrains Mono, register them, use Inter 13 px for the interface and mono 12.5 px for data; verify by screenshot
- [x] 1.3 Persist the theme in settings and restore it at start; verify across a restart
- [ ] 1.4 Complete the icon set (server, role, extension, console, plan, export, more, hash, braces, eye, folder, chevrons, close) as 24 px line icons; verify each renders

## 2. Shared components

- [x] 2.1 `view/ui.rs`: buttons (ghost, outline, primary, danger, icon-only, disabled), segmented control, pill, card, tile, badge, bar, shortcut hint, info banner, text input with label
- [ ] 2.2 Dialog over scrim, and the menu component (header line, groups, shortcuts, disabled reason, keyboard navigation, clamped to the window)
- [ ] 2.3 Shared table style (28 px rows, header, line-soft borders, hover, right-aligned numbers, card wrapper); verify result grid and overview tables use it

## 3. App shell

- [x] 3.1 Title bar: connection-colour strip, icon, connection switcher, centred search button, theme button; start-page variant
- [x] 3.2 Explorer header (EXPLORER, Refresh, New console), 280 px width
- [x] 3.3 Tab strip: kind icon and colour, amber unsaved dot, 20 px close, active top line in kind colour, plus button, scroll active into view, neighbour activation
- [x] 3.4 "Nothing open" state with New console and Search
- [x] 3.5 Status bar tinted with the connection colour: version, host and port, last action, count, transaction state

## 4. Start page

- [x] 4.1 Layout 620 + 320 with narrow wrap, heading texts for empty and non-empty, filter by name, host, port and database
- [x] 4.2 Connection row: badge colour, address (Cloud SQL form), version, last used, Edit, Duplicate, Delete, Connect primary only on first row, name click connects
- [ ] 4.3 Row states: Connecting pill, confirm delete in row, duplicate "<name> copy" below, edit opens dialog, both empty messages
- [ ] 4.4 Cloud SQL card opens the dialog on the Cloud SQL form; Jump back in lists consoles, tables and plans and opens them; Shortcuts; footer bar

## 5. Connections dialog

- [x] 5.1 Two-pane dialog: list with colour dots and "connected", New connection row, opens from switcher, Edit, New connection and the ⌘O command
- [x] 5.2 Direct form with Certificates section; Cloud SQL form with project, instance list, database and Log in with
- [x] 5.3 Colour swatches (apply at once), Save password in keychain, Read-only, Production
- [ ] 5.4 Button row: test result text, Disconnect, Test, Cancel, Save, Connect; verify Test reports "Connected in N ms · TLS" against the fixtures

## 6. Explorer tree

- [x] 6.1 Structure: server, Databases, Roles, per database schemas and Extensions; groups only when non-empty with live counts; Materialized views, Foreign tables, Procedures, Types groups
- [x] 6.2 Row anatomy: chevron, kind icon and colour, details (count, connected, partitioned, version, column type coloured by family, key icon), group and server styling, "empty" and "not connected" lines
- [ ] 6.3 Click behaviour per kind table, chevron without tab, collapse on second click, active-tab row highlighted across the panel
- [ ] 6.4 Hover three-dot button and accent outline while the menu is open

## 7. Menus, Rename and Drop

- [x] 7.1 `olifant-catalog::admin`: rename and drop statement builders with quoting, cascade and force; unit tests for every row of the spec's statement table
- [ ] 7.2 Menu contents for every kind (Explorer, hover button, overview rows), Copy with status confirmation, Query in console, Show DDL, disabled signed-in role
- [ ] 7.3 Rename dialog: live statement, quoting note, 63 character error, disabled states, Enter and Esc, server error in red
- [x] 7.4 Drop dialog: warning text per kind, checkbox rules, typed confirmation, live statement, danger button
- [x] 7.5 Run through the engine; the database in use goes through a second connection and the window continues or reconnects
- [ ] 7.6 After success: tree, tab labels, overviews, counts, History and status bar update; tabs of dropped items close; verify on the Postgres 18 fixture
- [ ] 7.7 Replace the old connection-only rename with the same mechanism where it fits (F2 on a connection keeps working)

## 8. Console tab

- [x] 8.1 Toolbar: Run with ⌘↵ hint, Explain, Format, divider, commit mode control, transaction pill with Commit and Roll back, line count
- [ ] 8.2 Editor: line-number gutter, syntax colours from tokens, 8 line minimum, placeholder
- [x] 8.3 Format: lowercase keywords, clauses on their own lines; unit test
- [x] 8.4 Results strip with Result, Messages, History, summary, Copy and Export
- [ ] 8.5 Result grid: header with typed labels, row numbers, type colours, dimmed timestamp fractions, empty states and four hints
- [x] 8.6 Messages and History views; History records submitted edits, renames and drops; click loads the statement
- [x] 8.7 Transactions: auto-commit default, manual opens on first statement, amber dot and status bar

## 9. Table tab

- [x] 9.1 One tab per object with Data, Structure and DDL; DDL only for functions, procedures, sequences and types
- [x] 9.2 Data toolbar: filter box with hint and clear, Add row, Delete, Set NULL, pending pill, Revert, Review and submit; filter operators per the spec
- [x] 9.3 Grid: three-step sort with arrow, select then edit, Enter and Esc, empty is NULL, marks (edited, new, deleted), identity key not editable, help line, unsaved dot
- [ ] 9.4 Review panel under the toolbar with formatted statements and the one-transaction note; Submit, Keep editing; status text and History entry
- [ ] 9.5 Read-only banners (no key, view kinds) and the two empty states
- [x] 9.6 Structure view: header, Columns, Indexes (no raw SQL), Checks
- [x] 9.7 DDL view: line numbers, colours, Copy, Open in console

## 10. Plan tab

- [x] 10.1 Header numbers with coloured rules and the single finding banner with Run ANALYZE and its success state
- [x] 10.2 Plan table: Node with connectors and family markers, Self time, Share bar (orange at 30%), Rows, Estimated amber at 10x, no Loops column
- [x] 10.3 Node details panel (280 px), Tree and Text views, Copy and Open SQL

## 11. Overview pages

- [ ] 11.1 Catalog queries: sessions, connection counts, max_connections, uptime, roles with attributes and membership, encodings, per-database extensions with descriptions, largest tables, schema owner and routine counts
- [x] 11.2 Server overview: header, four tiles, Databases, Roles, Sessions tables
- [ ] 11.3 Database overview: tiles, Schemas, Largest tables, Extensions, and the unconnected-database variant with Connect banner
- [x] 11.4 Schema overview: tiles, kind filter with counts, Objects table, empty schema card; fix the "schema in schema" fact line
- [ ] 11.5 Names open items, rows have the menu, size bars scaled to the largest in the table

## 12. Search palette

- [x] 12.1 Palette panel with Objects and Commands sections, fuzzy matching, recent objects, empty message, keyboard control
- [ ] 12.2 Commands: New console, Explain, Switch theme, Connections, Disconnect with shortcuts

## 13. Shortcuts

- [ ] 13.1 Every shortcut of the spec's table works (⌘K, ⌘T, ⌘↵, ⌘E, ⌘O, ⌘⇧L, ⌘⇧D, F2, Enter, ⌘N, ⌘F, Esc handling); verify each in the app

## 14. Bugs and closing

- [ ] 14.1 Roles and Extensions load with real counts, Extensions under each database, schema fact line fixed
- [ ] 14.2 Walk the acceptance checklist in light and dark, record results and screenshots notes in `docs/design/README.md`
- [ ] 14.3 Update `docs/architecture.md` and README for new modules; full test suite on fixtures; clippy clean; commit and push

## 15. Production connections (design of 2026-12-21, spec sections "Production connections" and "Confirming a statement on production")

- [x] 15.1 The amber full-width banner and the toolbar PRODUCTION badge are removed
- [x] 15.2 A 2 px red frame around the window on a production connection; the title-bar strip is red
- [x] 15.3 "Production" tag (and "Read-only" tag) in the connection switcher; red "Production" block at the left of the status bar
- [x] 15.4 Console toolbar guard chip ("Asks before changes", "Makes changes: asks before it runs", "Read-only: this statement will not be sent")
- [x] 15.5 Run turns red "Run on production…" only while the current statement changes data or structure (parsed with the engine classifier)
- [x] 15.6 "Run this on production?" confirmation (statement, connection, auto-commit sentence); Cancel first, Esc cancels, Enter does not confirm
- [x] 15.7 Read-only: Run dimmed for a changing statement; pressing it reports "Read-only connection: the statement was not sent." in the status bar
- [x] 15.8 Table review panel: red "Submit to production", no second question
- [ ] 15.9 Check the frame, tags and dialog in the dark theme on a real window (not yet looked at)

## 16. App prototype (docs/design/app-prototype/index.html)

- [x] 16.1 Compare the clickable prototype with the app screen by screen; it matches except for the items below.
- [x] 16.2 Explorer connection rows: right-click and "…" menu with Connect, Edit connection…, Duplicate, Delete connection…; the open connection's menu gets Duplicate and Delete connection… too.
- [x] 16.3 "Delete connection" confirmation dialog (red button, note when the connection is open); it removes only the saved connection.
- [x] 16.4 Guard chip reads "Read-only session" on a read-only connection.
- [ ] 16.5 Check the new menus and dialog on a real window, light and dark.
