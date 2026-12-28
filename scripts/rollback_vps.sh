#!/usr/bin/env bash
# Rollback rápido al binario `horizon-engine` previo en /opt/horizon-server y desactivación de mca.

set -euo pipefail

HORIZON_DIR="${1:-/opt/horizon-server}"
BIN_DIR="$HORIZON_DIR/bin/horizon-server-linux-x86_64"
BACKUP_PREV="$HORIZON_DIR/bin/backups/horizon-engine.prev"
DATA_DIR="$HORIZON_DIR/data"

[[ $EUID -eq 0 ]] || { echo "Error: ejecuta este script como root (sudo)." >&2; exit 1; }
[[ -f "$BACKUP_PREV" ]] || { echo "Error: no se encontró backup previo en $BACKUP_PREV" >&2; exit 1; }

echo "==> Restaurando horizon-engine previo..."
install -m 0755 -o root -g root "$(readlink -f "$BACKUP_PREV")" "$BIN_DIR/horizon-engine"

if [[ -f "$DATA_DIR/horizon-mods.txt" ]]; then
  sed -i 's/^mod\.mca:.*/mod.mca:false/' "$DATA_DIR/horizon-mods.txt"
  chown 10001:10001 "$DATA_DIR/horizon-mods.txt"
fi

echo "==> Reconstruyendo y reiniciando horizon-server..."
(
  cd "$HORIZON_DIR"
  docker compose build
  docker compose up -d
)
docker exec horizon-server horizon-server status || true
echo "==> Rollback completado."
