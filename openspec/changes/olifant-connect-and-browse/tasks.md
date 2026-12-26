# Tasks

## 1. Workspace and CI

- [x] 1.1 Create the Cargo workspace with `olifant-connect`, `olifant-engine`, `olifant-catalog` and `olifant-app`, pinned dependency versions, and verify `cargo build --workspace` succeeds
- [x] 1.2 Make `olifant-app` open an empty GPUI window and verify it launches on macOS
- [x] 1.3 Add CI building the workspace and running `cargo test` on macOS, Linux and Windows, and verify all three jobs pass on the first push (CI green on macOS, Ubuntu, Windows, run for 0.3.11)
- [x] 1.4 Add a Postgres Docker fixture (several schemas, partitioned table, views, functions, a role without privileges) and verify a smoke test connects to it on Linux CI (`integration` job green on Linux CI)
- [x] 1.5 Write a README with build, test and fixture commands, and verify the commands run as written

## 2. Connection profiles and secrets

- [x] 2.1 Implement the profile model and TOML store in the OS config directory with a schema version, and verify unit tests cover create, edit, duplicate, delete, duplicate-name rejection and restart persistence
- [x] 2.2 Implement the keychain trait with the OS backend and an in-memory fake, and verify a test that the profile file never contains the password text
- [x] 2.3 Implement the no-Secret-Service fallback (prompt, store nothing) and verify with a test using a failing keychain fake
- [x] 2.4 Add read-only and production flags to the profile and verify they round-trip through the store

## 3. Direct connections

- [x] 3.1 Define the `Dialer` trait and implement `DirectDialer` with TLS by SSL mode, and verify integration tests for success, wrong password and failed certificate verification
- [x] 3.2 Implement the core runtime, the command handle and the event channel in `olifant-engine`, and verify a headless test connects, receives a "connected" event and runs no work on the caller thread
- [x] 3.3 Support cancelling a connection attempt and verify a test against an unreachable address cancels within one second

## 4. Cloud SQL connector

- [ ] 4.1 Spike `cloud-sql-connector` against a real instance on macOS: ADC, certificate, mutual TLS on port 3307, and record the result in the change's notes file
- [ ] 4.2 Implement `CloudSqlDialer` behind the `Dialer` trait with ADC and service-account key support, and verify a connection to the test instance with a database password
- [ ] 4.3 Implement IAM login (user and service-account name forms) and verify a passwordless connection to the test instance
- [ ] 4.4 Implement certificate renewal and verify a connection kept open past one certificate lifetime still works and a new one succeeds
- [ ] 4.5 Implement IP type selection with the private-route error message and verify the error text with a unit test and a manual private-IP attempt
- [x] 4.6 Map missing credentials, disabled Admin API and missing role to distinct errors and verify with unit tests on faked Admin API responses
- [ ] 4.7 Run the Cloud SQL IAM connection on Linux and on the Windows VM and record pass or fail per system
- [ ] 4.8 Decide whether the connector crate stays or the Google-client fallback is built, and record the decision

## 5. Schema catalog

- [x] 5.1 Implement database and schema-name listing and server-level roles and extensions, and verify against the Docker fixture
- [x] 5.2 Implement per-schema loading of tables, views, materialized views, foreign tables, sequences, functions, procedures and types, and verify against the fixture
- [x] 5.3 Implement per-table columns, keys, indexes, constraints, triggers, policies and nested partitions, and verify against the fixture
- [x] 5.4 Implement the per-connection cache, node refresh, system-schema toggle and per-node error handling, and verify tests for cache hits, refresh seeing a new table, and the unprivileged-role schema showing an error while others load
- [x] 5.5 Implement the separate background catalog connection and a second connection for a second database, and verify a test that catalog reads complete while another session runs `pg_sleep`
- [x] 5.6 Implement fuzzy quick-open over the cache and verify the "usrord" matches `user_orders` test
- [x] 5.7 Gate catalog queries by server version for Postgres 14 and later and verify the fixture passes on 14 and the latest release

## 6. Application screens

- [ ] 6.1 Build the connection list and profile editor screens following `docs/design/ui-screens.html` and verify by screenshot comparison against the prototype
- [ ] 6.2 Build the schema tree panel with lazy expand, refresh, error nodes, system-schema toggle and quick open, and verify against the Docker fixture by hand
- [x] 6.3 Show the production marker on every window and tab of a production connection and verify by screenshot
- [x] 6.4 Show connecting state with a cancel action and verify the window stays responsive during a slow connect
- [ ] 6.5 Verify keyboard use of the tree and the Cmd or Ctrl main modifier on each platform

## 7. Milestone check

- [ ] 7.1 Connect to the Cloud SQL test instance with IAM login on macOS, Linux and Windows and verify its tables show in the tree
- [ ] 7.2 Record the GPUI and connector verdicts and whether the stack is confirmed or the Tauri or in-house fallback is chosen
