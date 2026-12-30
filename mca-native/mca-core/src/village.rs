//! Port fiel 1:1 de Aldeas, Edificios, Rangos, Tareas y Sistema de Impuestos de
//! MCA Reborn `8.2.3+26.3`:
//! - `Rank.java` (`OUTLAW`, `PEASANT`, `MERCHANT`, `NOBLE`, `MAYOR`, `MONARCH`)
//! - `Tasks.java` (`data/mca/tasks/{peasant,merchant,noble,mayor,monarch}.json`)
//! - `BuildingType.java` (`data/mca/building_types/*.json`) + 9 block tags oficiales
//! - `Building.java` + `Village.java` + `VillageManager.java` (`Holder::Level`)
//! - `VillageTaxesManager.java` (`taxesFactor = 0.5`, `taxSeason = 168_000`, `library ×1.5`, impactos de ánimo).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::Rng64;

/// Constantes exactas de `Config.java` en MCA Reborn `8.2.3+26.3`.
pub const TAXES_FACTOR: f64 = 0.5;
pub const TAX_SEASON_TICKS: u64 = 168_000;
/// Radio máximo para asociar edificios/aldeanos a una misma aldea (bloques).
pub const VILLAGE_MERGE_RADIUS: f64 = 96.0;

/// Rangos oficiales de `Rank.java` en MCA Reborn `8.2.3+26.3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rank {
    Outlaw,
    #[default]
    Peasant,
    Merchant,
    Noble,
    Mayor,
    Monarch,
}

impl Rank {
    pub const ALL: &'static [Self] = &[
        Self::Outlaw,
        Self::Peasant,
        Self::Merchant,
        Self::Noble,
        Self::Mayor,
        Self::Monarch,
    ];

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "outlaw" => Self::Outlaw,
            "peasant" => Self::Peasant,
            "merchant" => Self::Merchant,
            "noble" => Self::Noble,
            "mayor" => Self::Mayor,
            "monarch" => Self::Monarch,
            _ => Self::Peasant,
        }
    }

    pub fn is_at_least(self, other: Self) -> bool {
        self >= other
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Outlaw => "Forajido",
            Self::Peasant => "Campesino",
            Self::Merchant => "Comerciante",
            Self::Noble => "Noble",
            Self::Mayor => "Alcalde",
            Self::Monarch => "Monarca",
        }
    }
}

/// Requisito de rango cargado desde `data/mca/tasks/*.json` (`TaskRegistry.java`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RankTaskDef {
    Reputation { reputation: i32 },
    Population { population: usize },
    Building { building: String },
    Advancement { id: String },
}

impl RankTaskDef {
    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        match obj.get("type")?.as_str()? {
            "reputation" => Some(Self::Reputation {
                reputation: obj.get("reputation")?.as_i64()? as i32,
            }),
            "population" => Some(Self::Population {
                population: obj.get("population")?.as_u64()? as usize,
            }),
            "building" => Some(Self::Building {
                building: obj.get("building")?.as_str()?.to_owned(),
            }),
            "advancement" => Some(Self::Advancement {
                id: obj.get("id")?.as_str()?.to_owned(),
            }),
            _ => None,
        }
    }

    pub fn is_completed(
        &self,
        village: &Village,
        reputation: i32,
        completed_advancements: &BTreeSet<String>,
    ) -> bool {
        match self {
            Self::Reputation { reputation: req } => reputation >= *req,
            Self::Population { population: req } => village.population() >= *req,
            Self::Building { building } => village.has_building(building),
            Self::Advancement { id } => completed_advancements.contains(id),
        }
    }

    pub fn label_es(&self) -> String {
        match self {
            Self::Reputation { reputation } => format!("Reputacion >= {reputation}"),
            Self::Population { population } => format!("Poblacion >= {population}"),
            Self::Building { building } => {
                format!("Edificio: {}", building_label_es(building))
            }
            Self::Advancement { id } => {
                if id.contains("grim_reaper") {
                    "Derrotar a la Parca (Grim Reaper)".to_owned()
                } else {
                    format!("Logro: {id}")
                }
            }
        }
    }
}

