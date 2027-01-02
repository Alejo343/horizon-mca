//! Modelo de datos de aldeanos MCA alineado con MCA Reborn 8.2.3+26.3:
//! genética, rasgos, personalidad (14 oficiales), ánimo (`MoodGroup` 7 niveles),
//! estado civil, apariencia, recuerdos y saturación de regalos (`GiftSaturation`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::{McaCatalog, Rng64};
use crate::chores::{Chore, StoredStack};
use crate::eye_genetics::{EyeGenotype, EyeLocalExpression};
use crate::family::MoveState;
use crate::palette;

/// Versión actual del esquema persistido en `AttachmentType<VillagerData>`.
pub const VILLAGER_SCHEMA_VERSION: u16 = 2;

/// Límites exactos de `MoodGroup.java` en MCA Reborn.
pub const MOOD_MIN_LEVEL: i32 = -15;
pub const MOOD_MAX_LEVEL: i32 = 15;

/// Constantes exactas de infección progresiva (`Infectable.java` y `Config.java` en MCA Reborn `8.2.3+26.3`).
pub const INITIAL_INFECTION_AMOUNT: f32 = 0.001;
pub const FEVER_THRESHOLD: f32 = 0.2;
pub const BABBLING_THRESHOLD: f32 = 0.6;
pub const ZOMBIE_BITE_INFECTION_CHANCE: f32 = 0.05;
pub const INFECTION_TIME_TICKS: f32 = 72_000.0;
/// Duración de la curación de un aldeano zombi tras darle manzana dorada (10 s).
pub const ZOMBIE_CURE_TICKS: u32 = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gender {
    #[default]
    Male,
    Female,
}

impl Gender {
    pub fn entity_kind(self) -> &'static str {
        match self {
            Self::Male => "mca:male_villager",
            Self::Female => "mca:female_villager",
        }
    }

    pub fn zombie_entity_kind(self) -> &'static str {
        match self {
            Self::Male => "mca:male_zombie_villager",
            Self::Female => "mca:female_zombie_villager",
        }
    }

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Male => "Hombre",
            Self::Female => "Mujer",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgeStage {
    Baby,
    Toddler,
    Child,
    Teen,
    #[default]
    Adult,
}

impl AgeStage {
    pub fn id_str(self) -> &'static str {
        match self {
            Self::Baby => "baby",
            Self::Toddler => "toddler",
            Self::Child => "child",
            Self::Teen => "teen",
            Self::Adult => "adult",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Baby => "Bebé",
            Self::Toddler => "Infante",
            Self::Child => "Niño/a",
            Self::Teen => "Adolescente",
            Self::Adult => "Adulto/a",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Baby => Self::Toddler,
            Self::Toddler => Self::Child,
            Self::Child => Self::Teen,
            Self::Teen => Self::Adult,
            Self::Adult => Self::Baby,
        }
    }

    /// Escalas exactas de `AgeState.java` en MCA Reborn `8.2.3+26.3`.
    pub fn height_factor(self) -> f32 {
        match self {
            Self::Baby => 0.40,
            Self::Toddler => 0.55,
            Self::Child => 0.65,
            Self::Teen => 0.85,
            Self::Adult => 1.00,
        }
    }

    pub fn width_factor(self) -> f32 {
        match self {
            Self::Baby => 0.45,
            Self::Toddler => 0.60,
            Self::Child => 0.70,
            Self::Teen => 0.85,
            Self::Adult => 1.00,
        }
    }

    /// Factor de tamaño de cabeza (`AgeState.getHead()`): bebés y niños tienen cabeza proporcionalmente mayor.
    pub fn head_scale(self) -> f32 {
        match self {
            Self::Baby => 1.50,
            Self::Toddler => 1.30,
            Self::Child => 1.20,
            Self::Teen => 1.00,
            Self::Adult => 1.00,
        }
    }

    pub fn next_stage(self) -> Option<Self> {
        match self {
            Self::Baby => Some(Self::Toddler),
            Self::Toddler => Some(Self::Child),
            Self::Child => Some(Self::Teen),
            Self::Teen => Some(Self::Adult),
            Self::Adult => None,
        }
    }
}

/// Las 14 personalidades oficiales de `Personality.java` (MCA Reborn 8.2.3+26.3),
/// con alias serde para conservar compatibilidad con aldeanos guardados en v0.3/v0.4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Personality {
    #[default]
    Friendly,
    Flirty,
    #[serde(alias = "athletic")]
    Playful,
    Gloomy,
    Sensitive,
    Greedy,
    Odd,
    #[serde(alias = "grumpy")]
    Crabby,
    #[serde(alias = "confident")]
    Extroverted,
    Introverted,
    #[serde(alias = "lazy", alias = "sleepy")]
    Relaxed,
    Anxious,
    Peaceful,
    #[serde(alias = "jovial", alias = "witty")]
    Upbeat,
}

