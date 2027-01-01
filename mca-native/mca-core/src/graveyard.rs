//! Port fiel 1:1 de Cementerio, Lápidas, Resurrección, Ritual + Boss Grim Reaper y Destino
//! de MCA Reborn `8.2.3+26.3`:
//! - `GraveyardManager.java` (lápidas vacías/ocupadas, búsqueda más cercana, entierro automático)
//! - `TombstoneBlock.java` (resurrección de `500` ticks con rayos cada 20 ticks y campana cada 30 ticks)
//! - `StaffOfLifeItem.java` (`cure = true`, 5 usos) y `ScytheItem.java` (`cure = false`, absorción de alma)
//! - `ReaperSpawner.java` (`SUMMON_DURATION = 100`, noche `13_000..=23_000`, bloque de esmeralda + ≥3 pilares de obsidiana ≥2 de alto a ±3 bloques)
//! - `GrimReaperEntity.java` (`300 HP`, `10` daño, `BossBarColor.PURPLE`, `darkenScreen = true`, `GrimReaperMeleeGoal` + `GrimReaperRestGoal`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::villager::VillagerData;

/// Constantes exactas de `TombstoneBlock.java`, `ReaperSpawner.java` y `GrimReaperEntity.java`.
pub const TOMBSTONE_RESURRECTION_TICKS: u32 = 500;
pub const REAPER_SUMMON_DURATION_TICKS: u32 = 100;
pub const REAPER_MAX_HEALTH: f32 = 300.0;
pub const REAPER_ATTACK_DAMAGE: f32 = 10.0;
pub const REAPER_MELEE_COOLDOWN: u32 = 150;
pub const REAPER_BLOCK_TICKS: u32 = 50;
pub const REAPER_ATTACK_TICKS: u32 = 100;
pub const REAPER_RETREAT_TICKS: u32 = 20;
pub const REAPER_REST_COOLDOWN: i32 = 1000;
pub const REAPER_MAX_HEAL_STAGES: u32 = 5;
pub const REAPER_MAX_HEAL_TICKS: u32 = 400;
pub const STAFF_OF_LIFE_MAX_USES: u32 = 5;
pub const ADVANCEMENT_GRIM_REAPER: &str = "mca:adventure/kill_grim_reaper";
pub const GRAVE_SEARCH_RADIUS: f64 = 128.0;

/// Comprueba si un bloque corresponde al tag `#mca:tombstones`.
pub fn is_tombstone_block(block_id: &str) -> bool {
    block_id.starts_with("mca:") && block_id.ends_with("_headstone")
}

/// Comprueba si la hora del Overworld permite invocar a la Parca (`ReaperSpawner.isNightTime`: `13000..=23000`).
pub fn is_reaper_night_time(day_time: i64) -> bool {
    let t = day_time.rem_euclid(24_000);
    (13_000..=23_000).contains(&t)
}

/// Estado de ataque oficial de `ReaperAttackState.java`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaperAttackState {
    #[default]
    Idle,
    Pre,
    Post,
    Rest,
    Block,
}

/// Lápida registrada en el mundo (`TombstoneBlock.Data`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraveEntry {
    pub pos: [i32; 3],
    pub block_id: String,
    #[serde(default)]
    pub epitaph: String,
    #[serde(default)]
    pub occupant_uuid: Option<String>,
    #[serde(default)]
    pub occupant: Option<VillagerData>,
    #[serde(default)]
    pub resurrection_progress: u32,
    #[serde(default)]
    pub resurrect_cure: bool,
}

impl GraveEntry {
    pub fn empty(pos: [i32; 3], block_id: String) -> Self {
        Self {
            pos,
            block_id,
            epitaph: String::new(),
            occupant_uuid: None,
            occupant: None,
            resurrection_progress: 0,
            resurrect_cure: true,
        }
    }

    pub fn is_occupied(&self) -> bool {
        self.occupant.is_some()
    }

    pub fn is_resurrecting(&self) -> bool {
        self.resurrection_progress > 0 && self.occupant.is_some()
    }
}

