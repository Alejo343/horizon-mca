//! Catálogo de datos recargables de MCA Reborn 8.2.3+26.3:
//! `mca_names`, `skins/clothing`, `hair_layers`, `gifts` (completo con prioridad/condiciones/umbrales),
//! `dialogues` (árbol completo `Question`/`Answer`/`Result`/`Actions`), `tags/item` y `mca_lang` (`es_es`/`en_us`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::village::{BuildingTypeDef, Rank, RankTaskDef};
use crate::villager::Gender;

/// Generador pseudoaleatorio determinista ligero (SplitMix64).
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

/// Predicado común usado tanto en `gifts/*.json` (`satisfaction_boost`) como en `dialogues/*.json` (`chance`).
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionDef {
    pub weight: i32,
    pub predicates: Vec<(String, Value)>,
}

impl ConditionDef {
    pub fn parse_from_json(obj: &serde_json::Map<String, Value>, weight_key: &str) -> Self {
        let weight = obj
            .get(weight_key)
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let predicates = obj
            .iter()
            .filter(|(k, _)| k.as_str() != weight_key)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Self { weight, predicates }
    }

    pub fn primary_key(&self) -> &str {
        self.predicates
            .first()
            .map(|(k, _)| k.as_str())
            .unwrap_or("condition")
    }
}

/// Definición completa de un `GiftType.java` cargado desde `data/mca/gifts/*.json`.
#[derive(Clone, Debug, Default)]
pub struct GiftTypeDef {
    pub id: String,
    pub priority: i32,
    pub conditions: Vec<ConditionDef>,
    pub items: BTreeMap<String, i32>,
    pub tags: BTreeMap<String, i32>,
    pub fail_threshold: i32,
    pub good_threshold: i32,
    pub better_threshold: i32,
    pub resp_fail: String,
    pub resp_good: String,
    pub resp_better: String,
    pub resp_best: String,
}

/// Acciones de un resultado de diálogo (`Actions.java`).
#[derive(Clone, Debug, Default)]
pub struct DialogueActionsDef {
    pub next: Option<String>,
    pub say: Option<String>,
    pub positive: Option<i32>,
    pub negative: Option<i32>,
    pub command: Option<String>,
    pub remember_id: Option<String>,
    pub quit: bool,
}

impl DialogueActionsDef {
    pub fn is_positive(&self) -> bool {
        self.positive.is_some()
    }

    pub fn is_negative(&self) -> bool {
        self.negative.is_some()
    }
}

/// Resultado ponderado dentro de una respuesta (`Result.java`).
#[derive(Clone, Debug, Default)]
pub struct DialogueResultDef {
    pub base_chance: i32,
    pub apply_fatigue: bool,
    pub conditions: Vec<ConditionDef>,
    pub actions: DialogueActionsDef,
}

/// Respuesta seleccionable dentro de una pregunta (`Answer.java`).
#[derive(Clone, Debug, Default)]
pub struct DialogueAnswerDef {
    pub name: String,
    pub priority: i32,
    pub constraints: Vec<String>,
    pub results: Vec<DialogueResultDef>,
}

/// Pregunta completa de `data/mca/dialogues/<id>.json` (`Question.java`).
#[derive(Clone, Debug, Default)]
pub struct DialogueQuestionDef {
    pub id: String,
    pub auto: bool,
    pub silent: bool,
    pub answers: Vec<DialogueAnswerDef>,
}

/// Banco de traducciones oficiales de MCA (`es_es.json` + respaldo `en_us.json`),
/// indexado también por variantes `/1`, `/2`, ... para resolución rápida en O(1).
#[derive(Clone, Debug, Default)]
pub struct McaLangBank {
    pub es_exact: HashMap<String, String>,
    pub es_variants: HashMap<String, Vec<String>>,
    pub en_exact: HashMap<String, String>,
    pub en_variants: HashMap<String, Vec<String>>,
}