impl Personality {
    pub const ALL: &'static [Self] = &[
        Self::Friendly,
        Self::Flirty,
        Self::Playful,
        Self::Gloomy,
        Self::Sensitive,
        Self::Greedy,
        Self::Odd,
        Self::Crabby,
        Self::Extroverted,
        Self::Introverted,
        Self::Relaxed,
        Self::Anxious,
        Self::Peaceful,
        Self::Upbeat,
    ];

    /// Identificador exacto usado en `data/mca/dialogues/*.json`, `gifts/*.json` y `lang/*.json`.
    pub fn id_str(self) -> &'static str {
        match self {
            Self::Friendly => "friendly",
            Self::Flirty => "flirty",
            Self::Playful => "playful",
            Self::Gloomy => "gloomy",
            Self::Sensitive => "sensitive",
            Self::Greedy => "greedy",
            Self::Odd => "odd",
            Self::Crabby => "crabby",
            Self::Extroverted => "extroverted",
            Self::Introverted => "introverted",
            Self::Relaxed => "relaxed",
            Self::Anxious => "anxious",
            Self::Peaceful => "peaceful",
            Self::Upbeat => "upbeat",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Friendly => "Amigable",
            Self::Flirty => "Seductor(a)",
            Self::Playful => "Juguetón(a)",
            Self::Gloomy => "Melancólico(a)",
            Self::Sensitive => "Sensible",
            Self::Greedy => "Avaricioso(a)",
            Self::Odd => "Extraño(a)",
            Self::Crabby => "Gruñón(a)",
            Self::Extroverted => "Extrovertido(a)",
            Self::Introverted => "Introvertido(a)",
            Self::Relaxed => "Relajado(a)",
            Self::Anxious => "Ansioso(a)",
            Self::Peaceful => "Pacífico(a)",
            Self::Upbeat => "Optimista",
        }
    }

    pub fn description_es(self) -> &'static str {
        match self {
            Self::Friendly => "Hace amigos con facilidad.",
            Self::Flirty => "Le gusta charlar, coquetear y besar.",
            Self::Playful => "Ama los juegos y las bromas.",
            Self::Gloomy => "Siempre espera lo peor.",
            Self::Sensitive => "Pierde el doble de corazones al fallar una interacción.",
            Self::Greedy => "Valora mucho el oro y las riquezas.",
            Self::Odd => "Algunas interacciones son más impredecibles.",
            Self::Crabby => "Difícil de convencer al hablar.",
            Self::Extroverted => "Disfruta mucho conversar y socializar.",
            Self::Introverted => "Prefiere actividades tranquilas y solitarias.",
            Self::Relaxed => "Calmado y despreocupado.",
            Self::Anxious => "Se estresa con facilidad.",
            Self::Peaceful => "Evita los conflictos y prefiere la calma.",
            Self::Upbeat => "Alegre, ingenioso y optimista.",
        }
    }
}

/// Los 7 niveles oficiales de `MoodGroup.java` en MCA Reborn 8.2.3+26.3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    #[serde(alias = "furious")]
    Depressed,
    #[serde(alias = "angry")]
    Sad,
    #[serde(alias = "uncomfortable", alias = "bored")]
    Unhappy,
    #[default]
    Passive,
    Fine,
    #[serde(alias = "entertained", alias = "flirty")]
    Happy,
    Overjoyed,
}

impl Mood {
    /// Fórmula exacta de `MoodGroup.java` (líneas 45–61).
    pub fn from_points(points: i32) -> Self {
        const LEVELS: [Mood; 7] = [
            Mood::Depressed,
            Mood::Sad,
            Mood::Unhappy,
            Mood::Passive,
            Mood::Fine,
            Mood::Happy,
            Mood::Overjoyed,
        ];
        let clamped = points.clamp(MOOD_MIN_LEVEL, MOOD_MAX_LEVEL);
        let idx = (((clamped - MOOD_MIN_LEVEL) * (LEVELS.len() as i32))
            / (MOOD_MAX_LEVEL - MOOD_MIN_LEVEL))
            .clamp(0, (LEVELS.len() - 1) as i32) as usize;
        LEVELS[idx]
    }

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Depressed => "depressed",
            Self::Sad => "sad",
            Self::Unhappy => "unhappy",
            Self::Passive => "passive",
            Self::Fine => "fine",
            Self::Happy => "happy",
            Self::Overjoyed => "overjoyed",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Depressed => "Deprimido(a)",
            Self::Sad => "Triste",
            Self::Unhappy => "Infeliz",
            Self::Passive => "Pasivo",
            Self::Fine => "Buen humor",
            Self::Happy => "Feliz",
            Self::Overjoyed => "Lleno(a) de alegría",
        }
    }

    /// Colores exactos de `MoodGroup.java` (`ChatFormatting.RED`, `GOLD`, `WHITE`, `DARK_GREEN`, `GREEN`).
    pub fn color_rgb(self) -> u32 {
        match self {
            Self::Depressed => 0xFF5555,
            Self::Sad => 0xFFAA00,
            Self::Unhappy | Self::Passive | Self::Fine => 0xFFFFFF,
            Self::Happy => 0x00AA00,
            Self::Overjoyed => 0x55FF55,
        }
    }
}

/// Estado civil exacto de `RelationshipState.java` (mapeado a los íconos de `icons.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationshipState {
    #[default]
    Single,
    Promised,
    Engaged,
    MarriedToVillager,
    MarriedToPlayer,
    Widow,
}

impl RelationshipState {
    /// Clave exacta en `assets/mca/api/gui/icons.json`.
    pub fn icon_key(self) -> &'static str {
        match self {
            Self::Single => "notMarried",
            Self::Promised => "promised",
            Self::Engaged => "engaged",
            Self::MarriedToVillager => "married",
            Self::MarriedToPlayer => "marriedToPlayer",
            Self::Widow => "widow",
        }
    }

    pub fn label_es(self, spouse_name: Option<&str>) -> String {
        let who = spouse_name.unwrap_or("Desconocido");
        match self {
            Self::Single => "No casado(a)".to_owned(),
            Self::Promised => format!("Enamorado(a) de {who}"),
            Self::Engaged => format!("Comprometido(a) con {who}"),
            Self::MarriedToVillager | Self::MarriedToPlayer => format!("Casado(a) con {who}"),
            Self::Widow => "Viudo(a)".to_owned(),
        }
    }
}

/// Constantes exactas de `Config.java` en MCA Reborn `8.2.3+26.3`.
pub const TRAIT_CHANCE: f32 = 0.25;
pub const TRAIT_INHERIT_CHANCE: f32 = 0.5;
pub const GENETIC_IMMIGRANT_CHANCE: f32 = 0.20;

/// Los 21 rasgos oficiales de `Traits.java` en MCA Reborn `8.2.3+26.3`,
/// con alias serde para conservar compatibilidad con aldeanos guardados anteriormente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trait {
    #[serde(alias = "lactose_intolerant")]
    LactoseIntolerance,
    Bisexual,
    Albinism,
    Rainbow,
    RainbowEyes,
    Sirben,
    #[serde(alias = "dwarf", alias = "small")]
    Dwarfism,
    Homosexual,
    Heterochromia,
    Asexual,
    ColorBlind,
    #[serde(alias = "tall")]
    Athletic,
    LeftHanded,
    Weak,
    Tough,
    #[serde(alias = "coeliac")]
    CoeliacDisease,
    Diabetes,
    Vegetarian,
    Infertile,
    Electrified,
    NoAging,
}