/// Evento emitido al avanzar las resurrecciones activas cada tick.
#[derive(Clone, Debug, PartialEq)]
pub enum ResurrectionTickEvent {
    Bell { pos: [i32; 3], cure: bool },
    Lightning { pos: [i32; 3] },
    Completed {
        pos: [i32; 3],
        villager: VillagerData,
        cure: bool,
    },
}

/// Ritual de invocación activo de `ReaperSpawner.ActiveSummon`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveReaperRitual {
    pub altar_pos: [i32; 3],
    pub fire_pos: [i32; 3],
    pub totems: Vec<[i32; 3]>,
    pub spawn_pos: [i32; 3],
    pub ticks_remaining: u32,
}

/// Gestor persistente de cementerios y rituales guardado en `Holder::Level` (`GraveyardManager.java`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GraveyardManager {
    /// Clave `"x,y,z"` (compatible con JSON maps de serde) -> `GraveEntry`.
    #[serde(default)]
    pub graves: BTreeMap<String, GraveEntry>,
    /// Rituales de invocación de Grim Reaper en curso.
    #[serde(default)]
    pub active_rituals: Vec<ActiveReaperRitual>,
}

pub fn pos_key(pos: [i32; 3]) -> String {
    format!("{},{},{}", pos[0], pos[1], pos[2])
}

impl GraveyardManager {
    pub fn register_tombstone(&mut self, pos: [i32; 3], block_id: String) {
        let key = pos_key(pos);
        self.graves
            .entry(key)
            .or_insert_with(|| GraveEntry::empty(pos, block_id));
    }

    pub fn remove_tombstone(&mut self, pos: [i32; 3]) -> Option<GraveEntry> {
        self.graves.remove(&pos_key(pos))
    }

    pub fn get(&self, pos: [i32; 3]) -> Option<&GraveEntry> {
        self.graves.get(&pos_key(pos))
    }

    pub fn get_mut(&mut self, pos: [i32; 3]) -> Option<&mut GraveEntry> {
        self.graves.get_mut(&pos_key(pos))
    }