/// Definición oficial de tipo de edificio cargada desde `data/mca/building_types/*.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingTypeDef {
    pub name: String,
    pub color: u32,
    pub priority: i32,
    pub visible: bool,
    pub no_beds: bool,
    pub blocks: BTreeMap<String, usize>,
    pub icon_u: i32,
    pub icon_v: i32,
    pub grouped: bool,
    pub merge_range: i32,
}

impl BuildingTypeDef {
    pub fn from_json(name: String, v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let color_hex = obj
            .get("color")
            .and_then(Value::as_str)
            .unwrap_or("ffffffff");
        let color = u32::from_str_radix(color_hex, 16).unwrap_or(0xFFFF_FFFF) & 0x00FF_FFFF;
        let priority = obj.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32;
        let visible = obj.get("visible").and_then(Value::as_bool).unwrap_or(true);
        let no_beds = obj.get("noBeds").and_then(Value::as_bool).unwrap_or(false);
        let icon_u = obj.get("iconU").and_then(Value::as_i64).unwrap_or(0) as i32;
        let icon_v = obj.get("iconV").and_then(Value::as_i64).unwrap_or(0) as i32;
        let grouped = obj.get("grouped").and_then(Value::as_bool).unwrap_or(false);
        let merge_range = obj.get("mergeRange").and_then(Value::as_i64).unwrap_or(0) as i32;

        let mut blocks = BTreeMap::new();
        if let Some(bobj) = obj.get("blocks").and_then(Value::as_object) {
            for (k, val) in bobj {
                if let Some(cnt) = val.as_u64() {
                    blocks.insert(k.clone(), cnt as usize);
                }
            }
        }
        Some(Self {
            name,
            color,
            priority,
            visible,
            no_beds,
            blocks,
            icon_u,
            icon_v,
            grouped,
            merge_range,
        })
    }

    /// Comprueba si el conjunto de bloques escaneados satisface todos los requisitos de este edificio.
    pub fn matches_counts(&self, block_counts: &BTreeMap<String, usize>) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        for (req_key, &min_count) in &self.blocks {
            let have: usize = block_counts
                .iter()
                .filter(|(blk, _)| block_matches_requirement(blk, req_key))
                .map(|(_, &c)| c)
                .sum();
            if have < min_count {
                return false;
            }
        }
        true
    }
}

/// Evalúa coincidencia exacta de bloque o de cualquiera de los 9 tags oficiales usados por `building_types/*.json`.
pub fn block_matches_requirement(block_id: &str, requirement: &str) -> bool {
    if !requirement.starts_with('#') {
        return block_id == requirement;
    }
    match requirement {
        "#minecraft:beds" => block_id.ends_with("_bed"),
        "#minecraft:cauldrons" => {
            block_id == "minecraft:cauldron" || block_id.ends_with("_cauldron")
        }
        "#minecraft:flower_pots" => {
            block_id == "minecraft:flower_pot" || block_id.starts_with("minecraft:potted_")
        }
        "#mca:anvils" => {
            matches!(
                block_id,
                "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil"
            )
        }
        "#mca:chests" => {
            matches!(
                block_id,
                "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:barrel"
            )
        }
        "#mca:iron_bars" => block_id == "minecraft:iron_bars",
        "#mca:iron_doors" => block_id == "minecraft:iron_door",
        "#mca:tombstones" => block_id.starts_with("mca:") && block_id.ends_with("_headstone"),
        "#mca:town_center" => block_id == "minecraft:bell",
        _ => false,
    }
}

/// Determina el tipo de edificio oficial de mayor prioridad según `Building.determineType()`.
pub fn classify_building(
    block_counts: &BTreeMap<String, usize>,
    building_types: &[BuildingTypeDef],
) -> Option<BuildingTypeDef> {
    classify_building_filtered(block_counts, building_types, None)
}