impl Trait {
    pub const ALL: &'static [Self] = &[
        Self::LactoseIntolerance,
        Self::Bisexual,
        Self::Albinism,
        Self::Rainbow,
        Self::RainbowEyes,
        Self::Sirben,
        Self::Dwarfism,
        Self::Homosexual,
        Self::Heterochromia,
        Self::Asexual,
        Self::ColorBlind,
        Self::Athletic,
        Self::LeftHanded,
        Self::Weak,
        Self::Tough,
        Self::CoeliacDisease,
        Self::Diabetes,
        Self::Vegetarian,
        Self::Infertile,
        Self::Electrified,
        Self::NoAging,
    ];

    /// Peso exacto de aparición aleatoria (`Traits.register(..., chance, inherit)`).
    pub fn spawn_chance_weight(self) -> f32 {
        match self {
            Self::Rainbow | Self::RainbowEyes => 0.05,
            Self::Sirben => 0.025,
            Self::Electrified | Self::NoAging => 0.0,
            _ => 1.0,
        }
    }

    /// Factor exacto de herencia (`Traits.register(..., chance, inherit)`).
    pub fn inherit_weight(self) -> f32 {
        match self {
            Self::LactoseIntolerance
            | Self::Albinism
            | Self::Sirben
            | Self::Dwarfism
            | Self::Weak
            | Self::Tough
            | Self::CoeliacDisease
            | Self::Diabetes
            | Self::Vegetarian => 1.0,
            Self::Heterochromia | Self::ColorBlind | Self::Athletic | Self::LeftHanded => 0.5,
            Self::Bisexual
            | Self::Rainbow
            | Self::RainbowEyes
            | Self::Homosexual
            | Self::Asexual
            | Self::Infertile
            | Self::Electrified
            | Self::NoAging => 0.0,
        }
    }

    /// Réplica exacta de `Traits.randomize()` en `Traits.java` (L150-159).
    pub fn randomize(rng: &mut Rng64) -> Vec<Self> {
        let total: f32 = Self::ALL.iter().map(|t| t.spawn_chance_weight()).sum();
        let mut out = Vec::new();
        for &t in Self::ALL {
            let w = t.spawn_chance_weight();
            if w <= 0.0 {
                continue;
            }
            let prob = (TRAIT_CHANCE / total) * w;
            if rng.next_f32() < prob {
                out.push(t);
            }
        }
        out
    }

    /// Réplica exacta de `Traits.getInheritedTraits()` en `Traits.java` (L103-105).
    pub fn inherit_from(parent_a: &[Self], parent_b: &[Self], rng: &mut Rng64) -> Vec<Self> {
        let mut out = Vec::new();
        for &t in parent_a.iter().chain(parent_b.iter()) {
            let prob = t.inherit_weight() * TRAIT_INHERIT_CHANCE;
            if prob > 0.0 && rng.next_f32() < prob && !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// Factor vertical exacto de `Traits.getVerticalScaleFactor()`.
    pub fn vertical_scale(traits: &[Self]) -> f32 {
        if traits.contains(&Self::Dwarfism) {
            0.65
        } else {
            1.0
        }
    }

    /// Factor horizontal exacto de `Traits.getHorizontalScaleFactor()`.
    pub fn horizontal_scale(traits: &[Self]) -> f32 {
        let mut f = 1.0;
        if traits.contains(&Self::Dwarfism) {
            f *= 0.85;
        }
        if traits.contains(&Self::Tough) {
            f *= 1.2;
        }
        if traits.contains(&Self::Weak) {
            f *= 0.85;
        }
        f
    }

    /// Clave oficial usada en `data/mca/gifts/*.json` y `lang/es_es.json`.
    pub fn id_str(self) -> &'static str {
        match self {
            Self::LactoseIntolerance => "lactose_intolerance",
            Self::Bisexual => "bisexual",
            Self::Albinism => "albinism",
            Self::Rainbow => "rainbow",
            Self::RainbowEyes => "rainbow_eyes",
            Self::Sirben => "sirben",
            Self::Dwarfism => "dwarfism",
            Self::Homosexual => "homosexual",
            Self::Heterochromia => "heterochromia",
            Self::Asexual => "asexual",
            Self::ColorBlind => "color_blind",
            Self::Athletic => "athletic",
            Self::LeftHanded => "left_handed",
            Self::Weak => "weak",
            Self::Tough => "tough",
            Self::CoeliacDisease => "coeliac_disease",
            Self::Diabetes => "diabetes",
            Self::Vegetarian => "vegetarian",
            Self::Infertile => "infertile",
            Self::Electrified => "electrified",
            Self::NoAging => "no_aging",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::LactoseIntolerance => "Intolerancia a la lactosa",
            Self::Bisexual => "Bisexual",
            Self::Albinism => "Albinismo",
            Self::Rainbow => "Arcoíris",
            Self::RainbowEyes => "Ojos arcoíris",
            Self::Sirben => "Sirben",
            Self::Dwarfism => "Enanismo",
            Self::Homosexual => "Homosexual",
            Self::Heterochromia => "Heterocromía",
            Self::Asexual => "Asexual",
            Self::ColorBlind => "Daltónico",
            Self::Athletic => "Atlético",
            Self::LeftHanded => "Zurdo",
            Self::Weak => "Débil",
            Self::Tough => "Resistente",
            Self::CoeliacDisease => "Enfermedad celíaca",
            Self::Diabetes => "Diabetes",
            Self::Vegetarian => "Vegetariano",
            Self::Infertile => "Infértil",
            Self::Electrified => "Electrificado",
            Self::NoAging => "Sin envejecimiento",
        }
    }
}

/// Genes normalizados (0.0..=1.0) y genotipo mendeliano de ojos (`Genetics.java` + `EyeGenetics.java`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Genetics {
    pub size: f32,
    pub width: f32,
    pub melanin: f32,
    pub hemoglobin: f32,
    pub eumelanin: f32,
    pub pheomelanin: f32,
    pub voice_pitch: f32,
    /// Genotipo diploide mendeliano de ojos (`EyeGenetics.java`).
    #[serde(default)]
    pub eye_genotype: EyeGenotype,
    /// Expresión local para `Traits.HETEROCHROMIA` (ojo izquierdo ≠ derecho).
    #[serde(default)]
    pub eye_local: Option<EyeLocalExpression>,
}

