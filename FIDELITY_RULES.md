# Regla de Fidelidad 1:1 con MCA Reborn (`8.2.3+26.3`)

**Regla obligatoria para todo el proyecto `horizon-mca`:**

1. **No inventar fórmulas, constantes, tablas, UI ni mecánicas de MCA.**
   - Antes de implementar cualquier sistema (genética, ojos, rasgos, colores, crecimiento, corazones, diálogos, regalos, tareas, guardias, aldeas, edificios, impuestos, cementerio, Grim Reaper, pantallas), **leer el archivo Java/JSON exacto** en el clon upstream `mca-upstream-26.3` (`Luke100000/minecraft-comes-alive @ 8.2.3+26.3`).
2. **Prototipos temporales solo si se documentan y se reemplazan por la lógica 1:1.**
   - Si una limitación de Horizon obliga a una adaptación técnica (por ejemplo, menú cofre para clientes Starling Android sin UI nativa, o `NoAI` + empuje/pathfinding si un goal no existe), **indicarlo explícitamente** al usuario y mantener las fórmulas, textos, tablas y reglas de negocio 100% fieles a MCA Reborn.
3. **Auditoría abierta de desviaciones actuales a corregir (pendientes de alinear 1:1):**
   - `Genetics.java`: mutación `±0.10` (`(rand - 0.5) * 0.2`), `centeredRandom`, escala `0.75 + gene / 2`, genética persistente del jugador y dependencia de bioma/altura Y en `randomize()`.
   - `EyeGenetics.java`: sistema mendeliano real de 2 loci (`PigmentA/B`, `ModifierA/B` en `0..2`), dominancia, `HETEROCHROMIA` real (ojo izquierdo/derecho distintos) y `ALBINISM`.
   - `ColorPalette.java`: muestrear los colormaps oficiales `villager_skin.png` y `villager_hair.png` en vez de fórmulas RGB lineales aproximadas.
   - `Traits.java`: los 21 rasgos oficiales con `chance` e `inherit` individuales (`traitChance = 0.25`, `traitInheritChance = 0.5`) y multiplicadores exactos (`DWARFISM`, `TOUGH`, `WEAK`).
   - `AgeState.java` + `CommonConfig.java`: `babyItemGrowUpTime = 24000` (20 min), `villagerMaxAgeTime = 384000` (4 etapas × 96.000 ticks), `procreationCooldown = 72000` (1 h), proporciones exactas de cabeza/ancho/alto por etapa (`BABY`..`ADULT`), y nacimiento inicial en etapa `TODDLER` (no `Child`).
   - `VillagerEntityMCA` / `InteractScreen`: `day_time` real del servidor en `EvalContext` (hoy fijo a `6000`), `emeralds_count` real del inventario del jugador (hoy `0`), y pantalla `NameBabyScreen` / `FamilyTreeScreen` gráfica navegable.
   - `FollowTask` / `MoveState`: usar `register_goals` nativo de Horizon (`mob.ai.goals`) con pathfinding real en lugar de `entity_push` cada 6 ticks.
