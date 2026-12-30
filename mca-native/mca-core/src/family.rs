//! Árbol genealógico (`FamilyTree.java` / `FamilyTreeNode.java`), estado de movimiento
//! (`MoveState.java`), bebés heredables (`BabyItem.java`) y datos familiares del jugador.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::catalog::{McaCatalog, Rng64};
use crate::villager::{AgeStage, Gender, Genetics, RelationshipState, Trait, VillagerData};

/// Tiempo oficial de crecimiento del ítem bebé antes de nacer (`CommonConfig.babyItemGrowUpTime = 24000`, 20 min).
/// Nota: `/mca grow` sigue permitiendo acelerarlo al instante para pruebas o comodidad.
pub const BABY_GROW_UP_TICKS: u64 = 24_000;
/// Duración oficial de cada etapa de edad (`CommonConfig.villagerMaxAgeTime = 384000 / 4 = 96000` ticks).
pub const AGE_STAGE_TICKS: u64 = 96_000;
/// Probabilidad oficial de gemelos (`Config.twinBabyChance = 0.05f`).
pub const TWIN_BABY_CHANCE: f32 = 0.05;
/// Corazones iniciales de un hijo hacia sus padres (`Config.childInitialHearts = 100`).
pub const CHILD_INITIAL_HEARTS: i32 = 100;
/// Cooldown oficial de procreación entre embarazos (`Config.procreationCooldown = 72000`, 1 hora).
pub const PROCREATION_COOLDOWN_TICKS: u64 = 72_000;

/// Estado de movimiento del aldeano (`MoveState.java`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveState {
    #[default]
    Move,
    Stay,
    Follow,
}

impl MoveState {
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Move => "Libre",
            Self::Stay => "Quieto",
            Self::Follow => "Siguiendo",
        }
    }
}

/// Nodo persistente del árbol genealógico (`FamilyTreeNode.java`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyTreeNode {
    pub id: String,
    pub name: String,
    pub is_player: bool,
    pub gender: Gender,
    #[serde(default)]
    pub profession: String,
    #[serde(default)]
    pub father: Option<String>,
    #[serde(default)]
    pub mother: Option<String>,
    #[serde(default)]
    pub spouse: Option<String>,
    #[serde(default)]
    pub relationship: RelationshipState,
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default)]
    pub deceased: bool,
}

/// Vista compacta enviada al cliente para mostrar el árbol familiar en `InteractScreen` o chat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyTreeSummary {
    pub focus_name: String,
    pub father_name: Option<String>,
    pub mother_name: Option<String>,
    pub spouse_name: Option<String>,
    pub children: Vec<String>,
    pub siblings: Vec<String>,
}

/// Árbol genealógico global guardado en `Holder::Level` (`FamilyTree.java`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyTree {
    #[serde(default)]
    pub nodes: BTreeMap<String, FamilyTreeNode>,
}

impl FamilyTree {
    pub fn player_node_id(uuid_hex: &str) -> String {
        format!("p:{uuid_hex}")
    }

    pub fn villager_node_id(uuid_hex: &str) -> String {
        format!("v:{uuid_hex}")
    }

    pub fn get_or_create_player(&mut self, uuid_hex: &str, name: &str) -> &mut FamilyTreeNode {
        let id = Self::player_node_id(uuid_hex);
        let entry = self.nodes.entry(id.clone()).or_insert_with(|| FamilyTreeNode {
            id,
            name: name.to_owned(),
            is_player: true,
            gender: Gender::Male,
            profession: "player".to_owned(),
            ..Default::default()
        });
        entry.name = name.to_owned();
        entry
    }

