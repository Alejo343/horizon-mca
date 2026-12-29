//! Catálogo de datos recargables de MCA (`data/mca/{mca_names,skins/clothing,hair_layers,gifts,dialogues}`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::villager::Gender;

/// Generador pseudoaleatorio determinista ligero (SplitMix64), sin dependencias externas.
#[derive(Clone, Debug)]
pub struct Rng64(u64);

impl Rng64 {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn range_usize(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }

    pub fn chance(&mut self, prob: f32) -> bool {
        self.next_f32() < prob.clamp(0.0, 1.0)
    }
}

/// Entrada de ropa cargada desde `data/mca/skins/clothing/{male,female}.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClothingEntry {
    pub id: String,
    #[serde(default = "default_profession")]
    pub profession: String,
    #[serde(default = "default_chance")]
    pub chance: f32,
}

fn default_profession() -> String {
    "minecraft:none".to_owned()
}

fn default_chance() -> f32 {
    1.0
}

/// Capas de cabello cargadas desde `data/mca/hair_layers/{base,back,front,bangs,extra}.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HairLayerPool {
    pub base: Vec<String>,
    pub back: Vec<String>,
    pub front: Vec<String>,
    pub bangs: Vec<String>,
    pub extra: Vec<String>,
}

/// Definición resumida de un archivo de regalos (`data/mca/gifts/*.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GiftRule {
    pub id: String,
    pub items: BTreeMap<String, i32>,
    pub tags: BTreeMap<String, i32>,
}

/// Estadísticas de carga del catálogo MCA para `/mca stats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogStats {
    pub male_names: usize,
    pub female_names: usize,
    pub male_clothing: usize,
    pub female_clothing: usize,
    pub hair_textures: usize,
    pub gift_rules: usize,
    pub dialogues: usize,
}

/// Catálogo unificado de recursos de dominio MCA recargable en servidor.
#[derive(Clone, Debug, Default)]
pub struct McaCatalog {
    pub male_names: Vec<(String, u32)>,
    pub female_names: Vec<(String, u32)>,
    pub male_clothing: Vec<ClothingEntry>,
    pub female_clothing: Vec<ClothingEntry>,
    pub hair_layers: HairLayerPool,
    pub gifts: Vec<GiftRule>,
    pub dialogue_ids: Vec<String>,
}

const FALLBACK_MALE_NAMES: &[&str] = &[
    "Liam", "Mateo", "Lucas", "Noah", "Julian", "Daniel", "Tomas", "Gabriel", "Adrian", "Samuel",
];
const FALLBACK_FEMALE_NAMES: &[&str] = &[
    "Elena", "Sofia", "Clara", "Lucia", "Valeria", "Emma", "Nora", "Isabella", "Camila", "Aria",
];

