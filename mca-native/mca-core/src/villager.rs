//! Modelo de datos de aldeanos MCA: genética, rasgos, personalidad, ánimo, apariencia y recuerdos.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::{McaCatalog, Rng64};

/// Versión actual del esquema persistido en `AttachmentType<VillagerData>`.
pub const VILLAGER_SCHEMA_VERSION: u16 = 1;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Personality {
    Athletic,
    Confident,
    Flirty,
    #[default]
    Friendly,
    Greedy,
    Grumpy,
    Jovial,
    Lazy,
    Odd,
    Peaceful,
    Playful,
    Sensitive,
    Sleepy,
    Witty,
}

impl Personality {
    pub const ALL: &'static [Self] = &[
        Self::Athletic,
        Self::Confident,
        Self::Flirty,
        Self::Friendly,
        Self::Greedy,
        Self::Grumpy,
        Self::Jovial,
        Self::Lazy,
        Self::Odd,
        Self::Peaceful,
        Self::Playful,
        Self::Sensitive,
        Self::Sleepy,
        Self::Witty,
    ];

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Athletic => "Atlético",
            Self::Confident => "Seguro",
            Self::Flirty => "Coqueto",
            Self::Friendly => "Amigable",
            Self::Greedy => "Codicioso",
            Self::Grumpy => "Gruñón",
            Self::Jovial => "Jovial",
            Self::Lazy => "Perezoso",
            Self::Odd => "Excéntrico",
            Self::Peaceful => "Pacífico",
            Self::Playful => "Juguetón",
            Self::Sensitive => "Sensible",
            Self::Sleepy => "Somnoliento",
            Self::Witty => "Ingenioso",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    Depressed,
    Sad,
    Uncomfortable,
    #[default]
    Passive,
    Happy,
    Overjoyed,
    Bored,
    Entertained,
    Angry,
    Furious,
    Flirty,
}

impl Mood {
    pub fn from_points(points: i32) -> Self {
        match points {
            ..=-15 => Self::Depressed,
            -14..=-8 => Self::Sad,
            -7..=-3 => Self::Uncomfortable,
            -2..=2 => Self::Passive,
            3..=9 => Self::Happy,
            10.. => Self::Overjoyed,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Depressed => "Deprimido",
            Self::Sad => "Triste",
            Self::Uncomfortable => "Incómodo",
            Self::Passive => "Tranquilo",
            Self::Happy => "Feliz",
            Self::Overjoyed => "Radiante",
            Self::Bored => "Aburrido",
            Self::Entertained => "Entretenido",
            Self::Angry => "Enojado",
            Self::Furious => "Furioso",
            Self::Flirty => "Coqueto",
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
    ];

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
            Self::LactoseIntolerant => "Intolerante a la lactosa",
            Self::Coeliac => "Celíaco",
            Self::Dwarf => "Enano",
        }
    }
}

