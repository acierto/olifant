#!/bin/bash
set -e
psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d second <<'SQL'
CREATE SCHEMA other;
CREATE TABLE other.things (id int PRIMARY KEY);
SQL