/// Clasifica filtrando por edificios interiores (`Some(false)`) o exteriores agrupados (`Some(true)`).
pub fn classify_building_filtered(
    block_counts: &BTreeMap<String, usize>,
    building_types: &[BuildingTypeDef],
    grouped_filter: Option<bool>,
) -> Option<BuildingTypeDef> {
    building_types
        .iter()
        .filter(|bt| {
            bt.name != "blocked"
                && bt.name != "building"
                && grouped_filter.is_none_or(|g| bt.grouped == g)
                && bt.matches_counts(block_counts)
        })
        .max_by_key(|bt| (bt.priority, bt.blocks.values().sum::<usize>()))
        .cloned()
}

pub fn building_label_es(name: &str) -> &'static str {
    match name {
        "house" => "Casa",
        "big_house" => "Casa grande",
        "town_center" => "Centro del pueblo",
        "storage" => "Almacén",
        "blacksmith" => "Herrería",
        "armory" => "Armería",
        "armorer" => "Herrero de armaduras",
        "weaponsmith" => "Armero",
        "toolsmith" => "Herrero de herramientas",
        "library" => "Biblioteca",
        "inn" => "Posada",
        "infirmary" => "Enfermería",
        "graveyard" => "Cementerio",
        "prison" => "Prisión",
        "bakery" => "Panadería",
        "butcher" => "Carnicería",
        "cartographer" => "Cartografía",
        "fishermans_hut" => "Cabaña de pescador",
        "fletcher" => "Flechería",
        "leatherworker" => "Peletería",
        "mason" => "Albañilería",
        "weaving_mill" => "Telar",
        "bookkeeper" => "Contaduría",
        "music_store" => "Tienda de música",
        _ => "Edificio",
    }
}

/// Edificio registrado dentro de una aldea (`Building.java`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VillageBuilding {
    pub id: u32,
    pub building_type: String,
    pub center: [i32; 3],
    pub beds: usize,
    pub color: u32,
}

/// Residentes registrados en la aldea para `CivilRegistry` y cálculo de población/reputación.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VillageResident {
    pub uuid_hex: String,
    pub name: String,
    pub profession: String,
}

/// Resultado de ejecutar una temporada de impuestos (`VillageTaxesManager.taxes`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxSeasonResult {
    pub emeralds_added: u32,
    pub mood_impact: i32,
    pub message_es: String,
}

/// Aldea persistida en el mundo (`Village.java`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Village {
    pub id: u32,
    pub name: String,
    pub center: [i32; 3],
    /// Tasa de impuestos `0.0..=1.0` (`Village.taxes`).
    #[serde(default)]
    pub taxes: f32,
    /// Umbral de población `0.0..=1.0` (`Village.populationThreshold = 0.75`).
    #[serde(default = "default_pop_threshold")]
    pub population_threshold: f32,
    /// Esmeraldas acumuladas pendientes de cobro (`storageBuffer`).
    #[serde(default)]
    pub pending_tax_emeralds: u32,
    /// Último tick en el que corrió la temporada de impuestos.
    #[serde(default)]
    pub last_tax_tick: u64,
    #[serde(default)]
    pub next_building_id: u32,
    #[serde(default)]
    pub buildings: Vec<VillageBuilding>,
    /// Residentes `villager_uuid_hex -> VillageResident`.
    #[serde(default)]
    pub residents: BTreeMap<String, VillageResident>,
    /// Reputación por jugador `player_uuid_hex -> (villager_uuid_hex -> hearts)` (`Village.reputation`).
    #[serde(default)]
    pub reputation: BTreeMap<String, BTreeMap<String, i32>>,
}

fn default_pop_threshold() -> f32 {
    0.75
}

impl Village {
    pub fn population(&self) -> usize {
        self.residents.len()
    }

    pub fn max_population(&self) -> usize {
        self.buildings.iter().map(|b| b.beds).sum()
    }

    pub fn has_building(&self, btype: &str) -> bool {
        self.buildings.iter().any(|b| b.building_type == btype)
    }

    pub fn set_reputation(&mut self, player_hex: &str, villager_hex: &str, hearts: i32) {
        self.reputation
            .entry(player_hex.to_owned())
            .or_default()
            .insert(villager_hex.to_owned(), hearts);
    }

