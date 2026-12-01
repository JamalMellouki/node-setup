#!/usr/bin/env bash
# Made By MELLOUKI JAMAL
set -euo pipefail

VERSION="0.1.0"
RELEASE="https://github.com/JamalMellouki/node-setup/releases/download/v${VERSION}"
PORT=18080
WORKDIR="/etc/node-agent"

PUBLIC_URL=""
MAIN_URL=""
NODE_NAME=""
NODE_KEY=""

log() { printf '\033[1;32m[node-setup]\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[node-setup] WARN:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[1;31m[node-setup] ERROR:\033[0m %s\n' "$*" >&2; exit 1; }

for arg in "$@"; do
  case "$arg" in
    PUBLIC_URL=*) PUBLIC_URL="${arg#PUBLIC_URL=}" ;;
    MAIN_URL=*) MAIN_URL="${arg#MAIN_URL=}" ;;
    NODE_NAME=*) NODE_NAME="${arg#NODE_NAME=}" ;;
    NODE_KEY=*) NODE_KEY="${arg#NODE_KEY=}" ;;
    *) warn "ignoring argument: $arg" ;;
  esac
done

[[ -n "$PUBLIC_URL" ]] || die "PUBLIC_URL is empty"
[[ -n "$MAIN_URL" ]] || die "MAIN_URL is empty"
[[ -n "$NODE_NAME" ]] || die "NODE_NAME is empty"
[[ "$EUID" -eq 0 ]] || die "run as root"
command -v curl >/dev/null || die "curl is required"
PUBLIC_URL="${PUBLIC_URL%/}"
MAIN_URL="${MAIN_URL%/}"

if [[ "${NODE_SETUP_STAGE:-}" == "2" ]]; then
  if [[ -f "$WORKDIR/install.env" ]]; then
    source "$WORKDIR/install.env"
    NODE_KEY="$NODE_KEY_VALUE"
    rm -f "$WORKDIR/install.env"
  fi
  [[ -n "$NODE_KEY" ]] || die "node key missing — pass NODE_KEY or rerun the installer"
else
  if [[ -z "$NODE_KEY" ]]; then
    read -rp "Node key: " NODE_KEY </dev/tty || die "cannot read node key"
    echo
  fi
  [[ -n "$NODE_KEY" ]] || die "node key is empty"
  mkdir -p "$WORKDIR"
  printf 'NODE_KEY_VALUE=%q\n' "$NODE_KEY" > "$WORKDIR/install.env"
  chmod 600 "$WORKDIR/install.env"
  curl -fsSL "https://raw.githubusercontent.com/JamalMellouki/node-setup/main/setup.sh?nocache=$(date +%s)" -o "$WORKDIR/setup.sh"
  chmod 700 "$WORKDIR/setup.sh"
  echo "[node-setup] running in background — log: /var/log/node-setup.log"
  setsid nohup env NODE_SETUP_STAGE=2 bash "$WORKDIR/setup.sh" "$@" >/var/log/node-setup.log 2>&1 </dev/null &
  exit 0
fi

