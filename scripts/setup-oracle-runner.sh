#!/usr/bin/env bash
# Installs (or repairs) a self-hosted GitHub Actions runner for acierto/olifant on the
# shared Oracle VM (agents-runner, Ubuntu ARM64). Adapted from backstage-radar's
# scripts/setup-oracle-runner.sh. Safe to re-run; pass --reregister to register again.
#
# The VM is SHARED (backstage-radar's runner, the sheltersync stack). This script only
# touches its own directory (~/actions-runner-olifant) and its own systemd unit. It never
# prunes docker and never reboots.
#
# Usage: scripts/setup-oracle-runner.sh [--reregister] [user@host] [ssh options...]
#   e.g. scripts/setup-oracle-runner.sh ubuntu@158.101.198.99 -i ~/.ssh/<key> -o IdentitiesOnly=yes
# Needs: gh (logged in, repo admin) and SSH access to the VM.
set -euo pipefail

REREGISTER=0
[ "${1:-}" = --reregister ] && { REREGISTER=1; shift; }
TARGET="${1:-ubuntu@158.101.198.99}"; [ $# -gt 0 ] && shift
REPO=acierto/olifant
NAME=oracle-olifant
VER=$(gh api repos/actions/runner/releases/latest --jq '.tag_name | ltrimstr("v")')
TOKEN=$(gh api -X POST "repos/$REPO/actions/runners/registration-token" --jq .token)

ssh "$@" "$TARGET" "TOKEN='$TOKEN' VER='$VER' REPO='$REPO' NAME='$NAME' REREGISTER='$REREGISTER' bash -s" <<'REMOTE'
set -euo pipefail
DIR=~/actions-runner-olifant
mkdir -p "$DIR" && cd "$DIR"

if [ ! -f config.sh ]; then
  curl -fsSL -o runner.tgz "https://github.com/actions/runner/releases/download/v$VER/actions-runner-linux-arm64-$VER.tar.gz"
  tar xzf runner.tgz && rm runner.tgz
  sudo ./bin/installdependencies.sh
fi

# Build dependencies for the Linux app build (GPUI); additive apt packages only.
sudo apt-get install -y --no-install-recommends build-essential cmake clang pkg-config libssl-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev \
  libfontconfig-dev libvulkan-dev libasound2-dev

if [ ! -f .runner ] || [ "$REREGISTER" = 1 ]; then
  [ -f .service ] && { sudo ./svc.sh stop || true; sudo ./svc.sh uninstall || true; }
  ./config.sh --unattended --url "https://github.com/$REPO" --token "$TOKEN" \
    --name "$NAME" --labels oracle,olifant --replace
fi
[ -f .service ] || sudo ./svc.sh install
UNIT=$(cat .service)

# Restart if it dies; keep CI from starving the other services on this VM.
sudo mkdir -p "/etc/systemd/system/$UNIT.d"
sudo tee "/etc/systemd/system/$UNIT.d/resilience.conf" >/dev/null <<EOF
[Unit]
Wants=network-online.target
After=network-online.target
StartLimitIntervalSec=0

[Service]
Restart=always
RestartSec=15
Nice=5
MemoryHigh=4G
MemoryMax=6G
EOF

sudo systemctl daemon-reload
sudo systemctl enable "$UNIT"
sudo systemctl restart "$UNIT"
sleep 3
systemctl is-active "$UNIT"
REMOTE

sleep 10
gh api "repos/$REPO/actions/runners" --jq '.runners[] | "\(.name) \(.status) \(.labels | map(.name) | join(","))"'