impl McaLangBank {
    pub fn load(&mut self, files: &[(String, Value)]) {
        self.es_exact.clear();
        self.es_variants.clear();
        self.en_exact.clear();
        self.en_variants.clear();

        for (id, value) in files {
            let Some(obj) = value.as_object() else {
                continue;
            };
            let is_es = id.ends_with("/es_es")
                || id.ends_with(":es_es")
                || id.ends_with("_es_es")
                || id == "es_es";
            let is_en = id.ends_with("/en_us")
                || id.ends_with(":en_us")
                || id.ends_with("_en_us")
                || id == "en_us";
            if !is_es && !is_en {
                continue;
            }
            let (exact, variants) = if is_es {
                (&mut self.es_exact, &mut self.es_variants)
            } else {
                (&mut self.en_exact, &mut self.en_variants)
            };
            for (k, v) in obj {
                let Some(text) = v.as_str() else {
                    continue;
                };
                if let Some((base, suffix)) = k.rsplit_once('/')
                    && suffix.chars().all(|c| c.is_ascii_digit())
                {
                    variants
                        .entry(base.to_owned())
                        .or_default()
                        .push(text.to_owned());
                } else {
                    exact.insert(k.clone(), text.to_owned());
                }
            }
        }
        for list in self.es_variants.values_mut() {
            list.sort();
        }
        for list in self.en_variants.values_mut() {
            list.sort();
        }
    }

    pub fn key_count(&self) -> usize {
        self.es_exact.len() + self.es_variants.len()
    }

    fn pick_in<'a>(
        exact: &'a HashMap<String, String>,
        variants: &'a HashMap<String, Vec<String>>,
        key: &str,
        rng: &mut Rng64,
    ) -> Option<&'a str> {
        if let Some(list) = variants.get(key)
            && !list.is_empty()
        {
            return Some(&list[rng.range_usize(list.len())]);
        }
        exact.get(key).map(String::as_str)
    }

    /// Resuelve una clave de UI exacta (`gui.button.*`, `dialogue.main.chat`, `analysis.*`, etc.).
    pub fn tr(&self, key: &str) -> Option<&str> {
        self.es_exact
            .get(key)
            .or_else(|| self.en_exact.get(key))
            .map(String::as_str)
    }

    /// Resuelve un diálogo con la jerarquía exacta de MCA Reborn:
    /// 1) `es_es` personalidad (`<personality>.<key>`)
    /// 2) `es_es` tipo de relación (`<dialogue_type>.<key>`)
    /// 3) `es_es` genérico (`<key>`)
    /// 4) `en_us` respaldo con la misma jerarquía.
    pub fn resolve_dialogue(
        &self,
        key: &str,
        personality_id: &str,
        dialogue_type: &str,
        player_name: &str,
        villager_name: &str,
        rng: &mut Rng64,
    ) -> Option<String> {
        let pers_key = format!("{personality_id}.{key}");
        let type_key = format!("{dialogue_type}.{key}");

        let raw = Self::pick_in(&self.es_exact, &self.es_variants, &pers_key, rng)
            .or_else(|| Self::pick_in(&self.es_exact, &self.es_variants, &type_key, rng))
            .or_else(|| Self::pick_in(&self.es_exact, &self.es_variants, key, rng))
            .or_else(|| Self::pick_in(&self.en_exact, &self.en_variants, &pers_key, rng))
            .or_else(|| Self::pick_in(&self.en_exact, &self.en_variants, &type_key, rng))
            .or_else(|| Self::pick_in(&self.en_exact, &self.en_variants, key, rng))?;

        Some(format_mca_placeholders(raw, player_name, villager_name))
    }
}

pub fn format_mca_placeholders(raw: &str, player_name: &str, villager_name: &str) -> String {
    raw.replace("%player%", player_name)
        .replace("%villager%", villager_name)
        .replace("%supporter%", "Aldeano")
        .replace("%1$s", player_name)
        .replace("%2$s", villager_name)
        .replace("%s", player_name)
}

/// Oferta oficial de comercio de Cultista o Aventurero (`data/mca/villager_trade/*.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecialTradeOffer {
    pub id: String,
    pub profession: String,
    pub wants_item: String,
    pub wants_count: u32,
    pub gives_item: String,
    pub gives_count: u32,
    pub max_uses: u32,
    pub xp: u32,
}

