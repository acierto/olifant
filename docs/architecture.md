# Postgres viewer: technical architecture

Dec 18, 2026 · @Bogdan

## Goals and scope

Olifant is a standalone desktop Postgres client written in Rust. It matches the daily JetBrains database workflow for Postgres, and goes further on Cloud SQL and Postgres-specific tooling.

**Version 1 must do four things well, on macOS, Linux and Windows:**

- Query console with a results grid
- Editing table data
- Schema browsing and DDL
- EXPLAIN plans

**Where it should beat JetBrains:**

- Cloud SQL login with IAM, with no proxy process and no driver setup
- A browser of Cloud SQL instances in a Google Cloud project
- Start-up time and memory use
- Postgres-only depth after version 1: live activity, locks, slow-query statistics

**Out of scope for version 1:**

- Databases other than Postgres
- Refactoring across a schema, such as renaming a column everywhere
- Schema comparison and migration generation
- A PL/pgSQL debugger
- Team features such as shared queries or sync

**Design rules:**

- The core knows nothing about the UI, so the UI toolkit can be replaced.
- Postgres only. No abstraction layer over SQL dialects.
- The tool shows every statement that changes data before it runs.
- Database and network work never runs on the UI thread.

## Architecture overview

The app has two layers. The UI sends commands down and gets events back, and never touches a connection.

*Diagram: The UI talks only to the core, and one crate owns every connection (architecture · UI layer, core crates, 4 outside systems)*

`olifant-connect` is the only crate that opens sockets, reads credentials or talks to Google. The language server reaches a Cloud SQL database through a loopback bridge that `olifant-connect` provides.

## Workspace and crates

Olifant’s code is one Cargo workspace: six small crates with no UI code, and one app crate that holds everything GPUI.

| Crate | Owns | Builds on |
| --- | --- | --- |
| `olifant-connect` | Connection profiles, authentication, the Cloud SQL dialer, secrets | Tokio, rustls, Google’s Cloud SQL Admin client, the OS keychain |
| `olifant-engine` | Sessions, running and cancelling queries, result paging, transactions | `olifant-connect`, `tokio-postgres` |
| `olifant-catalog` | Reading the system catalogs, caching them, generating DDL | `olifant-engine` |
| `olifant-edit` | Pending row changes and the SQL they turn into | `olifant-engine`, `olifant-catalog` |
| `olifant-plan` | Parsing and analysing EXPLAIN output | Nothing. Pure data in, pure data out |
| `olifant-intel` | Starting and talking to the Postgres Language Server | `olifant-connect` |
| `olifant-app` | Windows, panels, editor, grids, key bindings | All of the above, plus GPUI Kit |

**How the UI and the core talk**

- The core runs on its own Tokio runtime, because `tokio-postgres` needs one and GPUI schedules its own tasks.
- The UI sends commands through a handle, such as run this SQL in session 3. The core answers with events on a channel: a page of rows, a notice, query finished, catalog updated.
- The UI never holds a database connection. It holds ids for sessions and results.

This split means the core can be tested headless against a real Postgres in Docker. It also means a command-line tool or a later Zed extension can reuse the core unchanged.

## Connections and Cloud SQL

Every connection ends as the same thing: an encrypted byte stream that `tokio-postgres` speaks the Postgres protocol over. A connection profile only decides how that stream is opened and how the user logs in.

| Mode | How the stream opens | Login |
| --- | --- | --- |
| Direct | TCP to the host on port 5432, TLS according to the profile’s SSL mode | Password or client certificate |
| Cloud SQL, native | Built-in connector: short-lived certificate from the Cloud SQL Admin API, then mutual TLS to the instance’s server-side proxy on port 3307 | IAM with no password, or a database password |
| Cloud SQL, manual IAM | Direct TLS to the instance address | IAM email as user, OAuth access token as password |
| Local proxy | TCP to a `cloud-sql-proxy` the user already runs | Whatever the proxy is set up for |

An SSH tunnel mode comes after version 1.

**The native Cloud SQL connector, step by step**

