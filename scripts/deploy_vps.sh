#!/usr/bin/env bash
# Despliegue seguro de Horizon MCA (horizon-engine + mca.hmod) sobre /opt/horizon-server.
# Respeta UID 10001:10001, aislamiento de red Docker y hace backup automático antes de tocar nada.

set -euo pipefail

HORIZON_DIR="/opt/horizon-server"
ENGINE_SRC=""
HMOD_SRC=""
SKIP_BACKUP=0

usage() {
  cat <<EOF
Uso: sudo bash $0 --engine <ruta/horizon-engine> --hmod <ruta/mca.hmod> [--horizon-dir /opt/horizon-server] [--skip-backup]
EOF
  exit 1
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --engine) ENGINE_SRC="$2"; shift 2 ;;
    --hmod) HMOD_SRC="$2"; shift 2 ;;
    --horizon-dir) HORIZON_DIR="$2"; shift 2 ;;
    --skip-backup) SKIP_BACKUP=1; shift ;;
    *) usage ;;
  esac
done

[[ $EUID -eq 0 ]] || { echo "Error: ejecuta este script como root (sudo)." >&2; exit 1; }
[[ -n "$ENGINE_SRC" && -f "$ENGINE_SRC" ]] || { echo "Error: --engine no existe: $ENGINE_SRC" >&2; exit 1; }
[[ -n "$HMOD_SRC" && -f "$HMOD_SRC" ]] || { echo "Error: --hmod no existe: $HMOD_SRC" >&2; exit 1; }

BIN_DIR="$HORIZON_DIR/bin/horizon-server-linux-x86_64"
DATA_DIR="$HORIZON_DIR/data"
BACKUP_DIR="$HORIZON_DIR/bin/backups"
TS="$(date -u +%Y%m%dT%H%M%SZ)"

echo "==> 1. Verificando binario horizon-engine..."
chmod 0755 "$ENGINE_SRC"
"$ENGINE_SRC" --launch-api >/dev/null || { echo "Error: el binario no responde a --launch-api" >&2; exit 1; }

if [[ "$SKIP_BACKUP" -eq 0 ]]; then
  echo "==> 2. Haciendo backup del mundo en vivo..."
  docker exec horizon-server horizon-server backup "pre-mca-${TS}" || true
fi

echo "==> 3. Guardando copia de rollback del horizon-engine actual..."
mkdir -p "$BACKUP_DIR"
if [[ -f "$BIN_DIR/horizon-engine" ]]; then
  cp -a "$BIN_DIR/horizon-engine" "$BACKUP_DIR/horizon-engine.${TS}.bak"
  ln -sfn "$BACKUP_DIR/horizon-engine.${TS}.bak" "$BACKUP_DIR/horizon-engine.prev"
fi

echo "==> 4. Instalando mca.hmod y activando mod.mca:true..."
mkdir -p "$DATA_DIR/horizon-mods"
cp -f "$HMOD_SRC" "$DATA_DIR/horizon-mods/mca.hmod"

MODS_TXT="$DATA_DIR/horizon-mods.txt"
touch "$MODS_TXT"
if grep -q '^mod\.mca:' "$MODS_TXT"; then
  sed -i 's/^mod\.mca:.*/mod.mca:true/' "$MODS_TXT"
else
  echo "mod.mca:true" >> "$MODS_TXT"
fi
chown -R 10001:10001 "$DATA_DIR/horizon-mods" "$MODS_TXT"

echo "==> 5. Sustituyendo horizon-engine y reconstruyendo imagen Docker endurecida..."
install -m 0755 -o root -g root "$ENGINE_SRC" "$BIN_DIR/horizon-engine"
(
  cd "$HORIZON_DIR"
  docker compose build
  docker compose up -d
)

echo "==> 6. Esperando arranque del servidor (hasta 30s)..."
for i in $(seq 1 15); do
  if docker exec horizon-server horizon-server status >/dev/null 2>&1; then
    docker exec horizon-server horizon-server status
    echo "==> Despliegue completado con éxito."
    exit 0
  fi
  sleep 2
done

echo "AVISO: el servidor tardó más de 30s en responder; revisa 'docker logs --tail 80 horizon-server'." >&2
exit 1
