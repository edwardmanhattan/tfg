#!/usr/bin/env bash
# Run with sudo, from the repository root, AFTER deploy/install-profile.sh.
# Root steps only: user creation, /etc files, systemd unit.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)

if ! getent passwd tfg >/dev/null; then
  useradd --create-home --shell /bin/bash tfg
fi
for group in video render input; do
  if getent group "$group" >/dev/null; then
    usermod -aG "$group" tfg
  fi
done
uid=$(id -u tfg)

install -d -o tfg -g tfg -m 0755 /home/tfg/.local/share/tfg
install -d -o tfg -g tfg -m 0755 /home/tfg/.local/state/tfg

install -d -m 0755 /etc/tfg
if [[ ! -e /etc/tfg/console.env ]]; then
  cat >/etc/tfg/console.env <<'ENV'
# Root-owned, mode 0600. Real environment variables win over a .env in cwd.
TFG_MINOS_HOST=http://10.2.1.33/api/v1
TFG_WINDOW_SIZE=1920x1080
# Mesa from the same Nix profile supplies the Intel ANV ICD, and the loader
# is loaded at runtime rather than linked.
VK_ICD_FILENAMES=/nix/var/nix/profiles/tfg/share/vulkan/icd.d/intel_icd.x86_64.json
LD_LIBRARY_PATH=/nix/var/nix/profiles/tfg/lib
# The control planes stay off for the standalone console.
# TFG_CONTROL_LISTEN=
# TFG_CONTROL_SERVER=
ENV
  chmod 0600 /etc/tfg/console.env
fi

# The file may predate this line. Add it without touching other settings.
if ! grep -q '^VK_ICD_FILENAMES=' /etc/tfg/console.env; then
  echo 'VK_ICD_FILENAMES=/nix/var/nix/profiles/tfg/share/vulkan/icd.d/intel_icd.x86_64.json' \
    >>/etc/tfg/console.env
fi
if ! grep -q '^LD_LIBRARY_PATH=' /etc/tfg/console.env; then
  echo 'LD_LIBRARY_PATH=/nix/var/nix/profiles/tfg/lib' >>/etc/tfg/console.env
fi

install -m 0644 "$here/deploy/tfg-console.service" /etc/systemd/system/tfg-console.service

set -a
# shellcheck disable=SC1091
. /etc/tfg/console.env
set +a
echo "--- probe as tfg"
runuser -u tfg -- env HOME=/home/tfg \
  LD_LIBRARY_PATH="$LD_LIBRARY_PATH" \
  VK_ICD_FILENAMES="$VK_ICD_FILENAMES" \
  /nix/var/nix/profiles/tfg/bin/tfg --probe-gpu || true

systemctl daemon-reload
systemctl enable tfg-console.service
systemctl restart tfg-console.service || true

sleep 3
for sock in wayland-0 wayland-1; do
  if [ -S "/run/user/$uid/$sock" ]; then
    runuser -u tfg -- env XDG_RUNTIME_DIR=/run/user/$uid WAYLAND_DISPLAY="$sock" \
      /nix/var/nix/profiles/tfg/bin/grim /tmp/tfg-shot.png && break
  fi
done
ls -l /tmp/tfg-shot.png 2>&1 || true

systemctl status tfg-console.service --no-pager || true
journalctl -u tfg-console.service --no-pager -n 40 || true
