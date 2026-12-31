# Guía de Continuación — Horizon MCA (PC Windows + VPS + Starling Android)

> **Propósito de este documento:** Permitir continuar el proyecto directamente desde una nueva conversación de Antigravity en el PC de David (`C:\horizon-mods\horizon-mca` y WSL2 `~/horizon-mods/horizon-mca`) sin perder contexto, aprendizajes ni soluciones a errores ya diagnosticados.

---

## 1. Resumen del Proyecto y Estado Actual

- **Objetivo:** Port fiel 1:1 de **Minecraft Comes Alive Reborn (`8.2.3+26.3`, GPL-3.0)** a:
  1. **Servidor dedicado Horizon 26.3 (Linux x86_64, Docker endurecido en VPS)** — **COMPLETADO (`v1.0.0` estable en producción)**.
  2. **Cliente PC Windows (`Horizon Offline Launcher @ 280c0ed`)** — **COMPLETADO (`v1.0.0` estable compilado y verificado)**.
  3. **Cliente Android (`Starling v0.9.3 / Sunrise 26.3 @ e8f7d15`)** — **EN PROGRESO (Fase A1+A2 implementada en `mca-starling/`, lista para verificación final y prueba en Pixel 8 Pro; Fase A3 Singleplayer pendiente)**.
- **Repositorio Git:** `https://github.com/Alejo343/horizon-mca.git`
  - **Rama activa:** **`main`** *(IMPORTANTE: en GitHub la rama por defecto sigue siendo `master` con un commit antiguo; siempre trabajar y hacer `git pull` en **`main`**)*.
- **Regla de Oro de Fidelidad (`FIDELITY_RULES.md`):**
  - **NUNCA inventar** fórmulas, probabilidades, paletas, rasgos, diálogos, edificios, rangos ni mecánicas de MCA.
  - Consultar siempre el código fuente/JSON oficial de **MCA Reborn `8.2.3+26.3`** (`Luke100000/minecraft-comes-alive`, rama `26.3`).

### Qué ya está 100% terminado y probado en vivo (`v1.0.0` PC + VPS)
- **Content Mod (`mca-content/`):** 56 ítems, 15 bloques, 5 entidades (`mca:villager`, `mca:grim_reaper`, etc.), 1 menú, 50 recetas 26.3, 500 texturas optimizadas en `assets/mca/textures/entity/mca/` (con separación esclerótica + iris para heterocromía y `hair_layers`), 101 sonidos, 40 idiomas y todos los JSON oficiales (`dialogues/`, `gifts/`, `mca_names/`, `building_types/`, `tasks/`).
- **Lógica compartida (`mca-native/mca-core/`):** 100% Rust puro sin dependencia de Horizon/Sunrise (reutilizable al 100% por PC, VPS y Starling Android):
  - `palette.rs`: tablas RGB 32×32 exactas de `ColorPalette.java` (piel y pelo).
  - `eye_genetics.rs`: genética mendeliana de 2 loci diploides (`Pigment`, `Modifier`), `HETEROCHROMIA` real (2 ojos distintos), `ALBINISM`, `RAINBOW_EYES`.
  - `villager.rs`: los 21 rasgos oficiales (`Traits.java`), 14 personalidades, 7 niveles de ánimo, herencia genética con mutación `±0.10`, edades (`Baby`/`Toddler`/`Child`/`Teen`/`Adult`).
  - `interaction.rs`: motor 1:1 de `Dialogues`, `GiftType`, `GiftSaturation` (cola 16, `0.5 * sat^0.85`), `SpecialCaseGift` (ramo 10♥, compromiso 50♥, boda 100♥) y `Analysis`.
  - `family.rs`: `FamilyTree` persistente, procreación (5% gemelos), matrimonio entre jugadores, `MoveState`.
  - `chores.rs`: tareas autónomas (`Harvest`, `Chop`, `Hunt`, `Fish`, `Prospect`) y guardias.
  - `village.rs`: `VillageManager`, 26 edificios oficiales (`building_types/*.json`), 9 block tags, rangos (`Forajido` → `Monarca`), impuestos 1:1 (`taxesFactor = 0.5`, ciclo `168 000` ticks, biblioteca `×1.5`).
  - `graveyard.rs`: `GraveyardManager`, lápidas, resurrección 500 ticks (`StaffOfLife` / `Scythe`), ritual nocturno (`13 000–23 000`, bloque de esmeralda + ≥3 pilares obsidiana) y combate 1:1 de `GrimReaperEntity` (300 HP reales, `Block` 0% daño, `Rest` cada 20% HP con curación, rayos y esbirros).
