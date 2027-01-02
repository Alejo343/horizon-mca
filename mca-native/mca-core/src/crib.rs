//! Port fiel de Cunas MCA (`CribEntity.java` / `CribItem.java` de MCA Reborn `8.2.3+26.3`).
//!
//! Permite colocar cunas en el mundo, acostar un bebé (`mca:baby_boy`, `mca:baby_girl`,
//! `mca:sirben_baby_boy`, `mca:sirben_baby_girl`) para que crezca seguro sin ocupar el inventario,
//! recogerlo en cualquier momento y hacerlo nacer como infante (`AgeStage::Toddler`) al completar
//! `BABY_GROW_UP_TICKS` (24 000 ticks) preservando su genética mendeliana y rasgo `Sirben`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::family::BabyRecord;
use crate::villager::Gender;

/// Comprueba si un bloque corresponde a una cuna MCA (`mca:*_crib`).
pub fn is_crib_block(block_id: &str) -> bool {
    block_id.starts_with("mca:") && block_id.ends_with("_crib")
}

/// Comprueba si un ítem corresponde a un bebé MCA (normal o Sirben).
pub fn parse_baby_item(item_id: &str) -> Option<(Gender, bool)> {
    match item_id {
        "mca:baby_boy" => Some((Gender::Male, false)),
        "mca:baby_girl" => Some((Gender::Female, false)),
        "mca:sirben_baby_boy" => Some((Gender::Male, true)),
        "mca:sirben_baby_girl" => Some((Gender::Female, true)),
        _ => None,
    }
}

/// Devuelve el ítem exacto para devolver un bebé a la mano del jugador.
pub fn baby_item_id(gender: Gender, is_sirben: bool) -> &'static str {
    match (gender, is_sirben) {
        (Gender::Male, false) => "mca:baby_boy",
        (Gender::Female, false) => "mca:baby_girl",
        (Gender::Male, true) => "mca:sirben_baby_boy",
        (Gender::Female, true) => "mca:sirben_baby_girl",
    }
}

/// Registro persistente de una cuna colocada en el mundo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CribSlot {
    pub pos: [i32; 3],
    pub block_id: String,
    #[serde(default)]
    pub owner_uuid: Option<String>,
    #[serde(default)]
    pub baby: Option<BabyRecord>,
    #[serde(default)]
    pub is_sirben: bool,
    #[serde(default)]
    pub notified_ready: bool,
}

impl CribSlot {
    pub fn empty(pos: [i32; 3], block_id: String) -> Self {
        Self {
            pos,
            block_id,
            owner_uuid: None,
            baby: None,
            is_sirben: false,
            notified_ready: false,
        }
    }

    pub fn is_occupied(&self) -> bool {
        self.baby.is_some()
    }
}

/// Gestor persistente de todas las cunas del nivel (`Holder::Level`, `mca:crib_manager`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CribManager {
    #[serde(default)]
    pub cribs: BTreeMap<String, CribSlot>,
}

impl CribManager {
    pub fn key(pos: [i32; 3]) -> String {
        format!("{},{},{}", pos[0], pos[1], pos[2])
    }

    pub fn register_crib(&mut self, pos: [i32; 3], block_id: String) {
        let k = Self::key(pos);
        self.cribs
            .entry(k)
            .and_modify(|s| s.block_id = block_id.clone())
            .or_insert_with(|| CribSlot::empty(pos, block_id));
    }

    /// Elimina una cuna y devuelve el bebé guardado (si había uno) para no perderlo al romper el bloque.
    pub fn remove_crib(&mut self, pos: [i32; 3]) -> Option<(Option<String>, BabyRecord, bool)> {
        let slot = self.cribs.remove(&Self::key(pos))?;
        let baby = slot.baby?;
        Some((slot.owner_uuid, baby, slot.is_sirben))
    }

    pub fn get(&self, pos: [i32; 3]) -> Option<&CribSlot> {
        self.cribs.get(&Self::key(pos))
    }

