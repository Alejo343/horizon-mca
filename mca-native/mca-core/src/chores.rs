//! Tareas autónomas (`Chore.java`), inventario persistente del aldeano (`UpdatableInventory.java`)
//! y helpers de herramientas/combate de guardias fieles a MCA Reborn `8.2.3+26.3`.

use serde::{Deserialize, Serialize};

use crate::catalog::Rng64;

/// Tamaño del inventario persistente del aldeano (3 filas × 9 slots, compatible con menú cofre).
pub const VILLAGER_INVENTORY_SIZE: usize = 27;

/// Tareas oficiales de `Chore.java` en MCA Reborn `8.2.3+26.3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chore {
    #[default]
    None,
    /// `Chore.PROSPECT` ("prospecting") — minar/buscar minerales cercanos (requiere pico).
    Prospect,
    /// `Chore.HARVEST` ("harvesting") — cosechar cultivos maduros y replantar (requiere azada).
    Harvest,
    /// `Chore.CHOP` ("chopping") — talar árboles cercanos (requiere hacha).
    Chop,
    /// `Chore.HUNT` ("hunting") — cazar animales no domesticados cercanos (requiere espada).
    Hunt,
    /// `Chore.FISH` ("fishing") — pescar en agua cercana (requiere caña de pescar).
    Fish,
}

impl Chore {
    pub fn by_command(cmd: &str) -> Option<Self> {
        match cmd.trim().to_ascii_lowercase().as_str() {
            "none" | "stop" | "chore.stop" => Some(Self::None),
            "prospect" | "prospecting" | "mine" | "mining" => Some(Self::Prospect),
            "harvest" | "harvesting" => Some(Self::Harvest),
            "chop" | "chopping" => Some(Self::Chop),
            "hunt" | "hunting" => Some(Self::Hunt),
            "fish" | "fishing" => Some(Self::Fish),
            _ => None,
        }
    }

    pub fn command_id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Prospect => "prospecting",
            Self::Harvest => "harvesting",
            Self::Chop => "chopping",
            Self::Hunt => "hunting",
            Self::Fish => "fishing",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::None => "Ninguna",
            Self::Prospect => "Minar / Prospectar",
            Self::Harvest => "Cosechar",
            Self::Chop => "Talar madera",
            Self::Hunt => "Cazar",
            Self::Fish => "Pescar",
        }
    }

    pub fn missing_tool_es(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Prospect => "Necesito un pico en mi inventario para prospectar minerales.",
            Self::Harvest => "Necesito una azada en mi inventario para cosechar.",
            Self::Chop => "Necesito un hacha en mi inventario para talar árboles.",
            Self::Hunt => "Necesito una espada en mi inventario para cazar.",
            Self::Fish => "Necesito una caña de pescar en mi inventario para pescar.",
        }
    }

    /// Comprueba si un ítem sirve como herramienta de esta tarea (`Chore.matchesTool`).
    pub fn matches_tool(self, item_id: &str) -> bool {
        match self {
            Self::None => false,
            Self::Prospect => is_pickaxe(item_id),
            Self::Harvest => is_hoe(item_id),
            Self::Chop => is_axe(item_id),
            Self::Hunt => is_sword(item_id),
            Self::Fish => is_fishing_rod(item_id),
        }
    }
}

/// Pila serializable dentro del inventario del aldeano (`VillagerData.inventory`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredStack {
    pub item: String,
    pub count: u32,
    #[serde(default)]
    pub damage: u32,
}

impl StoredStack {
    pub fn new(item: impl Into<String>, count: u32) -> Self {
        Self {
            item: item.into(),
            count,
            damage: 0,
        }
    }

    pub fn max_stack_size(&self) -> u32 {
        if is_hoe(&self.item)
            || is_axe(&self.item)
            || is_sword(&self.item)
            || is_pickaxe(&self.item)
            || is_fishing_rod(&self.item)
            || is_armor(&self.item)
            || self.item == "minecraft:bow"
            || self.item == "minecraft:crossbow"
        {
            1
        } else {
            64
        }
    }
}

