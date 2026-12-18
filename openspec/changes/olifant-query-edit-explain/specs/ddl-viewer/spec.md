# Spec Delta

## Purpose

Defines generating and showing DDL text for catalog objects.

## ADDED Requirements

### Requirement: DDL for every object kind
The system SHALL show DDL for tables, views, materialized views, foreign tables, sequences, functions, procedures, types, indexes, constraints, triggers and policies, using the server's own definition functions where Postgres provides them.

#### Scenario: View
- **WHEN** the user opens the DDL of a view
- **THEN** a `CREATE VIEW` statement with the server's query text is shown

#### Scenario: Function
- **WHEN** the user opens the DDL of a function
- **THEN** its full `CREATE FUNCTION` definition is shown

### Requirement: Table DDL
The system SHALL generate table DDL with columns, types, defaults, identity and generated columns, not-null, constraints, indexes, comments and partitioning, and SHALL produce DDL that recreates the table when run.

#### Scenario: Round trip
- **WHEN** DDL generated for each fixture table is run in an empty database
- **THEN** the recreated tables have the same columns, constraints and indexes

### Requirement: Read-only tab
The system SHALL show DDL in a read-only tab with an action that opens the text in a console.

#### Scenario: Open in console
- **WHEN** the user chooses Open in console
- **THEN** a console tab opens holding the DDL text