    pub fn get_or_create_villager(
        &mut self,
        villager_uuid_hex: &str,
        data: &VillagerData,
    ) -> &mut FamilyTreeNode {
        let id = Self::villager_node_id(villager_uuid_hex);
        let entry = self.nodes.entry(id.clone()).or_insert_with(|| FamilyTreeNode {
            id,
            name: data.name.clone(),
            is_player: false,
            gender: data.gender,
            profession: data.profession.clone(),
            father: data.father_id.clone(),
            mother: data.mother_id.clone(),
            ..Default::default()
        });
        entry.name = data.name.clone();
        entry.gender = data.gender;
        entry.profession = data.profession.clone();
        if entry.father.is_none() {
            entry.father = data.father_id.clone();
        }
        if entry.mother.is_none() {
            entry.mother = data.mother_id.clone();
        }
        entry
    }

    pub fn record_marriage(&mut self, id_a: &str, id_b: &str, rel_a: RelationshipState, rel_b: RelationshipState) {
        if let Some(a) = self.nodes.get_mut(id_a) {
            a.spouse = Some(id_b.to_owned());
            a.relationship = rel_a;
        }
        if let Some(b) = self.nodes.get_mut(id_b) {
            b.spouse = Some(id_a.to_owned());
            b.relationship = rel_b;
        }
    }

    pub fn record_divorce(&mut self, id_a: &str, id_b: &str) {
        if let Some(a) = self.nodes.get_mut(id_a) {
            if a.spouse.as_deref() == Some(id_b) {
                a.spouse = None;
                a.relationship = RelationshipState::Single;
            }
        }
        if let Some(b) = self.nodes.get_mut(id_b) {
            if b.spouse.as_deref() == Some(id_a) {
                b.spouse = None;
                b.relationship = RelationshipState::Single;
            }
        }
    }

    pub fn record_birth(
        &mut self,
        child_id: &str,
        child_name: &str,
        gender: Gender,
        father_id: Option<&str>,
        mother_id: Option<&str>,
    ) {
        self.nodes.insert(
            child_id.to_owned(),
            FamilyTreeNode {
                id: child_id.to_owned(),
                name: child_name.to_owned(),
                is_player: false,
                gender,
                profession: "minecraft:none".to_owned(),
                father: father_id.map(str::to_owned),
                mother: mother_id.map(str::to_owned),
                ..Default::default()
            },
        );
        for parent_id in [father_id, mother_id].into_iter().flatten() {
            if let Some(p) = self.nodes.get_mut(parent_id)
                && !p.children.iter().any(|c| c == child_id)
            {
                p.children.push(child_id.to_owned());
            }
        }
    }

    pub fn name_of(&self, id: &str) -> Option<String> {
        self.nodes.get(id).map(|n| n.name.clone())
    }

    pub fn summarize(&self, focus_id: &str, fallback_name: &str) -> FamilyTreeSummary {
        let Some(node) = self.nodes.get(focus_id) else {
            return FamilyTreeSummary {
                focus_name: fallback_name.to_owned(),
                ..Default::default()
            };
        };
        let father_name = node.father.as_deref().and_then(|id| self.name_of(id));
        let mother_name = node.mother.as_deref().and_then(|id| self.name_of(id));
        let spouse_name = node.spouse.as_deref().and_then(|id| self.name_of(id));
        let children: Vec<String> = node
            .children
            .iter()
            .filter_map(|cid| {
                self.nodes.get(cid).map(|c| {
                    let g = match c.gender {
                        Gender::Male => "H",
                        Gender::Female => "M",
                    };
                    format!("{} ({g})", c.name)
                })
            })
            .collect();

        // Hermanos: otros hijos de padre o madre
        let mut siblings = Vec::new();
        for parent_id in [node.father.as_deref(), node.mother.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some(parent) = self.nodes.get(parent_id) {
                for cid in &parent.children {
                    if cid != focus_id
                        && let Some(sib) = self.nodes.get(cid)
                        && !siblings.contains(&sib.name)
                    {
                        siblings.push(sib.name.clone());
                    }
                }
            }
        }

        FamilyTreeSummary {
            focus_name: node.name.clone(),
            father_name,
            mother_name,
            spouse_name,
            children,
            siblings,
        }
    }
}

