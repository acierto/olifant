# Implementation notes

Findings made while implementing this change. Facts first, then what is not yet verified.

## Findings

- **GPUI needs nightly Rust.** `gpui` 0.3.0 and the `gpui-fast` fork both use unstable library features (`trim_prefix_suffix`, `drop_guard`) and fail to compile on stable 1.99.1. The workspace is pinned to `nightly-2026-12-17` in `rust-toolchain.toml`. The core crates have no GPUI code and also build on stable.
- **Depend on `gpui-kit`, not `gpui` and `gpui-component` separately.** It pins the matching GPUI family and re-exports it.
- **`cloud-sql-connector` 0.8 dials only the instance's primary (public) address.** So private (private services access) and Private Service Connect profiles use our own dialer, `olifant-connect/src/admin_dialer.rs`, built on `google-cloud-sql-v1`. It does what the Auth Proxy does: RSA key pair, ephemeral client certificate from the Admin API, mutual TLS 1.3 to port 3307, server verified against the instance CA, certificate renewed 4 minutes before expiry, one refetch-and-retry when opening fails. Private uses the `PRIVATE` address; PSC connects to the PSC DNS name (`dns_names` entry of type PSC, else `dns_name` when `psc_enabled`). Public still goes through the crate.
- **The connector does support** IAM login tokens (`LoginTokenSource`), service-account key credentials and certificate renewal (a refresh cache keyed on the certificate's `notAfter`, 4 minute margin). All of this was read in the crate source; none of it has run against a real instance.
- **Finding Google credentials is slow on a laptop** (about 31 s with no credentials, probing the GCE metadata server). Discovery is capped at 10 s and then reports the `gcloud auth application-default login` hint.
- **A boxed `dyn AsyncRead + AsyncWrite` stream breaks `Send` inference** for futures built on `tokio-postgres::connect_raw` ("not general enough"). The dialer returns a concrete `Stream` enum instead.
- **Postgres 18 lists NOT NULL as constraints** (`contype = 'n'`); the catalog excludes them since columns already carry `not_null`.
- **Self-signed server certificates that are their own CA** are rejected by rustls/webpki as an end-entity certificate. `verify-ca` and `verify-full` need a server certificate signed by a CA. The TLS fixture does this.
- **The catalog cannot be denied per schema by privilege**: `pg_class`, `pg_proc` and `pg_type` are readable for every schema. The per-node error behaviour is verified with a database the role may not connect to, and in the tree model with injected failures.
- **Catalog depends on connect, and the engine on catalog**, not catalog on engine as in `docs/architecture.md`: it avoids a cycle, and the catalog needs only a connection.

## Not verified

These tasks need things this environment does not have, so they are unchecked in `tasks.md`:

- A Cloud SQL test instance with IAM login (tasks 4.1 to 4.4, 4.7, 4.8, 7.1). No Google credentials exist on this machine.
- CI on three operating systems (1.3): the workflow is written but has never run, because nothing has been pushed.
- Private and PSC addresses against a real instance (4.5): the dialer is tested end to end against a fake Admin API and a local TLS server that requires a client certificate (`tests/private_dialer.rs`), but never against Google. Open points for the real test: PSC DNS-name resolution from outside the VPC; instances using a customer-managed CAS server CA, where the Auth Proxy also checks the host name (Olifant checks the chain only, as it does for Google-managed CAs).
- Keyboard use and screenshots on Linux and Windows (6.5).

## Debug-build hooks

Debug builds only (`cfg!(debug_assertions)`): `OLIFANT_PROFILES` (profile file path), `OLIFANT_DEV_PASSWORD` (password used when none is typed or remembered), `OLIFANT_DEV_AUTOCONNECT` (profile name to connect at start-up). They exist so scripted runs never touch the real profile file or keychain.

## Found by CI on GitHub (2026-12-18)

- macOS (build and all tests), Linux (build and tests), the stable-Rust check on the core crates and the Docker integration job (Postgres 14 and 18, TLS) all pass.
- **Windows does not build:** `cloud-sql-connector` 0.8 imports `tokio::net::UnixListener` unconditionally, so it cannot compile on Windows. Fix for the Windows phase: drop the crate and use our own `admin_dialer` for public addresses too, taking IAM login tokens from `google-cloud-auth` directly.
