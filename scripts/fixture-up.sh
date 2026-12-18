#!/bin/bash
# Start the Postgres test fixtures and wait until they are healthy.
set -euo pipefail
cd "$(dirname "$0")/../docker"
docker compose up -d --build --wait
# Export the TLS fixture's CA certificate for the verification tests.
docker compose cp pg-tls:/var/lib/postgresql/ca.crt ./ca.crt