impl Default for Genetics {
    fn default() -> Self {
        Self {
            size: 0.5,
            width: 0.5,
            melanin: 0.35,
            hemoglobin: 0.45,
            eumelanin: 0.65,
            pheomelanin: 0.25,
            voice_pitch: 1.0,
            eye_genotype: EyeGenotype::default(),
            eye_local: None,
        }
    }
}

/// Temperatura base aproximada de biomas vanilla para `Genetics.randomize()`.
pub fn biome_base_temperature(biome: Option<&str>) -> f32 {
    let b = biome.unwrap_or("minecraft:plains");
    let short = b.strip_prefix("minecraft:").unwrap_or(b);
    if short.contains("desert") || short.contains("badlands") || short.contains("savanna") {
        2.0
    } else if short.contains("jungle") || short.contains("mangrove") {
        0.95
    } else if short.contains("snow") || short.contains("frozen") || short.contains("ice") || short.contains("grove") || short.contains("peaks") {
        -0.3
    } else if short.contains("taiga") || short.contains("windswept") {
        0.25
    } else {
        0.8
    }
}

impl Genetics {
    /// Distribución centrada exacta de `Genetics.centeredRandom()` (`Genetics.java` L254-256).
    fn centered_random(rng: &mut Rng64) -> f32 {
        ((rng.next_f32() - 0.5) * (rng.next_f32() - 0.5) + 0.5).clamp(0.0, 1.0)
    }

    /// `Genetics.temperatureBaseRandom(temp)` (`Genetics.java` L258-260).
    fn temperature_base_random(rng: &mut Rng64, temp: f32) -> f32 {
        (rng.next_f32() - 0.5) * 0.35 + temp * 0.4 + 0.1
    }

    /// Generación 1:1 de `Genetics.randomize()` considerando bioma, altura Y e inmigración genética.
    pub fn random_in_world(rng: &mut Rng64, biome: Option<&str>, y: f64) -> Self {
        let mut temp = biome_base_temperature(biome);
        if rng.next_f32() < GENETIC_IMMIGRANT_CHANCE {
            temp = rng.next_f32() * 2.0 - 0.5;
        }
        let height = ((y as f32) - 63.0) / 128.0;
        let melanin = (Self::temperature_base_random(rng, temp) - height * 0.2).clamp(0.0, 1.0);
        let hemoglobin =
            (Self::temperature_base_random(rng, temp) * 0.5 + height * 0.5).clamp(0.0, 1.0);

        Self {
            size: Self::centered_random(rng),
            width: Self::centered_random(rng),
            melanin,
            hemoglobin,
            eumelanin: rng.next_f32(),
            pheomelanin: rng.next_f32(),
            voice_pitch: 0.85 + rng.next_f32() * 0.30,
            eye_genotype: EyeGenotype::founder(rng),
            eye_local: Some(EyeGenotype::local_expression(rng)),
        }
    }

    pub fn random(rng: &mut Rng64) -> Self {
        Self::random_in_world(rng, None, 64.0)
    }

    /// Herencia 1:1 de `Genetics.Gene.mutate(mother, father)` (`Genetics.java` L375-383)
    /// + herencia mendeliana real de ojos (`EyeGenetics.inherit`).
    pub fn inherit(mother: &Self, father: &Self, rng: &mut Rng64) -> Self {
        let mutate = |m: f32, f: f32, r: &mut Rng64| {
            let interpolation = r.next_f32();
            let mutation = (r.next_f32() - 0.5) * 0.20;
            (m * interpolation + f * (1.0 - interpolation) + mutation).clamp(0.0, 1.0)
        };
        let voice_norm_m = ((mother.voice_pitch - 0.85) / 0.30).clamp(0.0, 1.0);
        let voice_norm_f = ((father.voice_pitch - 0.85) / 0.30).clamp(0.0, 1.0);
        Self {
            size: mutate(mother.size, father.size, rng),
            width: mutate(mother.width, father.width, rng),
            melanin: mutate(mother.melanin, father.melanin, rng),
            hemoglobin: mutate(mother.hemoglobin, father.hemoglobin, rng),
            eumelanin: mutate(mother.eumelanin, father.eumelanin, rng),
            pheomelanin: mutate(mother.pheomelanin, father.pheomelanin, rng),
            voice_pitch: 0.85 + mutate(voice_norm_m, voice_norm_f, rng) * 0.30,
            eye_genotype: EyeGenotype::inherit(mother.eye_genotype, father.eye_genotype, rng),
            eye_local: Some(EyeGenotype::local_expression(rng)),
        }
    }

    /// Escala vertical exacta (`Genetics.getVerticalScaleFactor` × `AgeState.height` × `Traits.getVerticalScaleFactor`).
    pub fn scale_y(&self, stage: AgeStage, traits: &[Trait]) -> f32 {
        let base = 0.75 + self.size * 0.5;
        (base * stage.height_factor() * Trait::vertical_scale(traits)).clamp(0.35, 1.35)
    }

    /// Escala horizontal exacta (`Genetics.getHorizontalScaleFactor` × `AgeState.width` × `Traits.getHorizontalScaleFactor`).
    pub fn scale_xz(&self, stage: AgeStage, traits: &[Trait]) -> f32 {
        let base = 0.75 + self.width * 0.5;
        (base * stage.width_factor() * Trait::horizontal_scale(traits)).clamp(0.35, 1.40)
    }

    /// Color exacto de piel muestreando `villager_skin.png` (`ColorPalette.SKIN`), respetando `ALBINISM`.
    pub fn skin_rgb(&self, traits: &[Trait]) -> u32 {
        self.skin_rgb_infected(traits, 0.0)
    }

    /// Color exacto de piel con desplazamiento verdoso por infección (`SkinExporter.getSkinColor` -> `ColorPalette.SKIN.getColor`).
    pub fn skin_rgb_infected(&self, traits: &[Trait], infection_progress: f32) -> u32 {
        let albinism = if traits.contains(&Trait::Albinism) {
            0.1
        } else {
            1.0
        };
        palette::skin_color(
            self.melanin * albinism,
            self.hemoglobin * albinism,
            infection_progress.clamp(0.0, 1.0),
        )
    }

