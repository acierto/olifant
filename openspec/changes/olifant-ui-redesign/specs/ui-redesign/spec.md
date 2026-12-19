# Spec Delta

## Purpose

Defines the visible behaviour of Olifant, as fixed by `docs/design/ui-implementation-spec.md`. That document is the full authority for sizes, colours, states and texts; the requirements here name the behaviour that must be true.

## ADDED Requirements

### Requirement: Tokens and fonts
The system SHALL take every colour, size and font from the spec's token tables in a light and a dark theme, bundle Inter and JetBrains Mono, remember the theme across restarts, and show no black button or toolkit default colour.

#### Scenario: Theme survives restart
- **WHEN** the user switches to dark and restarts the app
- **THEN** the app opens in dark

### Requirement: App shell
The system SHALL show a title bar with a connection-colour strip, connection switcher, search button and theme button, a 280 px Explorer with Refresh and New console, a tab strip with kind icons, colours and unsaved dots, a "Nothing open" state, and a status bar tinted with the connection colour.

#### Scenario: Close last tab
- **WHEN** the user closes the last tab
- **THEN** the content area shows "Nothing open" with New console and Search buttons

### Requirement: Start page and Connections dialog
The system SHALL open on the start page with the connection list, row states (Connecting, confirm delete, duplicate, edit), filter, Cloud SQL card, Jump back in and shortcuts, and SHALL create, edit, test and switch connections in one Connections dialog with Direct and Cloud SQL forms, colour swatches and the three option checkboxes.

#### Scenario: Delete confirmation
- **WHEN** the user clicks Delete on a row
- **THEN** the row asks "Delete this connection?" with Delete and Cancel inside the row

### Requirement: Explorer tree and menus
The system SHALL show server, Databases, Roles, schemas, grouped objects and Extensions under each database with live counts, open the right tab on click, and offer a menu on right-click, on the hover three-dot button and on overview table rows, with the contents the spec lists for each kind.

#### Scenario: Column click
- **WHEN** the user clicks a column
- **THEN** its table's tab opens on Structure

### Requirement: Rename and Drop
The system SHALL show the exact statement in Rename and Drop dialogs, enforce their confirmation rules, run them (through a second connection for the database in use), and then update the tree, tabs, overviews, counts, History and status bar.

#### Scenario: Drop a schema holding objects
- **WHEN** the user opens Drop on a schema that holds objects
- **THEN** the Drop button stays disabled until the name is typed and the cascade box is ticked

### Requirement: Console
The system SHALL provide the console toolbar (Run, Explain, Format, commit mode, transaction controls, line count), a syntax-coloured editor with line numbers, and Result, Messages and History views.

#### Scenario: Format
- **WHEN** the user clicks Format
- **THEN** the statement has lowercase keywords and each main clause on its own line

### Requirement: Table tab
The system SHALL open one tab per object holding Data, Structure and DDL, with filter, three-step sort, select-then-edit cells, edit marks, a review panel, read-only banners and empty states, and DDL only for objects without columns.

#### Scenario: Review
- **WHEN** the user clicks Review and submit
- **THEN** a panel under the toolbar shows the formatted statements and Submit runs them in one transaction

### Requirement: Plan tab
The system SHALL show execution time, planning time and node count, at most one finding with a fix button, the plan table without a Loops column, and a node details panel, in Tree and Text views.

#### Scenario: Stale statistics
- **WHEN** estimates are off by ten times or more
- **THEN** one finding offers Run ANALYZE, and afterwards turns into the success banner

### Requirement: Overview pages
The system SHALL give the server, each database and each schema an overview with header, four tiles and tables fed by real catalog data, a Connect banner for an unconnected database, a kind filter on schemas, and an empty-schema card.

#### Scenario: Unconnected database
- **WHEN** the user opens a database the window has no connection to
- **THEN** only Size and Connections tiles show with the Connect banner

### Requirement: Search palette and shortcuts
The system SHALL open a search and commands palette with ⌘K or the title bar button, and SHALL make every shortcut the interface displays work.

#### Scenario: Palette
- **WHEN** the user presses ⌘K and types a table name
- **THEN** matching objects and commands are listed and Enter opens the highlighted one

### Requirement: Listed bugs
The system SHALL read "In database <name> · owner <role>" on the schema overview, place Extensions under each database, and load Roles and Extensions with real counts.

#### Scenario: Roles count
- **WHEN** the server overview opens
- **THEN** Roles shows the real number of roles
