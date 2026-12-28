# Horizon MCA — Port de Minecraft Comes Alive para Horizon 26.3 (Rust)

Port de **Minecraft Comes Alive (MCA Reborn)** hacia el motor nativo **Horizon** en Rust,
orientado inicialmente a **Minecraft Java Edition 26.3** (protocolo `777`):

- **Servidor dedicado:** `horizon-rust/horizon` @ `9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0`
- **Cliente offline:** `gerdaroot/Horizon-Offline-Launcher` @ `280c0ed1227262fda4972902acc7302334e3574d`

> **Licencia:** GNU General Public License v3.0 (GPL-3.0), en compatibilidad con
> `Luke100000/minecraft-comes-alive` (MCA Reborn) cuyos assets y datos se reutilizan
> progresivamente a partir de la Fase 1.

## Estructura del repositorio

```text
horizon-mca/
├── mca-content/               # Content Mod (.hmod, API 0.2, side = "both")
│   ├── horizon-mod.toml
│   ├── assets/mca/            # Modelos, texturas, traducciones, pieles, sonidos
│   └── data/mca/horizon/      # Ítems, bloques, entidades, creative tabs, menús
├── mca-native/                # Native Trait Mod (.hnmod)
│   ├── horizon-mixin.toml     # Manifiesto de Horizon native mod
│   ├── mca-core/              # Crate Rust puro (lógica de dominio y protocolo)
│   └── api/                   # Crate [api] que implementa horizon_client::mod_api::Hooks
├── scripts/                   # Scripts de compilación reproducible y despliegue Docker
└── .github/workflows/         # CI/CD: tests, .hmod, .hnmod, servidor Linux y cliente Windows
```

## Cómo compilar

### Opción A — GitHub Actions (recomendado sin PC de compilación)
1. Crea un repositorio público en GitHub (GPL-3.0) y sube esta carpeta.
2. En la pestaña **Actions**, ejecuta el workflow **`Build Horizon MCA (26.3)`** (`workflow_dispatch`) o haz push a `main`.
3. Descarga los artefactos generados:
   - `mca-content-hmod` → `mca.hmod` (instalar en servidor y cliente).
   - `mca-native-hnmod` → `mca.hnmod` (paquete fuente nativo).
   - `horizon-server-mca-linux-x86_64` → binario `horizon-engine` headless para el VPS.
   - `horizon-client-mca-windows-x64` → binario `horizon-client.exe` offline con el mod integrado.

### Opción B — Compilación local (cuando tengas tu PC disponible)
```bash
# 1. Ejecutar pruebas unitarias de la lógica pura (rápido, sin compilar Horizon)
cargo test --manifest-path mca-native/mca-core/Cargo.toml

# 2. Empaquetar y validar el Content Mod (.hmod)
(cd mca-content && cargo horizon-mod build && cargo horizon-mod check target/horizon-mod/mca.hmod)

# 3. Compilar el binario de servidor Linux o cliente local con el mod nativo integrado
python3 scripts/build_engine.py --mode server --out dist/server
python3 scripts/build_engine.py --mode client --out dist/client
```

## Despliegue en `/opt/horizon-server` (VPS)

```bash
sudo bash scripts/deploy_vps.sh \
  --engine /ruta/al/horizon-engine \
  --hmod /ruta/al/mca.hmod
```
El script hace backup automático del mundo y del binario anterior, instala `mca.hmod` con
permisos `10001:10001`, activa `mod.mca:true`, reconstruye la imagen Docker endurecida y
reinicia el contenedor `horizon-server`.

## Verificación de Fase 0 ("Vertical Slice")
1. Conéctate al servidor con el cliente compilado y `mca.hmod` activado.
2. Comprueba que recibes el mensaje de bienvenida de MCA al entrar.
3. Abre el inventario creativo y verifica la pestaña **Minecraft Comes Alive** con `mca:wedding_ring`.
4. Ejecuta `/mca version` y `/mca ping` en el chat: el servidor enviará un paquete por
   `horizon:mod_net` (`mca:s2c`), el cliente responderá por `mca:c2s` y el servidor confirmará
   el *round-trip* en el chat.
