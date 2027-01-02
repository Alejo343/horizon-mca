# Horizon MCA — Minecraft Comes Alive para Horizon 26.3 & Starling Android

Port fiel 1:1 de **[Minecraft Comes Alive Reborn (`8.2.3+26.3`)](https://github.com/Luke100000/minecraft-comes-alive)** escrito en **Rust** para el ecosistema nativo **Horizon 26.3** (PC Windows y Servidor dedicado Linux) y **Starling Android (`v0.9.3` / Sunrise 26.3)**.

> **Licencia:** GNU General Public License v3.0 (**GPL-3.0**), en compatibilidad directa con MCA Reborn (`Luke100000/minecraft-comes-alive`). Todos los assets, texturas, sonidos, traducciones y tablas de datos oficiales pertenecen a sus autores originales bajo GPL-3.0.

---

## Descarga rápida (`v1.0.0`)

Descarga los archivos desde la sección **[Releases (Latest)](https://github.com/Alejo343/horizon-mca/releases/latest)**:

| Plataforma | Archivos necesarios | Modos soportados en `v1.0.0` |
|---|---|---|
| **PC Windows (x64)** | `horizon-client-windows-x64.exe` + `mca.hmod` | Un Jugador y Multijugador |
| **Android (Starling `v0.9.3`)** | `mca-starling.smod` | Multijugador en servidores Horizon MCA *(Un Jugador offline llegará en la próxima actualización)* |
| **Servidor Linux (`x86_64`)** | `horizon-engine-linux-x86_64` + `mca.hmod` | Dedicado Minecraft `26.3` (protocolo `777`), compatible con PC + Starling Android |

---

## Qué incluye `v1.0.0`

- **Aldeanos humanos 3D 64×64 (`wide` y `slim`):**
  - Paletas RGB oficiales 32×32 de piel y cabello (`ColorPalette`), capas de pelo completas (`hair_layers`), ropa por profesión y género, escala genética/infantil y **pose acostada en cama con ojos cerrados al dormir**.
  - Genética mendeliana real de ojos (2 loci diploides, **heterocromía** real de 2 colores, **albinismo** y ojos arcoíris) y los **21 rasgos oficiales** heredables.
- **Interacción social y relaciones 1:1:**
  - 14 personalidades, 7 niveles de ánimo, motor completo de diálogos, regalos con saturación (cola FIFO 16), ramo de flores, compromiso, bodas con aldeanos y entre jugadores, divorcio, procreación (5% gemelos) y árbol genealógico persistente.
  - Pantallas nativas (`InteractScreen`, `BlueprintScreen`, `DestinyScreen`, `FamilyTree`, `Editor`, `Chores`) en **PC y Android táctil**.
- **Tareas autónomas y guardias:**
  - Cosechar, talar, cazar, pescar, prospectar y modo Guardia con navegación A* nativa e inventario persistente de 27 slots por aldeano.
- **Aldeas, edificios y rangos:**
  - Escáner de habitaciones cerradas y camas, los 26 tipos de edificios oficiales, rangos (`Forajido` → `Monarca`), impuestos y biblioteca (`×1.5`).
- **Cementerio y jefe La Parca (`Grim Reaper`):**
  - 13 tipos de lápidas, entierro automático, resurrección de 500 ticks (`mca:staff_of_life` y `mca:scythe`), ritual nocturno (`13000–23000`: bloque de esmeralda + ≥3 pilares de obsidiana encendidos) y combate contra La Parca (300 HP reales, Boss Bar morada, fases de curación y rayos).
- **28 logros oficiales integrados en Minecraft (`L`):**
  - Pestaña propia **Minecraft Comes Alive** + 4 logros en **Aventura** (`Vence a la muerte`, etc.) con toasts, anuncios en chat, XP y compatibilidad con `/advancement revoke`.
- **40 idiomas** (incluyendo Español completo), 56 ítems, 15 bloques, 50 recetas `26.3` y 101 sonidos oficiales.

---

## Instalación

### 1. PC Windows (`Horizon Offline Launcher` — Minecraft `26.3`)
Versiones fijadas: `gerdaroot/Horizon-Offline-Launcher @ 280c0ed` (Minecraft `26.3`).

1. Descarga **`mca.hmod`** y **`horizon-client-windows-x64.exe`** desde la [última release](https://github.com/Alejo343/horizon-mca/releases/latest).
2. Copia `mca.hmod` en `%APPDATA%\horizon\horizon-mods\mca.hmod`.
3. Actívalo en **Options → Mods** (o añade `mod.mca:true` en `%APPDATA%\horizon\horizon-mods.txt`).
4. Haz copia de seguridad de tu `horizon-client.exe` actual en `%APPDATA%\horizon-launcher\versions\<tu-version-26.3>\` y sustitúyelo por `horizon-client-windows-x64.exe` (renombrado a **`horizon-client.exe`**).
5. Abre el juego desde el launcher: verás el mensaje de bienvenida `[MCA]` y podrás jugar en **Un Jugador** o conectarte a un servidor Horizon MCA.

### 2. Android (`Starling v0.9.3` — ARM64)
Versiones fijadas: **Starling `v0.9.3`** (`Sunrise 26.3 @ e8f7d15`).

1. Si tenías instalada una versión anterior de `mca.smod` / `mca-starling.smod`, **elimínala primero** en Starling → **Installed** *(evita el error `Duplicate("mca")` al iniciar)*.
2. Descarga **`mca-starling.smod`** desde la [última release](https://github.com/Alejo343/horizon-mca/releases/latest), impórtalo en Starling y actívalo.
3. En la pantalla de Mods de Starling, pulsa **Compile** (~4 min; Starling compila y descarga automáticamente la librería nativa ARM64 para tu dispositivo).
4. Reinicia Starling y conéctate a un servidor dedicado **Horizon MCA 26.3**.

> **Nota sobre Android en `v1.0.0`:** actualmente `mca-starling.smod` incluye el cliente nativo completo (render 3D humanoide, sueño en cama, pantallas táctiles nativas, puente `horizon:mod_net` y logros). El modo **Un Jugador offline en Android** está planificado para la siguiente fase.

### 3. Servidor dedicado Linux (`x86_64`)
Versiones fijadas: `horizon-rust/horizon @ 9f42064` (Minecraft `26.3`, GLIBC ≥ 2.35 / Debian Bookworm / Ubuntu 22.04).

1. Descarga **`horizon-engine-linux-x86_64`** y **`mca.hmod`**.
2. Coloca `mca.hmod` en `data/horizon-mods/mca.hmod` y añade `mod.mca:true` en `data/horizon-mods.txt`.
3. Sustituye `horizon-engine` por `horizon-engine-linux-x86_64` (`chmod +x horizon-engine`) e inicia tu servidor.
   - Si usas despliegue Docker endurecido en `/opt/horizon-server`, puedes usar:
     ```bash
     sudo bash scripts/deploy_vps.sh \
       --engine /ruta/a/horizon-engine-linux-x86_64 \
       --hmod /ruta/a/mca.hmod
     ```

---

## Comandos principales (`/mca`)

- `/mca version` / `/mca ping` — verifica la versión y la conexión nativa cliente-servidor.
- `/mca destiny` — abre la pantalla de elección de destino inicial.
- `/mca family` — consulta tu árbol genealógico.
- `/mca name-baby <nombre>` — nombra a un bebé en tu inventario.
- `/mca propose <jugador>` / `/mca accept` / `/mca divorce` — matrimonio entre jugadores.
- `/mca graves` — lista las lápidas registradas en el cementerio.
- `/mca grow` *(OP)* — acelera una etapa de crecimiento del aldeano que miras.
- `/mca hearts <cantidad>` *(OP)* — ajusta corazones del aldeano que miras.
- `/mca summon-reaper` *(OP)* — invoca a La Parca cerca de ti.

---

## Estructura del repositorio y compilación desde fuente

```text
horizon-mca/
├── mca-content/               # Content Mod (.hmod, API 0.2, assets + 28 logros + datos MCA)
├── mca-native/
│   ├── mca-core/              # Crate Rust puro compartido por PC, Servidor y Android
│   └── api/                   # Hooks, render 3D humanoide y UI nativa para Horizon 26.3
├── mca-starling/              # Mod nativo unificado (.smod) para Starling Android v0.9.3
├── scripts/                   # build_engine.py, pack_starling_smod.py, check_starling.py, deploy_vps.sh
└── .github/workflows/         # CI/CD: tests, .hmod, .hnmod, servidor Linux y cliente Windows
```

```bash
# Tests unitarios de lógica pura (mca-core)
cargo test --manifest-path mca-native/mca-core/Cargo.toml

# Empaquetar Content Mod (.hmod)
(cd mca-content && cargo horizon-mod build && cargo horizon-mod check target/horizon-mod/mca.hmod)

# Compilar servidor Linux o cliente PC
python3 scripts/build_engine.py --mode server --out dist/server
python3 scripts/build_engine.py --mode client --out dist/client

# Empaquetar y verificar mod de Starling Android (.smod)
python3 scripts/check_starling.py --out dist/mca-starling.smod
```

---

## Hoja de ruta (próximas versiones)

- **Paridad 1:1 restante:** libros de lore legibles (`ExtendedBookScreen`), anillo de casamentero, rastreador de aldeanos, pociones de metamorfosis, editor creativo completo, mapa topográfico 2D en `BlueprintScreen`, grafo interactivo en `FamilyTreeScreen`, `NameBabyScreen`, `WhistleScreen`, cunas 3D, aldeanos zombi MCA con infección progresiva y tradeos de Cultistas/Aventureros.
- **Un Jugador offline en Starling Android** (`mca-starling/src/server.rs`).