    pub fn get_mut(&mut self, pos: [i32; 3]) -> Option<&mut CribSlot> {
        self.cribs.get_mut(&Self::key(pos))
    }

    /// Acuesta un bebé dentro de la cuna si está libre.
    pub fn place_baby(
        &mut self,
        pos: [i32; 3],
        block_id: String,
        owner_uuid: String,
        baby: BabyRecord,
        is_sirben: bool,
    ) -> bool {
        let k = Self::key(pos);
        let slot = self
            .cribs
            .entry(k)
            .or_insert_with(|| CribSlot::empty(pos, block_id));
        if slot.baby.is_some() {
            return false;
        }
        slot.owner_uuid = Some(owner_uuid);
        slot.baby = Some(baby);
        slot.is_sirben = is_sirben;
        slot.notified_ready = false;
        true
    }

    /// Saca al bebé de la cuna y la deja vacía.
    pub fn take_baby(&mut self, pos: [i32; 3]) -> Option<(Option<String>, BabyRecord, bool)> {
        let slot = self.cribs.get_mut(&Self::key(pos))?;
        let baby = slot.baby.take()?;
        let owner = slot.owner_uuid.take();
        let is_sirben = slot.is_sirben;
        slot.is_sirben = false;
        slot.notified_ready = false;
        Some((owner, baby, is_sirben))
    }

    /// Devuelve las posiciones de cunas cuyo bebé acaba de quedar listo para nacer y las marca notificadas.
    pub fn poll_newly_ready(&mut self, now_tick: u64) -> Vec<([i32; 3], Option<String>, String)> {
        let mut out = Vec::new();
        for slot in self.cribs.values_mut() {
            if let Some(ref baby) = slot.baby
                && !slot.notified_ready
                && baby.is_ready(now_tick)
            {
                slot.notified_ready = true;
                let name = baby.name.clone().unwrap_or_else(|| "Tu bebé".to_owned());
                out.push((slot.pos, slot.owner_uuid.clone(), name));
            }
        }
        out
    }

    /// Lista las posiciones de todas las cunas actualmente ocupadas (para emitir partículas de sueño/corazones).
    pub fn occupied_positions(&self, now_tick: u64) -> Vec<([i32; 3], bool)> {
        self.cribs
            .values()
            .filter_map(|s| s.baby.as_ref().map(|b| (s.pos, b.is_ready(now_tick))))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::BABY_GROW_UP_TICKS;
    use crate::villager::Genetics;

    #[test]
    fn crib_places_grows_notifies_and_releases_baby() {
        let mut mgr = CribManager::default();
        let pos = [10, 64, -5];
        assert!(is_crib_block("mca:white_oak_crib"));
        assert!(!is_crib_block("minecraft:oak_planks"));
        mgr.register_crib(pos, "mca:white_oak_crib".into());

        let baby = BabyRecord {
            id: 42,
            gender: Gender::Female,
            name: Some("Luna".into()),
            father_id: "p:111".into(),
            father_name: "David".into(),
            mother_id: "v:222".into(),
            mother_name: "Elena".into(),
            genetics: Genetics::default(),
            traits: Vec::new(),
            born_tick: 100,
            grow_ticks: BABY_GROW_UP_TICKS,
        };
        assert!(mgr.place_baby(pos, "mca:white_oak_crib".into(), "111".into(), baby.clone(), false));
        assert!(!mgr.place_baby(pos, "mca:white_oak_crib".into(), "111".into(), baby, false));
        assert!(mgr.poll_newly_ready(500).is_empty());

        let ready = mgr.poll_newly_ready(100 + BABY_GROW_UP_TICKS);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].0, pos);
        assert_eq!(ready[0].2, "Luna");
        assert!(mgr.poll_newly_ready(100 + BABY_GROW_UP_TICKS + 20).is_empty());

        let (_, taken, sirben) = mgr.take_baby(pos).expect("baby inside");
        assert_eq!(taken.id, 42);
        assert!(!sirben);
        assert!(!mgr.get(pos).unwrap().is_occupied());
    }
}
