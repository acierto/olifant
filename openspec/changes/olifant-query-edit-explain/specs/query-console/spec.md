# Spec Delta

## Purpose

Defines how users run SQL against a connected database and read the results.

## ADDED Requirements

### Requirement: Console sessions
The system SHALL give each console tab its own database connection, so session settings, temporary tables and open transactions in one tab do not affect another tab or the schema tree.

#### Scenario: Session state stays in the tab
- **WHEN** the user runs `SET search_path TO sales` in one console and `SHOW search_path` in a second console
- **THEN** the second console shows its own unchanged value

#### Scenario: Tree stays responsive
- **WHEN** a console is running a slow statement
- **THEN** the user can still expand tree nodes

### Requirement: Running statements
The system SHALL run the statement under the cursor, the selection, or the whole script, splitting text with the Postgres parser so dollar-quoted bodies and semicolons inside strings do not split a statement, and SHALL show each statement that returns rows in its own result tab.

#### Scenario: Run under cursor
- **WHEN** the cursor is inside the second of three statements and the user runs the current statement
- **THEN** only that statement runs

#### Scenario: Function body with semicolons
- **WHEN** a script contains a `CREATE FUNCTION` with a dollar-quoted body holding semicolons
- **THEN** it runs as one statement

#### Scenario: Script with two queries
- **WHEN** the user runs a script containing two `SELECT` statements
- **THEN** two result tabs appear

### Requirement: Cancel
The system SHALL let the user cancel a running statement, using a separate cancel request, and SHALL leave the session usable afterwards.

#### Scenario: Cancel a long query
- **WHEN** the user cancels `SELECT pg_sleep(60)`
- **THEN** the statement stops within a few seconds, an error states it was cancelled, and the next statement runs normally

### Requirement: Paged results
The system SHALL load the first 500 rows of a result, load further pages as the user scrolls, show the row count as "500+" until the end is reached, and offer a one-click fetch of all rows.

#### Scenario: Large result
- **WHEN** a query returns more than 500 rows
- **THEN** 500 rows show first, more load on scrolling, and the count reads "500+" until all rows are read

### Requirement: Transactions
The system SHALL support auto-commit and manual mode per console; in manual mode it SHALL show Commit and Rollback and a visible in-transaction marker.

#### Scenario: Manual mode rollback
- **WHEN** the user inserts a row in manual mode and presses Rollback
- **THEN** the row does not exist afterwards

### Requirement: Value rendering
The system SHALL decode result values into typed values and show NULL differently from an empty string, show timestamps in the session time zone, and request types without a decoder in text form.

#### Scenario: NULL and empty string
- **WHEN** a result holds NULL and an empty string
- **THEN** the grid shows them differently

#### Scenario: Unknown type
- **WHEN** a column has a type with no decoder
- **THEN** its value shows as Postgres' text form

### Requirement: Output and history
The system SHALL show server notices and `RAISE` messages in an output panel and SHALL save each executed statement locally with time, duration, row count and profile, searchable by text.

#### Scenario: Notice
- **WHEN** a statement raises a notice
- **THEN** it appears in the output panel

#### Scenario: History search
- **WHEN** the user searches history for a word in an earlier statement
- **THEN** matching statements are listed with their time and duration

### Requirement: Production safeguard
The system SHALL ask for confirmation before running a statement that changes data or structure on a production profile, and SHALL refuse such statements on a read-only profile.

#### Scenario: Read-only profile
- **WHEN** the user runs `DELETE FROM t` on a read-only profile
- **THEN** the statement is not sent and a message says the profile is read-only