/// Genes normalizados (0.0..=1.0) heredables entre padres e hijos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Genetics {
    /// Estatura (0.0 baja .. 1.0 alta).
    pub size: f32,
    /// Complexión horizontal (0.0 delgado .. 1.0 ancho).
    pub width: f32,
    /// Melanina de la piel (0.0 clara .. 1.0 oscura).
    pub melanin: f32,
    /// Hemoglobina / subtono cálido de la piel.
    pub hemoglobin: f32,
    /// Eumelanina del cabello (oscuridad).
    pub eumelanin: f32,
    /// Feomelanina del cabello (rojizo/rubio).
    pub pheomelanin: f32,
    /// Tono de voz (0.8..=1.2).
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
        // Distribución más natural promediando dos tiradas uniformes.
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

    /// Hereda genes mezclando padre y madre con pequeña mutación (preparado para Fase 5).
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
            voice_pitch: (0.85 + mix((a.voice_pitch - 0.85) / 0.30, (b.voice_pitch - 0.85) / 0.30, rng) * 0.30),
        }
    }

    /// Escala vertical para renderizado humanoide en Fase 3.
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

    /// Escala horizontal para renderizado humanoide en Fase 3.
    pub fn scale_xz(&self, stage: AgeStage) -> f32 {
        ((0.88 + self.width * 0.24) * stage.height_factor()).clamp(0.45, 1.20)
    }

    /// Tinte RGB (`0xRRGGBB`) aproximado para la piel a partir de melanina y hemoglobina.
    pub fn skin_rgb(&self) -> u32 {
        let m = self.melanin.clamp(0.0, 1.0);
        let h = self.hemoglobin.clamp(0.0, 1.0);
        let r = (242.0 - m * 145.0 + h * 10.0).clamp(45.0, 255.0) as u32;
        let g = (206.0 - m * 138.0 - h * 6.0).clamp(32.0, 235.0) as u32;
        let b = (176.0 - m * 126.0 - h * 10.0).clamp(24.0, 215.0) as u32;
        (r << 16) | (g << 8) | b
    }

    /// Tinte RGB (`0xRRGGBB`) aproximado para el cabello a partir de eumelanina y feomelanina.
    pub fn hair_rgb(&self) -> u32 {
        let e = self.eumelanin.clamp(0.0, 1.0);
        let p = self.pheomelanin.clamp(0.0, 1.0);
        let r = (225.0 * (1.0 - e * 0.82) + p * 45.0).clamp(22.0, 245.0) as u32;
        let g = (195.0 * (1.0 - e * 0.86) - p * 25.0).clamp(18.0, 225.0) as u32;
        let b = (155.0 * (1.0 - e * 0.90) - p * 45.0).clamp(14.0, 200.0) as u32;
        (r << 16) | (g << 8) | b
    }

    /// Color genético del iris (`0xRRGGBB`): marrón oscuro, castaño, avellana, miel, azul, gris o verde.
    pub fn eye_rgb(&self) -> u32 {
        // Paleta natural ponderada por melanina/eumelanina/feomelanina.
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

/// Relación y memoria de un aldeano respecto a un jugador concreto.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerMemory {
    pub hearts: i32,
    #[serde(default)]
    pub interaction_fatigue: u16,
    #[serde(default)]
    pub gifts_given: u32,
    #[serde(default)]
    pub engaged: bool,
    #[serde(default)]
    pub married: bool,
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
    pub home_village: Option<String>,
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
            home_village: None,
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
            // `base` cubre siempre coronilla y laterales del cráneo; si no se cargó, `hair_sprites()` aporta estilo completo.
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
            profession: profession.to_owned(),
            personality,
            mood,
            mood_points,
            traits,
            genetics,
            appearance,
            memories: BTreeMap::new(),
            spouse_uuid: None,
            home_village: None,
        }
    }

    pub fn hearts_for(&self, player_uuid_hex: &str) -> i32 {
        self.memories
            .get(player_uuid_hex)
            .map_or(0, |m| m.hearts)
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

    /// Genera un perfil determinista de respaldo en cliente mientras llega `VillagerSnapshot`.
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
        Self::generate((entity_id as u64).wrapping_mul(0x517C_C1B7_2722_0A95), gender, "minecraft:none", &catalog)
    }

    /// Indica si este aldeano usa brazos delgados (`slim`, 3 px) o clásicos (`wide`, 4 px).
    pub fn is_slim(&self) -> bool {
        self.gender == Gender::Female
    }

    /// Sprite base de piel en el atlas de Horizon (`assets/mca/textures/entity/mca/skin/...`).
    pub fn skin_sprite(&self) -> String {
        let variant = ((self.genetics.melanin * 5.0) as u8).min(4);
        match self.gender {
            Gender::Female => format!("mca:entity/mca/skin/female/{variant}"),
            Gender::Male => format!("mca:entity/mca/skin/male/{variant}_classic"),
        }
    }

    /// Sprite de esclerótica/cejas/pestañas (sin iris verde chroma).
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

    /// Sprite del iris en escala de grises listo para teñir con `genetics.eye_rgb()`.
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

    /// Sprite de ropa en el atlas de Horizon.
    pub fn clothing_sprite(&self) -> String {
        if self.appearance.clothing.is_empty() {
            return match self.gender {
                Gender::Male => "mca:entity/mca/clothing/normal/male/none/0".to_owned(),
                Gender::Female => "mca:entity/mca/clothing/normal/female/none/0".to_owned(),
            };
        }
        skin_path_to_sprite(&self.appearance.clothing)
    }

    /// Lista ordenada de sprites de cabello que garantizan cobertura completa del cráneo y espalda.
    pub fn hair_sprites(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(6);
        // Auto-reparación para aldeanos guardados antes de v0.4.0-alpha.1 (sin `hair_base`):
        // usar un peinado completo de `hair/{male,female}/N` garantiza coronilla + lados + nuca.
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

    /// Formatea una ficha clara para mostrar en chat (`/mca inspect` o clic derecho en Fase 2).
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
        let prof_short = self.profession.strip_prefix("minecraft:").unwrap_or(&self.profession);
        vec![
            format!(
                "[MCA] {} ({}, profesión: {})",
                self.name,
                self.gender.label_es(),
                prof_short
            ),
            format!(
                "  Personalidad: {} | Ánimo: {} ({:+}) | Corazones: {}",
                self.personality.label_es(),
                self.mood.label_es(),
                self.mood_points,
                hearts
            ),
            format!(
                "  Rasgos: {} | Escala: {:.2}x | Piel: #{:06X} | Pelo: #{:06X}",
                traits_str,
                self.genetics.scale_y(self.age_stage, &self.traits),
                self.genetics.skin_rgb(),
                self.genetics.hair_rgb()
            ),
        ]
    }
}