impl McaCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stats(&self) -> CatalogStats {
        let hair_textures = self.hair_layers.base.len()
            + self.hair_layers.back.len()
            + self.hair_layers.front.len()
            + self.hair_layers.bangs.len()
            + self.hair_layers.extra.len();
        CatalogStats {
            male_names: self.male_names.len(),
            female_names: self.female_names.len(),
            male_clothing: self.male_clothing.len(),
            female_clothing: self.female_clothing.len(),
            hair_textures,
            gift_rules: self.gifts.len(),
            dialogues: self.dialogue_ids.len(),
        }
    }

    /// Carga listas ponderadas de nombres desde `data/mca/mca_names/<pais>/<male|female>.json`.
    pub fn load_names(&mut self, files: &[(String, Value)]) {
        let mut male: BTreeMap<String, u32> = BTreeMap::new();
        let mut female: BTreeMap<String, u32> = BTreeMap::new();

        for (id, value) in files {
            let Some(obj) = value.as_object() else {
                continue;
            };
            let target = if id.ends_with("/female") || id.ends_with(":female") {
                &mut female
            } else if id.ends_with("/male") || id.ends_with(":male") {
                &mut male
            } else {
                continue;
            };
            for (name, weight_val) in obj {
                let w = weight_val.as_u64().unwrap_or(100).clamp(1, 100_000) as u32;
                let entry = target.entry(name.clone()).or_insert(0);
                *entry = entry.saturating_add(w);
            }
        }

        self.male_names = male.into_iter().collect();
        self.female_names = female.into_iter().collect();
    }

    /// Carga catálogos de ropa desde `data/mca/skins/clothing/{male,female}.json`.
    pub fn load_clothing(&mut self, files: &[(String, Value)]) {
        let mut male = Vec::new();
        let mut female = Vec::new();
        for (id, value) in files {
            let Some(arr) = value.as_array() else {
                continue;
            };
            let parsed: Vec<ClothingEntry> = arr
                .iter()
                .filter_map(|v| serde_json::from_value::<ClothingEntry>(v.clone()).ok())
                .collect();
            if id.ends_with("/female") || id.ends_with(":female") {
                female.extend(parsed);
            } else if id.ends_with("/male") || id.ends_with(":male") {
                male.extend(parsed);
            }
        }
        self.male_clothing = male;
        self.female_clothing = female;
    }

    /// Carga capas de pelo desde `data/mca/hair_layers/{base,back,front,bangs,extra}.json`.
    pub fn load_hair_layers(&mut self, files: &[(String, Value)]) {
        let mut pool = HairLayerPool::default();
        for (id, value) in files {
            let Some(arr) = value.get("textures").and_then(Value::as_array) else {
                continue;
            };
            let textures: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            let key = id.rsplit('/').next().unwrap_or(id);
            let key = key.rsplit(':').next().unwrap_or(key);
            match key {
                "base" => pool.base = textures,
                "back" => pool.back = textures,
                "front" => pool.front = textures,
                "bangs" => pool.bangs = textures,
                "extra" => pool.extra = textures,
                _ => {}
            }
        }
        self.hair_layers = pool;
    }

    /// Carga reglas de regalos desde `data/mca/gifts/*.json`.
    pub fn load_gifts(&mut self, files: &[(String, Value)]) {
        let mut rules = Vec::new();
        for (id, value) in files {
            let Some(items_obj) = value.get("items").and_then(Value::as_object) else {
                continue;
            };
            let mut items = BTreeMap::new();
            let mut tags = BTreeMap::new();
            for (k, v) in items_obj {
                let Some(score) = v.as_i64() else {
                    continue;
                };
                if let Some(tag) = k.strip_prefix('#') {
                    tags.insert(tag.to_owned(), score as i32);
                } else {
                    items.insert(k.clone(), score as i32);
                }
            }
            rules.push(GiftRule {
                id: id.clone(),
                items,
                tags,
            });
        }
        self.gifts = rules;
    }

    /// Registra los árboles de diálogo cargados desde `data/mca/dialogues/*.json`.
    pub fn load_dialogues(&mut self, files: &[(String, Value)]) {
        self.dialogue_ids = files.iter().map(|(id, _)| id.clone()).collect();
        self.dialogue_ids.sort();
    }

    /// Selecciona un nombre ponderado según género (con fallback integrado).
    pub fn pick_name(&self, gender: Gender, rng: &mut Rng64) -> String {
        let list = match gender {
            Gender::Male => &self.male_names,
            Gender::Female => &self.female_names,
        };
        if list.is_empty() {
            let fallback = match gender {
                Gender::Male => FALLBACK_MALE_NAMES,
                Gender::Female => FALLBACK_FEMALE_NAMES,
            };
            return fallback[rng.range_usize(fallback.len())].to_owned();
        }
        let total: u64 = list.iter().map(|(_, w)| *w as u64).sum();
        if total == 0 {
            return list[rng.range_usize(list.len())].0.clone();
        }
        let mut roll = rng.next_u64() % total;
        for (name, w) in list {
            let w64 = *w as u64;
            if roll < w64 {
                return name.clone();
            }
            roll -= w64;
        }
        list[0].0.clone()
    }

    /// Selecciona una textura de ropa acorde a género y profesión (con fallback a `minecraft:none`).
    pub fn pick_clothing(&self, gender: Gender, profession: &str, rng: &mut Rng64) -> String {
        let pool = match gender {
            Gender::Male => &self.male_clothing,
            Gender::Female => &self.female_clothing,
        };
        let matching: Vec<&ClothingEntry> = pool
            .iter()
            .filter(|e| e.profession == profession)
            .collect();
        let candidates: Vec<&ClothingEntry> = if !matching.is_empty() {
            matching
        } else {
            let none: Vec<&ClothingEntry> = pool
                .iter()
                .filter(|e| e.profession == "minecraft:none")
                .collect();
            if !none.is_empty() { none } else { pool.iter().collect() }
        };

        if candidates.is_empty() {
            return match gender {
                Gender::Male => "mca:skins/clothing/normal/male/none/0.png".to_owned(),
                Gender::Female => "mca:skins/clothing/normal/female/none/0.png".to_owned(),
            };
        }
        candidates[rng.range_usize(candidates.len())].id.clone()
    }

    /// Evalúa la puntuación base de un regalo por ID de ítem (base para Fase 4).
    pub fn gift_score_for_item(&self, item_id: &str) -> Option<i32> {
        let mut best: Option<i32> = None;
        for rule in &self.gifts {
            if let Some(&score) = rule.items.get(item_id) {
                best = Some(best.map_or(score, |cur| cur.max(score)));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn loads_names_clothing_hair_and_gifts() {
        let mut cat = McaCatalog::new();
        cat.load_names(&[
            ("mca:spain/female".into(), json!({"Elena": 500, "Lucia": 200})),
            ("mca:spain/male".into(), json!({"Mateo": 400})),
        ]);
        cat.load_clothing(&[(
            "mca:female".into(),
            json!([
                {"id": "mca:skins/clothing/normal/female/none/0.png", "profession": "minecraft:none", "chance": 0.85},
                {"id": "mca:skins/clothing/normal/female/farmer/0.png", "profession": "minecraft:farmer", "chance": 1.0}
            ]),
        )]);
        cat.load_hair_layers(&[
            ("mca:back".into(), json!({"textures": ["mca:skins/layered_hair/back/1.png"]})),
            ("mca:bangs".into(), json!({"textures": ["mca:skins/layered_hair/bangs/1.png"]})),
        ]);
        cat.load_gifts(&[(
            "mca:flowers".into(),
            json!({"items": {"minecraft:poppy": 15, "#minecraft:small_flowers": 10}}),
        )]);
        cat.load_dialogues(&[("mca:main".into(), json!({}))]);

        let st = cat.stats();
        assert_eq!(st.female_names, 2);
        assert_eq!(st.male_names, 1);
        assert_eq!(st.female_clothing, 2);
        assert_eq!(st.hair_textures, 2);
        assert_eq!(st.gift_rules, 1);
        assert_eq!(st.dialogues, 1);

        let mut rng = Rng64::new(12345);
        assert_eq!(cat.pick_name(Gender::Male, &mut rng), "Mateo");
        assert_eq!(
            cat.pick_clothing(Gender::Female, "minecraft:farmer", &mut rng),
            "mca:skins/clothing/normal/female/farmer/0.png"
        );
        assert_eq!(cat.gift_score_for_item("minecraft:poppy"), Some(15));
    }
}