/// Bebé portado por el jugador hasta que crezca a niño (`BabyItem.java`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BabyRecord {
    pub id: u64,
    pub gender: Gender,
    pub name: Option<String>,
    pub father_id: String,
    pub father_name: String,
    pub mother_id: String,
    pub mother_name: String,
    pub genetics: Genetics,
    #[serde(default)]
    pub traits: Vec<Trait>,
    pub born_tick: u64,
    pub grow_ticks: u64,
}

impl BabyRecord {
    pub fn item_id(&self) -> &'static str {
        match self.gender {
            Gender::Male => "mca:baby_boy",
            Gender::Female => "mca:baby_girl",
        }
    }

    pub fn is_ready(&self, current_tick: u64) -> bool {
        current_tick.saturating_sub(self.born_tick) >= self.grow_ticks
    }

    pub fn progress_percent(&self, current_tick: u64) -> u8 {
        if self.grow_ticks == 0 {
            return 100;
        }
        let elapsed = current_tick.saturating_sub(self.born_tick);
        ((elapsed.saturating_mul(100)) / self.grow_ticks).min(100) as u8
    }

    /// Genera un bebé heredando genética 1:1 (`Genetics.combine` + `EyeGenetics.inherit`)
    /// y rasgos (`Traits.getInheritedTraits`) de ambos padres (`BabyItem.createItem`).
    pub fn conceive(
        id: u64,
        parent_a_id: String,
        parent_a_name: String,
        parent_a_genetics: Option<&Genetics>,
        parent_a_traits: &[Trait],
        parent_b_id: String,
        parent_b_name: String,
        parent_b_genetics: &Genetics,
        parent_b_traits: &[Trait],
        born_tick: u64,
        seed: u64,
    ) -> Self {
        let mut rng = Rng64::new(seed);
        let gender = if (rng.next_u64() & 1) == 0 {
            Gender::Male
        } else {
            Gender::Female
        };
        let base_a = parent_a_genetics
            .cloned()
            .unwrap_or_else(Genetics::default);
        let genetics = Genetics::inherit(&base_a, parent_b_genetics, &mut rng);
        let traits = Trait::inherit_from(parent_a_traits, parent_b_traits, &mut rng);

        Self {
            id,
            gender,
            name: None,
            father_id: parent_a_id,
            father_name: parent_a_name,
            mother_id: parent_b_id,
            mother_name: parent_b_name,
            genetics,
            traits,
            born_tick,
            grow_ticks: BABY_GROW_UP_TICKS,
        }
    }

    /// Convierte el bebé listo en un `VillagerData` en etapa `AgeStage::Toddler` (`BabyItem.java`)
    /// con genética mendeliana y rasgos heredados de ambos padres.
    pub fn into_child_villager(
        &self,
        parent_player_uuid_hex: &str,
        catalog: &McaCatalog,
        seed: u64,
    ) -> VillagerData {
        let mut data = VillagerData::generate(seed, self.gender, "minecraft:none", catalog);
        if let Some(ref custom) = self.name
            && !custom.trim().is_empty()
        {
            data.name = custom.trim().to_owned();
        }
        data.age_stage = AgeStage::Toddler;
        data.genetics = self.genetics.clone();
        data.traits = self.traits.clone();
        data.father_id = Some(self.father_id.clone());
        data.mother_id = Some(self.mother_id.clone());
        data.father_name = Some(self.father_name.clone());
        data.mother_name = Some(self.mother_name.clone());
        data.set_hearts(parent_player_uuid_hex, CHILD_INITIAL_HEARTS);
        data
    }
}

