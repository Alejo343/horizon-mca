//! Motor de interacciones sociales, regalos, compromiso/matrimonio y diálogos de MCA.

use serde::{Deserialize, Serialize};

use crate::catalog::{McaCatalog, Rng64};
use crate::villager::{Mood, Personality, VillagerData};

/// Acciones sociales disponibles en `InteractScreen` y en el menú cofre de respaldo (Starling).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocialAction {
    Chat,
    Joke,
    ShakeHand,
    TellStory,
    Flirt,
    Hug,
    Kiss,
    Gift,
    Propose,
}

impl SocialAction {
    pub const ALL: &'static [Self] = &[
        Self::Chat,
        Self::Joke,
        Self::ShakeHand,
        Self::TellStory,
        Self::Flirt,
        Self::Hug,
        Self::Kiss,
        Self::Gift,
        Self::Propose,
    ];

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Chat => "Charlar",
            Self::Joke => "Bromear",
            Self::ShakeHand => "Saludar",
            Self::TellStory => "Contar historia",
            Self::Flirt => "Coquetear",
            Self::Hug => "Abrazar",
            Self::Kiss => "Besar",
            Self::Gift => "Regalar",
            Self::Propose => "Proponer",
        }
    }

    pub fn icon_item(self) -> &'static str {
        match self {
            Self::Chat => "minecraft:writable_book",
            Self::Joke => "minecraft:feather",
            Self::ShakeHand => "minecraft:sunflower",
            Self::TellStory => "minecraft:book",
            Self::Flirt => "minecraft:poppy",
            Self::Hug => "mca:bouquet",
            Self::Kiss => "minecraft:rose_bush",
            Self::Gift => "minecraft:emerald",
            Self::Propose => "mca:wedding_ring",
        }
    }

    pub fn min_hearts_hint(self) -> i32 {
        match self {
            Self::Flirt => 15,
            Self::Hug => 45,
            Self::Kiss => 75,
            Self::Propose => 100,
            _ => -100,
        }
    }
}

/// Resultado evaluado por el servidor al ejecutar una acción social.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionOutcome {
    pub success: bool,
    pub hearts_delta: i32,
    pub new_hearts: i32,
    pub mood_delta: i32,
    pub speech: String,
    /// Ítem a consumir (1 unidad) del jugador en supervivencia, si aplica (regalo o anillo).
    pub consume_item: Option<String>,
    pub engaged_now: bool,
    pub married_now: bool,
}

/// Saludo contextual al abrir `InteractScreen`.
pub fn greeting_for(villager: &VillagerData, player_name: &str, player_uuid_hex: &str) -> String {
    let mem = villager.memories.get(player_uuid_hex);
    let hearts = mem.map_or(0, |m| m.hearts);
    if mem.is_some_and(|m| m.married) {
        return format!("¡Hola cariño, {player_name}! Qué alegría verte de nuevo.");
    }
    if mem.is_some_and(|m| m.engaged) {
        return format!("¡{player_name}! Ya casi llega nuestra boda, ¿cómo estás?");
    }
    match hearts {
        80.. => format!("¡{player_name}! Siempre me alegra el día verte por aquí."),
        30..=79 => format!("¡Hola {player_name}! ¿Qué tal va tu aventura hoy?"),
        0..=29 => match villager.personality {
            Personality::Grumpy => format!("¿Qué quieres, {player_name}? Tengo cosas que hacer."),
            Personality::Flirty => format!("Vaya, vaya... hola, {player_name}."),
            Personality::Sleepy => format!("*Bosteza*... Hola, {player_name}."),
            Personality::Jovial | Personality::Friendly => {
                format!("¡Hola {player_name}! Qué gusto saludarte.")
            }
            _ => format!("Hola, {player_name}. ¿Necesitas algo?"),
        },
        _ => format!("No tengo muchas ganas de hablar ahora, {player_name}..."),
    }
}