    /// Color exacto de cabello muestreando `villager_hair.png` (`ColorPalette.HAIR`), respetando `ALBINISM`.
    pub fn hair_rgb(&self, traits: &[Trait]) -> u32 {
        if traits.contains(&Trait::Albinism) {
            0xF4F2EE
        } else {
            palette::hair_color(self.eumelanin, self.pheomelanin, 0.0)
        }
    }

    /// Color exacto del iris izquierdo o derecho (`Genetics.getNaturalEyeColor` + `EyeGenetics.resolveNatural`).
    pub fn eye_rgb(&self, left: bool, traits: &[Trait]) -> u32 {
        let albinism = traits.contains(&Trait::Albinism);
        let heterochromia = traits.contains(&Trait::Heterochromia);
        let local = if heterochromia { self.eye_local } else { None };
        self.eye_genotype.resolve_natural(local, left, albinism)
    }
}

/// Apariencia sincronizada al cliente para el render humanoide (Fase 3).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    pub clothing: String,
    #[serde(default)]
    pub hair_base: Option<String>,
    #[serde(default)]
    pub hair_back: Option<String>,
    #[serde(default)]
    pub hair_front: Option<String>,
    #[serde(default)]
    pub hair_bangs: Option<String>,
    #[serde(default)]
    pub hair_extra: Option<String>,
    #[serde(default)]
    pub eye_style: u8,
}

/// Relación y memoria de un aldeano respecto a un jugador concreto (`Memories.java`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerMemory {
    pub hearts: i32,
    #[serde(default)]
    pub interaction_fatigue: i32,
    #[serde(default)]
    pub gifts_given: u32,
    #[serde(default)]
    pub promised: bool,
    #[serde(default)]
    pub engaged: bool,
    #[serde(default)]
    pub married: bool,
    /// Recuerdos a largo plazo (`LongTermMemory.java`: `seen`, `asked_to_stay`, etc.).
    #[serde(default)]
    pub long_term_memory: BTreeMap<String, i64>,
}

/// Estado completo y persistente de un aldeano MCA guardado en `AttachmentType<VillagerData>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VillagerData {
    #[serde(default = "default_schema")]
    pub schema: u16,
    pub name: String,
    pub gender: Gender,
    #[serde(default)]
    pub age_stage: AgeStage,
    #[serde(default = "default_profession")]
    pub profession: String,
    #[serde(default)]
    pub personality: Personality,
    #[serde(default)]
    pub mood: Mood,
    #[serde(default)]
    pub mood_points: i32,
    #[serde(default)]
    pub traits: Vec<Trait>,
    #[serde(default)]
    pub genetics: Genetics,
    #[serde(default)]
    pub appearance: Appearance,
    /// Mapa `player_uuid_hex -> PlayerMemory`.
    #[serde(default)]
    pub memories: BTreeMap<String, PlayerMemory>,
    #[serde(default)]
    pub spouse_uuid: Option<String>,
    #[serde(default)]
    pub spouse_name: Option<String>,
    #[serde(default)]
    pub home_village: Option<String>,
    /// Cola FIFO de los últimos 16 ítems regalados (`GiftSaturation.java`).
    #[serde(default)]
    pub gift_saturation: Vec<String>,
    /// Estado de movimiento (`MoveState.java`: Libre, Quieto, Siguiendo).
    #[serde(default)]
    pub move_state: MoveState,
    /// UUID hex del jugador al que sigue (si `move_state == MoveState::Follow`).
    #[serde(default)]
    pub follow_player: Option<String>,
    /// IDs y nombres de padres para árbol genealógico e ícono `parents`.
    #[serde(default)]
    pub father_id: Option<String>,
    #[serde(default)]
    pub mother_id: Option<String>,
    #[serde(default)]
    pub father_name: Option<String>,
    #[serde(default)]
    pub mother_name: Option<String>,
    /// Ticks acumulados para crecimiento (`AgeState.java`: 4 etapas × 96.000 ticks).
    #[serde(default)]
    pub age_ticks: u64,
    /// Último tick en el que procreó (para respetar `procreationCooldown = 72_000`).
    #[serde(default)]
    pub last_procreate_tick: u64,
    /// Tarea autónoma asignada (`Chore.java`).
    #[serde(default)]
    pub chore: Chore,
    /// UUID hex del jugador que asignó la tarea actual.
    #[serde(default)]
    pub chore_owner: Option<String>,
    /// Modo guardia activo (patrulla y defiende de mobs hostiles a 32 bloques).
    #[serde(default)]
    pub is_guard: bool,
    /// Inventario persistente de 27 slots (herramientas, armas y botín recolectado).
    #[serde(default)]
    pub inventory: Vec<Option<StoredStack>>,
    /// Dirección de cama mientras duerme (`1=north`, `2=south`, `3=west`, `4=east`), `None` si está despierto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleeping_facing: Option<u8>,
    /// Si el aldeano ya está zombificado (`ZombieVillagerEntityMCA`).
    #[serde(default)]
    pub is_zombie: bool,
    /// Progreso de infección (`Infectable.java`: `0.0` sano, `0.001..1.0` infectado, `>= 1.0` conversión).
    #[serde(default)]
    pub infection_progress: f32,
    /// Ticks restantes de curación activa tras recibir una manzana dorada (`0` = sin curación en curso).
    #[serde(default)]
    pub cure_ticks: u32,
}

fn default_schema() -> u16 {
    VILLAGER_SCHEMA_VERSION
}

fn default_profession() -> String {
    "minecraft:none".to_owned()
}