/// Añade un ítem al inventario de 27 slots del aldeano, apilando primero y luego usando huecos vacíos.
/// Devuelve `true` si se pudo almacenar al menos parte del stack.
pub fn inv_add_item(inv: &mut Vec<Option<StoredStack>>, item: &str, mut count: u32) -> bool {
    if count == 0 {
        return false;
    }
    if inv.len() < VILLAGER_INVENTORY_SIZE {
        inv.resize(VILLAGER_INVENTORY_SIZE, None);
    }
    let probe = StoredStack::new(item, 1);
    let max_stack = probe.max_stack_size();
    let initial = count;

    if max_stack > 1 {
        for slot in inv.iter_mut().take(VILLAGER_INVENTORY_SIZE) {
            if let Some(st) = slot
                && st.item == item
                && st.damage == 0
                && st.count < max_stack
            {
                let add = (max_stack - st.count).min(count);
                st.count += add;
                count -= add;
                if count == 0 {
                    return true;
                }
            }
        }
    }

    for slot in inv.iter_mut().take(VILLAGER_INVENTORY_SIZE) {
        if slot.is_none() {
            let add = max_stack.min(count);
            *slot = Some(StoredStack::new(item, add));
            count -= add;
            if count == 0 {
                return true;
            }
        }
    }

    count < initial
}

/// Busca el índice del primer slot que contiene una herramienta válida para `chore`.
pub fn inv_find_chore_tool(inv: &[Option<StoredStack>], chore: Chore) -> Option<usize> {
    inv.iter().enumerate().find_map(|(i, s)| {
        let st = s.as_ref()?;
        if st.count > 0 && chore.matches_tool(&st.item) {
            Some(i)
        } else {
            None
        }
    })
}

/// Devuelve el ítem de mejor arma en el inventario para guardias (espada/hacha).
pub fn inv_best_weapon(inv: &[Option<StoredStack>]) -> Option<&str> {
    inv.iter()
        .filter_map(|s| s.as_ref())
        .filter(|s| s.count > 0 && (is_sword(&s.item) || is_axe(&s.item)))
        .max_by_key(|s| weapon_tier(&s.item))
        .map(|s| s.item.as_str())
}

fn weapon_tier(id: &str) -> u8 {
    if id.contains("netherite") {
        6
    } else if id.contains("diamond") {
        5
    } else if id.contains("iron") {
        4
    } else if id.contains("stone") {
        3
    } else if id.contains("golden") {
        2
    } else {
        1
    }
}

pub fn is_hoe(id: &str) -> bool {
    id.ends_with("_hoe")
}

pub fn is_axe(id: &str) -> bool {
    id.ends_with("_axe")
}

pub fn is_sword(id: &str) -> bool {
    id.ends_with("_sword")
}

pub fn is_pickaxe(id: &str) -> bool {
    id.ends_with("_pickaxe")
}

pub fn is_fishing_rod(id: &str) -> bool {
    id == "minecraft:fishing_rod"
}

pub fn is_armor(id: &str) -> bool {
    id.ends_with("_helmet")
        || id.ends_with("_chestplate")
        || id.ends_with("_leggings")
        || id.ends_with("_boots")
}

/// Mobs hostiles que atacan los guardias (`GuardEnemiesSensor.java`, excluyendo Creepers por seguridad).
pub fn is_guard_enemy(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:zombie"
            | "minecraft:husk"
            | "minecraft:drowned"
            | "minecraft:zombie_villager"
            | "mca:male_zombie_villager"
            | "mca:female_zombie_villager"
            | "minecraft:skeleton"
            | "minecraft:stray"
            | "minecraft:bogged"
            | "minecraft:spider"
            | "minecraft:cave_spider"
            | "minecraft:pillager"
            | "minecraft:vindicator"
            | "minecraft:evoker"
            | "minecraft:ravager"
            | "minecraft:witch"
            | "minecraft:slime"
            | "minecraft:phantom"
            | "minecraft:silverfish"
            | "minecraft:endermite"
    )
}

/// Mobs zombi capaces de transmitir infección por mordida (`MixinZombie.java`).
pub fn is_zombie_biter(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:zombie"
            | "minecraft:husk"
            | "minecraft:drowned"
            | "minecraft:zombie_villager"
            | "mca:male_zombie_villager"
            | "mca:female_zombie_villager"
    )
}

/// Animales cazables en `HuntingTask.java` (no domesticables).
pub fn is_huntable_animal(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:cow"
            | "minecraft:pig"
            | "minecraft:sheep"
            | "minecraft:chicken"
            | "minecraft:rabbit"
            | "minecraft:mooshroom"
    )
}

/// Botín aproximado al matar un animal cazado (si los drops no se capturan directamente).
pub fn hunting_drops(kind: &str) -> &'static [(&'static str, u32)] {
    match kind {
        "minecraft:cow" | "minecraft:mooshroom" => {
            &[("minecraft:beef", 2), ("minecraft:leather", 1)]
        }
        "minecraft:pig" => &[("minecraft:porkchop", 2)],
        "minecraft:sheep" => &[("minecraft:mutton", 2), ("minecraft:white_wool", 1)],
        "minecraft:chicken" => &[("minecraft:chicken", 1), ("minecraft:feather", 1)],
        "minecraft:rabbit" => &[("minecraft:rabbit", 1), ("minecraft:rabbit_hide", 1)],
        _ => &[],
    }
}