/// Probabilidad base (0.05..=0.95) según acción, personalidad, corazones, ánimo y fatiga.
fn success_chance(
    action: SocialAction,
    villager: &VillagerData,
    hearts: i32,
    fatigue: u16,
    married: bool,
) -> f32 {
    let base: f32 = match action {
        SocialAction::Chat => 0.80,
        SocialAction::ShakeHand => 0.85,
        SocialAction::Joke => 0.68,
        SocialAction::TellStory => 0.72,
        SocialAction::Flirt => if hearts >= 15 || married { 0.65 } else { 0.25 },
        SocialAction::Hug => if hearts >= 45 || married { 0.75 } else { 0.15 },
        SocialAction::Kiss => if hearts >= 75 || married { 0.80 } else { 0.08 },
        SocialAction::Gift | SocialAction::Propose => 1.0,
    };

    let pers_mod: f32 = match (villager.personality, action) {
        (Personality::Friendly | Personality::Jovial, SocialAction::Chat | SocialAction::Joke) => 0.15,
        (Personality::Witty | Personality::Playful, SocialAction::Joke | SocialAction::TellStory) => 0.18,
        (Personality::Flirty, SocialAction::Flirt | SocialAction::Kiss) => 0.22,
        (Personality::Grumpy, SocialAction::Joke | SocialAction::Flirt) => -0.18,
        (Personality::Sensitive, SocialAction::Hug | SocialAction::TellStory) => 0.15,
        (Personality::Sensitive, SocialAction::Joke) => -0.10,
        (Personality::Peaceful, SocialAction::Chat | SocialAction::ShakeHand) => 0.12,
        (Personality::Confident, SocialAction::Flirt | SocialAction::TellStory) => 0.10,
        (Personality::Lazy | Personality::Sleepy, SocialAction::TellStory) => -0.08,
        _ => 0.0,
    };

    let mood_mod = (villager.mood_points as f32) * 0.015;
    let heart_mod = (hearts.clamp(-50, 120) as f32) * 0.002;
    let fatigue_penalty = (fatigue.min(12) as f32) * 0.055;

    (base + pers_mod + mood_mod + heart_mod - fatigue_penalty).clamp(0.05, 0.96)
}

