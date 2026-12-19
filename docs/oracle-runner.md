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

## Recovery attempt, 2026-12-18 (approved by the user; ended without a fix, service restored)
What was tried, in order:
1. Created `recovery-tmp` (VM.Standard.E2.1.Micro, Always Free, Oracle Linux 9, key `olifant_runner`). SSH worked.
2. Stopped `agents-runner` (graceful), detached its 150 GB boot volume.
3. Tried to attach that volume to `recovery-tmp` as a data disk: the console's "Attach block volume" button stays disabled
   (boot volumes have no "attach to another instance" entry either). Dead end.
4. Terminated `recovery-tmp` and its boot volume (storage quota: free tier is 200 GB).
5. Tried a small ARM instance (`recovery-arm`, Ubuntu 24.04) to boot the runner's disk via "Replace boot volume", which makes
   cloud-init re-apply the new instance's SSH key. Blocked: the account's A1 limit is exactly the 2 OCPU / 12 GB that
   `agents-runner` uses (API error: service limits exceeded, standard-a1 core and memory counts).
6. Re-attached the boot volume to `agents-runner` and started it. backstage-radar's runner was online again within a minute.
   Downtime was about 25 minutes, 13:22 to ~13:50 UTC. SSH is still refused (`Permission denied (publickey)`). No temporary
   resources remain.

Remaining options (each needs the user's go-ahead):
- A. Shrink `agents-runner` to 1 OCPU / 6 GB while it is stopped, create the ARM temp instance, swap boot volumes, fix
  `authorized_keys`, swap back, then scale `agents-runner` up again. Risk: scaling back up can fail on host capacity.
- B. The user, from a machine that still reaches the VM, appends `~/.ssh/olifant_runner.pub` to `/home/ubuntu/.ssh/authorized_keys`.
- C. Skip the Oracle runner; releases are built on the Mac.

## Second recovery attempt, 2026-12-18 evening (option A, approved by the user): failed on Oracle capacity
- Stopped `agents-runner`, shrank it to 1 OCPU / 6 GB (Edit instance works while stopped).
- Creating the temporary ARM instance `recovery-arm` (Ubuntu 24.04, A1.Flex 1 OCPU / 6 GB, key `olifant_runner`) failed twice with
  "Out of capacity for shape VM.Standard.A1.Flex in availability domain AD-1" (the Amsterdam region has a single AD).
- Restored `agents-runner` to 2 OCPU / 12 GB and started it (one start was rejected with "Too many requests for the tenant";
  wait about a minute between OCI actions). backstage-radar's runner came back online.
- Lessons: the console cannot attach a boot volume as a data disk; free-tier ARM capacity in eu-amsterdam-1 AD-1 is not available on demand;
  do not click an OCI action repeatedly (rate limit). No temporary resources were left behind.
- Still open: B (user appends `olifant_runner.pub` to the VM's `authorized_keys` from any machine that can still log in) or
  C (skip the Oracle runner), or retry A later when A1 capacity frees up.

## Decision, 2026-12-19: skip the Oracle runner for Olifant
The user chose to skip it. Releases are built and published from the maintainer's Mac (`scripts/package-macos.sh`, then `gh release create`).
`scripts/setup-oracle-runner.sh` stays in the repo; to revive it, append `~/.ssh/olifant_runner.pub` to `/home/ubuntu/.ssh/authorized_keys` on the VM and run the script.