impl Default for VillagerData {
    fn default() -> Self {
        Self {
            schema: VILLAGER_SCHEMA_VERSION,
            name: "Villager".to_owned(),
            gender: Gender::Male,
            age_stage: AgeStage::Adult,
            profession: default_profession(),
            personality: Personality::Friendly,
            mood: Mood::Passive,
            mood_points: 0,
            traits: Vec::new(),
            genetics: Genetics::default(),
            appearance: Appearance::default(),
            memories: BTreeMap::new(),
            spouse_uuid: None,
            spouse_name: None,
            home_village: None,
            gift_saturation: Vec::new(),
            move_state: MoveState::Move,
            follow_player: None,
            father_id: None,
            mother_id: None,
            father_name: None,
            mother_name: None,
            age_ticks: 0,
            last_procreate_tick: 0,
            chore: Chore::None,
            chore_owner: None,
            is_guard: false,
            inventory: Vec::new(),
            sleeping_facing: None,
            is_zombie: false,
            infection_progress: 0.0,
            cure_ticks: 0,
        }
    }
}

impl VillagerData {
    /// Genera un perfil completo de aldeano MCA con bioma y altura Y (`Genetics.randomize()` + `Traits.randomize()`).
    pub fn generate_in_world(
        seed: u64,
        gender: Gender,
        profession: &str,
        catalog: &McaCatalog,
        biome: Option<&str>,
        y: f64,
    ) -> Self {
        let mut rng = Rng64::new(seed);
        let name = catalog.pick_name(gender, &mut rng);
        let personality = Personality::ALL[rng.range_usize(Personality::ALL.len())];
        let mood_points = (rng.range_usize(9) as i32) - 2; // -2..=6
        let mood = Mood::from_points(mood_points);
        let genetics = Genetics::random_in_world(&mut rng, biome, y);
        let traits = Trait::randomize(&mut rng);

        let pick_opt = |pool: &[String], prob: f32, r: &mut Rng64| -> Option<String> {
            if pool.is_empty() || !r.chance(prob) {
                None
            } else {
                Some(pool[r.range_usize(pool.len())].clone())
            }
        };

        let appearance = Appearance {
            clothing: catalog.pick_clothing(gender, profession, &mut rng),
            hair_base: pick_opt(&catalog.hair_layers.base, 1.0, &mut rng),
            hair_back: pick_opt(
                &catalog.hair_layers.back,
                if gender == Gender::Female { 0.90 } else { 0.45 },
                &mut rng,
            ),
            hair_front: pick_opt(&catalog.hair_layers.front, 0.85, &mut rng),
            hair_bangs: pick_opt(&catalog.hair_layers.bangs, 0.80, &mut rng),
            hair_extra: pick_opt(&catalog.hair_layers.extra, 0.25, &mut rng),
            eye_style: (rng.next_u64() % 11) as u8,
        };

        Self {
            schema: VILLAGER_SCHEMA_VERSION,
            name,
            gender,
            age_stage: AgeStage::Adult,
            profession: normalize_profession(profession),
            personality,
            mood,
            mood_points,
            traits,
            genetics,
            appearance,
            memories: BTreeMap::new(),
            spouse_uuid: None,
            spouse_name: None,
            home_village: None,
            gift_saturation: Vec::new(),
            move_state: MoveState::Move,
            follow_player: None,
            father_id: None,
            mother_id: None,
            father_name: None,
            mother_name: None,
            age_ticks: 0,
            last_procreate_tick: 0,
            chore: Chore::None,
            chore_owner: None,
            is_guard: false,
            inventory: Vec::new(),
            sleeping_facing: None,
            is_zombie: false,
            infection_progress: 0.0,
            cure_ticks: 0,
        }
    }

    /// Genera un perfil completo de aldeano MCA con valores por defecto (pradera, Y=64).
    pub fn generate(seed: u64, gender: Gender, profession: &str, catalog: &McaCatalog) -> Self {
        Self::generate_in_world(seed, gender, profession, catalog, None, 64.0)
    }

    /// Progreso efectivo de infección para renderizado (`1.0` si ya es zombi).
    pub fn effective_infection(&self) -> f32 {
        if self.is_zombie {
            1.0
        } else {
            self.infection_progress.clamp(0.0, 1.0)
        }
    }

    pub fn is_infected(&self) -> bool {
        self.is_zombie || self.infection_progress >= INITIAL_INFECTION_AMOUNT
    }

    pub fn has_fever(&self) -> bool {
        !self.is_zombie && self.infection_progress >= FEVER_THRESHOLD
    }

    pub fn is_babbling(&self) -> bool {
        self.is_zombie || self.infection_progress >= BABBLING_THRESHOLD
    }

    /// Inicia la infección progresiva si el aldeano aún no está infectado (`Infectable.setInfected`).
    pub fn infect(&mut self) -> bool {
        if self.is_zombie || self.infection_progress >= INITIAL_INFECTION_AMOUNT {
            return false;
        }
        self.infection_progress = INITIAL_INFECTION_AMOUNT;
        true
    }

    /// Avanza `dt_ticks` de infección (`1.0 / INFECTION_TIME_TICKS` por tick). Devuelve `true` al alcanzar `1.0`.
    pub fn advance_infection(&mut self, dt_ticks: u32) -> bool {
        if self.is_zombie || self.infection_progress < INITIAL_INFECTION_AMOUNT {
            return false;
        }
        self.infection_progress =
            (self.infection_progress + (dt_ticks as f32) / INFECTION_TIME_TICKS).min(1.0);
        self.infection_progress >= 1.0
    }

    /// Cura por completo la infección y la zombificación, preservando toda la identidad y genética.
    pub fn cure(&mut self) {
        self.is_zombie = false;
        self.infection_progress = 0.0;
        self.cure_ticks = 0;
    }

