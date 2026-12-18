#!/bin/bash
# Stop and remove the Postgres test fixtures (only the olifant-test project).
set -euo pipefail
cd "$(dirname "$0")/../docker"
docker compose down -v