- **PC + VPS (`mca-native/api/`):**
  - Renderizador 3D humanoide 64×64 (`wide`/`slim`), escala infantil/genética, heterocromía 3D y La Parca 3D (`renderer.rs`).
  - Pantallas nativas (`InteractScreen`, `BlueprintScreen` 4 pestañas, `DestinyScreen`, `FamilyTree`, `Editor`, `Chores`) + Boss Bar morada nativa (`ui.rs`).
  - Navegación A* nativa de Horizon (`mob_navigate`/`mob_stop`/`mob_look_at`), escáner 1:1 de habitación cerrada con techo y conteo de camas por `part=head`, inventario de 27 slots, auditoría de seguridad en `net_from_client` (límite 8 KiB + anti-farmeo en `apply_destiny_choice`).

---

## 2. Entorno, Rutas y Versiones Exactas

### 2.1 PC de David (Windows + WSL2)
| Componente | Ruta / Valor | Notas |
|---|---|---|
| **Repo Windows** | `C:\horizon-mods\horizon-mca` | Rama `main`. Compila cliente Windows. |
| **Caché cliente Windows** | `C:\horizon-mods\cache\client-26.3` | Base `gerdaroot/Horizon-Offline-Launcher @ 280c0ed1227262fda4972902acc7302334e3574d`. Ya compilada/caliente (~30–60 s incremental). |
| **Binario activo en Horizon Launcher** | `%APPDATA%\horizon-launcher\versions\nightly-2026-11-15-280c0ed\horizon-client.exe` | **SIEMPRE actualizar este archivo**, NO `run\...\game\horizon-client.exe` (el launcher sobreescribe `run\` desde `versions\` cada vez que pulsas Play). |
| **`.hmod` activo en PC** | `%APPDATA%\horizon\horizon-mods\mca.hmod` | Activado con `mod.mca:true` en `%APPDATA%\horizon\horizon-mods.txt`. |
| **Distro WSL2** | `Ubuntu-22.04` en `D:\WSL\Ubuntu-22.04` | **GLIBC 2.35** (compatible con Debian Bookworm GLIBC 2.36 del VPS). **NO usar Ubuntu 24.04 (GLIBC 2.39) ni Debian Trixie (GLIBC 2.41).** |
| **Repo Linux (WSL2)** | `~/horizon-mods/horizon-mca` | Compilar SIEMPRE en filesystem nativo Linux (`~/`), nunca bajo `/mnt/c/`. |
| **Caché servidor Linux** | `~/horizon-mods/cache/server-26.3` | Base `horizon-rust/horizon @ 9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0`. Ya compilada/caliente (~30–60 s incremental). |
| **Caché SDK Starling** | `~/horizon-mods/cache/starling-e8f7d15` | Base `starling-client/starling @ e8f7d1528fd3384287110e52b62f770e0bae0df6`. |
| **SSH al VPS** | `ssh mivps` / `scp ... mivps:/tmp/` | Configurado tanto en Windows como en WSL2 (`~/.ssh/`). |

### 2.2 Servidor VPS (`/opt/horizon-server`, `72.60.116.212:25565`)
- **Versión fijada:** Horizon `Nightly 2026-11-13 · 9f42064` (Minecraft `26.3`, protocolo `777`). **NO actualizar a 26.4.1.**
- **Docker endurecido:** contenedor `horizon-server`, `read_only: true`, UID/GID `10001:10001`, `mem_limit: 2g`, `cpus: 1.5`, red `br-horizon` con egress `DROP` (sin acceso a internet).
- **Mundo actual:** semilla `-5831362641909587104` (configurada en `/opt/horizon-server/data/server.toml`).
- **Operadores (`ops.json`):** `Player89152` (PC) y `MrKlein` (Starling Android).
- **Comandos útiles en el VPS (`ssh mivps`):**
  ```bash
  docker exec horizon-server /opt/horizon/horizon-server status
  docker exec horizon-server /opt/horizon/horizon-server cmd "<comando_mc>"
  docker exec horizon-server /opt/horizon/horizon-server backup
  docker logs --tail 30 horizon-server
  # Desplegar binario nuevo (+ opcional --hmod):
  /root/.gemini/antigravity/scratch/horizon-mca/scripts/deploy_vps.sh --engine /tmp/horizon-engine [--hmod /tmp/mca.hmod]
  # Rollback inmediato al motor anterior:
  /root/.gemini/antigravity/scratch/horizon-mca/scripts/rollback_vps.sh
  ```

### 2.3 Dispositivo Android
- **Dispositivo:** Google Pixel 8 Pro (`aarch64` / `arm64-v8a`, Android SDK 37).
- **Cliente:** **Starling `v0.9.3`** (`Sunrise 0.1.0`, commit exacto `e8f7d1528fd3384287110e52b62f770e0bae0df6`).
- **Compile v2 confirmado activo:** `https://github.com/starling-client/mod-builds/releases/download/store/builds.json` incluye `e8f7d1528fd3384287110e52b62f770e0bae0df6` (`arm64-v8a`). Al importar un `.smod` con `[native]` y activarlo en Starling, aparece el botón **Compile** que compila y descarga `libmca.so` ARM64 para tu APK en ~4 minutos (no hace falta APK custom).

---

## 3. Comandos de Compilación Local (sin GitHub Actions)

Todos se pueden ejecutar **desde una sola PowerShell de Windows**:

### Compilar e instalar cliente Windows (`horizon-client.exe`)
```powershell
cd C:\horizon-mods\horizon-mca
git pull
$env:RUSTFLAGS = "-C target-feature=+crt-static"
python scripts\build_engine.py --mode client --work-dir C:\horizon-mods\cache\client-26.3 --out dist\client
Stop-Process -Name "horizon-client" -Force -ErrorAction SilentlyContinue
Copy-Item dist\client\horizon-client.exe "$env:APPDATA\horizon-launcher\versions\nightly-2026-11-15-280c0ed\horizon-client.exe" -Force
```

### Compilar servidor Linux (`horizon-engine`) + `mca.hmod` y subir al VPS
```powershell
wsl -d Ubuntu-22.04 -- bash -lc 'source "$HOME/.cargo/env" && cd ~/horizon-mods/horizon-mca && git pull && python3 scripts/build_engine.py --mode server --work-dir ~/horizon-mods/cache/server-26.3 --out dist/server && (cd mca-content && cargo horizon-mod build) && cp mca-content/target/horizon-mod/mca.hmod /mnt/c/Users/David/AppData/Roaming/horizon/horizon-mods/mca.hmod && scp dist/server/horizon-engine mca-content/target/horizon-mod/mca.hmod mivps:/tmp/'
```

### Verificar, testear y empaquetar mod nativo de Starling Android (`mca-starling.smod`)
```powershell
wsl -d Ubuntu-22.04 -- bash -lc 'source "$HOME/.cargo/env" && cd ~/horizon-mods/horizon-mca && git pull && python3 scripts/check_starling.py --out /mnt/c/Users/David/Downloads/mca-starling.smod'
```

---

## 4. Errores Conocidos, Trampas y Soluciones (¡Leer antes de editar!)

### 4.1 Horizon `26.3` (`9f42064` / `280c0ed`)
1. **`GuestUse::OnBlock` salta `use_item`:** al hacer clic derecho apuntando a un bloque (tanto en servidor como en un jugador por loopback `127.0.0.1`), Horizon solo llama a `use_item_on` y **nunca** a `use_item`. Todo ítem interactivo (`mca:blueprint`, `mca:civil_registry`, etc.) debe manejarse en **ambos** hooks.
2. **Jugador fuera de `server_players` durante `use_item` / `use_item_on`:** durante esos hooks el jugador activo está movido a `acting_player`. Cualquier `open_menu` o `net_send_to_player` debe encolarse y ejecutarse 1 tick después en `tick()`.
3. **Plantilla `minecraft:zombie` limita la salud real a 20 HP:** aunque el JSON declare `max_health: 300.0`, Horizon la recorta a `20.0`. Por eso `GrimReaperEntity` mantiene `boss_hp: 300.0` virtual en `ReaperCombatState`, rellena la entidad a `20.0` cada tick (`< 19.5`) mientras `boss_hp > 20.0`, cancela muertes prematuras en `living_death` y usa `read_entity_health_opt` (para no dejar la Boss Bar morada atascada al morir).
4. **`horizon:mod_net` bloqueado para clientes no-`"horizon"`:** `crates/horizon-client/src/game/native_net.rs` tenía `.find(|g| g.placed && g.uuid == player && g.brand == "horizon")`, descartando paquetes hacia Starling (`brand == "sunrise"`). **Ya resuelto:** `scripts/build_engine.py` parchea esa línea automáticamente al compilar `--mode server`.
5. **Movimiento de aldeanos en reversa / atascados:** nunca mover aldeanos seteando coordenadas a mano contra el Brain vanilla; usar `mob_navigate`, `mob_stop` y `mob_look_at`.
6. **Escáner de habitaciones/camas:** usar flood-fill cerrado con `has_roof_above` y contar camas solo por `host.block_property(pos, "part") == Some("head")`.
7. **`server.toml` manda sobre `server.properties`:** `horizon-server` regenera `server.properties` desde `/opt/horizon-server/data/server.toml` en cada arranque. Cambiar semilla, puertos o whitelist siempre en `server.toml` y preservar dueño `10001:10001`.
8. **`horizon-server` CLI en Docker:** el subcomando de consola es `cmd` (ej. `horizon-server cmd "op MrKlein"`), no `command` ni `send`.
9. **Dueño de `/opt/horizon-server/data/`:** siempre `10001:10001`. Nunca editar archivos como `root` sin hacer `chown -R 10001:10001`.

### 4.2 Starling Android (`v0.9.3` / `Sunrise e8f7d15`)
1. **Crash instantáneo al abrir juego (`sunrise_mod_host::loading::starling::load_code` → `std::process::exit(1)`):**
   - Causa exacta verificada en `loading/starling.rs` y `dependencies.rs`: `Error::Duplicate("mca")` cuando hay **dos copias** del mod (`mca.smod` + otro `mca.smod`/`mca.hmod`) en `sunrise-mods/` o `sunrise-native-mods/`.
   - **Solución:** siempre **eliminar el `mca*` anterior** en Starling (*Installed* o vía app Archivos → proveedor *Starling* → `sunrise-mods/`) antes de importar uno nuevo.
2. **Carpeta de registros en Sunrise:** en `.smod` los registros JSON van bajo **`data/mca/sunrise/`** (`item/`, `block/`, `entity_type/`, `creative_tab/`, `menu/`), **NO** bajo `data/mca/horizon/`. `scripts/pack_starling_smod.py` renombra esto automáticamente.
3. **`DrawContext::text` invisible si falta canal alpha:** a diferencia de Horizon, `DrawContext::text` en Sunrise usa ARGB estricto (`0x00FFFFFF` es transparente y no dibuja nada). `UiHost::opaque` en `scripts/pack_starling_smod.py` fuerza `0xFF00_0000 | rgb`.
4. **Reglas estrictas de Starling Compile v2 (`starling-client/mod-builds` `scripts/mod_lib.py`):**
   - Prohibido `build.rs`, `build-dependencies`, `[features]`, dependencias `git`/`path` fuera del `.smod`, y tablas `[native.mixin]`/`[native.bridge]`.
   - Permitido: `sunrise-mod-api` + crates ya presentes en el `Cargo.lock` de Starling (`serde` con `derive`, `serde_json`, `sha2`, `log`).
   - Por eso `scripts/pack_starling_smod.py` copia `mca-native/mca-core/src/*.rs` dentro de `mca-starling/src/core/` (reescribiendo `crate::` → `crate::core::`) para que el `.smod` sea 100% autocontenido y mantenga una sola fuente de verdad.
5. **Puente de red VPS ↔ Starling Android:**
   - `horizon:mod_net` **NO** está en `RESERVED_ENGINE_CHANNELS` de Sunrise.
   - `mca-starling/src/lib.rs` recibe mensajes del VPS en `Hooks::client_packet` (`event.packet.custom_payload` con `channel == "horizon:mod_net"`) y responde con `host.send_packet(ServerboundPlayPacket::new(Identifier::parse("minecraft:custom_payload"), body))` codificado por `mca-starling/src/wire.rs` (VarInt string `"horizon:mod_net"` + VarInt string `"mca:c2s"` + VarInt byte array).
   - Al recibir `ServerToClient::Hello`, Starling responde `ClientToServer::HelloAck`, por lo que el VPS lo añade a `native_clients` y le abre las **pantallas nativas completas** en lugar del menú cofre de 3 filas.
6. **Hooks de solo lectura en Sunrise (`screen_closing`):** recibe `&dyn ClientHost` (inmutable); cualquier envío al cerrar se encola en `pending_client_actions` y se ejecuta en `client_tick_post` (`&mut dyn ClientHost`).
7. **Nota sobre GitHub Actions:** evitar depender de GitHub Actions si hay colas largas o errores `ENOTFOUND` en `upload-artifact` bajo Node 24; la compilación local en PC + WSL2 tarda ~1 min. Además, en `build.yml` se eliminó `pull_request:` por seguridad.

---

## 5. Punto Exacto Donde Quedamos y Próximos Pasos

Último commit subido en `main`: **`a7e2f7f`** (`fix(starling): align ServerToClient/ClientToServer variants and ui sprite/click signatures`).

### Paso 1 — Verificar y generar `mca-starling.smod` (Fase A1+A2)
Ejecutar en PowerShell (ya todo el código está en `main`, solo falta correr `check_starling.py` tras el fix `a7e2f7f`):
```powershell
wsl -d Ubuntu-22.04 -- bash -lc 'source "$HOME/.cargo/env" && cd ~/horizon-mods/horizon-mca && git pull && python3 scripts/check_starling.py --out /mnt/c/Users/David/Downloads/mca-starling.smod'
```
- Debe pasar `cargo check`, `cargo test` (incluyendo roundtrip de `wire.rs` y toda la suite de `mca-core`) y generar `C:\Users\David\Downloads\mca-starling.smod`.

### Paso 2 — Recompilar y desplegar `horizon-engine` con el puente para Starling en el VPS
```powershell
wsl -d Ubuntu-22.04 -- bash -lc 'source "$HOME/.cargo/env" && cd ~/horizon-mods/horizon-mca && python3 scripts/build_engine.py --mode server --work-dir ~/horizon-mods/cache/server-26.3 --out dist/server && scp dist/server/horizon-engine mivps:/tmp/'
ssh mivps "/root/.gemini/antigravity/scratch/horizon-mca/scripts/deploy_vps.sh --engine /tmp/horizon-engine && rm -f /tmp/horizon-engine"
```

### Paso 3 — Probar `mca-starling.smod` en Pixel 8 Pro (Starling `v0.9.3`)
1. Abrir Starling → **Installed** → **borrar el `mca.smod` antiguo** (para evitar `Duplicate("mca")`).
2. Importar `mca-starling.smod` y activarlo.
3. En la pantalla de Mods de Starling, pulsar **Compile** (~4 min; Starling descarga `libmca.so` ARM64 y lo activa para el siguiente arranque).
4. Reiniciar Starling, entrar al servidor `72.60.116.212:25565` y verificar:
   - Modelos humanos 3D 64×64 (piel, ojos/heterocromía, pelo completo, ropa, La Parca 3D).
   - Clic derecho en aldeano abre **`InteractScreen`** nativo (no el cofre de 3 filas), con botones táctiles y cierre limpio.
   - `mca:blueprint` abre **`BlueprintScreen`** y `/mca destiny` abre **`DestinyScreen`**.
   - Ajustar tamaños/espaciados de botones táctiles en `ui.rs` si en la pantalla del Pixel 8 Pro alguno se ve pequeño o incómodo.

### Paso 4 — Fase A3: Modo Un Jugador (Singleplayer offline en Android)
Una vez verificada Fase A1+A2 en el servidor:
- Portar los hooks de servidor de `mca-native/api/src/lib.rs` dentro de `mca-starling/src/server.rs` usando `ServerHost` de `sunrise-mod-api` (`e8f7d15`):
  - `entity_join_level`, `entity_interact`, `use_item` / `use_item_on`, `block_place`, `living_death`, `server_tick`, `register_commands` (`/mca ...`), `AttachmentDescriptor` persistente y `sunrise:payloads` (para hablar entre servidor integrado y cliente local sin depender del túnel `horizon:mod_net` del VPS).
- Validar con `check_starling.py` → recompilar con **Compile** en Starling → probar creando un mundo local **Un Jugador** en el celular.

### Paso 5 (Opcional) — Pendientes menores de Fase 7
- Correr `docker exec horizon-server /opt/horizon/horizon-server report 60` con 50–100 aldeanos activos en el VPS para certificar MSPT/RAM bajo estrés.
- Publicar los binarios `v1.0.0` (`horizon-client.exe`, `horizon-engine`, `mca.hmod`, `mca-starling.smod`) en GitHub Releases si se quieren compartir con otros jugadores.

---

## 6. Prompt listo para pegar al abrir la nueva conversación en tu PC

```text
Abre la carpeta C:\horizon-mods\horizon-mca como workspace y lee primero HANDOFF_CONTINUACION.md y FIDELITY_RULES.md.
Estamos continuando el port de Minecraft Comes Alive (Horizon MCA) para Starling Android v0.9.3 (Fase A1+A2 lista en el último commit de main).
Ejecuta el Paso 1 (check_starling.py en WSL2) y el Paso 2 (recompilar y desplegar horizon-engine al VPS vía ssh mivps) para probar mca-starling.smod en mi Pixel 8 Pro, y luego seguimos con Fase A3 (Un Jugador en Android).
```
