//! Motor 1:1 fiel de MCA Reborn 8.2.3+26.3:
//! - `Dialogues.java` + `Question.java` + `Result.java` + `Actions.java` + `Constraint.java`
//! - `VillagerBrain.rewardHearts` (incluyendo penalización x2 de `Personality::Sensitive`)
//! - `GiftType.java` + `GiftPredicate.java` + `GiftSaturation.java` + `BreedableRelationship.giveGift`
//! - `SpecialCaseGift` (`mca:bouquet`, `mca:engagement_ring*`, `mca:wedding_ring*`)
//! - `Analysis.java` (desglose real de probabilidades/satisfacción para el ícono de análisis).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::{
    ConditionDef, DialogueQuestionDef, GiftTypeDef, McaCatalog, Rng64, format_mca_placeholders,
};
use crate::family::{FamilyTree, MoveState};
use crate::villager::{AgeStage, Personality, VillagerData};

/// Constantes exactas de `Config.java` en MCA Reborn 8.2.3+26.3.
pub const MARRIAGE_HEARTS_REQUIREMENT: i32 = 100;
pub const ENGAGEMENT_HEARTS_REQUIREMENT: i32 = 50;
pub const BOUQUET_HEARTS_REQUIREMENT: i32 = 10;
pub const INTERACTION_CHANCE_FATIGUE: f32 = 1.0;
pub const GIFT_DESATURATION_QUEUE_LENGTH: usize = 16;
pub const GIFT_DESATURATION_FACTOR: f32 = 0.5;
pub const GIFT_DESATURATION_EXPONENT: f64 = 0.85;
pub const GIFT_SATISFACTION_FACTOR: f64 = 0.33;
pub const GIFT_MOOD_EFFECT: f32 = 0.5;
pub const BASE_GIFT_MOOD_EFFECT: f32 = 1.0;

/// Desglose de probabilidades o satisfacción (`Analysis.java`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Analysis {
    pub summands: Vec<(String, i32)>,
}

impl Analysis {
    pub fn add(&mut self, key: impl Into<String>, value: i32) {
        if value == 0 {
            return;
        }
        let key = key.into();
        if let Some((_, existing)) = self.summands.iter_mut().find(|(k, _)| *k == key) {
            *existing += value;
        } else {
            self.summands.push((key, value));
        }
    }

    pub fn total(&self) -> i32 {
        self.summands.iter().map(|(_, v)| *v).sum()
    }

    /// Etiqueta localizada de una clave de análisis (`analysis.<key>`).
    pub fn label_es(key: &str) -> &str {
        match key {
            "base" => "Base",
            "fatigue" => "Fatiga",
            "desaturation" => "Saturación",
            "personality" => "Personalidad",
            "mood" => "Ánimo",
            "hearts" | "hearts_min" | "hearts_max" => "Corazones",
            "profession" => "Profesión",
            "trait" => "Rasgo",
            "gender" => "Género",
            "age_group" => "Edad",
            "is_married" => "Matrimonio",
            "biome" => "Bioma",
            "memory" => "Recuerdo",
            "constraints" => "Condición",
            _ => key,
        }
    }
}

/// Contexto del mundo/jugador para evaluar `Constraint` y `GiftPredicate`.
#[derive(Clone, Debug, Default)]
pub struct EvalContext<'a> {
    pub player_uuid_hex: &'a str,
    pub player_name: &'a str,
    pub held_item: Option<&'a str>,
    pub emeralds_count: u32,
    pub day_time: i64,
}

/// Resultado de ejecutar un paso del árbol de diálogos (`Dialogues.selectAnswer`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogueStepOutcome {
    /// Si el árbol continúa con una pregunta interactiva, contiene `(question_id, text, silent, answers)`.
    pub next_prompt: Option<DialoguePromptData>,
    /// Frase final o intermedia dicha por el aldeano (ya traducida desde `es_es.json`).
    pub speech: Option<String>,
    pub hearts_delta: i32,
    pub positive_fx: bool,
    pub negative_fx: bool,
    pub analysis: Option<Analysis>,
    /// Comando adicional emitido por el diálogo (`"slap"`, `"trade"`, etc.).
    pub command: Option<String>,
    pub close_screen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialoguePromptData {
    pub question_id: String,
    pub question_text: String,
    pub silent: bool,
    /// `(answer_id, label_es)`
    pub answers: Vec<(String, String)>,
}

/// Resultado de dar un regalo o ítem especial de relación (`BreedableRelationship.giveGift`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftOutcome {
    pub accepted: bool,
    pub consume_item: Option<String>,
    pub hearts_delta: i32,
    pub speech: String,
    pub analysis: Option<Analysis>,
    pub positive_fx: bool,
    pub negative_fx: bool,
    pub promised_now: bool,
    pub engaged_now: bool,
    pub married_now: bool,
}