    /// Busca la lápida vacía más cercana dentro de `max_dist` bloques (`GraveyardManager.findNearest`).
    pub fn find_nearest_empty(&self, from: [i32; 3], max_dist: f64) -> Option<[i32; 3]> {
        let max_sq = max_dist * max_dist;
        self.graves
            .values()
            .filter(|g| !g.is_occupied())
            .filter_map(|g| {
                let dx = (g.pos[0] - from[0]) as f64;
                let dy = (g.pos[1] - from[1]) as f64;
                let dz = (g.pos[2] - from[2]) as f64;
                let d2 = dx * dx + dy * dy + dz * dz;
                (d2 <= max_sq).then_some((g.pos, d2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p)
    }

    /// Entierra un aldeano fallecido en la lápida más cercana libre.
    pub fn bury_nearest(
        &mut self,
        death_pos: [i32; 3],
        villager_uuid_hex: String,
        villager: VillagerData,
    ) -> Option<[i32; 3]> {
        let grave_pos = self.find_nearest_empty(death_pos, GRAVE_SEARCH_RADIUS)?;
        if let Some(entry) = self.get_mut(grave_pos) {
            entry.epitaph = format!("En memoria de {} ({})", villager.name, villager.profession_label_es());
            entry.occupant_uuid = Some(villager_uuid_hex);
            entry.occupant = Some(villager);
            entry.resurrection_progress = 0;
            return Some(grave_pos);
        }
        None
    }

    /// Inicia la resurrección 1:1 de una lápida ocupada (`TombstoneBlock.Data.startResurrecting`).
    pub fn start_resurrection(
        &mut self,
        pos: [i32; 3],
        cure: bool,
    ) -> Result<String, &'static str> {
        let Some(entry) = self.get_mut(pos) else {
            return Err("Esta lápida no está registrada o está vacía.");
        };
        let Some(ref occ) = entry.occupant else {
            return Err("Esta lápida está vacía.");
        };
        if entry.resurrection_progress > 0 {
            return Err("Esta lápida ya está en proceso de resurrección.");
        }
        entry.resurrection_progress = 1;
        entry.resurrect_cure = cure;
        Ok(occ.name.clone())
    }

    /// Avanza 1 tick todas las resurrecciones en curso (`TombstoneBlock.Data.tick`: 500 ticks).
    pub fn tick_resurrections(&mut self, seed: u64) -> Vec<ResurrectionTickEvent> {
        let mut events = Vec::new();
        for entry in self.graves.values_mut() {
            if !entry.is_resurrecting() {
                continue;
            }
            entry.resurrection_progress += 1;
            let p = entry.resurrection_progress;
            if p % 30 == 0 {
                events.push(ResurrectionTickEvent::Bell {
                    pos: entry.pos,
                    cure: entry.resurrect_cure,
                });
            }
            // `random.nextInt(10) > 5 && resurrectionProgress % 20 == 0` (~40% cada 20 ticks)
            if p % 20 == 0 {
                let roll = (seed ^ (p as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) % 10;
                if roll > 5 {
                    events.push(ResurrectionTickEvent::Lightning { pos: entry.pos });
                }
            }
            if p > TOMBSTONE_RESURRECTION_TICKS {
                let cure = entry.resurrect_cure;
                let pos = entry.pos;
                entry.resurrection_progress = 0;
                entry.epitaph.clear();
                entry.occupant_uuid = None;
                if let Some(villager) = entry.occupant.take() {
                    events.push(ResurrectionTickEvent::Completed {
                        pos,
                        villager,
                        cure,
                    });
                }
            }
        }
        events
    }

    pub fn start_reaper_ritual(&mut self, altar_pos: [i32; 3], totems: Vec<[i32; 3]>) -> bool {
        let fire_pos = [altar_pos[0], altar_pos[1] + 1, altar_pos[2]];
        if self.active_rituals.iter().any(|r| r.altar_pos == altar_pos) {
            return false;
        }
        self.active_rituals.push(ActiveReaperRitual {
            altar_pos,
            fire_pos,
            totems,
            spawn_pos: [fire_pos[0], fire_pos[1] + 10, fire_pos[2]],
            ticks_remaining: REAPER_SUMMON_DURATION_TICKS,
        });
        true
    }
}

/// Estado de combate 1:1 de una instancia viva de `GrimReaperEntity` (300 HP reales).
#[derive(Clone, Debug)]
pub struct ReaperCombatState {
    pub state: ReaperAttackState,
    /// Vida real de boss (0.0..=300.0), independiente del límite base de la plantilla `zombie` (20 HP).
    pub boss_hp: f32,
    /// Última vida observada en la entidad subyacente para calcular el daño recibido cada tick.
    pub last_entity_hp: f32,
    /// Última posición conocida del boss (para otorgar recompensas al morir aunque la entidad desaparezca).
    pub last_pos: [f64; 3],
    pub tick_count: u32,
    pub last_attack_tick: u32,
    pub block_ticks: u32,
    pub attack_ticks: u32,
    pub retreat_ticks: u32,
    pub last_heal_tick: i32,
    pub healing_count: u32,
    pub healing_ticks: u32,
}

impl Default for ReaperCombatState {
    fn default() -> Self {
        Self {
            state: ReaperAttackState::Idle,
            boss_hp: REAPER_MAX_HEALTH,
            last_entity_hp: 20.0,
            last_pos: [0.0, 64.0, 0.0],
            tick_count: 0,
            last_attack_tick: 0,
            block_ticks: 0,
            attack_ticks: 0,
            retreat_ticks: 0,
            last_heal_tick: -REAPER_REST_COOLDOWN,
            healing_count: 0,
            healing_ticks: 0,
        }
    }
}

impl ReaperCombatState {
    /// Aplica daño recibido respetando 1:1 `GrimReaperEntity.hurtServer`:
    /// - `Block`: 0 daño (bloqueado).
    /// - `Rest`: 25% de daño.
    /// - Resto: 100% de daño.
    pub fn apply_damage(&mut self, raw_damage: f32) -> f32 {
        if raw_damage <= 0.0 {
            return 0.0;
        }
        let effective = match self.state {
            ReaperAttackState::Block => 0.0,
            ReaperAttackState::Rest => raw_damage * 0.25,
            _ => raw_damage,
        };
        self.boss_hp = (self.boss_hp - effective).max(0.0);
        effective
    }

    /// Comprueba si debe iniciar fase de descanso/curación (`GrimReaperRestGoal.canUse`).
    pub fn should_start_rest(&self, hp: f32) -> bool {
        let threshold =
            REAPER_MAX_HEALTH * (1.0 - (self.healing_count as f32 + 1.0) / REAPER_MAX_HEAL_STAGES as f32);
        (self.tick_count as i32) > self.last_heal_tick + REAPER_REST_COOLDOWN
            && self.healing_count < REAPER_MAX_HEAL_STAGES
            && hp <= threshold
            && self.healing_ticks == 0
    }

    pub fn begin_rest(&mut self) {
        self.healing_ticks = REAPER_MAX_HEAL_TICKS;
        self.last_heal_tick = self.tick_count as i32;
        self.healing_count += 1;
        self.block_ticks = 0;
        self.attack_ticks = 0;
        self.retreat_ticks = 0;
        self.state = ReaperAttackState::Rest;
    }

    pub fn can_start_melee(&self, dist_sq: f64) -> bool {
        self.state != ReaperAttackState::Rest
            && self.block_ticks == 0
            && self.attack_ticks == 0
            && self.retreat_ticks == 0
            && dist_sq <= 144.0
            && self.tick_count > self.last_attack_tick + REAPER_MELEE_COOLDOWN
    }

    pub fn begin_melee(&mut self) {
        self.block_ticks = REAPER_BLOCK_TICKS;
        self.attack_ticks = REAPER_ATTACK_TICKS;
        self.retreat_ticks = REAPER_RETREAT_TICKS;
        self.last_attack_tick = self.tick_count;
        self.state = ReaperAttackState::Block;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::McaCatalog;
    use crate::villager::Gender;

    #[test]
    fn graveyard_buries_and_resurrects_in_500_ticks() {
        let mut gm = GraveyardManager::default();
        gm.register_tombstone([10, 64, 10], "mca:upright_headstone".into());
        gm.register_tombstone([40, 64, 40], "mca:cross_headstone".into());

        let cat = McaCatalog::new();
        let v = VillagerData::generate(42, Gender::Female, "minecraft:librarian", &cat);
        let name = v.name.clone();
        let buried = gm.bury_nearest([12, 64, 11], "abc".into(), v);
        assert_eq!(buried, Some([10, 64, 10]));

        let started = gm.start_resurrection([10, 64, 10], true).expect("start");
        assert_eq!(started, name);

        let mut completed = None;
        let mut bells = 0usize;
        for t in 0..505 {
            for ev in gm.tick_resurrections(t) {
                match ev {
                    ResurrectionTickEvent::Bell { .. } => bells += 1,
                    ResurrectionTickEvent::Completed { villager, cure, .. } => {
                        completed = Some((villager, cure));
                    }
                    _ => {}
                }
            }
        }
        assert!(bells >= 16);
        let (revived, cure) = completed.expect("resurrected");
        assert_eq!(revived.name, name);
        assert!(cure);
        assert!(!gm.get([10, 64, 10]).unwrap().is_occupied());
    }

    #[test]
    fn reaper_night_and_rest_thresholds_match_upstream() {
        assert!(!is_reaper_night_time(6_000));
        assert!(is_reaper_night_time(13_000));
        assert!(is_reaper_night_time(18_000));
        assert!(is_reaper_night_time(23_000));
        assert!(!is_reaper_night_time(23_500));

        let mut rc = ReaperCombatState::default();
        assert_eq!(rc.boss_hp, 300.0);
        rc.tick_count = 10;
        rc.apply_damage(60.0);
        assert_eq!(rc.boss_hp, 240.0);
        assert!(rc.should_start_rest(rc.boss_hp)); // 300 * (1 - 1/5) = 240
        rc.begin_rest();
        assert_eq!(rc.state, ReaperAttackState::Rest);
        assert_eq!(rc.healing_ticks, 400);
        // En fase Rest recibe solo 25% de daño (`GrimReaperEntity.java` L206)
        rc.apply_damage(20.0);
        assert_eq!(rc.boss_hp, 235.0);
        // En fase Block bloquea 100% del daño (`GrimReaperEntity.java` L181)
        rc.state = ReaperAttackState::Block;
        rc.apply_damage(50.0);
        assert_eq!(rc.boss_hp, 235.0);
    }
}