    /// Reputación exacta (`Village.getReputation(player)`): suma de corazones con residentes.
    pub fn get_reputation(&self, player_hex: &str) -> i32 {
        self.reputation
            .get(player_hex)
            .map(|m| m.values().sum())
            .unwrap_or(0)
    }

    /// Calcula el rango oficial del jugador en esta aldea (`Tasks.getRank`).
    pub fn rank_for(
        &self,
        player_hex: &str,
        tasks: &BTreeMap<Rank, Vec<RankTaskDef>>,
        completed_advancements: &BTreeSet<String>,
    ) -> Rank {
        let rep = self.get_reputation(player_hex);
        for &rank in Rank::ALL.iter().rev() {
            if rank == Rank::Outlaw {
                return Rank::Outlaw;
            }
            let Some(reqs) = tasks.get(&rank) else {
                if rank == Rank::Peasant && rep >= 0 {
                    return Rank::Peasant;
                }
                continue;
            };
            if reqs
                .iter()
                .all(|t| t.is_completed(self, rep, completed_advancements))
            {
                return rank;
            }
        }
        Rank::Outlaw
    }

    /// Registra o actualiza un edificio escaneado (fusiona si el centroide de la habitación está a <= 3 bloques).
    pub fn upsert_building(
        &mut self,
        btype: &BuildingTypeDef,
        center: [i32; 3],
        beds: usize,
    ) -> (u32, bool) {
        let effective_beds = if btype.no_beds { 0 } else { beds };
        if let Some(existing) = self.buildings.iter_mut().find(|b| {
            let dx = b.center[0] - center[0];
            let dy = b.center[1] - center[1];
            let dz = b.center[2] - center[2];
            dx * dx + dy * dy + dz * dz <= 9
        }) {
            existing.building_type = btype.name.clone();
            existing.center = center;
            existing.beds = effective_beds;
            existing.color = btype.color;
            return (existing.id, false);
        }
        self.next_building_id += 1;
        let id = self.next_building_id;
        self.buildings.push(VillageBuilding {
            id,
            building_type: btype.name.clone(),
            center,
            beds: effective_beds,
            color: btype.color,
        });
        self.recompute_center();
        (id, true)
    }

    fn recompute_center(&mut self) {
        if self.buildings.is_empty() {
            return;
        }
        let n = self.buildings.len() as i64;
        let sx: i64 = self.buildings.iter().map(|b| b.center[0] as i64).sum();
        let sy: i64 = self.buildings.iter().map(|b| b.center[1] as i64).sum();
        let sz: i64 = self.buildings.iter().map(|b| b.center[2] as i64).sum();
        self.center = [(sx / n) as i32, (sy / n) as i32, (sz / n) as i32];
    }

    /// Réplica exacta de `VillageTaxesManager.taxes(world)` (`VillageTaxesManager.java` L42-119).
    pub fn run_tax_season(&mut self, seed: u64) -> TaxSeasonResult {
        let mut rng = Rng64::new(seed);
        let pop = self.population() as f64;
        let mut taxes = TAXES_FACTOR * pop * (self.taxes as f64) + (rng.next_f32() as f64);
        let r = self.taxes + (rng.next_f32() - 0.5) * rng.next_f32();
        let mut mood_impact = 0;

        let msg = if self.taxes <= 0.0 {
            mood_impact = 5;
            taxes = 0.0;
            format!(
                "[MCA] {} está feliz de no pagar impuestos (+5 ánimo).",
                self.name
            )
        } else if r < 0.1 {
            taxes += pop * 0.25;
            format!(
                "[MCA] Los habitantes de {} donaron impuestos extra por gratitud.",
                self.name
            )
        } else if r < 0.3 {
            mood_impact = 5;
            format!(
                "[MCA] Los impuestos en {} fueron bien recibidos (+5 ánimo).",
                self.name
            )
        } else if r < 0.7 {
            format!("[MCA] Se han recaudado los impuestos de {}.", self.name)
        } else if r < 0.8 {
            mood_impact = -5;
            format!(
                "[MCA] Los aldeanos de {} están descontentos con los impuestos (-5 ánimo).",
                self.name
            )
        } else if r < 0.9 {
            mood_impact = -10;
            format!(
                "[MCA] ¡Los aldeanos de {} están enfadados por los altos impuestos! (-10 ánimo).",
                self.name
            )
        } else {
            taxes = 0.0;
            format!(
                "[MCA] ¡Revuelta fiscal en {}! Los aldeanos se negaron a pagar.",
                self.name
            )
        };

        if self.has_building("library") {
            taxes *= 1.5;
        }

        let added = if taxes.is_finite() && taxes > 0.0 {
            (taxes.floor() as u32).min(1024)
        } else {
            0
        };
        self.pending_tax_emeralds = self.pending_tax_emeralds.saturating_add(added).min(1024);

        TaxSeasonResult {
            emeralds_added: added,
            mood_impact,
            message_es: msg,
        }
    }
}