/// Convierte una ruta MCA (`mca:skins/clothing/normal/female/none/0.png`) a su sprite en Horizon
/// (`mca:entity/mca/clothing/normal/female/none/0`), normalizando variantes burnt/zombie a normal.
pub fn skin_path_to_sprite(path: &str) -> String {
    let stripped = path
        .strip_prefix("mca:skins/")
        .or_else(|| path.strip_prefix("skins/"))
        .unwrap_or(path);
    let stripped = stripped.strip_suffix(".png").unwrap_or(stripped);
    let normalized = stripped
        .replace("clothing/burnt/", "clothing/normal/")
        .replace("clothing/zombie/", "clothing/normal/");
    format!("mca:entity/mca/{normalized}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_mca_skin_paths_to_horizon_entity_sprites() {
        assert_eq!(
            skin_path_to_sprite("mca:skins/clothing/normal/female/none/0.png"),
            "mca:entity/mca/clothing/normal/female/none/0"
        );
        assert_eq!(
            skin_path_to_sprite("mca:skins/layered_hair/back/12.png"),
            "mca:entity/mca/layered_hair/back/12"
        );
        assert_eq!(
            skin_path_to_sprite("mca:skins/clothing/burnt/male/farmer/1.png"),
            "mca:entity/mca/clothing/normal/male/farmer/1"
        );
    }

    #[test]
    fn generates_and_roundtrips_villager_data() {
        let catalog = McaCatalog::new();
        let mut v = VillagerData::generate(9999, Gender::Female, "minecraft:none", &catalog);
        assert!(!v.name.is_empty());
        assert_eq!(v.gender, Gender::Female);
        assert_eq!(v.hearts_for("abc"), 0);
        assert_eq!(v.adjust_hearts("abc", 35), 35);
        assert_eq!(v.set_hearts("abc", 150), 150);

        let raw = serde_json::to_string(&v).expect("serialize VillagerData");
        let parsed: VillagerData = serde_json::from_str(&raw).expect("deserialize VillagerData");
        assert_eq!(parsed, v);
    }

    #[test]
    fn genetics_inheritance_stays_in_bounds() {
        let mut rng = Rng64::new(77);
        let a = Genetics::random(&mut rng);
        let b = Genetics::random(&mut rng);
        let child = Genetics::inherit(&a, &b, &mut rng);
        assert!((0.0..=1.0).contains(&child.size));
        assert!((0.0..=1.0).contains(&child.melanin));
        assert!((0.85..=1.1501).contains(&child.voice_pitch));
    }
}
