# Oracle self-hosted runner (status and access)

State as of 2026-12-18. Update this file whenever it changes.

## What exists
- Shared VM `agents-runner`: Ubuntu 24.04 ARM64, `ubuntu@158.101.198.99`, private IP 10.0.0.75,
  OCI region eu-amsterdam-1 (console: cloud.oracle.com, compartment root, instance OCID ends `...wicm2a`).
- It also hosts backstage-radar's runner (`agents-runner`, online on GitHub) and the sheltersync stack.
  Never reboot, stop, or docker-prune it without asking; a reboot was done once on 2026-12-18.
- No runner is registered for `acierto/olifant` yet. Releases are built locally with `scripts/package-macos.sh`
  and published with `gh release create` (hosted macOS runners were out of capacity).

## How to install the Olifant runner
`scripts/setup-oracle-runner.sh ubuntu@158.101.198.99 [-i <key>]`
It takes a fresh registration token from `gh`, so no stored token is needed. It only touches
`~/actions-runner-olifant` (runner name `oracle-olifant`, labels `oracle,olifant`).

## Access: BLOCKED on 2026-12-18
- SSH on port 22 is open, but `~/.ssh/id_ed25519` (`loitr-server`, the key sheltersync's `OCI-VM.md` documents) is refused
  from this Mac. The user's own shell gets the same error. `~/.ssh/olifant_runner` (generated here) was never installed.
- OCI Run Command is unusable: the command `agent-command-20261218-1148` shows Delivery `Expired`, Execution `Accepted`.
- Not a session of mine configured the runner; the working setup is backstage-radar's, done earlier.

## To unblock
1. From any machine that still reaches the VM (or OCI Cloud Shell via the private IP), append
   `~/.ssh/olifant_runner.pub` to `/home/ubuntu/.ssh/authorized_keys`.
2. Run the setup script above with `-i ~/.ssh/olifant_runner`.
3. Record the result here and tick the runner task in OpenSpec.

## Recovery in progress (2026-12-18, approved by the user)
- Created temporary instance `recovery-tmp` (VM.Standard.E2.1.Micro, Always Free, Oracle Linux 9, same subnet, key `~/.ssh/olifant_runner`).
- Plan: stop `agents-runner`, detach its boot volume, attach it to `recovery-tmp` as a block volume, add
  `olifant_runner.pub` to `/home/ubuntu/.ssh/authorized_keys` (fix ownership/permissions, check why `id_ed25519` was refused),
  detach, reattach as the boot volume of `agents-runner`, start it, verify the runners are online.
- Afterwards terminate `recovery-tmp` (and its boot volume) so nothing is left behind.