/// Gestor global de aldeas guardado en `Holder::Level` (`VillageManager.java`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VillageManager {
    #[serde(default)]
    pub next_village_id: u32,
    #[serde(default)]
    pub villages: BTreeMap<u32, Village>,
}

const VILLAGE_PREFIXES: &[&str] = &[
    "Villa", "Puerto", "Valle", "Bosque", "Monte", "Río", "Fuente", "Campo", "Alba", "Sol",
];
const VILLAGE_SUFFIXES: &[&str] = &[
    "verde", "claro", "dorado", "alto", "nuevo", "sereno", "brisa", "roble", "piedra", "flor",
];

impl VillageManager {
    pub fn find_nearest_id(&self, pos: [i32; 3], max_dist: f64) -> Option<u32> {
        let max_sq = max_dist * max_dist;
        self.villages
            .values()
            .filter_map(|v| {
                let dx = (v.center[0] - pos[0]) as f64;
                let dz = (v.center[2] - pos[2]) as f64;
                let d2 = dx * dx + dz * dz;
                (d2 <= max_sq).then_some((v.id, d2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    pub fn get_or_create_near(&mut self, pos: [i32; 3], seed: u64) -> &mut Village {
        if let Some(id) = self.find_nearest_id(pos, VILLAGE_MERGE_RADIUS) {
            return self.villages.get_mut(&id).expect("village exists");
        }
        self.next_village_id += 1;
        let id = self.next_village_id;
        let mut rng = Rng64::new(seed ^ (id as u64));
        let name = format!(
            "{} {}",
            VILLAGE_PREFIXES[rng.range_usize(VILLAGE_PREFIXES.len())],
            VILLAGE_SUFFIXES[rng.range_usize(VILLAGE_SUFFIXES.len())]
        );
        self.villages.insert(
            id,
            Village {
                id,
                name,
                center: pos,
                taxes: 0.0,
                population_threshold: 0.75,
                ..Default::default()
            },
        );
        self.villages.get_mut(&id).expect("inserted village")
    }
}

/// Instantánea enviada al cliente para renderizar `BlueprintScreen` (`mca:blueprint`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlueprintSummary {
    pub village_id: u32,
    pub village_name: String,
    pub center: [i32; 3],
    pub population: usize,
    pub max_population: usize,
    pub reputation: i32,
    pub rank: Rank,
    pub tax_percent: u8,
    pub pending_tax_emeralds: u32,
    pub has_storage: bool,
    pub has_library: bool,
    /// `(label_es, center, beds, color_rgb)`
    pub buildings: Vec<(String, [i32; 3], usize, u32)>,
    /// `(rank_label_es, task_label_es, completed)`
    pub tasks: Vec<(String, String, bool)>,
    /// `(name, profession_es)`
    pub residents: Vec<(String, String)>,
}

/// Construye la vista `BlueprintSummary` a partir de una aldea, tareas y jugador.
pub fn build_blueprint_summary(
    village: &Village,
    player_hex: &str,
    tasks_map: &BTreeMap<Rank, Vec<RankTaskDef>>,
    completed_advancements: &BTreeSet<String>,
) -> BlueprintSummary {
    let rep = village.get_reputation(player_hex);
    let rank = village.rank_for(player_hex, tasks_map, completed_advancements);

    let buildings = village
        .buildings
        .iter()
        .map(|b| {
            (
                building_label_es(&b.building_type).to_owned(),
                b.center,
                b.beds,
                b.color,
            )
        })
        .collect();

    let mut tasks = Vec::new();
    for &r in &[
        Rank::Peasant,
        Rank::Merchant,
        Rank::Noble,
        Rank::Mayor,
        Rank::Monarch,
    ] {
        if let Some(list) = tasks_map.get(&r) {
            for t in list {
                tasks.push((
                    r.label_es().to_owned(),
                    t.label_es(),
                    t.is_completed(village, rep, completed_advancements),
                ));
            }
        }
    }

    let residents = village
        .residents
        .values()
        .map(|r| {
            (
                r.name.clone(),
                crate::villager::profession_label_es(&r.profession).to_owned(),
            )
        })
        .collect();

    BlueprintSummary {
        village_id: village.id,
        village_name: village.name.clone(),
        center: village.center,
        population: village.population(),
        max_population: village.max_population(),
        reputation: rep,
        rank,
        tax_percent: (village.taxes * 100.0).round().clamp(0.0, 100.0) as u8,
        pending_tax_emeralds: village.pending_tax_emeralds,
        has_storage: village.has_building("storage"),
        has_library: village.has_building("library"),
        buildings,
        tasks,
        residents,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn building_classification_respects_priority_and_tags() {
        let house = BuildingTypeDef::from_json(
            "house".into(),
            &json!({"priority": 1, "blocks": {"#minecraft:beds": 1}}),
        )
        .unwrap();
        let inn = BuildingTypeDef::from_json(
            "inn".into(),
            &json!({
                "priority": 4,
                "noBeds": true,
                "blocks": {"#minecraft:beds": 4, "minecraft:jukebox": 1, "minecraft:smoker": 1}
            }),
        )
        .unwrap();
        let mut counts = BTreeMap::new();
        counts.insert("minecraft:red_bed".into(), 4);
        counts.insert("minecraft:jukebox".into(), 1);
        counts.insert("minecraft:smoker".into(), 1);
        let chosen = classify_building(&counts, &[house, inn]).unwrap();
        assert_eq!(chosen.name, "inn");
        assert!(chosen.no_beds);
    }

    #[test]
    fn rank_and_taxes_follow_mca_reborn_rules() {
        let mut v = Village {
            id: 1,
            name: "Villa Sol".into(),
            center: [0, 64, 0],
            taxes: 0.2,
            ..Default::default()
        };
        for i in 0..10 {
            let uid = format!("v{i}");
            v.residents.insert(
                uid.clone(),
                VillageResident {
                    uuid_hex: uid.clone(),
                    name: format!("Aldeano {i}"),
                    profession: "minecraft:farmer".into(),
                },
            );
            v.set_reputation("p1", &uid, 50);
        }
        assert_eq!(v.get_reputation("p1"), 500);

        let mut tasks = BTreeMap::new();
        tasks.insert(Rank::Peasant, vec![RankTaskDef::Reputation { reputation: 0 }]);
        tasks.insert(
            Rank::Merchant,
            vec![
                RankTaskDef::Reputation { reputation: 400 },
                RankTaskDef::Building {
                    building: "storage".into(),
                },
            ],
        );

        let adv = BTreeSet::new();
        // Sin storage todavía es Campesino
        assert_eq!(v.rank_for("p1", &tasks, &adv), Rank::Peasant);
        // Al añadir storage sube a Comerciante
        let storage = BuildingTypeDef::from_json(
            "storage".into(),
            &json!({"priority": 2, "blocks": {"#mca:chests": 4}}),
        )
        .unwrap();
        v.upsert_building(&storage, [2, 64, 2], 0);
        assert_eq!(v.rank_for("p1", &tasks, &adv), Rank::Merchant);

        let res = v.run_tax_season(42);
        assert!(res.emeralds_added >= 1);
    }
}