/// Calcula el conjunto de `Constraint` activos (`Constraint.allMatching` en Java).
pub fn matching_constraints(villager: &VillagerData, player_uuid_hex: &str) -> HashSet<&'static str> {
    let mut set = HashSet::new();
    let mem = villager.memories.get(player_uuid_hex);
    let is_spouse = mem.is_some_and(|m| m.married);
    let is_engaged = mem.is_some_and(|m| m.engaged);
    let is_promised = mem.is_some_and(|m| m.promised);

    match villager.age_stage {
        AgeStage::Baby => {
            set.insert("baby");
            set.insert("!toddler");
            set.insert("!child");
            set.insert("!teen");
            set.insert("!adult");
        }
        AgeStage::Toddler => {
            set.insert("!baby");
            set.insert("toddler");
            set.insert("!child");
            set.insert("!teen");
            set.insert("!adult");
        }
        AgeStage::Child => {
            set.insert("!baby");
            set.insert("!toddler");
            set.insert("child");
            set.insert("!teen");
            set.insert("!adult");
        }
        AgeStage::Teen => {
            set.insert("!baby");
            set.insert("!toddler");
            set.insert("!child");
            set.insert("teen");
            set.insert("!adult");
        }
        AgeStage::Adult => {
            set.insert("!baby");
            set.insert("!toddler");
            set.insert("!child");
            set.insert("!teen");
            set.insert("adult");
        }
    }

    let player_node = FamilyTree::player_node_id(player_uuid_hex);
    let is_child_of_player = villager.father_id.as_deref() == Some(player_node.as_str())
        || villager.mother_id.as_deref() == Some(player_node.as_str());
    let is_family = is_spouse || is_child_of_player;

    set.insert(if is_spouse { "spouse" } else { "!spouse" });
    set.insert(if is_engaged { "engaged" } else { "!engaged" });
    set.insert(if is_promised { "promised" } else { "!promised" });
    set.insert(if is_family { "family" } else { "!family" });
    set.insert(if is_child_of_player { "kids" } else { "!kids" });
    set.insert("!parent");
    set.insert(if is_child_of_player {
        "relative"
    } else {
        "!relative"
    });
    set.insert("!orphan");

    let prof = villager.profession.as_str();
    set.insert(if prof == "minecraft:cleric" { "cleric" } else { "!cleric" });
    set.insert(if prof == "mca:adventurer" { "adventurer" } else { "!adventurer" });
    set.insert(if prof == "mca:mercenary" { "mercenary" } else { "!mercenary" });
    set.insert(if prof == "mca:outlaw" { "outlawed" } else { "!outlawed" });
    set.insert(if villager.can_trade() { "trader" } else { "!trader" });

    set.insert("peasant");
    set.insert("!noble");
    set.insert("!mayor");
    set.insert("!monarch");
    set.insert(if villager.move_state == MoveState::Follow {
        "following"
    } else {
        "!following"
    });
    set.insert(if villager.move_state == MoveState::Stay {
        "staying"
    } else {
        "!staying"
    });
    set.insert(if villager.home_village.is_some() {
        "has_village"
    } else {
        "!has_village"
    });
    set.insert("!village_has_space");
    set.insert("!hit_by");
    set.insert("!riding");

    set
}

fn constraints_match(required: &[String], active: &HashSet<&'static str>) -> bool {
    required.iter().all(|req| active.contains(req.as_str()))
}

fn divide_and_add(obj: &serde_json::Map<String, Value>, value: f64) -> f32 {
    let dividend = obj.get("dividend").and_then(Value::as_f64).unwrap_or(1.0);
    let add = obj.get("add").and_then(Value::as_f64).unwrap_or(0.0);
    let max = obj.get("max").and_then(Value::as_f64).unwrap_or(1.0);
    let res = if dividend.abs() < 1e-9 {
        add
    } else {
        (value / dividend) + add
    };
    res.clamp(0.0, max) as f32
}