/// Estado familiar y genético persistente de cada jugador (`Holder::Player`, `copy_on_death: true`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerFamilyData {
    #[serde(default)]
    pub spouse_id: Option<String>,
    #[serde(default)]
    pub spouse_name: Option<String>,
    #[serde(default)]
    pub spouse_is_player: bool,
    /// Propuesta pendiente de matrimonio entre jugadores: `(from_uuid_hex, from_name)`.
    #[serde(default)]
    pub pending_proposal_from: Option<(String, String)>,
    /// Genoma persistente del jugador para que todos sus hijos hereden de la misma genética.
    #[serde(default)]
    pub genetics: Option<Genetics>,
    /// Rasgos heredables del jugador.
    #[serde(default)]
    pub traits: Vec<Trait>,
    /// Bebés concebidos que el jugador lleva encima.
    #[serde(default)]
    pub babies: Vec<BabyRecord>,
    /// Si el jugador ya eligió su Destino inicial (`DestinyScreen`).
    #[serde(default)]
    pub destiny_chosen: bool,
    /// Género elegido por el jugador en `DestinyScreen`.
    #[serde(default)]
    pub destiny_gender: Gender,
    /// Origen elegido en `DestinyScreen` (`"village"`, `"somewhere"`, `"cabin"`).
    #[serde(default)]
    pub destiny_origin: Option<String>,
    /// Logros MCA completados por este jugador (p. ej. `"mca:adventure/grim_reaper"` para Monarca).
    #[serde(default)]
    pub completed_advancements: BTreeSet<String>,
    /// Si la Guadaña (`mca:scythe`) del jugador tiene un alma absorbida lista para resurrección oscura.
    #[serde(default)]
    pub scythe_has_soul: bool,
}

impl PlayerFamilyData {
    pub fn ensure_genetics(&mut self, seed: u64) -> &Genetics {
        if self.genetics.is_none() {
            let mut rng = Rng64::new(seed);
            self.genetics = Some(Genetics::random(&mut rng));
            self.traits = Trait::randomize(&mut rng);
        }
        self.genetics.as_ref().expect("genetics initialized")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_tree_records_marriage_and_birth() {
        let mut tree = FamilyTree::default();
        let p_id = FamilyTree::player_node_id("aaa");
        tree.get_or_create_player("aaa", "David");
        let cat = McaCatalog::new();
        let v = VillagerData::generate(10, Gender::Female, "minecraft:librarian", &cat);
        let v_id = FamilyTree::villager_node_id("bbb");
        tree.get_or_create_villager("bbb", &v);
        tree.record_marriage(
            &p_id,
            &v_id,
            RelationshipState::MarriedToVillager,
            RelationshipState::MarriedToPlayer,
        );
        tree.record_birth("v:ccc", "Sofia", Gender::Female, Some(&p_id), Some(&v_id));

        let sum = tree.summarize(&p_id, "David");
        assert_eq!(sum.spouse_name.as_deref(), Some(v.name.as_str()));
        assert_eq!(sum.children, vec!["Sofia (M)".to_owned()]);
    }

    #[test]
    fn baby_inherits_genetics_and_grows_into_child() {
        let cat = McaCatalog::new();
        let mom = VillagerData::generate(20, Gender::Female, "minecraft:none", &cat);
        let mut baby = BabyRecord::conceive(
            1,
            "p:aaa".into(),
            "David".into(),
            None,
            &[],
            "v:bbb".into(),
            mom.name.clone(),
            &mom.genetics,
            &mom.traits,
            100,
            777,
        );
        assert!(!baby.is_ready(200));
        assert!(baby.is_ready(100 + BABY_GROW_UP_TICKS));
        baby.name = Some("Lucas".into());
        let child = baby.into_child_villager("aaa", &cat, 888);
        assert_eq!(child.name, "Lucas");
        assert_eq!(child.age_stage, AgeStage::Toddler);
        assert_eq!(child.hearts_for("aaa"), CHILD_INITIAL_HEARTS);
        assert_eq!(child.father_name.as_deref(), Some("David"));
    }
}
