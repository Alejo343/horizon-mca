//! Modelo de datos de aldeanos MCA alineado con MCA Reborn 8.2.3+26.3:
//! genética, rasgos, personalidad (14 oficiales), ánimo (`MoodGroup` 7 niveles),
//! estado civil, apariencia, recuerdos y saturación de regalos (`GiftSaturation`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::{McaCatalog, Rng64};
use crate::family::MoveState;

/// Versión actual del esquema persistido en `AttachmentType<VillagerData>`.
pub const VILLAGER_SCHEMA_VERSION: u16 = 2;

/// Límites exactos de `MoodGroup.java` en MCA Reborn.
pub const MOOD_MIN_LEVEL: i32 = -15;
pub const MOOD_MAX_LEVEL: i32 = 15;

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

    pub fn height_factor(self) -> f32 {
        match self {
            Self::Baby => 0.45,
            Self::Toddler => 0.58,
            Self::Child => 0.72,
            Self::Teen => 0.88,
            Self::Adult => 1.0,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trait {
    Small,
    Tall,
    Weak,
    Tough,
    ColorBlind,
    Rainbow,
    Electrified,
    Heterochromia,
    LeftHanded,
    Vegetarian,
    LactoseIntolerant,
    Coeliac,
    Dwarf,
}

impl Trait {
    pub const COMMON: &'static [Self] = &[
        Self::Small,
        Self::Tall,
        Self::Weak,
        Self::Tough,
        Self::LeftHanded,
        Self::Vegetarian,
        Self::Heterochromia,
        Self::ColorBlind,
        Self::Rainbow,
        Self::Dwarf,
        Self::LactoseIntolerant,
        Self::Coeliac,
    ];

    /// Clave oficial usada en `data/mca/gifts/*.json` y `lang/es_es.json`.
    pub fn id_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Tall => "tall",
            Self::Weak => "weak",
            Self::Tough => "tough",
            Self::ColorBlind => "color_blind",
            Self::Rainbow => "rainbow",
            Self::Electrified => "electrified",
            Self::Heterochromia => "heterochromia",
            Self::LeftHanded => "left_handed",
            Self::Vegetarian => "vegetarian",
            Self::LactoseIntolerant => "lactose_intolerance",
            Self::Coeliac => "coeliac_disease",
            Self::Dwarf => "dwarfism",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Small => "Bajo",
            Self::Tall => "Alto",
            Self::Weak => "Débil",
            Self::Tough => "Resistente",
            Self::ColorBlind => "Daltónico",
            Self::Rainbow => "Arcoíris",
            Self::Electrified => "Electrificado",
            Self::Heterochromia => "Heterocromía",
            Self::LeftHanded => "Zurdo",
            Self::Vegetarian => "Vegetariano",
            Self::LactoseIntolerant => "Intolerancia a la lactosa",
            Self::Coeliac => "Enfermedad celíaca",
            Self::Dwarf => "Enanismo",
        }
    }
}

/// Genes normalizados (0.0..=1.0) heredables entre padres e hijos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Genetics {
    pub size: f32,
    pub width: f32,
    pub melanin: f32,
    pub hemoglobin: f32,
    pub eumelanin: f32,
    pub pheomelanin: f32,
    pub voice_pitch: f32,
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
        }
    }
}

impl Genetics {
    pub fn random(rng: &mut Rng64) -> Self {
        let bell = |r: &mut Rng64| (r.next_f32() + r.next_f32()) * 0.5;
        Self {
            size: bell(rng),
            width: bell(rng),
            melanin: rng.next_f32(),
            hemoglobin: bell(rng),
            eumelanin: rng.next_f32(),
            pheomelanin: rng.next_f32(),
            voice_pitch: 0.85 + rng.next_f32() * 0.30,
        }
    }

    pub fn inherit(a: &Self, b: &Self, rng: &mut Rng64) -> Self {
        let mix = |x: f32, y: f32, r: &mut Rng64| {
            let t = r.next_f32();
            let mutation = (r.next_f32() - 0.5) * 0.12;
            (x * t + y * (1.0 - t) + mutation).clamp(0.0, 1.0)
        };
        Self {
            size: mix(a.size, b.size, rng),
            width: mix(a.width, b.width, rng),
            melanin: mix(a.melanin, b.melanin, rng),
            hemoglobin: mix(a.hemoglobin, b.hemoglobin, rng),
            eumelanin: mix(a.eumelanin, b.eumelanin, rng),
            pheomelanin: mix(a.pheomelanin, b.pheomelanin, rng),
            voice_pitch: (0.85
                + mix((a.voice_pitch - 0.85) / 0.30, (b.voice_pitch - 0.85) / 0.30, rng) * 0.30),
        }
    }