/// Evalúa `GiftPredicate.test` / `InteractionPredicate.test` exactamente como en Java.
fn test_condition(
    cond: &ConditionDef,
    villager: &VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    active_constraints: &HashSet<&'static str>,
) -> f32 {
    if cond.predicates.is_empty() {
        return 0.0;
    }
    let mut factor = 1.0_f32;
    let mem = villager.memories.get(ctx.player_uuid_hex);
    let hearts = mem.map_or(0, |m| m.hearts);

    for (key, val) in &cond.predicates {
        let single = match key.as_str() {
            "profession" => val
                .as_str()
                .is_some_and(|p| villager.profession == p) as u8 as f32,
            "age_group" => val
                .as_str()
                .is_some_and(|g| villager.age_stage.id_str().eq_ignore_ascii_case(g)) as u8 as f32,
            "gender" => val
                .as_str()
                .is_some_and(|g| villager.gender.id_str().eq_ignore_ascii_case(g)) as u8 as f32,
            "min_health" => 1.0,
            "is_married" => val
                .as_bool()
                .is_some_and(|m| villager.spouse_uuid.is_some() == m) as u8 as f32,
            "has_home" | "has_village" => val
                .as_bool()
                .is_some_and(|h| villager.home_village.is_some() == h) as u8 as f32,
            "mood" => val
                .as_str()
                .is_some_and(|m| villager.mood.id_str().eq_ignore_ascii_case(m)) as u8 as f32,
            "personality" => val
                .as_str()
                .is_some_and(|p| villager.personality.id_str().eq_ignore_ascii_case(p)) as u8 as f32,
            "is_pregnant" => val.as_bool().is_some_and(|p| !p) as u8 as f32,
            "trait" => val.as_str().is_some_and(|t| {
                villager
                    .traits
                    .iter()
                    .any(|tr| tr.id_str().eq_ignore_ascii_case(t))
            }) as u8 as f32,
            "item" => val
                .as_str()
                .is_some_and(|i| ctx.held_item == Some(i)) as u8 as f32,
            "tag" => val.as_str().is_some_and(|t| {
                ctx.held_item
                    .is_some_and(|item| catalog.item_matches_tag(item, t))
            }) as u8 as f32,
            "hearts_min" => val.as_i64().is_some_and(|min_h| (hearts as i64) >= min_h) as u8 as f32,
            "hearts_max" => val.as_i64().is_some_and(|max_h| (hearts as i64) <= max_h) as u8 as f32,
            "hearts" => val
                .as_object()
                .map_or(0.0, |o| divide_and_add(o, hearts as f64)),
            "memory" => val.as_object().map_or(0.0, |o| {
                let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                let seen_val = mem
                    .and_then(|m| m.long_term_memory.get(id).copied())
                    .unwrap_or(0);
                divide_and_add(o, seen_val as f64)
            }),
            "emeralds" => val
                .as_u64()
                .is_some_and(|amt| (ctx.emeralds_count as u64) >= amt) as u8 as f32,
            "rank" => val
                .as_str()
                .is_some_and(|r| r.eq_ignore_ascii_case("peasant")) as u8 as f32,
            "time_min" => val
                .as_i64()
                .is_some_and(|t| (ctx.day_time.rem_euclid(24000)) >= t) as u8 as f32,
            "time_max" => val
                .as_i64()
                .is_some_and(|t| (ctx.day_time.rem_euclid(24000)) <= t) as u8 as f32,
            "constraints" => val.as_str().is_some_and(|list| {
                list.split(',')
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .all(|c| active_constraints.contains(c))
            }) as u8 as f32,
            _ => 0.0,
        };
        factor *= single;
    }
    factor
}

/// Tipo de diálogo de `DialogueType.java` según relación con el jugador.
pub fn dialogue_type_for(villager: &VillagerData, player_uuid_hex: &str) -> &'static str {
    let mem = villager.memories.get(player_uuid_hex);
    if mem.is_some_and(|m| m.married) {
        return "spouse";
    }
    if mem.is_some_and(|m| m.engaged) {
        return "engaged";
    }
    match villager.age_stage {
        AgeStage::Baby => "baby",
        AgeStage::Toddler => "toddler",
        AgeStage::Child => "child",
        AgeStage::Teen => "teen",
        AgeStage::Adult => "adult",
    }
}

/// Implementación exacta de `VillagerBrain.rewardHearts(ServerPlayer, int)`.
pub fn reward_hearts(
    villager: &mut VillagerData,
    player_uuid_hex: &str,
    mut hearts: i32,
) -> i32 {
    if hearts == 0 {
        return 0;
    }
    if hearts < 0 && villager.personality == Personality::Sensitive {
        // `VillagerBrain.java:543`: sensitive people doubles the loss
        hearts *= 2;
    }
    let mem = villager
        .memories
        .entry(player_uuid_hex.to_owned())
        .or_default();
    mem.interaction_fatigue = (mem.interaction_fatigue + 1).min(20);
    mem.hearts = (mem.hearts + hearts).clamp(-200, 1000);
    villager.modify_mood(hearts);
    hearts
}

fn translate_dialogue_line(
    catalog: &McaCatalog,
    villager: &VillagerData,
    ctx: &EvalContext<'_>,
    key: &str,
    rng: &mut Rng64,
) -> String {
    let dtype = dialogue_type_for(villager, ctx.player_uuid_hex);
    catalog
        .lang
        .resolve_dialogue(
            key,
            villager.personality.id_str(),
            dtype,
            ctx.player_name,
            &villager.name,
            rng,
        )
        .unwrap_or_else(|| format_mca_placeholders(key, ctx.player_name, &villager.name))
}