/// Punto clave de horario diario de aldeanos MCA (`data/mca/timeline/villager_schedules.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleKeyframe {
    pub ticks: i64,
    pub activity: String,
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
    pub lang_keys: usize,
}

/// Catálogo unificado de recursos de dominio MCA recargable en servidor.
#[derive(Clone, Debug, Default)]
pub struct McaCatalog {
    pub male_names: Vec<(String, u32)>,
    pub female_names: Vec<(String, u32)>,
    pub male_clothing: Vec<ClothingEntry>,
    pub female_clothing: Vec<ClothingEntry>,
    pub hair_layers: HairLayerPool,
    pub gifts: Vec<GiftTypeDef>,
    pub dialogues: HashMap<String, DialogueQuestionDef>,
    pub item_tags: HashMap<String, Vec<String>>,
    pub lang: McaLangBank,
    pub building_types: Vec<BuildingTypeDef>,
    pub rank_tasks: BTreeMap<Rank, Vec<RankTaskDef>>,
    /// Tradeos oficiales cargados desde `data/mca/villager_trade/` (`"cultist"` / `"adventurer"`).
    pub special_trades: BTreeMap<String, Vec<SpecialTradeOffer>>,
    /// Horarios oficiales cargados desde `data/mca/timeline/villager_schedules.json`.
    pub schedules: BTreeMap<String, Vec<ScheduleKeyframe>>,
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
            dialogues: self.dialogues.len(),
            lang_keys: self.lang.key_count(),
        }
    }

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

    /// Carga los 26 tipos oficiales de edificio desde `data/mca/building_types/*.json`.
    pub fn load_building_types(&mut self, files: &[(String, Value)]) {
        let mut out = Vec::new();
        for (id, value) in files {
            let name = id
                .rsplit('/')
                .next()
                .unwrap_or(id)
                .rsplit(':')
                .next()
                .unwrap_or(id)
                .to_owned();
            if let Some(bt) = BuildingTypeDef::from_json(name, value) {
                out.push(bt);
            }
        }
        out.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.name.cmp(&b.name)));
        self.building_types = out;
    }

    /// Carga las tareas oficiales de rango desde `data/mca/tasks/*.json` (`Tasks.java`).
    pub fn load_tasks(&mut self, files: &[(String, Value)]) {
        let mut map: BTreeMap<Rank, Vec<RankTaskDef>> = BTreeMap::new();
        for (id, value) in files {
            let Some(arr) = value.as_array() else {
                continue;
            };
            let key = id
                .rsplit('/')
                .next()
                .unwrap_or(id)
                .rsplit(':')
                .next()
                .unwrap_or(id);
            let rank = Rank::from_name(key);
            let list: Vec<RankTaskDef> = arr.iter().filter_map(RankTaskDef::from_json).collect();
            map.insert(rank, list);
        }
        self.rank_tasks = map;
    }

    /// Carga completa de `data/mca/gifts/*.json` siguiendo `GiftType.fromJson`.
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

            let conditions = value
                .get("conditions")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_object)
                        .map(|o| ConditionDef::parse_from_json(o, "satisfaction_boost"))
                        .collect()
                })
                .unwrap_or_default();

            let priority = value.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32;
            let thresholds = value.get("thresholds").and_then(Value::as_object);
            let fail_threshold = thresholds
                .and_then(|t| t.get("fail"))
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            let good_threshold = thresholds
                .and_then(|t| t.get("good"))
                .and_then(Value::as_i64)
                .unwrap_or(10) as i32;
            let better_threshold = thresholds
                .and_then(|t| t.get("better"))
                .and_then(Value::as_i64)
                .unwrap_or(20) as i32;

            let resp = value.get("responses").and_then(Value::as_object);
            let resp_of = |key: &str, default_val: &str| -> String {
                resp.and_then(|r| r.get(key))
                    .and_then(Value::as_str)
                    .unwrap_or(default_val)
                    .to_owned()
            };

            rules.push(GiftTypeDef {
                id: id.clone(),
                priority,
                conditions,
                items,
                tags,
                fail_threshold,
                good_threshold,
                better_threshold,
                resp_fail: resp_of("fail", "gift.fail"),
                resp_good: resp_of("good", "gift.good"),
                resp_better: resp_of("better", "gift.better"),
                resp_best: resp_of("best", "gift.best"),
            });
        }
        self.gifts = rules;
    }

    /// Carga completa de `data/mca/dialogues/*.json` siguiendo `Dialogues.loadDialogue` + `Question.fromJson`.
    pub fn load_dialogues(&mut self, files: &[(String, Value)]) {
        self.dialogues.clear();
        for (raw_id, value) in files {
            let Some(obj) = value.as_object() else {
                continue;
            };
            let Some(answers_arr) = obj.get("answers").and_then(Value::as_array) else {
                continue;
            };

            // El ID del diálogo en MCA es el nombre de archivo sin namespace ni ruta (`chat.topic`, `main`, `root`...).
            let id = raw_id
                .rsplit('/')
                .next()
                .unwrap_or(raw_id)
                .rsplit(':')
                .next()
                .unwrap_or(raw_id)
                .to_owned();

            let auto = obj.get("auto").and_then(Value::as_bool).unwrap_or(false);
            let silent = obj.get("silent").and_then(Value::as_bool).unwrap_or(false);

            let mut answers = Vec::new();
            for (idx, ans_val) in answers_arr.iter().enumerate() {
                let Some(ans_obj) = ans_val.as_object() else {
                    continue;
                };
                let name = ans_obj
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("ans_{idx}"));
                let priority = ans_obj
                    .get("priority")
                    .and_then(Value::as_i64)
                    .unwrap_or(0) as i32;
                let constraints = ans_obj
                    .get("constraints")
                    .and_then(Value::as_str)
                    .map(|s| {
                        s.split(',')
                            .map(str::trim)
                            .filter(|c| !c.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();

                let mut results = Vec::new();
                if let Some(res_arr) = ans_obj.get("results").and_then(Value::as_array) {
                    for res_val in res_arr {
                        let Some(res_obj) = res_val.as_object() else {
                            continue;
                        };
                        let base_chance = res_obj
                            .get("baseChance")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32;
                        let apply_fatigue = res_obj
                            .get("applyFatigue")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let conditions = res_obj
                            .get("conditions")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_object)
                                    .map(|o| ConditionDef::parse_from_json(o, "chance"))
                                    .collect()
                            })
                            .unwrap_or_default();

                        let mut actions = DialogueActionsDef::default();
                        if let Some(act_obj) = res_obj.get("actions").and_then(Value::as_object) {
                            actions.next = act_obj
                                .get("next")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            actions.say = act_obj
                                .get("say")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            actions.positive = act_obj
                                .get("positive")
                                .and_then(Value::as_i64)
                                .map(|v| v as i32);
                            actions.negative = act_obj
                                .get("negative")
                                .and_then(Value::as_i64)
                                .map(|v| v as i32);
                            actions.command = act_obj
                                .get("command")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            actions.remember_id = act_obj
                                .get("remember")
                                .and_then(Value::as_object)
                                .and_then(|r| r.get("id"))
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            actions.quit = act_obj.contains_key("quit") || actions.next.is_none();
                        }
                        results.push(DialogueResultDef {
                            base_chance,
                            apply_fatigue,
                            conditions,
                            actions,
                        });
                    }
                }

                answers.push(DialogueAnswerDef {
                    name,
                    priority,
                    constraints,
                    results,
                });
            }

            // `baseConditions` de `Question.fromJson` (inyectado en cada answer.results[r])
            if let Some(base_conds) = obj.get("baseConditions").and_then(Value::as_array) {
                for (r_idx, cond_list_val) in base_conds.iter().enumerate() {
                    let Some(cond_list) = cond_list_val.as_array() else {
                        continue;
                    };
                    for cond_val in cond_list {
                        let Some(cond_obj) = cond_val.as_object() else {
                            continue;
                        };
                        let pred = ConditionDef::parse_from_json(cond_obj, "chance");
                        for ans in &mut answers {
                            if let Some(res) = ans.results.get_mut(r_idx) {
                                res.conditions.push(pred.clone());
                            }
                        }
                    }
                }
            }

            answers.sort_by_key(|a| a.priority);
            self.dialogues.insert(
                id.clone(),
                DialogueQuestionDef {
                    id,
                    auto,
                    silent,
                    answers,
                },
            );
        }
    }

    pub fn load_lang(&mut self, files: &[(String, Value)]) {
        self.lang.load(files);
    }

    /// Carga los tradeos exclusivos de Cultistas y Aventureros (`data/mca/villager_trade/`).
    pub fn load_villager_trades(&mut self, files: &[(String, Value)]) {
        let mut by_prof: BTreeMap<String, Vec<SpecialTradeOffer>> = BTreeMap::new();
        for (raw_id, value) in files {
            let Some(obj) = value.as_object() else {
                continue;
            };
            let prof = if raw_id.contains("cultist") {
                "cultist"
            } else if raw_id.contains("adventurer") {
                "adventurer"
            } else {
                continue;
            };
            let Some(wants) = obj.get("wants").and_then(Value::as_object) else {
                continue;
            };
            let Some(gives) = obj.get("gives").and_then(Value::as_object) else {
                continue;
            };
            let Some(wants_item) = wants.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(gives_item) = gives.get("id").and_then(Value::as_str) else {
                continue;
            };
            let wants_count = wants
                .get("count")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)))
                .unwrap_or(1)
                .clamp(1, 64) as u32;
            let gives_count = gives
                .get("count")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)))
                .unwrap_or(1)
                .clamp(1, 64) as u32;
            let max_uses = obj
                .get("max_uses")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)))
                .unwrap_or(1) as u32;
            let xp = obj
                .get("xp")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)))
                .unwrap_or(1) as u32;
            by_prof
                .entry(prof.to_owned())
                .or_default()
                .push(SpecialTradeOffer {
                    id: raw_id.clone(),
                    profession: prof.to_owned(),
                    wants_item: wants_item.to_owned(),
                    wants_count,
                    gives_item: gives_item.to_owned(),
                    gives_count,
                    max_uses,
                    xp,
                });
        }
        for list in by_prof.values_mut() {
            list.sort_by(|a, b| a.id.cmp(&b.id));
        }
        self.special_trades = by_prof;
    }

    /// Devuelve las ofertas de comercio para una profesión especial (`mca:cultist` o `mca:adventurer`).
    pub fn special_trades_for(&self, profession: &str) -> &[SpecialTradeOffer] {
        let key = profession
            .strip_prefix("mca:")
            .or_else(|| profession.strip_prefix("minecraft:"))
            .unwrap_or(profession);
        self.special_trades
            .get(key)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Carga los horarios oficiales de MCA (`data/mca/timeline/villager_schedules.json`).
    pub fn load_schedules(&mut self, files: &[(String, Value)]) {
        let mut out: BTreeMap<String, Vec<ScheduleKeyframe>> = BTreeMap::new();
        for (_id, value) in files {
            let Some(tracks) = value.get("tracks").and_then(Value::as_object) else {
                continue;
            };
            for (track_name, track_val) in tracks {
                let Some(keyframes) = track_val.get("keyframes").and_then(Value::as_array) else {
                    continue;
                };
                let mut entries = Vec::new();
                for kf in keyframes {
                    if let (Some(ticks), Some(act)) = (
                        kf.get("ticks").and_then(Value::as_i64),
                        kf.get("value").and_then(Value::as_str),
                    ) {
                        entries.push(ScheduleKeyframe {
                            ticks,
                            activity: act.to_owned(),
                        });
                    }
                }
                entries.sort_by_key(|k| k.ticks);
                if !entries.is_empty() {
                    out.insert(track_name.clone(), entries);
                }
            }
        }
        self.schedules = out;
    }

    /// Actividad programada de un aldeano según la hora del día (`0..24000`).
    pub fn activity_at(&self, track: &str, day_time: i64) -> &str {
        let Some(frames) = self.schedules.get(track) else {
            return "minecraft:idle";
        };
        let tod = day_time.rem_euclid(24_000);
        let mut current = frames
            .last()
            .map(|f| f.activity.as_str())
            .unwrap_or("minecraft:idle");
        for f in frames {
            if f.ticks <= tod {
                current = f.activity.as_str();
            } else {
                break;
            }
        }
        current
    }

    /// Comprueba si `item_id` pertenece a una etiqueta de ítem (`#minecraft:flowers`, `#minecraft:fishes`, etc.).
    pub fn item_matches_tag(&self, item_id: &str, tag: &str) -> bool {
        let tag = tag.strip_prefix('#').unwrap_or(tag);
        if let Some(entries) = self.item_tags.get(tag)
            && entries.iter().any(|e| e == item_id)
        {
            return true;
        }
        builtin_item_matches_tag(item_id, tag)
    }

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
        let mut pick = rng.next_u64() % total;
        for (name, w) in list {
            let w64 = *w as u64;
            if pick < w64 {
                return name.clone();
            }
            pick -= w64;
        }
        list[0].0.clone()
    }

    pub fn pick_clothing(&self, gender: Gender, profession: &str, rng: &mut Rng64) -> String {
        let pool = match gender {
            Gender::Male => &self.male_clothing,
            Gender::Female => &self.female_clothing,
        };
        if pool.is_empty() {
            return match gender {
                Gender::Male => "mca:skins/clothing/normal/male/none/0.png".to_owned(),
                Gender::Female => "mca:skins/clothing/normal/female/none/0.png".to_owned(),
            };
        }
        let matching: Vec<&ClothingEntry> =
            pool.iter().filter(|e| e.profession == profession).collect();
        let candidates: Vec<&ClothingEntry> = if !matching.is_empty() {
            matching
        } else {
            let none_match: Vec<&ClothingEntry> = pool
                .iter()
                .filter(|e| e.profession == "minecraft:none" || e.profession.is_empty())
                .collect();
            if !none_match.is_empty() {
                none_match
            } else {
                pool.iter().collect()
            }
        };

        let total: f32 = candidates.iter().map(|c| c.chance.max(0.01)).sum();
        let mut pick = rng.next_f32() * total;
        for entry in &candidates {
            let w = entry.chance.max(0.01);
            if pick <= w {
                return entry.id.clone();
            }
            pick -= w;
        }
        candidates[0].id.clone()
    }
}