    pub fn scale_y(&self, stage: AgeStage, traits: &[Trait]) -> f32 {
        let mut s = (0.88 + self.size * 0.24) * stage.height_factor();
        if traits.contains(&Trait::Tall) {
            s *= 1.12;
        }
        if traits.contains(&Trait::Small) || traits.contains(&Trait::Dwarf) {
            s *= 0.82;
        }
        s.clamp(0.42, 1.25)
    }

    pub fn scale_xz(&self, stage: AgeStage) -> f32 {
        ((0.88 + self.width * 0.24) * stage.height_factor()).clamp(0.45, 1.20)
    }

    pub fn skin_rgb(&self) -> u32 {
        let m = self.melanin.clamp(0.0, 1.0);
        let h = self.hemoglobin.clamp(0.0, 1.0);
        let r = (242.0 - m * 145.0 + h * 10.0).clamp(45.0, 255.0) as u32;
        let g = (206.0 - m * 138.0 - h * 6.0).clamp(32.0, 235.0) as u32;
        let b = (176.0 - m * 126.0 - h * 10.0).clamp(24.0, 215.0) as u32;
        (r << 16) | (g << 8) | b
    }

    pub fn hair_rgb(&self) -> u32 {
        let e = self.eumelanin.clamp(0.0, 1.0);
        let p = self.pheomelanin.clamp(0.0, 1.0);
        let r = (225.0 * (1.0 - e * 0.82) + p * 45.0).clamp(22.0, 245.0) as u32;
        let g = (195.0 * (1.0 - e * 0.86) - p * 25.0).clamp(18.0, 225.0) as u32;
        let b = (155.0 * (1.0 - e * 0.90) - p * 45.0).clamp(14.0, 200.0) as u32;
        (r << 16) | (g << 8) | b
    }

    pub fn eye_rgb(&self) -> u32 {
        const PALETTE: &[u32] = &[
            0x3B2314, // marrón oscuro
            0x5C381E, // castaño cálido
            0x7A4E28, // avellana
            0x8E6B2E, // miel / ámbar
            0x2E6B9E, // azul profundo
            0x4A90C8, // azul claro
            0x5E7382, // gris azulado
            0x3D7A4A, // verde bosque
        ];
        let mix = (self.eumelanin * 0.45 + self.pheomelanin * 0.35 + self.melanin * 0.20)
            .clamp(0.0, 0.9999);
        let idx = ((mix * (PALETTE.len() as f32)) as usize).min(PALETTE.len() - 1);
        PALETTE[idx]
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
    /// Ticks acumulados para crecimiento `Child -> Teen -> Adult`.
    #[serde(default)]
    pub age_ticks: u64,
    /// Último tick en el que procreó (para respetar cooldown oficial).
    #[serde(default)]
    pub last_procreate_tick: u64,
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
        }
    }
}

impl VillagerData {
    /// Genera un perfil completo de aldeano MCA de forma determinista a partir de `seed`.
    pub fn generate(seed: u64, gender: Gender, profession: &str, catalog: &McaCatalog) -> Self {
        let mut rng = Rng64::new(seed);
        let name = catalog.pick_name(gender, &mut rng);
        let personality = Personality::ALL[rng.range_usize(Personality::ALL.len())];
        let mood_points = (rng.range_usize(9) as i32) - 2; // -2..=6
        let mood = Mood::from_points(mood_points);
        let genetics = Genetics::random(&mut rng);

        let mut traits = Vec::new();
        if rng.chance(0.28) {
            let t1 = Trait::COMMON[rng.range_usize(Trait::COMMON.len())];
            traits.push(t1);
            if rng.chance(0.18) {
                let t2 = Trait::COMMON[rng.range_usize(Trait::COMMON.len())];
                if !traits.contains(&t2) {
                    traits.push(t2);
                }
            }
        }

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
        }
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
                | "mca:adventurer"
                | "mca:mercenary"
        )
    }

    /// Sincroniza la profesión vanilla real del aldeano (y actualiza su ropa si cambió).
    pub fn sync_profession(&mut self, vanilla_profession: &str, catalog: &McaCatalog, seed: u64) -> bool {
        let norm = normalize_profession(vanilla_profession);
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
        let gender = match kind {
            "mca:male_villager" => Gender::Male,
            "mca:female_villager" => Gender::Female,
            _ => {
                if (entity_id & 1) == 0 {
                    Gender::Male
                } else {
                    Gender::Female
                }
            }
        };
        let catalog = McaCatalog::new();
        Self::generate(
            (entity_id as u64).wrapping_mul(0x517C_C1B7_2722_0A95),
            gender,
            "minecraft:none",
            &catalog,
        )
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
                "  Rasgos: {} | Talla: {:.0}% | Piel: #{:06X} | Pelo: #{:06X}",
                traits_str,
                self.genetics.scale_y(self.age_stage, &self.traits) * 100.0,
                self.genetics.skin_rgb(),
                self.genetics.hair_rgb()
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
    } else {
        format!("minecraft:{t}")
    }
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
}