fn build_prompt_data(
    question: &DialogueQuestionDef,
    villager: &VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    active_constraints: &HashSet<&'static str>,
    rng: &mut Rng64,
) -> DialoguePromptData {
    let q_key = format!("dialogue.{}", question.id);
    let question_text = translate_dialogue_line(catalog, villager, ctx, &q_key, rng);

    let mut answers = Vec::new();
    for ans in &question.answers {
        if !constraints_match(&ans.constraints, active_constraints) {
            continue;
        }
        let a_key = format!("dialogue.{}.{}", question.id, ans.name);
        let label = catalog
            .lang
            .tr(&a_key)
            .map(|s| format_mca_placeholders(s, ctx.player_name, &villager.name))
            .unwrap_or_else(|| translate_dialogue_line(catalog, villager, ctx, &a_key, rng));
        answers.push((ans.name.clone(), label));
    }

    DialoguePromptData {
        question_id: question.id.clone(),
        question_text,
        silent: question.silent,
        answers,
    }
}

/// Inicia la conversación al pulsar "Hablar" (`InteractionDialogueInitMessage` → pregunta `"root"`).
pub fn start_dialogue(
    villager: &mut VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    seed: u64,
) -> DialogueStepOutcome {
    let mut rng = Rng64::new(seed);
    let start_id = if catalog.dialogues.contains_key("root") {
        "root"
    } else if catalog.dialogues.contains_key("main") {
        "main"
    } else {
        return DialogueStepOutcome {
            next_prompt: None,
            speech: Some("¡Hola! (Catálogo de diálogos no cargado)".to_owned()),
            hearts_delta: 0,
            positive_fx: false,
            negative_fx: false,
            analysis: None,
            command: None,
            close_screen: false,
        };
    };

    let Some(q) = catalog.dialogues.get(start_id) else {
        unreachable!()
    };
    if q.auto {
        let first_ans = q
            .answers
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        select_dialogue_answer_inner(villager, ctx, catalog, start_id, &first_ans, &mut rng, 0)
    } else {
        let active = matching_constraints(villager, ctx.player_uuid_hex);
        let prompt = build_prompt_data(q, villager, ctx, catalog, &active, &mut rng);
        DialogueStepOutcome {
            next_prompt: Some(prompt),
            speech: None,
            hearts_delta: 0,
            positive_fx: false,
            negative_fx: false,
            analysis: None,
            command: None,
            close_screen: false,
        }
    }
}

/// Selecciona una respuesta en una pregunta de diálogo (`Dialogues.selectAnswer` en Java).
pub fn select_dialogue_answer(
    villager: &mut VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    question_id: &str,
    answer_id: &str,
    seed: u64,
) -> DialogueStepOutcome {
    let mut rng = Rng64::new(seed);
    select_dialogue_answer_inner(villager, ctx, catalog, question_id, answer_id, &mut rng, 0)
}