    /// Distorsiona el habla cuando el aldeano supera `BABBLING_THRESHOLD` (`0.6`) o está zombificado.
    pub fn babble_speech(&self, text: &str) -> String {
        if !self.is_babbling() {
            return text.to_owned();
        }
        if self.is_zombie {
            return "Grrr... ceree... brooos... *gruñido*".to_owned();
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut out = Vec::with_capacity(words.len() + 1);
        for (i, w) in words.iter().enumerate() {
            if i % 3 == 1 {
                out.push("*cof*");
            } else if i % 4 == 2 {
                out.push("grrr...");
            } else {
                out.push(w);
            }
        }
        out.join(" ")
    }

    /// Indica si este aldeano puede comerciar (`VillagerEntityMCA.canTradeWithProfession`).
    pub fn can_trade(&self) -> bool {
        !matches!(
            self.profession.as_str(),
            "" | "minecraft:none"
                | "none"
                | "minecraft:nitwit"
                | "nitwit"
                | "mca:guard"
                | "mca:archer"
                | "mca:outlaw"
                | "mca:mercenary"
        )
    }

    pub fn is_special_trader(&self) -> bool {
        matches!(self.profession.as_str(), "mca:cultist" | "mca:adventurer")
    }

    /// Sincroniza la profesión vanilla real del aldeano (y actualiza su ropa si cambió).
    /// Conserva profesiones especiales MCA (`mca:*`) para que el aldeano vanilla no las borre.
    pub fn sync_profession(&mut self, vanilla_profession: &str, catalog: &McaCatalog, seed: u64) -> bool {
        let norm = normalize_profession(vanilla_profession);
        if self.profession.starts_with("mca:") && norm == "minecraft:none" {
            return false;
        }
        if norm == self.profession {
            return false;
        }
        self.profession = norm;
        let mut rng = Rng64::new(seed);
        self.appearance.clothing = catalog.pick_clothing(self.gender, &self.profession, &mut rng);
        true
    }

    pub fn profession_label_es(&self) -> &'static str {
        profession_label_es(&self.profession)
    }

    pub fn relationship_for(&self, player_uuid_hex: &str) -> RelationshipState {
        if let Some(mem) = self.memories.get(player_uuid_hex) {
            if mem.married {
                return RelationshipState::MarriedToPlayer;
            }
            if mem.engaged {
                return RelationshipState::Engaged;
            }
            if mem.promised {
                return RelationshipState::Promised;
            }
        }
        if self.spouse_uuid.is_some() {
            RelationshipState::MarriedToVillager
        } else {
            RelationshipState::Single
        }
    }

    pub fn modify_mood(&mut self, delta: i32) {
        self.mood_points = (self.mood_points + delta).clamp(MOOD_MIN_LEVEL, MOOD_MAX_LEVEL);
        self.mood = Mood::from_points(self.mood_points);
    }

    pub fn hearts_for(&self, player_uuid_hex: &str) -> i32 {
        self.memories.get(player_uuid_hex).map_or(0, |m| m.hearts)
    }

    pub fn adjust_hearts(&mut self, player_uuid_hex: &str, delta: i32) -> i32 {
        let entry = self
            .memories
            .entry(player_uuid_hex.to_owned())
            .or_default();
        entry.hearts = (entry.hearts + delta).clamp(-200, 1000);
        entry.hearts
    }

    pub fn set_hearts(&mut self, player_uuid_hex: &str, value: i32) -> i32 {
        let entry = self
            .memories
            .entry(player_uuid_hex.to_owned())
            .or_default();
        entry.hearts = value.clamp(-200, 1000);
        entry.hearts
    }

    pub fn fallback_for_entity(entity_id: u32, kind: &str) -> Self {
        let is_zombie = matches!(
            kind,
            "mca:male_zombie_villager" | "mca:female_zombie_villager" | "minecraft:zombie_villager"
        );
        let gender = match kind {
            "mca:male_villager" | "mca:male_zombie_villager" => Gender::Male,
            "mca:female_villager" | "mca:female_zombie_villager" => Gender::Female,
            _ => {
                if (entity_id & 1) == 0 {
                    Gender::Male
                } else {
                    Gender::Female
                }
            }
        };
        let catalog = McaCatalog::new();
        let mut data = Self::generate(
            (entity_id as u64).wrapping_mul(0x517C_C1B7_2722_0A95),
            gender,
            "minecraft:none",
            &catalog,
        );
        if is_zombie {
            data.is_zombie = true;
            data.infection_progress = 1.0;
        }
        data
    }

    pub fn is_slim(&self) -> bool {
        self.gender == Gender::Female
    }

    pub fn skin_sprite(&self) -> String {
        let variant = ((self.genetics.melanin * 5.0) as u8).min(4);
        match self.gender {
            Gender::Female => format!("mca:entity/mca/skin/female/{variant}"),
            Gender::Male => format!("mca:entity/mca/skin/male/{variant}_classic"),
        }
    }

    pub fn face_sclera_sprite(&self, blinking: bool) -> String {
        if blinking {
            "mca:entity/mca/face/normal/blink".to_owned()
        } else {
            format!(
                "mca:entity/mca/face/normal/{}_sclera",
                self.appearance.eye_style % 11
            )
        }
    }

    pub fn face_iris_sprite(&self, blinking: bool) -> Option<String> {
        if blinking {
            None
        } else {
            Some(format!(
                "mca:entity/mca/face/normal/{}_iris",
                self.appearance.eye_style % 11
            ))
        }
    }

    pub fn clothing_sprite(&self) -> String {
        if self.appearance.clothing.is_empty() {
            return match self.gender {
                Gender::Male => "mca:entity/mca/clothing/normal/male/none/0".to_owned(),
                Gender::Female => "mca:entity/mca/clothing/normal/female/none/0".to_owned(),
            };
        }
        skin_path_to_sprite(&self.appearance.clothing)
    }

    pub fn hair_sprites(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(6);
        if self.appearance.hair_base.is_none() {
            const MALE_IDS: &[u32] = &[
                0, 1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23, 24,
                25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
            ];
            const FEMALE_IDS: &[u32] = &[
                0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23, 24,
                25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
            ];
            let (folder, pool) = match self.gender {
                Gender::Male => ("male", MALE_IDS),
                Gender::Female => ("female", FEMALE_IDS),
            };
            let hash = self
                .name
                .bytes()
                .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
            let idx = pool[(hash.wrapping_add((self.genetics.eumelanin * 97.0) as u32) as usize)
                % pool.len()];
            out.push(format!("mca:entity/mca/hair/{folder}/{idx}"));
            return out;
        }

        for opt in [
            &self.appearance.hair_base,
            &self.appearance.hair_back,
            &self.appearance.hair_front,
            &self.appearance.hair_bangs,
            &self.appearance.hair_extra,
        ] {
            if let Some(p) = opt {
                out.push(skin_path_to_sprite(p));
            }
        }
        out
    }

