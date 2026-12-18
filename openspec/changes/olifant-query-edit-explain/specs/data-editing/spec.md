# Spec Delta

## Purpose

Defines viewing a table as a grid and changing its rows safely.

## ADDED Requirements

### Requirement: Table view
The system SHALL open a table from the tree in a grid with server-side sorting by clicking a column header and a filter bar that takes a `WHERE` expression.

#### Scenario: Sort
- **WHEN** the user clicks a column header
- **THEN** the rows are re-read from the server with a matching `ORDER BY`

#### Scenario: Filter
- **WHEN** the user enters `total > 100`
- **THEN** only matching rows are read, and an invalid expression shows the server's error

### Requirement: Editability
The system SHALL make a table grid editable when the table has a primary key or a unique index on non-null columns, and SHALL otherwise show it read-only with the reason, offering an opt-in to match on all column values.

#### Scenario: Table with a key
- **WHEN** the user opens a table with a primary key
- **THEN** cells can be edited

#### Scenario: Table without a key
- **WHEN** the user opens a table with no key
- **THEN** the grid is read-only and says why

### Requirement: Pending changes
The system SHALL hold edited cells, new rows and deleted rows as pending changes marked in the grid, and SHALL send nothing until the user submits; the user SHALL be able to set a cell to NULL or its default and revert a cell, a row or everything.

#### Scenario: Edit then revert
- **WHEN** the user edits a cell and reverts it
- **THEN** no change is pending

### Requirement: SQL preview
The system SHALL show the exact statements a submit will run before anything runs, and values SHALL travel as typed parameters, never spliced into SQL text.

#### Scenario: Preview
- **WHEN** the user edits two cells and opens the preview
- **THEN** the `UPDATE` statements for them are listed

### Requirement: Guarded submit
The system SHALL apply all changes in one transaction, match an update on the key plus the original values of the edited columns, and roll back everything and flag the row when any update or delete does not affect exactly one row; after success it SHALL show the row as read back with `RETURNING`.

#### Scenario: Concurrent change
- **WHEN** another session changes a row the user edited, and the user submits
- **THEN** nothing is applied, the row is flagged, and the user is told it changed

#### Scenario: Defaults after insert
- **WHEN** the user inserts a row and leaves a defaulted column empty
- **THEN** the row shows the value the server assigned

### Requirement: Production confirmation
The system SHALL ask for confirmation before submitting changes on a production profile and SHALL not allow submit on a read-only profile.

#### Scenario: Production submit
- **WHEN** the user submits on a production profile
- **THEN** a confirmation shows the statement count before anything runs