1. Load Google credentials from Application Default Credentials, the file that `gcloud auth application-default login` writes. A profile can point at a service-account key instead.
2. Ask the Cloud SQL Admin API for the instance’s connect settings: its IP addresses and server CA certificate.
3. Generate an RSA key pair in memory and ask the Admin API to sign a client certificate for it. [Google’s proxy documentation](https://docs.cloud.google.com/sql/docs/postgres/sql-proxy) says these certificates expire in about an hour.
4. Open TLS 1.3 to port 3307 with that certificate, and verify the server against the instance CA.
5. Hand the stream to `tokio-postgres`, which runs the normal Postgres start-up inside it.
6. Renew the certificate before it expires. Open connections keep running.

**IAM login.** With automatic IAM database authentication the profile stores only the user name, and the connector supplies the token. [Google’s login guide](https://docs.cloud.google.com/sql/docs/postgres/iam-logins) gives the name format: the full email for a person, and the email without `.gserviceaccount.com` for a service account.

**Build or reuse.** The community crate [`cloud-sql-connector`](https://docs.rs/cloud-sql-connector/0.3.0) already implements steps 2 to 4. It is young, still at 0.x versions, and its documentation does not state IAM database authentication or Windows support. The plan is to use it behind our own `Dialer` trait. If it falls short, the same trait gets a second implementation on Google’s official [`google-cloud-sql-v1`](https://lib.rs/crates/google-cloud-sql-v1) client, which is labelled stable.

**Limits that come from Cloud SQL itself**

- A connector does not create a network path. [Google’s connector overview](https://docs.cloud.google.com/sql/docs/postgres/language-connectors) is explicit on this, so an instance with only a private IP still needs a VPN or bastion. The profile has an IP type setting: public, private or Private Service Connect.
- The same page says connectors cannot be used with IAM database authentication when the organisation enforces context-aware access.
- The Cloud SQL Admin API must be enabled in the project, and the user needs the Cloud SQL Client role, plus Cloud SQL Instance User for IAM login.

**Instance browser.** The Admin API lists the instances in a project. The user types a project id, picks an instance, and gets a pre-filled profile.

**Secrets**

- Profiles live in a plain file in the OS config directory and never contain passwords.
- Passwords go to the OS keychain: macOS Keychain, Windows Credential Manager, or the Secret Service on Linux.
- Access tokens and certificate keys stay in memory only.

## Query execution and results

A query console owns one database session, results arrive in pages of 500 rows, and any running statement can be cancelled.

**Sessions**

- Each console tab has its own connection, so `SET`, temporary tables and open transactions behave as they do in `psql`.
- Catalog reads and the data editor use a separate background connection per profile. The schema tree never waits behind a slow query.
- Each console is in auto-commit mode or manual mode. Manual mode shows Commit and Rollback buttons and a clear in-transaction marker.

**Running a script**

- The editor text is split into statements with the real Postgres parser, `libpg_query`. Dollar-quoted function bodies and semicolons inside strings split correctly.
- The user runs the statement under the cursor, the selection, or the whole script. Each statement that returns rows gets its own result tab.
- Notices and `RAISE` messages stream into an output panel next to the results.

**Paging**

- The first page is 500 rows. Further pages load as the user scrolls.
- Paging uses a Postgres portal: the server keeps the query open and hands out rows on request.
- A portal lives only inside a transaction. A paged result therefore holds a transaction open until every row is read, the result is closed, or an idle timeout passes.
- The row count shows as “500+” until the end is reached. Fetch all is one click.

**Cancel and timeouts**

- Postgres cancels a statement through a second, short connection that carries a cancel key. For Cloud SQL that connection goes through the same dialer.
- Each console has an optional statement timeout.

**Values**

- Rows decode into the tool’s own `Value` type: null, booleans, integers, exact decimals, text, bytes, dates and times, intervals, UUID, JSON, arrays and ranges.
- Types without a decoder, such as PostGIS geometry or pgvector, are requested in text form. Postgres can print every type as text.
- The grid shows NULL differently from an empty string, opens JSON and long text in a side viewer, and shows timestamps in the session time zone.

**Memory, export and history**

- The grid draws only visible rows. Loaded rows stay in memory up to a configurable cap.
- Export to CSV, JSON or SQL inserts streams from the server to the file and does not pass through the grid.
- Every executed statement is saved locally with its time, duration, row count and profile, and is searchable.

## Schema browsing and DDL

The schema tree is built by reading the Postgres system catalogs directly. It loads one schema at a time and caches the result per connection.

**What the tree shows**

- Server level: databases, roles, extensions
- Per schema: tables, views, materialized views, foreign tables, sequences, functions and procedures, types
- Per table: columns, keys, indexes, constraints, triggers, row-level security policies, and partitions nested under their parent

**Loading and refresh**

- On connect the tree loads databases and schema names only.
- Expanding a schema runs one batch of catalog queries for that schema.
- `pg_catalog` and `information_schema` are hidden unless the user turns them on.
- Any node can be refreshed by hand. The tree also refreshes after a console runs a statement that changes structure, such as `CREATE` or `ALTER`.
- A Postgres connection is bound to one database. Opening a second database in the tree opens a second connection.
- Quick open finds any loaded object by fuzzy name.

**Where DDL comes from**

| Object | Source |
| --- | --- |
| Views, materialized views | `pg_get_viewdef` |
| Functions, procedures | `pg_get_functiondef` |
| Indexes | `pg_get_indexdef` |
| Constraints | `pg_get_constraintdef` |
| Triggers | `pg_get_triggerdef` |
| Tables, sequences, types, policies | Assembled by the tool from catalog rows |

Table DDL is the one large piece of original work here. It has to produce columns, defaults, identity and generated columns, constraints, indexes, comments and partitioning, and it has to work on every supported Postgres version.

DDL opens in a read-only editor tab with an Open in console action. In version 1, structure changes are made by writing SQL. A visual table editor comes later.

## Editing table data

Edits collect in the grid as pending changes, are shown as SQL before anything runs, and apply in one transaction that rolls back unless every change hits exactly one row.

**When a grid is editable**

- A table opened from the tree is editable.
- A query result is editable when all its columns come from one table and include that table’s key. Postgres reports the source table and column of every result column, so the tool checks this without parsing the SQL.
- Any other result is read-only, and the grid says why.

**Identifying a row**

- The primary key, or failing that a unique index on non-null columns.
- A table with neither is read-only by default. The user can opt in to matching on all column values, still guarded by the one-row check below.

**Pending changes**

- Edited cells, new rows and deleted rows are marked in the grid and held in a change set. Nothing is sent yet.
- The user can set a cell to NULL or to its default, paste a block of cells, and revert a cell, a row or everything.
- A preview shows the exact statements that will run.
- Values travel as typed parameters. They are never spliced into SQL text.

**Submitting**

1. Begin a transaction.
2. Run one parameterised `INSERT`, `UPDATE` or `DELETE` per change. The `WHERE` clause of an update holds the key and the original values of the edited columns, which catches a row someone else changed in the meantime.
3. Check that each update and delete affected exactly one row. If not, roll back everything and flag the row.
4. Read the new row back with `RETURNING`, so defaults, generated columns and trigger effects appear in the grid.
5. Commit.

**Sorting and filtering.** In a table view, clicking a column header changes the `ORDER BY` on the server, and the filter bar takes a `WHERE` expression. Sorting a paged result on the client would give wrong answers.

**Safety.** A profile can be marked read-only or production. A production profile carries a coloured marker in every tab and asks for confirmation before a submit.

## SQL intelligence

Completion, diagnostics, hover and formatting come from the open-source [Postgres Language Server](https://pg-language-server.com/latest/), run as a child process and spoken to over the Language Server Protocol.

**What it provides.** Its site lists autocompletion and hover, syntax diagnostics, type checking, formatting, migration and database linting, and PL/pgSQL support. It is built on `libpg_query`, Postgres’ own parser, and is MIT licensed.

**How it plugs in**

- The GPUI Kit code editor already speaks LSP for diagnostics, completion and hover. `olifant-intel` starts one server per connected database and wires it to that database’s console editors.
- The server needs its own database connection to learn the schema. Its [getting started guide](https://pg-language-server.com/latest/getting_started/) shows the settings: host, port, user name, password and database.
- The server cannot dial a Cloud SQL instance itself. For those profiles the tool opens a listener on 127.0.0.1 that forwards through the tool’s own dialer, and points the server at that port.
- The server has a setting to run without a connection. The editor then still gets syntax errors and formatting.

**Why a child process**

- LSP is the server’s public interface. The project also contains Rust crates and a WebAssembly build, but its README does not say the crates are meant for embedding.
- A crash in the server cannot take the app down. The tool restarts it.
- Running it in-process stays an option if latency turns out to matter.

**What the tool adds itself**

- Jump from an identifier in the editor to its DDL or its node in the tree, resolved through `olifant-catalog`.
- Snippets and a history-aware suggestion list.

The server binary ships inside the app bundle, pinned to a tested version per platform.

## EXPLAIN plans

The plan view runs `EXPLAIN` with JSON output, turns it into a tree, and points at the nodes where the time goes and where the planner’s row estimates are wrong.

**Two modes**

- **Explain** runs `EXPLAIN (FORMAT JSON)`. The statement does not execute. The view shows the plan and its cost estimates.
- **Explain analyze** runs `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`. The statement executes and is measured.
- For a statement that changes data, analyze runs inside a transaction that is rolled back, after a confirmation. Side effects outside the transaction, such as consumed sequence values, are not undone, and the confirmation says so.

**What `olifant-plan` computes for each node**

- Self time: the node’s own time across all its loops, minus its children
- Share of the total run time
- Estimate error: planned rows against actual rows, as a ratio
- Buffers hit and read

**Warnings it raises**

- A sequential scan that throws away most of the rows it reads
- A sort or hash that spilled to disk
- A nested loop with a very high loop count
- A row estimate off by more than ten times

**How it is shown**

- A tree table with one row per plan node: self time, a share bar, actual and planned rows, loops and buffers.
- Selecting a node shows all its raw properties and highlights the table or alias in the SQL.
- A graph view of the same tree, with line thickness by row count.
- Tabs for the raw text and raw JSON.

`olifant-plan` takes a JSON string and returns a model. It is tested against a saved set of plans from each supported Postgres version.

## Platform notes

One codebase targets macOS, Linux and Windows. The [GPUI Kit README](https://github.com/longbridge/gpui-component) states support for all three, and the differences below are confined to `olifant-connect` and packaging.

| Concern | macOS | Linux | Windows |
| --- | --- | --- | --- |
| Windowing | Native | Wayland and X11, both enabled in the build | Native |
| Password storage | Keychain | Secret Service, such as GNOME Keyring or KWallet | Credential Manager |
| Google credentials file | `~/.config/gcloud/` | `~/.config/gcloud/` | `%APPDATA%\gcloud\` |
| Settings directory | `~/Library/Application Support/` | `$XDG_CONFIG_HOME` | `%APPDATA%` |
| Package | Signed, notarised `.dmg` | AppImage and `.deb` | Signed installer |
| Main modifier key | Cmd | Ctrl | Ctrl |

- On a Linux system with no Secret Service running, the tool asks for the password at connect time and stores nothing.
- Continuous integration builds the app and runs the core tests on all three systems from the first commit.
- Two dependencies need an early check on Windows: the Cloud SQL connector crate, and a Postgres Language Server binary.

## Milestones

The build runs in six milestones. The first one proves the two riskiest choices, GPUI and the Cloud SQL connection, before any feature work depends on them.

1. **Connect and browse.** Workspace and CI on three systems, connection profiles with keychain storage, direct and native Cloud SQL modes, the schema tree.

   Done when the app connects to a Cloud SQL instance with IAM login on all three systems and shows its tables.
2. **Query console.** Editor with highlighting, statement splitting, run and cancel, the paged results grid, value rendering, output panel, history.

   Done when a million-row result scrolls smoothly and a long query cancels cleanly.
3. **SQL intelligence.** Language server start and restart, completion, diagnostics, hover, formatting, the loopback bridge for Cloud SQL.

   Done when completion offers the columns of a table in a Cloud SQL database.
4. **Data editing.** Table view with server-side sort and filter, pending changes, SQL preview, guarded submit.

   Done when a concurrent change is caught and rolled back, and a table without a key stays read-only.
5. **DDL and EXPLAIN.** DDL for every object kind, the plan parser, the plan tree view.

   Done when generated table DDL recreates the test schemas exactly and plans render for every supported Postgres version.
6. **Beyond JetBrains.** Cloud SQL instance browser, export, live activity and lock views, slow-query statistics.

Milestone 1 ends with a decision. If GPUI or the connector crate has failed its check, the UI moves to Tauri or the connector is written in-house, and the other crates stay as they are.

## Risks and open questions

The largest risk is the UI foundation: GPUI is pre-1.0, and the editor is half of the product. Every risk below has a fallback that leaves the core crates untouched.

| Risk | Why it matters | Response |
| --- | --- | --- |
| GPUI changes its API between releases. Its [crate documentation](https://docs.rs/gpui) says so. | An upgrade can cost days | Pin versions, upgrade deliberately between milestones, keep all GPUI code in `olifant-app` |
| The GPUI Kit editor may lack features a SQL console needs, such as multiple cursors | The editor is half the experience | Check in milestone 2. Contribute upstream, or move the UI to Tauri with Monaco |
| The Cloud SQL connector crate is young | IAM login and Windows support are unverified | `Dialer` trait, with an in-house implementation on Google’s client as the second option |
| Paged results hold a transaction open | A long-open transaction keeps locks and holds back vacuum | Idle timeout, a visible marker, one-click fetch all |
| Generated table DDL can be subtly wrong | Wrong DDL is worse than none | Round-trip tests: generate, recreate, compare catalogs |
| The language server takes its password from a config file | A secret on disk | See the open question below |

**Open questions**

- [ ] What is the oldest Postgres version to support?
- [ ] How does the language server get a password without it touching disk?
- [ ] Do private-IP Cloud SQL instances need an SSH or IAP tunnel in version 1?
- [ ] Should paged results keep a transaction open, or re-run the query with a limit?
- [x] Is the project open source, and under which licence? Yes, MIT (`LICENSE`).

## Several connections in one window

The Explorer lists every saved connection, like the data sources of an IDE. A connected one shows
its tree; the others are one line, and a click connects. `Screen::Connected` holds the active
connection, which every view reads; the rest wait in `AppView::parked`. Using a row of another
connection swaps it in (`view/multi.rs`), and an engine event for a parked connection is handled
with that connection swapped in for the moment, so consoles keep running in the background.
Opening a connection never closes another; Disconnect closes only the one it is used on. A failed
attempt leaves a "!" on the connection's line with the full message in a hover card.

## Several databases at once

Cmd/Ctrl-click adds a database row of the Explorer to a selection and shift-click selects the range
from the last click (`view/multi_db.rs`). Two or more selected databases open one overview tab
(`selection`) with their size, sessions, creation time and last activity side by side, and the
right-click menu and the page's button offer one drop for all of them. The drop runs one
`drop database` statement per database, in order, on the database the window is on (that one is
left out), with `with (force)` when the box is ticked, and stops at the first error.

Postgres does not record when a database was created or last used. Olifant shows the time of the
database's `PG_VERSION` file as the creation time (needs `pg_read_server_files` or superuser; empty
on managed services) and the latest session activity from `pg_stat_activity` as "last active"
(empty when nobody is connected).

## Dropping objects

A drop is confirmed with one OK click; nothing is typed (decision of 2026-12-21, overriding the
"type the name" rule of the design board). The dialog still names the object, warns that it cannot
be undone and shows the statement. The box that closes open connections or drops what is inside a
schema starts ticked.