    pub fn format_summary(&self, viewer_uuid_hex: Option<&str>) -> Vec<String> {
        let traits_str = if self.traits.is_empty() {
            "Ninguno".to_owned()
        } else {
            self.traits
                .iter()
                .map(|t| t.label_es())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let hearts = viewer_uuid_hex.map_or(0, |u| self.hearts_for(u));
        vec![
            format!(
                "[MCA] {} ({}, {})",
                self.name,
                self.gender.label_es(),
                self.profession_label_es()
            ),
            format!(
                "  Personalidad: {} | Ánimo: {} ({:+}) | Corazones: {}",
                self.personality.label_es(),
                self.mood.label_es(),
                self.mood_points,
                hearts
            ),
            format!(
                "  Rasgos: {} | Talla: {:.0}% | Piel: #{:06X} | Pelo: #{:06X} | Ojos: #{:06X}",
                traits_str,
                self.genetics.scale_y(self.age_stage, &self.traits) * 100.0,
                self.genetics.skin_rgb(&self.traits),
                self.genetics.hair_rgb(&self.traits),
                self.genetics.eye_rgb(false, &self.traits)
            ),
        ]
    }
}

pub fn normalize_profession(raw: &str) -> String {
    let t = raw.trim().to_ascii_lowercase();
    if t.is_empty() {
        "minecraft:none".to_owned()
    } else if t.contains(':') {
        t
    } else if matches!(
        t.as_str(),
        "guard" | "archer" | "adventurer" | "cultist" | "outlaw" | "mercenary"
    ) {
        format!("mca:{t}")
    } else {
        format!("minecraft:{t}")
    }
}

/// Cicla profesiones para `mca:villager_editor` (incluyendo Cultista y Aventurero).
pub fn next_editor_profession(current: &str) -> &'static str {
    const ALL: &[&str] = &[
        "minecraft:none",
        "minecraft:farmer",
        "minecraft:librarian",
        "minecraft:cleric",
        "minecraft:armorer",
        "minecraft:weaponsmith",
        "minecraft:toolsmith",
        "minecraft:butcher",
        "minecraft:cartographer",
        "minecraft:fisherman",
        "minecraft:fletcher",
        "minecraft:leatherworker",
        "minecraft:mason",
        "minecraft:shepherd",
        "mca:guard",
        "mca:adventurer",
        "mca:cultist",
    ];
    let idx = ALL.iter().position(|&p| p == current).unwrap_or(0);
    ALL[(idx + 1) % ALL.len()]
}

pub fn profession_label_es(prof: &str) -> &'static str {
    match prof.strip_prefix("minecraft:").unwrap_or(prof) {
        "armorer" => "Herrero de armaduras",
        "butcher" => "Carnicero",
        "cartographer" => "Cartógrafo",
        "cleric" => "Clérigo",
        "farmer" => "Granjero",
        "fisherman" => "Pescador",
        "fletcher" => "Flechero",
        "leatherworker" => "Peletero",
        "librarian" => "Bibliotecario",
        "mason" => "Albañil",
        "nitwit" => "Holgazán",
        "shepherd" => "Pastor",
        "toolsmith" => "Herrero de herramientas",
        "weaponsmith" => "Armero",
        "mca:guard" => "Guardia",
        "mca:archer" => "Arquero",
        "mca:adventurer" => "Aventurero",
        "mca:cultist" => "Cultista",
        "mca:mercenary" => "Mercenario",
        _ => "Aldeano",
    }
}

fn skin_path_to_sprite(raw: &str) -> String {
    let trimmed = raw
        .strip_prefix("mca:skins/")
        .or_else(|| raw.strip_prefix("skins/"))
        .unwrap_or(raw);
    let no_ext = trimmed.strip_suffix(".png").unwrap_or(trimmed);
    format!("mca:entity/mca/{no_ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mood_group_matches_mca_reborn_formula() {
        assert_eq!(Mood::from_points(-15), Mood::Depressed);
        assert_eq!(Mood::from_points(-10), Mood::Sad);
        assert_eq!(Mood::from_points(-5), Mood::Unhappy);
        assert_eq!(Mood::from_points(0), Mood::Passive);
        assert_eq!(Mood::from_points(5), Mood::Fine);
        assert_eq!(Mood::from_points(10), Mood::Happy);
        assert_eq!(Mood::from_points(15), Mood::Overjoyed);
    }

    #[test]
    fn legacy_personality_aliases_deserialize_cleanly() {
        let p: Personality = serde_json::from_str("\"grumpy\"").unwrap();
        assert_eq!(p, Personality::Crabby);
        let p2: Personality = serde_json::from_str("\"jovial\"").unwrap();
        assert_eq!(p2, Personality::Upbeat);
    }

    #[test]
    fn can_trade_reflects_vanilla_profession() {
        let cat = McaCatalog::new();
        let mut v = VillagerData::generate(1, Gender::Female, "minecraft:none", &cat);
        assert!(!v.can_trade());
        assert!(v.sync_profession("minecraft:librarian", &cat, 2));
        assert!(v.can_trade());
        assert_eq!(v.profession_label_es(), "Bibliotecario");
    }

    #[test]
    fn infection_progresses_tints_skin_and_cures_cleanly() {
        let cat = McaCatalog::new();
        let mut v = VillagerData::generate(7, Gender::Male, "minecraft:farmer", &cat);
        let healthy_rgb = v.genetics.skin_rgb_infected(&v.traits, v.effective_infection());
        assert!(!v.is_infected());
        assert!(v.infect());
        assert!(v.is_infected());
        assert!(!v.has_fever());
        assert!(!v.advance_infection(20_000));
        assert!(v.has_fever());
        assert!(!v.is_babbling());
        assert!(!v.advance_infection(30_000));
        assert!(v.is_babbling());
        let sick_rgb = v.genetics.skin_rgb_infected(&v.traits, v.effective_infection());
        assert_ne!(healthy_rgb, sick_rgb);
        assert!(v.advance_infection(30_000));
        assert_eq!(v.infection_progress, 1.0);
        v.cure();
        assert!(!v.is_infected());
        assert_eq!(v.effective_infection(), 0.0);
    }
}