fn select_dialogue_answer_inner(
    villager: &mut VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    question_id: &str,
    answer_id: &str,
    rng: &mut Rng64,
    depth: u8,
) -> DialogueStepOutcome {
    let empty_out = || DialogueStepOutcome {
        next_prompt: None,
        speech: None,
        hearts_delta: 0,
        positive_fx: false,
        negative_fx: false,
        analysis: None,
        command: None,
        close_screen: false,
    };

    if depth >= 8 {
        return empty_out();
    }
    let Some(question) = catalog.dialogues.get(question_id) else {
        return empty_out();
    };
    let Some(answer) = question
        .answers
        .iter()
        .find(|a| a.name == answer_id)
        .or_else(|| question.answers.first())
    else {
        return empty_out();
    };

    let active_constraints = matching_constraints(villager, ctx.player_uuid_hex);
    if !constraints_match(&answer.constraints, &active_constraints) || answer.results.is_empty() {
        return empty_out();
    }

    // `Result.getChances` + suma de pesos positivos exactos de `Dialogues.java:107-125`
    let fatigue = villager
        .memories
        .get(ctx.player_uuid_hex)
        .map_or(0, |m| m.interaction_fatigue);

    let mut analyses: Vec<Analysis> = Vec::with_capacity(answer.results.len());
    let mut total_weight: i32 = 0;

    for res in &answer.results {
        let mut a = Analysis::default();
        if res.base_chance != 0 {
            a.add("base", res.base_chance);
        }
        let f = (fatigue as f32 * INTERACTION_CHANCE_FATIGUE) as i32;
        if res.apply_fatigue && f > 0 {
            a.add("fatigue", f);
        }
        for cond in &res.conditions {
            let score = (cond.weight as f32
                * test_condition(cond, villager, ctx, catalog, &active_constraints))
                as i32;
            if score != 0 {
                a.add(cond.primary_key(), score);
            }
        }
        total_weight += a.total().max(0);
        analyses.push(a);
    }

    // Selección ponderada exacta
    let chosen_idx = if total_weight <= 0 {
        0
    } else {
        let mut roll = rng.range_usize(total_weight as usize) as i32;
        let mut idx = 0;
        for (i, a) in analyses.iter().enumerate() {
            roll -= a.total().max(0);
            idx = i;
            if roll < 0 {
                break;
            }
        }
        idx
    };

    let chosen_actions = &answer.results[chosen_idx].actions;

    // `Dialogues.getFinalAnalysis` (solo si el resultado tiene impacto en corazones)
    let final_analysis = if chosen_actions.is_positive() || chosen_actions.is_negative() {
        let mut fa = Analysis::default();
        for (i, a) in analyses.iter().enumerate() {
            let acts = &answer.results[i].actions;
            let sign = if acts.is_positive() {
                1
            } else if acts.is_negative() {
                -1
            } else {
                0
            };
            if sign != 0 {
                for (k, v) in &a.summands {
                    fa.add(k.clone(), v * sign);
                }
            }
        }
        Some(fa)
    } else {
        None
    };

    // Ejecutar `Actions` en orden fiel a `Actions.java`
    let mut out = empty_out();
    out.analysis = final_analysis;

    if let Some(ref mem_id) = chosen_actions.remember_id {
        let mem = villager
            .memories
            .entry(ctx.player_uuid_hex.to_owned())
            .or_default();
        mem.long_term_memory.insert(mem_id.clone(), 1);
    }

    if let Some(pos) = chosen_actions.positive {
        let applied = reward_hearts(villager, ctx.player_uuid_hex, pos);
        out.hearts_delta += applied;
        if applied > 0 {
            out.positive_fx = true;
        }
    }

    if let Some(neg) = chosen_actions.negative {
        let applied = reward_hearts(villager, ctx.player_uuid_hex, -neg);
        out.hearts_delta += applied;
        if applied < 0 {
            out.negative_fx = true;
        }
    }

    if let Some(ref say_id) = chosen_actions.say {
        let key = format!("dialogue.{say_id}");
        out.speech = Some(translate_dialogue_line(catalog, villager, ctx, &key, rng));
    }

    if let Some(ref cmd) = chosen_actions.command {
        out.command = Some(cmd.clone());
    }

    if let Some(ref next_id) = chosen_actions.next {
        if let Some(next_q) = catalog.dialogues.get(next_id) {
            if next_q.auto {
                let next_ans = next_q
                    .answers
                    .first()
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                let chained = select_dialogue_answer_inner(
                    villager,
                    ctx,
                    catalog,
                    next_id,
                    &next_ans,
                    rng,
                    depth + 1,
                );
                // Combinar resultado del paso actual + paso encadenado
                out.next_prompt = chained.next_prompt;
                if chained.speech.is_some() {
                    out.speech = chained.speech;
                }
                out.hearts_delta += chained.hearts_delta;
                out.positive_fx |= chained.positive_fx;
                out.negative_fx |= chained.negative_fx;
                if chained.analysis.is_some() {
                    out.analysis = chained.analysis;
                }
                if chained.command.is_some() {
                    out.command = chained.command;
                }
                out.close_screen = chained.close_screen;
            } else {
                let updated_constraints = matching_constraints(villager, ctx.player_uuid_hex);
                let mut prompt = build_prompt_data(
                    next_q,
                    villager,
                    ctx,
                    catalog,
                    &updated_constraints,
                    rng,
                );
                // Si el paso anterior tenía un `"say"` (ej. saludo `greet.monarch` + `next: main`),
                // mostrar ese saludo en la parte superior del cuadro de diálogo.
                if let Some(ref spoken) = out.speech
                    && prompt.silent
                {
                    prompt.question_text = spoken.clone();
                    prompt.silent = false;
                }
                out.next_prompt = Some(prompt);
            }
        } else {
            // Hoja final: el aldeano dice `dialogue.<next_id>` (ej. `dialogue.flirt.success`)
            let key = format!("dialogue.{next_id}");
            out.speech = Some(translate_dialogue_line(catalog, villager, ctx, &key, rng));
        }
    }

    out
}

/// Evalúa `GiftType.getSatisfactionFor` (`GiftType.java:161-178`).
fn gift_satisfaction(
    gift: &GiftTypeDef,
    item_id: &str,
    villager: &VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    active_constraints: &HashSet<&'static str>,
) -> Analysis {
    let mut analysis = Analysis::default();
    let base = gift
        .items
        .get(item_id)
        .copied()
        .or_else(|| {
            gift.tags
                .iter()
                .find(|(tag, _)| catalog.item_matches_tag(item_id, tag))
                .map(|(_, v)| *v)
        })
        .unwrap_or(0);
    analysis.add("base", base);

    for cond in &gift.conditions {
        let factor = test_condition(cond, villager, ctx, catalog, active_constraints);
        if factor > 0.0 {
            let boost = (factor * cond.weight as f32) as i32;
            analysis.add(cond.primary_key(), boost);
        }
    }
    analysis
}

