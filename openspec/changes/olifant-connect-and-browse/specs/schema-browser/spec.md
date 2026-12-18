# Spec Delta

## Purpose

Defines the tree through which users browse a connected Postgres server's databases, schemas and objects, read straight from the system catalogs.

## ADDED Requirements

### Requirement: Initial tree contents
The system SHALL show only the databases and schema names when a connection opens, and SHALL load a schema's objects only when the user expands it.

#### Scenario: Connect to a large database
- **WHEN** the user connects
- **THEN** databases and schema names appear without any schema's objects being read

#### Scenario: Expand a schema
- **WHEN** the user expands a schema
- **THEN** its objects load and are shown, and the rest of the interface stays responsive

### Requirement: Object kinds
The system SHALL show, per schema, tables, views, materialized views, foreign tables, sequences, functions, procedures and types, and per table its columns, keys, indexes, constraints, triggers, row-level security policies and partitions nested under their parent.

#### Scenario: Partitioned table
- **WHEN** a table has partitions
- **THEN** the partitions appear nested under the parent table

#### Scenario: Table details
- **WHEN** the user expands a table
- **THEN** its columns with types, keys, indexes, constraints, triggers and policies are listed

### Requirement: Server-level objects
The system SHALL show the server's databases, roles and extensions.

#### Scenario: List roles and extensions
- **WHEN** the user expands the server node
- **THEN** databases, roles and installed extensions are listed

### Requirement: System schemas hidden by default
The system SHALL hide `pg_catalog` and `information_schema` unless the user turns them on.

#### Scenario: Toggle system schemas
- **WHEN** the user enables showing system schemas
- **THEN** `pg_catalog` and `information_schema` appear in the tree

### Requirement: One database per connection
The system SHALL open a separate connection when the user opens a second database in the tree.

#### Scenario: Open another database
- **WHEN** the user expands a database other than the connected one
- **THEN** a second connection to that database opens and its schemas load

### Requirement: Caching and refresh
The system SHALL cache loaded tree nodes per connection and SHALL let the user refresh any node by hand.

#### Scenario: Collapse and expand
- **WHEN** the user collapses and re-expands a loaded schema
- **THEN** it shows the cached contents without querying the server

#### Scenario: Manual refresh
- **WHEN** the user refreshes a node after another session created a table
- **THEN** the new table appears

### Requirement: Browsing never waits behind user queries
The system SHALL read the catalog on a background connection separate from any query session.

#### Scenario: Slow query running
- **WHEN** a long query runs in a console on the same profile
- **THEN** expanding a schema in the tree still completes promptly

### Requirement: Quick open
The system SHALL let the user find any loaded object by fuzzy name match.

#### Scenario: Fuzzy search
- **WHEN** the user types "usrord" in quick open
- **THEN** objects such as `user_orders` are listed, ranked by match quality

### Requirement: Catalog read errors
The system SHALL show an error on the affected node when catalog access is denied or fails, and SHALL leave other nodes usable.

#### Scenario: Insufficient privilege
- **WHEN** reading a schema fails because the role lacks privilege
- **THEN** that schema node shows the error and other schemas still load