NODE_HASH="$(printf '%s' "$NODE_KEY" | sha256sum | awk '{print $1}')"
[[ ${#NODE_HASH} -eq 64 ]] || die "hash computation failed"

log "installing packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq ca-certificates openssh-server curl

log "downloading node-agent ${VERSION}"
curl -fsSL "$RELEASE/node-agent" -o /usr/local/bin/node-agent
curl -fsSL "$RELEASE/node-agent.sha256" -o /tmp/agent.sha256
EXPECTED="$(awk '{print $1}' /tmp/agent.sha256)"
ACTUAL="$(sha256sum /usr/local/bin/node-agent | awk '{print $1}')"
[[ "$ACTUAL" == "$EXPECTED" ]] || die "checksum mismatch"
chmod 755 /usr/local/bin/node-agent
rm -f /tmp/agent.sha256

log "writing configuration"
mkdir -p "$WORKDIR"
cat > "$WORKDIR/config.env" <<ENV
NODE_NAME=$NODE_NAME
NODE_TOKEN_HASH=$NODE_HASH
NODE_PUBLIC_URL=$PUBLIC_URL
NODE_MAIN_URL=$MAIN_URL
ENV
chmod 600 "$WORKDIR/config.env"

cat > /etc/systemd/system/node-agent.service <<'EOF_UNIT'
# Made By MELLOUKI JAMAL
[Unit]
Description=node-agent remote control
After=network-online.target ssh.service
Wants=network-online.target
StartLimitIntervalSec=0

[Service]
Type=simple
EnvironmentFile=/etc/node-agent/config.env
ExecStart=/usr/local/bin/node-agent
Restart=always
RestartSec=2
WorkingDirectory=/
StandardOutput=append:/var/log/node-agent.log
StandardError=append:/var/log/node-agent.log
MemoryMax=32M
CPUQuota=40%
TasksMax=128
Nice=10

[Install]
WantedBy=multi-user.target
# Made By MELLOUKI JAMAL
EOF_UNIT

log "expanding disk into unallocated space"
if command -v lvextend >/dev/null 2>&1; then
  lvextend -l +100%FREE /dev/ubuntu-vg/ubuntu-lv >/dev/null 2>&1 || true
  resize2fs /dev/mapper/ubuntu--vg-ubuntu--lv >/dev/null 2>&1 || true
fi

log "preparing swap and zram"
RAM_MB="$(awk '/MemTotal/{print int($2/1024)}' /proc/meminfo)"
SWAP_GB=2
[[ "$RAM_MB" -ge 8192 ]] && SWAP_GB=4
if ! grep -q '^/swapfile' /etc/fstab; then
  fallocate -l "${SWAP_GB}G" /swapfile 2>/dev/null || dd if=/dev/zero of=/swapfile bs=1M count=$((SWAP_GB*1024)) status=none
  chmod 600 /swapfile
  mkswap /swapfile >/dev/null
  echo '/swapfile none swap sw 0 0' >> /etc/fstab
fi
swapon /swapfile 2>/dev/null || true
mkdir -p /etc/modules-load.d
printf 'zram\n' > /etc/modules-load.d/zram.conf
cat > /etc/systemd/system/zram.service <<'EOF_ZRAM'
# Made By MELLOUKI JAMAL
[Unit]
Description=zram compressed swap
After=systemd-modules-load.service
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/bin/sh -c 'modprobe zram num_devices=1 || true; if swapon --show | grep -q /dev/zram0; then exit 0; fi; [ -b /dev/zram0 ] || exit 1; echo 2G > /sys/block/zram0/disksize; mkswap /dev/zram0 >/dev/null; swapon -p 100 /dev/zram0'
[Install]
WantedBy=multi-user.target
# Made By MELLOUKI JAMAL
EOF_ZRAM
mkdir -p /etc/sysctl.d
printf 'vm.swappiness=10\nvm.vfs_cache_pressure=50\n' > /etc/sysctl.d/99-node-setup.conf
sysctl -p /etc/sysctl.d/99-node-setup.conf >/dev/null

log "cleaning disk and journals"
apt-get clean
rm -rf /var/lib/apt/lists/*
mkdir -p /etc/systemd/journald.conf.d
printf '[Journal]\nSystemMaxUse=20M\nRuntimeMaxUse=20M\nMaxRetentionSec=7day\n' > /etc/systemd/journald.conf.d/10-limit.conf
journalctl --rotate >/dev/null 2>&1 || true
CUR="$(cat /etc/machine-id)"
for d in /var/log/journal/*; do
  [ "$(basename "$d")" != "$CUR" ] && rm -rf "$d"
done

log "stopping non-essential services (platform agent kept)"
for s in fwupd.service ModemManager.service udisks2.service upower.service multipathd.service; do
  systemctl stop "$s" 2>/dev/null || true
  systemctl disable "$s" 2>/dev/null || true
done

log "configuring sshd additively (no restrictions)"
mkdir -p /etc/ssh/sshd_config.d
cat > /etc/ssh/sshd_config.d/99-node-agent.conf <<'EOF_SSHD'
# Made By MELLOUKI JAMAL
PasswordAuthentication yes
PermitRootLogin yes
UsePAM yes
TCPKeepAlive yes
ClientAliveInterval 30
ClientAliveCountMax 3
# Made By MELLOUKI JAMAL
EOF_SSHD
if ! sshd -t; then
  warn "sshd test failed — removing additive config"
  rm -f /etc/ssh/sshd_config.d/99-node-agent.conf
  sshd -t || die "sshd is broken; refusing to continue"
fi

systemctl daemon-reload
systemctl enable --now zram.service
systemctl enable --now node-agent
systemctl enable --now ssh
systemctl restart ssh 2>/dev/null || systemctl restart sshd 2>/dev/null || true

if ! systemctl is-active --quiet ssh; then warn "sshd not active"; fi
if ! systemctl is-active --quiet ailabs-helper-agent; then warn "platform agent not active — check terminal access"; fi

log "DONE"
log "  node   : $NODE_NAME"
log "  public : $PUBLIC_URL:$PORT"
log "  main   : $MAIN_URL"
log "  log    : /var/log/node-setup.log"
# Made By MELLOUKI JAMAL