fn gift_matches(gift: &GiftTypeDef, item_id: &str, catalog: &McaCatalog) -> bool {
    gift.items.contains_key(item_id)
        || gift
            .tags
            .keys()
            .any(|tag| catalog.item_matches_tag(item_id, tag))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GiftResponseTier {
    Fail,
    Good,
    Better,
    Best,
}

fn gift_response_tier(gift: &GiftTypeDef, sat: i32) -> GiftResponseTier {
    if sat <= gift.fail_threshold {
        GiftResponseTier::Fail
    } else if sat <= gift.good_threshold {
        GiftResponseTier::Good
    } else if sat <= gift.better_threshold {
        GiftResponseTier::Better
    } else {
        GiftResponseTier::Best
    }
}

fn gift_dialogue_key(gift: &GiftTypeDef, tier: GiftResponseTier) -> &str {
    match tier {
        GiftResponseTier::Fail => &gift.resp_fail,
        GiftResponseTier::Good => &gift.resp_good,
        GiftResponseTier::Better => &gift.resp_better,
        GiftResponseTier::Best => &gift.resp_best,
    }
}

/// Implementación fiel de `BreedableRelationship.giveGift` + `SpecialCaseGift` + `GiftSaturation`.
pub fn give_gift(
    villager: &mut VillagerData,
    ctx: &EvalContext<'_>,
    catalog: &McaCatalog,
    seed: u64,
) -> GiftOutcome {
    let mut rng = Rng64::new(seed);
    let Some(item_id) = ctx
        .held_item
        .filter(|s| !s.is_empty() && *s != "minecraft:air")
    else {
        return GiftOutcome {
            accepted: false,
            consume_item: None,
            hearts_delta: 0,
            speech: "No llevas ningún objeto en la mano para regalar.".to_owned(),
            analysis: None,
            positive_fx: false,
            negative_fx: false,
            promised_now: false,
            engaged_now: false,
            married_now: false,
        };
    };

    // 1. `SpecialCaseGift`: anillos y ramo (`RelationshipItem.java` + `Config.java`)
    let is_bouquet = item_id == "mca:bouquet";
    let is_engagement = matches!(item_id, "mca:engagement_ring" | "mca:engagement_ring_rg");
    let is_wedding = matches!(item_id, "mca:wedding_ring" | "mca:wedding_ring_rg");

    if is_bouquet || is_engagement || is_wedding {
        let mem = villager
            .memories
            .get(ctx.player_uuid_hex)
            .cloned()
            .unwrap_or_default();
        let required = if is_wedding {
            MARRIAGE_HEARTS_REQUIREMENT
        } else if is_engagement {
            ENGAGEMENT_HEARTS_REQUIREMENT
        } else {
            BOUQUET_HEARTS_REQUIREMENT
        };

        if mem.married {
            let line = translate_dialogue_line(
                catalog,
                villager,
                ctx,
                "interaction.marry.fail.marriedtoplayer",
                &mut rng,
            );
            return GiftOutcome {
                accepted: false,
                consume_item: None,
                hearts_delta: 0,
                speech: line,
                analysis: None,
                positive_fx: false,
                negative_fx: false,
                promised_now: false,
                engaged_now: false,
                married_now: false,
            };
        }

        if mem.hearts < required {
            let key = if is_wedding || is_engagement {
                "interaction.marry.fail.lowhearts"
            } else {
                "interaction.promise.fail.lowhearts"
            };
            let speech = translate_dialogue_line(catalog, villager, ctx, key, &mut rng);
            return GiftOutcome {
                accepted: false,
                consume_item: None,
                hearts_delta: 0,
                speech: format!("{speech} ({}/{required} corazones)", mem.hearts),
                analysis: None,
                positive_fx: false,
                negative_fx: true,
                promised_now: false,
                engaged_now: false,
                married_now: false,
            };
        }

        let entry = villager
            .memories
            .entry(ctx.player_uuid_hex.to_owned())
            .or_default();
        if is_wedding {
            entry.promised = true;
            entry.engaged = true;
            entry.married = true;
            villager.spouse_uuid = Some(ctx.player_uuid_hex.to_owned());
            villager.spouse_name = Some(ctx.player_name.to_owned());
            villager.modify_mood(10);
            let speech = translate_dialogue_line(
                catalog,
                villager,
                ctx,
                "interaction.marry.success",
                &mut rng,
            );
            return GiftOutcome {
                accepted: true,
                consume_item: Some(item_id.to_owned()),
                hearts_delta: 0,
                speech,
                analysis: None,
                positive_fx: true,
                negative_fx: false,
                promised_now: false,
                engaged_now: false,
                married_now: true,
            };
        } else if is_engagement {
            entry.promised = true;
            entry.engaged = true;
            villager.spouse_name = Some(ctx.player_name.to_owned());
            villager.modify_mood(6);
            let speech = translate_dialogue_line(
                catalog,
                villager,
                ctx,
                "interaction.engage.success",
                &mut rng,
            );
            return GiftOutcome {
                accepted: true,
                consume_item: Some(item_id.to_owned()),
                hearts_delta: 0,
                speech,
                analysis: None,
                positive_fx: true,
                negative_fx: false,
                promised_now: false,
                engaged_now: true,
                married_now: false,
            };
        } else {
            entry.promised = true;
            villager.spouse_name = Some(ctx.player_name.to_owned());
            villager.modify_mood(4);
            let speech = translate_dialogue_line(
                catalog,
                villager,
                ctx,
                "interaction.promise.success",
                &mut rng,
            );
            return GiftOutcome {
                accepted: true,
                consume_item: Some(item_id.to_owned()),
                hearts_delta: 0,
                speech,
                analysis: None,
                positive_fx: true,
                negative_fx: false,
                promised_now: true,
                engaged_now: false,
                married_now: false,
            };
        }
    }

    // 2. `GiftType.bestMatching` exacto (`GiftType.java:113-127`)
    let active_constraints = matching_constraints(villager, ctx.player_uuid_hex);
    let matching: Vec<&GiftTypeDef> = catalog
        .gifts
        .iter()
        .filter(|g| gift_matches(g, item_id, catalog))
        .collect();

    if matching.is_empty() {
        let speech = translate_dialogue_line(catalog, villager, ctx, "gift.fail", &mut rng);
        return GiftOutcome {
            accepted: false,
            consume_item: None,
            hearts_delta: 0,
            speech,
            analysis: None,
            positive_fx: false,
            negative_fx: true,
            promised_now: false,
            engaged_now: false,
            married_now: false,
        };
    }

    let max_priority = matching.iter().map(|g| g.priority).max().unwrap_or(0);
    let top: Vec<(&GiftTypeDef, Analysis)> = matching
        .into_iter()
        .filter(|g| g.priority == max_priority)
        .map(|g| (g, gift_satisfaction(g, item_id, villager, ctx, catalog, &active_constraints)))
        .collect();

    let (gift, mut analysis) = top
        .iter()
        .filter(|(g, a)| gift_response_tier(g, a.total()) == GiftResponseTier::Fail)
        .max_by_key(|(_, a)| a.total())
        .or_else(|| top.iter().max_by_key(|(_, a)| a.total()))
        .cloned()
        .unwrap();

    // 3. `BreedableRelationship.acceptGift` exacto (`BreedableRelationship.java:192-230`)
    let satisfaction = analysis.total();
    let response = gift_response_tier(gift, satisfaction);

    let occurrences = villager
        .gift_saturation
        .iter()
        .filter(|id| id.as_str() == item_id)
        .count() as i32;
    let penalty = ((occurrences as f64)
        * (GIFT_DESATURATION_FACTOR as f64)
        * (satisfaction.max(0) as f64).powf(GIFT_DESATURATION_EXPONENT)) as i32;
    if penalty != 0 {
        analysis.add("desaturation", -penalty);
    }

    let desaturated_total = analysis.total();
    let desaturated_response = gift_response_tier(gift, desaturated_total);
    let hearts_delta = ((desaturated_total as f64) * GIFT_SATISFACTION_FACTOR) as i32;

    let (accepted, consume_item, speech, pos_fx, neg_fx) = if response == GiftResponseTier::Fail {
        let s = translate_dialogue_line(
            catalog,
            villager,
            ctx,
            gift_dialogue_key(gift, response),
            &mut rng,
        );
        (false, None, s, false, true)
    } else if desaturated_response == GiftResponseTier::Fail {
        let s = translate_dialogue_line(catalog, villager, ctx, "gift.saturated", &mut rng);
        (false, None, s, false, true)
    } else {
        let s = translate_dialogue_line(
            catalog,
            villager,
            ctx,
            gift_dialogue_key(gift, desaturated_response),
            &mut rng,
        );
        villager.gift_saturation.push(item_id.to_owned());
        while villager.gift_saturation.len() > GIFT_DESATURATION_QUEUE_LENGTH {
            villager.gift_saturation.remove(0);
        }
        (true, Some(item_id.to_owned()), s, true, false)
    };

    let mood_delta = ((hearts_delta as f32) * GIFT_MOOD_EFFECT
        + BASE_GIFT_MOOD_EFFECT * (hearts_delta.signum() as f32)) as i32;
    villager.modify_mood(mood_delta);
    let mem = villager
        .memories
        .entry(ctx.player_uuid_hex.to_owned())
        .or_default();
    mem.hearts = (mem.hearts + hearts_delta).clamp(-200, 1000);
    if accepted {
        mem.gifts_given = mem.gifts_given.saturating_add(1);
    }

    GiftOutcome {
        accepted,
        consume_item,
        hearts_delta,
        speech,
        analysis: Some(analysis),
        positive_fx: pos_fx,
        negative_fx: neg_fx,
        promised_now: false,
        engaged_now: false,
        married_now: false,
    }
}

/// Acciones rápidas para el menú cofre de respaldo en Starling (Android),
/// todas delegando directamente al motor real de `Dialogues`, `GiftType` y `FamilyTree`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarlingSlotAction {
    MainAnswer(&'static str, &'static str, &'static str),
    Gift,
    Trade,
    CycleMove,
    FamilyTree,
    Procreate,
    Inventory,
    CycleChore,
    ToggleGuard,
}

pub const STARLING_CHEST_ACTIONS: &[(usize, StarlingSlotAction)] = &[
    (10, StarlingSlotAction::MainAnswer("chat", "Charlar", "minecraft:writable_book")),
    (11, StarlingSlotAction::MainAnswer("joke", "Bromear", "minecraft:feather")),
    (12, StarlingSlotAction::MainAnswer("story", "Contar historia", "minecraft:book")),
    (13, StarlingSlotAction::MainAnswer("rumors", "Rumores", "minecraft:map")),
    (14, StarlingSlotAction::MainAnswer("flirt", "Coquetear", "minecraft:poppy")),
    (15, StarlingSlotAction::MainAnswer("hug", "Abrazar", "mca:bouquet")),
    (16, StarlingSlotAction::MainAnswer("kiss", "Besar", "minecraft:rose_bush")),
    (18, StarlingSlotAction::Inventory),
    (19, StarlingSlotAction::CycleMove),
    (20, StarlingSlotAction::FamilyTree),
    (21, StarlingSlotAction::Gift),
    (22, StarlingSlotAction::Procreate),
    (23, StarlingSlotAction::Trade),
    (24, StarlingSlotAction::CycleChore),
    (25, StarlingSlotAction::ToggleGuard),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::villager::Gender;
    use serde_json::json;

    #[test]
    fn sensitive_villager_doubles_negative_heart_loss() {
        let cat = McaCatalog::new();
        let mut v = VillagerData::generate(1, Gender::Female, "minecraft:none", &cat);
        v.personality = Personality::Sensitive;
        let delta = reward_hearts(&mut v, "p1", -3);
        assert_eq!(delta, -6);
        assert_eq!(v.hearts_for("p1"), -6);
        assert_eq!(v.memories["p1"].interaction_fatigue, 1);
    }

    #[test]
    fn gift_saturation_reduces_repeated_gift_hearts() {
        let mut cat = McaCatalog::new();
        cat.load_gifts(&[(
            "mca:diamonds".into(),
            json!({
                "items": {"minecraft:diamond": 30},
                "thresholds": {"fail": 0, "good": 10, "better": 20}
            }),
        )]);
        cat.load_lang(&[(
            "mca:es_es".into(),
            json!({
                "gift.best/1": "¡Increíble!",
                "gift.better/1": "¡Muy bueno!",
                "gift.good/1": "Gracias.",
                "gift.saturated/1": "¡No más de estos!"
            }),
        )]);
        let mut v = VillagerData::generate(7, Gender::Male, "minecraft:none", &cat);
        let ctx = EvalContext {
            player_uuid_hex: "p1",
            player_name: "David",
            held_item: Some("minecraft:diamond"),
            emeralds_count: 0,
            day_time: 6000,
        };
        let first = give_gift(&mut v, &ctx, &cat, 1);
        let second = give_gift(&mut v, &ctx, &cat, 2);
        let third = give_gift(&mut v, &ctx, &cat, 3);
        assert!(first.accepted);
        assert_eq!(first.hearts_delta, 9); // (30 * 0.33) as i32
        assert!(second.hearts_delta < first.hearts_delta);
        assert!(third.hearts_delta <= second.hearts_delta);
    }

    #[test]
    fn dialogue_engine_runs_json_weights_and_analysis() {
        let mut cat = McaCatalog::new();
        cat.load_dialogues(&[
            (
                "mca:main".into(),
                json!({
                    "silent": true,
                    "answers": [{"name": "chat", "results": [{"actions": {"next": "chat"}}]}]
                }),
            ),
            (
                "mca:chat".into(),
                json!({
                    "auto": true,
                    "answers": [{
                        "results": [{
                            "baseChance": 10,
                            "actions": {"next": "chat.success", "positive": 5}
                        }]
                    }]
                }),
            ),
        ]);
        cat.load_lang(&[(
            "mca:es_es".into(),
            json!({"dialogue.chat.success/1": "¡Qué buen día, %player%!"}),
        )]);
        let mut v = VillagerData::generate(9, Gender::Female, "minecraft:none", &cat);
        let ctx = EvalContext {
            player_uuid_hex: "p1",
            player_name: "David",
            ..Default::default()
        };
        let out = select_dialogue_answer(&mut v, &ctx, &cat, "main", "chat", 42);
        assert_eq!(out.hearts_delta, 5);
        assert_eq!(out.speech.as_deref(), Some("¡Qué buen día, David!"));
        assert!(out.analysis.is_some());
    }
}