fn pick_line<'a>(lines: &'a [&'a str], rng: &mut Rng64) -> &'a str {
    lines[rng.range_usize(lines.len())]
}

/// Evalúa y aplica una acción social sobre `villager` (actualiza memoria, corazones y ánimo).
pub fn perform_action(
    villager: &mut VillagerData,
    player_uuid_hex: &str,
    player_name: &str,
    action: SocialAction,
    held_item: Option<&str>,
    catalog: &McaCatalog,
    seed: u64,
) -> InteractionOutcome {
    let mut rng = Rng64::new(seed);
    let current = villager
        .memories
        .get(player_uuid_hex)
        .cloned()
        .unwrap_or_default();

    // 1. Caso especial: Proponer compromiso / matrimonio con anillo
    if action == SocialAction::Propose {
        let item = held_item.unwrap_or("");
        let is_engagement = matches!(item, "mca:engagement_ring" | "mca:engagement_ring_rg");
        let is_wedding = matches!(item, "mca:wedding_ring" | "mca:wedding_ring_rg");

        if !is_engagement && !is_wedding {
            return InteractionOutcome {
                success: false,
                hearts_delta: 0,
                new_hearts: current.hearts,
                mood_delta: 0,
                speech: "Necesitas sostener un anillo de compromiso o de bodas en tu mano para proponerme eso.".to_owned(),
                consume_item: None,
                engaged_now: false,
                married_now: false,
            };
        }
        if current.married {
            return InteractionOutcome {
                success: true,
                hearts_delta: 0,
                new_hearts: current.hearts,
                mood_delta: 1,
                speech: format!("¡Ya estamos casados, {player_name}! Pero qué detalle tan lindo."),
                consume_item: None,
                engaged_now: false,
                married_now: false,
            };
        }
        let needed = if is_engagement { 60 } else { 100 };
        if current.hearts < needed {
            let new_h = villager.adjust_hearts(player_uuid_hex, -3);
            return InteractionOutcome {
                success: false,
                hearts_delta: -3,
                new_hearts: new_h,
                mood_delta: -1,
                speech: format!(
                    "¡Es demasiado pronto, {player_name}! Necesitamos conocernos mejor ({}/{} corazones).",
                    current.hearts, needed
                ),
                consume_item: None,
                engaged_now: false,
                married_now: false,
            };
        }

        let mem = villager
            .memories
            .entry(player_uuid_hex.to_owned())
            .or_default();
        let (engaged_now, married_now, delta, speech) = if is_wedding {
            mem.engaged = true;
            mem.married = true;
            mem.hearts = (mem.hearts + 25).clamp(-200, 1000);
            villager.spouse_uuid = Some(player_uuid_hex.to_owned());
            (
                false,
                true,
                25,
                format!("¡Sí, acepto casarme contigo, {player_name}! ¡Hoy es el día más feliz de mi vida!"),
            )
        } else {
            mem.engaged = true;
            mem.hearts = (mem.hearts + 15).clamp(-200, 1000);
            (
                true,
                false,
                15,
                format!("¡Sí, quiero comprometerme contigo, {player_name}! Solo falta el anillo de bodas."),
            )
        };
        let new_h = mem.hearts;
        villager.mood_points = (villager.mood_points + 6).clamp(-20, 20);
        villager.mood = Mood::from_points(villager.mood_points);
        return InteractionOutcome {
            success: true,
            hearts_delta: delta,
            new_hearts: new_h,
            mood_delta: 6,
            speech,
            consume_item: Some(item.to_owned()),
            engaged_now,
            married_now,
        };
    }

    // 2. Caso especial: Regalar el ítem en mano usando `data/mca/gifts/*.json`
    if action == SocialAction::Gift {
        let Some(item_id) = held_item.filter(|s| !s.is_empty() && *s != "minecraft:air") else {
            return InteractionOutcome {
                success: false,
                hearts_delta: 0,
                new_hearts: current.hearts,
                mood_delta: 0,
                speech: "No llevas ningún objeto en la mano para regalarme.".to_owned(),
                consume_item: None,
                engaged_now: false,
                married_now: false,
            };
        };

        let mut score = catalog
            .gift_score_for_item(item_id)
            .unwrap_or_else(|| default_gift_score(item_id));

        // Bonificaciones por personalidad
        if villager.personality == Personality::Greedy
            && (item_id.contains("gold") || item_id.contains("diamond") || item_id.contains("emerald"))
        {
            score += 10;
        } else if villager.personality == Personality::Flirty && item_id == "mca:bouquet" {
            score += 12;
        } else if villager.personality == Personality::Sensitive && item_id.contains("sword") {
            score -= 8;
        }

        // Escalar a corazones razonables (-10..+35)
        let hearts_delta = if score >= 35 {
            28
        } else if score >= 20 {
            18
        } else if score >= 10 {
            11
        } else if score > 0 {
            6
        } else if score == 0 {
            2
        } else {
            score.max(-10)
        };

        let mem = villager
            .memories
            .entry(player_uuid_hex.to_owned())
            .or_default();
        mem.hearts = (mem.hearts + hearts_delta).clamp(-200, 1000);
        mem.gifts_given = mem.gifts_given.saturating_add(1);
        mem.interaction_fatigue = mem.interaction_fatigue.saturating_sub(1);
        let new_h = mem.hearts;

        let mood_delta = if hearts_delta >= 15 {
            4
        } else if hearts_delta > 0 {
            2
        } else {
            -2
        };
        villager.mood_points = (villager.mood_points + mood_delta).clamp(-20, 20);
        villager.mood = Mood::from_points(villager.mood_points);

        let short_item = item_id
            .split(':')
            .nth(1)
            .unwrap_or(item_id)
            .replace('_', " ");
        let speech = if hearts_delta >= 18 {
            format!("¡Guau, un regalo increíble ({short_item})! ¡Muchísimas gracias, {player_name}!")
        } else if hearts_delta >= 6 {
            format!("¡Qué bonito detalle ({short_item})! Me gusta mucho, {player_name}.")
        } else if hearts_delta > 0 {
            format!("Gracias por esto ({short_item}), {player_name}.")
        } else {
            format!("Eh... no sé qué hacer con esto ({short_item}), {player_name}.")
        };

        return InteractionOutcome {
            success: hearts_delta > 0,
            hearts_delta,
            new_hearts: new_h,
            mood_delta,
            speech,
            consume_item: Some(item_id.to_owned()),
            engaged_now: false,
            married_now: false,
        };
    }

    // 3. Acciones sociales estándar (Charlar, Bromear, Saludar, Historia, Coquetear, Abrazar, Besar)
    let chance = success_chance(
        action,
        villager,
        current.hearts,
        current.interaction_fatigue,
        current.married,
    );
    let success = rng.chance(chance);

    let (hearts_delta, mood_delta) = match (action, success) {
        (SocialAction::Chat, true) => (4, 1),
        (SocialAction::Chat, false) => (-2, -1),
        (SocialAction::ShakeHand, true) => (3, 1),
        (SocialAction::ShakeHand, false) => (-1, -1),
        (SocialAction::Joke, true) => (6, 2),
        (SocialAction::Joke, false) => (-3, -1),
        (SocialAction::TellStory, true) => (5, 2),
        (SocialAction::TellStory, false) => (-2, -1),
        (SocialAction::Flirt, true) => (8, 2),
        (SocialAction::Flirt, false) => (-5, -2),
        (SocialAction::Hug, true) => (10, 3),
        (SocialAction::Hug, false) => (-6, -2),
        (SocialAction::Kiss, true) => (14, 4),
        (SocialAction::Kiss, false) => (-10, -3),
        (SocialAction::Gift | SocialAction::Propose, _) => unreachable!(),
    };

    let mem = villager
        .memories
        .entry(player_uuid_hex.to_owned())
        .or_default();
    mem.hearts = (mem.hearts + hearts_delta).clamp(-200, 1000);
    mem.interaction_fatigue = mem.interaction_fatigue.saturating_add(1).min(12);
    let new_h = mem.hearts;

    villager.mood_points = (villager.mood_points + mood_delta).clamp(-20, 20);
    villager.mood = Mood::from_points(villager.mood_points);

    let speech = match (action, success) {
        (SocialAction::Chat, true) => pick_line(
            &[
                "Hoy hace un día estupendo en la aldea, ¿verdad?",
                "Siempre es agradable ponerse al día contigo.",
                "He estado organizando mis cosas, pero siempre tengo tiempo para charlar.",
                "Dicen que más allá de las colinas hay cuevas llenas de diamantes.",
            ],
            &mut rng,
        ),
        (SocialAction::Chat, false) => pick_line(
            &[
                "Mmm... creo que ya hablamos bastante por ahora.",
                "Perdona, tengo la cabeza en otra cosa ahora mismo.",
                "¿Podemos seguir esta charla más tarde?",
            ],
            &mut rng,
        ),
        (SocialAction::ShakeHand, true) => pick_line(
            &[
                "¡Un placer saludarte formalmente!",
                "¡Buen apretón de manos! Así se hace.",
                "¡Saludos! Que tengas una gran jornada.",
            ],
            &mut rng,
        ),
        (SocialAction::ShakeHand, false) => pick_line(
            &[
                "Mejor mantenemos un poco la distancia por ahora.",
                "Eh... tengo las manos ocupadas ahora mismo.",
            ],
            &mut rng,
        ),
        (SocialAction::Joke, true) => pick_line(
            &[
                "¡Jajaja! ¡Esa sí que estuvo buena!",
                "¡No me esperaba ese final, qué risa!",
                "Tienes un gran sentido del humor.",
            ],
            &mut rng,
        ),
        (SocialAction::Joke, false) => pick_line(
            &[
                "Eh... no le vi mucha gracia, la verdad.",
                "Creo que ese chiste era mejor en tu cabeza.",
                "Mmm, prefiero otro tipo de humor.",
            ],
            &mut rng,
        ),
        (SocialAction::TellStory, true) => pick_line(
            &[
                "¡Qué historia tan fascinante! Cuéntame otra luego.",
                "No sabía que hubieras vivido algo así, ¡impresionante!",
                "Me encanta escuchar tus aventuras por el mundo.",
            ],
            &mut rng,
        ),
        (SocialAction::TellStory, false) => pick_line(
            &[
                "Eso suena un poco exagerado...",
                "*Bosteza*... Perdón, me perdí a mitad de la historia.",
            ],
            &mut rng,
        ),
        (SocialAction::Flirt, true) => pick_line(
            &[
                "¡Oh! Me vas a hacer sonrojar...",
                "Vaya, sí que sabes qué decir para alegrarme el día.",
                "Me encanta cuando te pones tan encantador.",
            ],
            &mut rng,
        ),
        (SocialAction::Flirt, false) => pick_line(
            &[
                "Creo que vas un poco rápido, ¿no?",
                "Prefiero que primero seamos mejores amigos.",
                "¡Oye! Un poco de calma, por favor.",
            ],
            &mut rng,
        ),
        (SocialAction::Hug, true) => pick_line(
            &[
                "¡Qué abrazo tan cálido! Lo necesitaba.",
                "Gracias, me siento muy bien contigo cerca.",
                "¡Aw, qué tierno!",
            ],
            &mut rng,
        ),
        (SocialAction::Hug, false) => pick_line(
            &[
                "Todavía no tenemos tanta confianza para abrazos.",
                "¡Oye, espacio personal, por favor!",
            ],
            &mut rng,
        ),
        (SocialAction::Kiss, true) => pick_line(
            &[
                "♥ ¡Qué momento tan dulce!",
                "Me haces la persona más feliz de toda la aldea.",
                "♥ Nunca me canso de estar contigo.",
            ],
            &mut rng,
        ),
        (SocialAction::Kiss, false) => pick_line(
            &[
                "¡Eh! ¡Aún no hemos llegado a ese punto!",
                "¡Eso es demasiado atrevido para ahora!",
            ],
            &mut rng,
        ),
        (SocialAction::Gift | SocialAction::Propose, _) => unreachable!(),
    }
    .to_owned();

    InteractionOutcome {
        success,
        hearts_delta,
        new_hearts: new_h,
        mood_delta,
        speech,
        consume_item: None,
        engaged_now: false,
        married_now: false,
    }
}

fn default_gift_score(item_id: &str) -> i32 {
    match item_id {
        "mca:bouquet" => 25,
        "mca:rose_gold_ingot" => 22,
        "minecraft:diamond" | "minecraft:emerald" => 25,
        "minecraft:gold_ingot" | "minecraft:cake" => 15,
        "minecraft:poppy" | "minecraft:dandelion" | "minecraft:apple" | "minecraft:bread" => 10,
        "minecraft:rotten_flesh" | "minecraft:dirt" | "minecraft:cobblestone" => -5,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::villager::Gender;
    use serde_json::json;

    #[test]
    fn gift_uses_catalog_and_consumes_item() {
        let mut cat = McaCatalog::new();
        cat.load_gifts(&[("mca:flowers".into(), json!({"items": {"minecraft:poppy": 20}}))]);
        let mut v = VillagerData::generate(42, Gender::Female, "minecraft:none", &cat);
        let out = perform_action(
            &mut v,
            "p1",
            "David",
            SocialAction::Gift,
            Some("minecraft:poppy"),
            &cat,
            100,
        );
        assert!(out.success);
        assert!(out.hearts_delta >= 15);
        assert_eq!(out.consume_item.as_deref(), Some("minecraft:poppy"));
        assert_eq!(v.hearts_for("p1"), out.new_hearts);
    }

    #[test]
    fn proposal_requires_hearts_and_ring() {
        let cat = McaCatalog::new();
        let mut v = VillagerData::generate(7, Gender::Female, "minecraft:none", &cat);
        // Sin corazones suficientes falla
        let fail = perform_action(
            &mut v,
            "p1",
            "David",
            SocialAction::Propose,
            Some("mca:wedding_ring"),
            &cat,
            1,
        );
        assert!(!fail.success);
        assert!(!fail.married_now);

        // Con 100 corazones y anillo de bodas casa y consume el anillo
        v.set_hearts("p1", 100);
        let ok = perform_action(
            &mut v,
            "p1",
            "David",
            SocialAction::Propose,
            Some("mca:wedding_ring"),
            &cat,
            2,
        );
        assert!(ok.success);
        assert!(ok.married_now);
        assert_eq!(ok.consume_item.as_deref(), Some("mca:wedding_ring"));
        assert_eq!(v.spouse_uuid.as_deref(), Some("p1"));
    }
}