/// Expansión rápida de tags estándar de Minecraft 26.3 usados en `data/mca/gifts/*.json`.
fn builtin_item_matches_tag(item_id: &str, tag: &str) -> bool {
    let short = item_id.strip_prefix("minecraft:").unwrap_or(item_id);
    match tag {
        "minecraft:flowers" | "minecraft:small_flowers" => matches!(
            short,
            "dandelion"
                | "poppy"
                | "blue_orchid"
                | "allium"
                | "azure_bluet"
                | "red_tulip"
                | "orange_tulip"
                | "white_tulip"
                | "pink_tulip"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "wither_rose"
                | "torchflower"
                | "sunflower"
                | "lilac"
                | "rose_bush"
                | "peony"
                | "pitcher_plant"
                | "pink_petals"
                | "cherry_leaves"
                | "flowering_azalea"
        ),
        "minecraft:fishes" => matches!(
            short,
            "cod" | "cooked_cod" | "salmon" | "cooked_salmon" | "tropical_fish" | "pufferfish"
        ),
        "minecraft:music_discs" => short.starts_with("music_disc_"),
        "minecraft:wool" => short.ends_with("_wool"),
        "minecraft:candles" => short == "candle" || short.ends_with("_candle"),
        "minecraft:banners" => short.ends_with("_banner"),
        "minecraft:beds" => short.ends_with("_bed"),
        "minecraft:planks" => short.ends_with("_planks"),
        "minecraft:logs" => short.ends_with("_log") || short.ends_with("_wood") || short.ends_with("_stem"),
        "minecraft:swords" => short.ends_with("_sword"),
        "minecraft:axes" => short.ends_with("_axe"),
        "minecraft:pickaxes" => short.ends_with("_pickaxe"),
        "minecraft:shovels" => short.ends_with("_shovel"),
        "minecraft:hoes" => short.ends_with("_hoe"),
        "minecraft:saplings" => short.ends_with("_sapling"),
        "minecraft:coals" => matches!(short, "coal" | "charcoal"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn loads_full_gift_and_dialogue_schemas() {
        let mut cat = McaCatalog::new();
        cat.load_gifts(&[(
            "mca:flowers".into(),
            json!({
                "priority": 1,
                "conditions": [{"age_group": "child", "satisfaction_boost": 10}],
                "thresholds": {"fail": 0, "good": 10, "better": 20},
                "responses": {"good": "gift.flowers.good"},
                "items": {"#minecraft:flowers": 5, "mca:bouquet": 25}
            }),
        )]);
        assert_eq!(cat.gifts.len(), 1);
        assert_eq!(cat.gifts[0].priority, 1);
        assert_eq!(cat.gifts[0].tags.get("minecraft:flowers"), Some(&5));
        assert!(cat.item_matches_tag("minecraft:poppy", "#minecraft:flowers"));

        cat.load_dialogues(&[(
            "mca:chat".into(),
            json!({
                "auto": true,
                "answers": [{
                    "results": [{
                        "baseChance": 5,
                        "conditions": [{"chance": 4, "personality": "gloomy"}],
                        "actions": {"next": "chat.topic", "positive": 5}
                    }]
                }]
            }),
        )]);
        let q = cat.dialogues.get("chat").expect("chat loaded");
        assert!(q.auto);
        assert_eq!(q.answers[0].results[0].actions.positive, Some(5));
    }

    #[test]
    fn lang_bank_prefers_spanish_base_over_english_personality_override() {
        let mut bank = McaLangBank::default();
        bank.load(&[
            (
                "mca:es_es".into(),
                json!({"dialogue.flirt.success/1": "¡Eres muy valiente, %player%!"}),
            ),
            (
                "mca:en_us".into(),
                json!({"flirty.dialogue.flirt.success/1": "You are irresistible!"}),
            ),
        ]);
        let mut rng = Rng64::new(1);
        let line = bank
            .resolve_dialogue("dialogue.flirt.success", "flirty", "adult", "David", "Elena", &mut rng)
            .unwrap();
        assert_eq!(line, "¡Eres muy valiente, David!");
    }

    #[test]
    fn loads_cultist_adventurer_trades_and_schedules() {
        let mut cat = McaCatalog::new();
        cat.load_villager_trades(&[
            (
                "mca:cultist/1/sirben_baby_boy".into(),
                json!({
                    "wants": {"id": "minecraft:emerald", "count": 5.0},
                    "gives": {"id": "mca:sirben_baby_boy"},
                    "max_uses": 1.0,
                    "xp": 1.0
                }),
            ),
            (
                "mca:adventurer/1/golden_apple".into(),
                json!({
                    "wants": {"id": "minecraft:emerald", "count": 8.0},
                    "gives": {"id": "minecraft:golden_apple"},
                    "max_uses": 3.0,
                    "xp": 10.0
                }),
            ),
        ]);
        let cult = cat.special_trades_for("mca:cultist");
        assert_eq!(cult.len(), 1);
        assert_eq!(cult[0].wants_count, 5);
        assert_eq!(cult[0].gives_item, "mca:sirben_baby_boy");
        assert_eq!(cat.special_trades_for("mca:adventurer").len(), 1);

        cat.load_schedules(&[(
            "mca:villager_schedules".into(),
            json!({
                "tracks": {
                    "mca:gameplay/default_villager_activity": {
                        "keyframes": [
                            {"ticks": 10, "value": "minecraft:idle"},
                            {"ticks": 2000, "value": "minecraft:work"},
                            {"ticks": 12500, "value": "minecraft:rest"}
                        ]
                    }
                }
            }),
        )]);
        assert_eq!(
            cat.activity_at("mca:gameplay/default_villager_activity", 3000),
            "minecraft:work"
        );
        assert_eq!(
            cat.activity_at("mca:gameplay/default_villager_activity", 14000),
            "minecraft:rest"
        );
    }
}