/// Cultivos maduros cosechables y sus drops (`HarvestingTask.java`).
/// Devuelve `(edad_maxima, bloque_replantado, item_drop, cantidad)`.
pub fn harvestable_crop(block: &str) -> Option<(&'static str, &'static str, &'static str, u32)> {
    match block {
        "minecraft:wheat" => Some(("7", "minecraft:wheat[age=0]", "minecraft:wheat", 2)),
        "minecraft:carrots" => Some(("7", "minecraft:carrots[age=0]", "minecraft:carrot", 3)),
        "minecraft:potatoes" => Some(("7", "minecraft:potatoes[age=0]", "minecraft:potato", 3)),
        "minecraft:beetroots" => Some(("3", "minecraft:beetroots[age=0]", "minecraft:beetroot", 2)),
        "minecraft:nether_wart" => {
            Some(("3", "minecraft:nether_wart[age=0]", "minecraft:nether_wart", 2))
        }
        _ => None,
    }
}

/// Comprueba si un bloque es tronco talable (`BlockTags.LOGS` en `ChoppingTask.java`).
pub fn is_log_block(block: &str) -> bool {
    block.ends_with("_log") || block.ends_with("_stem")
}

/// Comprueba si un bloque es una mena detectable por `Chore::Prospect`.
pub fn prospect_ore_label(block: &str) -> Option<&'static str> {
    match block {
        "minecraft:coal_ore" | "minecraft:deepslate_coal_ore" => Some("carbón"),
        "minecraft:iron_ore" | "minecraft:deepslate_iron_ore" => Some("hierro"),
        "minecraft:copper_ore" | "minecraft:deepslate_copper_ore" => Some("cobre"),
        "minecraft:gold_ore" | "minecraft:deepslate_gold_ore" => Some("oro"),
        "minecraft:redstone_ore" | "minecraft:deepslate_redstone_ore" => Some("redstone"),
        "minecraft:lapis_ore" | "minecraft:deepslate_lapis_ore" => Some("lapislázuli"),
        "minecraft:diamond_ore" | "minecraft:deepslate_diamond_ore" => Some("diamante"),
        "minecraft:emerald_ore" | "minecraft:deepslate_emerald_ore" => Some("esmeralda"),
        _ => None,
    }
}

/// Botín de pesca vanilla (`BuiltInLootTables.FISHING` usado por `FishingTask.java`).
pub fn roll_fishing_catch(rng: &mut Rng64) -> &'static str {
    let roll = rng.next_f32();
    if roll < 0.51 {
        "minecraft:cod"
    } else if roll < 0.72 {
        "minecraft:salmon"
    } else if roll < 0.83 {
        "minecraft:pufferfish"
    } else if roll < 0.85 {
        "minecraft:tropical_fish"
    } else if roll < 0.90 {
        "minecraft:name_tag"
    } else if roll < 0.94 {
        "minecraft:saddle"
    } else if roll < 0.97 {
        "minecraft:nautilus_shell"
    } else {
        "minecraft:lily_pad"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chore_tool_matching_matches_upstream() {
        assert!(Chore::Harvest.matches_tool("minecraft:iron_hoe"));
        assert!(Chore::Chop.matches_tool("minecraft:diamond_axe"));
        assert!(Chore::Hunt.matches_tool("minecraft:stone_sword"));
        assert!(Chore::Fish.matches_tool("minecraft:fishing_rod"));
        assert!(Chore::Prospect.matches_tool("minecraft:iron_pickaxe"));
        assert!(!Chore::Harvest.matches_tool("minecraft:iron_sword"));
    }

    #[test]
    fn inventory_stacks_and_finds_tools() {
        let mut inv = vec![None; VILLAGER_INVENTORY_SIZE];
        assert!(inv_add_item(&mut inv, "minecraft:iron_axe", 1));
        assert!(inv_add_item(&mut inv, "minecraft:oak_log", 12));
        assert!(inv_add_item(&mut inv, "minecraft:oak_log", 8));
        assert_eq!(inv_find_chore_tool(&inv, Chore::Chop), Some(0));
        assert_eq!(inv[1].as_ref().unwrap().count, 20);
    }
}
