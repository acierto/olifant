# Spec Delta

## Purpose

Defines running EXPLAIN and presenting the plan.

## ADDED Requirements

### Requirement: Explain modes
The system SHALL offer Explain, which does not execute the statement, and Explain analyze, which executes and measures it; for a statement that changes data, analyze SHALL run inside a transaction that is rolled back, after a confirmation that names side effects outside the transaction.

#### Scenario: Explain a select
- **WHEN** the user chooses Explain on a `SELECT`
- **THEN** the plan shows and the statement does not run

#### Scenario: Analyze an update
- **WHEN** the user chooses Explain analyze on an `UPDATE` and confirms
- **THEN** the plan shows with real timings and the table data is unchanged afterwards

### Requirement: Plan model
The system SHALL compute for each plan node its self time across loops, its share of total run time, the ratio of planned to actual rows, and its buffers hit and read.

#### Scenario: Self time
- **WHEN** a node has two loops and children
- **THEN** its self time is its time times its loops minus its children's time

### Requirement: Warnings
The system SHALL flag a sequential scan that discards most rows it reads, a sort or hash that spilled to disk, a nested loop with a very high loop count, and a row estimate off by more than ten times.

#### Scenario: Bad estimate
- **WHEN** a node planned 10 rows and produced 5000
- **THEN** the node is flagged with its estimate error

### Requirement: Plan view
The system SHALL show the plan as a tree table with self time, a share bar, actual and planned rows, loops and buffers, show all properties of a selected node, and offer raw text and raw JSON tabs.

#### Scenario: Node details
- **WHEN** the user selects a node
- **THEN** all its raw properties are shown

### Requirement: Supported versions
The system SHALL parse plans produced by every supported Postgres version.

#### Scenario: Version 14 and 18
- **WHEN** plans saved from Postgres 14 and 18 are parsed
- **THEN** both produce a plan model
