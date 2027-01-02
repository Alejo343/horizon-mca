//! Servidor integrado 1:1 de Horizon MCA para **Starling Android (Modo Un Jugador)**.
//!
//! Se ejecuta únicamente cuando el jugador abre un mundo local (Un Jugador / LAN) dentro de
//! Starling (`local_server_active == true`). En multijugador remoto contra el VPS Horizon,
//! este módulo permanece inactivo y el cliente sigue comunicándose 100% vía `horizon:mod_net`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentError, AttachmentKey, BossBarColor, Command,
    CommandArgumentValue, CommandInvocation, CommandRegistration, CommandSource, Compound,
    CriterionContext, CriterionTest, CriterionTestError, FileToIdConverter, Holder, Identifier,
    InteractionResult, ItemStack, LevelRef, MenuRef, MenuReplace, ParticleKey, ParticleOptions,
    PlayerRef, ProgressType, Registrar, ReloadResourceError, ServerHost, ServerReloadContext,
    ServerReloadListener, ServerReloadListeners, SoundSource, SpawnReason, Tag, Text,
};
use serde_json::Value;

use crate::core::books::{build_book_view, is_lore_book_item};
use crate::core::catalog::{McaCatalog, Rng64};
use crate::core::chores::{
    Chore, StoredStack, VILLAGER_INVENTORY_SIZE, harvestable_crop, hunting_drops, inv_add_item,
    inv_best_weapon, inv_find_chore_tool, is_guard_enemy, is_huntable_animal, is_log_block,
    is_zombie_biter, prospect_ore_label, roll_fishing_catch,
};
use crate::core::crib::{CribManager, baby_item_id, is_crib_block, parse_baby_item};
use crate::core::family::{
    AGE_STAGE_TICKS, BabyRecord, FamilyTree, MoveState, PROCREATION_COOLDOWN_TICKS,
    PlayerFamilyData, TWIN_BABY_CHANCE,
};
use crate::core::graveyard::{
    ADVANCEMENT_GRIM_REAPER, GraveyardManager, REAPER_ATTACK_DAMAGE, REAPER_MAX_HEALTH,
    ReaperAttackState, ReaperCombatState, ResurrectionTickEvent, is_reaper_night_time,
    is_tombstone_block,
};
use crate::core::interaction::{
    EvalContext, give_gift, select_dialogue_answer, start_dialogue,
};
use crate::core::village::{
    BlueprintSummary, Rank, TAX_SEASON_TICKS, VILLAGE_MERGE_RADIUS, Village, VillageManager,
    VillageResident, build_blueprint_summary, building_label_es, classify_building_filtered,
};
use crate::core::villager::{
    AgeStage, Gender, Personality, RelationshipState, Trait, VillagerData,
    ZOMBIE_BITE_INFECTION_CHANCE, ZOMBIE_CURE_TICKS, next_editor_profession, normalize_profession,
};
use crate::core::{
    ClientToServer, MOD_VERSION, PROTOCOL_VERSION, ServerToClient, TrackedVillagerEntry,
    cardinal_direction_es, uuid_hex,
};

const OVERWORLD: &str = "minecraft:overworld";
const REAPER_BAR_ID: &str = "mca:grim_reaper";

#[derive(Clone, Debug)]
struct ActiveInteraction {
    entity_id: u32,
    player_name: String,
    is_creative: bool,
    emeralds_count: u32,
    held_item: Option<(String, u32)>,
}

#[derive(Clone, Debug)]
struct ActiveInventoryMenu {
    entity_id: u32,
    menu: MenuRef,
}

#[derive(Clone, Debug)]
struct NavTarget {
    pos: [f64; 3],
    stop_dist: f64,
    speed: f64,
    last_path_tick: u64,
}

#[derive(Clone, Debug)]
enum PendingAdvancement {
    Generic(&'static str),
    Hearts {
        hearts: i32,
        increase: i32,
        source: &'static str,
    },
    Baby {
        count: i32,
    },
    Family {
        children: i32,
        grandchildren: i32,
    },
    ChildAgeState(&'static str),
    Rank(&'static str),
}

struct McaAttachments {
    villager_data: AttachmentKey<VillagerData>,
    family_tree: AttachmentKey<FamilyTree>,
    player_family: AttachmentKey<PlayerFamilyData>,
    village_manager: AttachmentKey<VillageManager>,
    graveyard_manager: AttachmentKey<GraveyardManager>,
    crib_manager: AttachmentKey<CribManager>,
    particle_heart: ParticleKey,
    particle_happy: ParticleKey,
    particle_angry: ParticleKey,
    particle_smoke: ParticleKey,
}

fn json_codec<T>() -> AttachmentCodec<T>
where
    T: serde::Serialize + serde::de::DeserializeOwned + 'static,
{
    AttachmentCodec {
        encode: |v, _| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok(Some([("json".into(), Tag::String(json.as_str().into()))].into()))
        },
        decode: |data, _| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }
}

#[derive(Clone, Copy)]
enum CatalogSection {
    Names,
    Clothing,
    HairLayers,
    Gifts,
    Dialogues,
    Lang,
    BuildingTypes,
    Tasks,
    VillagerTrades,
    Timeline,
}

struct CatalogReloadListener {
    catalog: Arc<RwLock<McaCatalog>>,
    section: CatalogSection,
}

impl ServerReloadListener for CatalogReloadListener {
    fn prepare(
        &self,
        context: &ServerReloadContext,
    ) -> Result<Box<dyn FnOnce() + Send + 'static>, ReloadResourceError> {
        let mut parsed: Vec<(String, Value)> = Vec::new();
        for id in context.list() {
            if let Some(bytes) = context.read(id)
                && let Ok(val) = serde_json::from_slice::<Value>(bytes)
            {
                parsed.push((id.to_string(), val));
            }
        }
        let catalog = Arc::clone(&self.catalog);
        let section = self.section;
        Ok(Box::new(move || {
            if let Ok(mut cat) = catalog.write() {
                match section {
                    CatalogSection::Names => cat.load_names(&parsed),
                    CatalogSection::Clothing => cat.load_clothing(&parsed),
                    CatalogSection::HairLayers => cat.load_hair_layers(&parsed),
                    CatalogSection::Gifts => cat.load_gifts(&parsed),
                    CatalogSection::Dialogues => cat.load_dialogues(&parsed),
                    CatalogSection::Lang => cat.load_lang(&parsed),
                    CatalogSection::BuildingTypes => cat.load_building_types(&parsed),
                    CatalogSection::Tasks => cat.load_tasks(&parsed),
                    CatalogSection::VillagerTrades => cat.load_villager_trades(&parsed),
                    CatalogSection::Timeline => cat.load_schedules(&parsed),
                }
            }
        }))
    }
}

/// Estado completo del servidor integrado de MCA en Starling Android.
pub struct McaServerState {
    pub local_server_active: AtomicBool,
    pub local_player_uuid: RwLock<Option<u128>>,
    pub local_s2c_queue: Mutex<Vec<ServerToClient>>,
    pub local_c2s_queue: Mutex<Vec<(u128, ClientToServer)>>,

    attachments: RwLock<Option<McaAttachments>>,
    catalog: Arc<RwLock<McaCatalog>>,
    next_nonce: AtomicU64,
    server_ticks: AtomicU64,

    last_interacted: RwLock<HashMap<u128, u32>>,
    active_interactions: RwLock<HashMap<u128, ActiveInteraction>>,
    active_inv_menus: RwLock<HashMap<u128, ActiveInventoryMenu>>,
    pending_inv_opens: Mutex<Vec<(u128, u32)>>,
    pending_bp_opens: Mutex<Vec<(u128, bool)>>,
    pending_destiny_opens: Mutex<Vec<(u128, u64)>>,
    pending_advancements: Mutex<Vec<(u128, PendingAdvancement)>>,
    pending_tombstones: Mutex<Vec<([i32; 3], String)>>,

    active_reapers: RwLock<HashMap<u32, ReaperCombatState>>,
    trade_armed: RwLock<HashMap<u128, (u32, Instant)>>,
    following_villagers: RwLock<HashMap<u32, String>>,
    growing_villagers: RwLock<HashSet<u32>>,
    chore_villagers: RwLock<HashSet<u32>>,
    guard_villagers: RwLock<HashSet<u32>>,
    active_nav_targets: RwLock<HashMap<u32, NavTarget>>,
    loaded_villagers: RwLock<HashSet<u32>>,
    loaded_zombies: RwLock<HashSet<u32>>,
    last_villager_hp: RwLock<HashMap<u32, f32>>,
    converting_entities: RwLock<HashSet<u32>>,
    sleeping_states: RwLock<HashMap<u32, Option<u8>>>,
    tracked_mobs: RwLock<HashMap<u32, String>>,
}

impl Default for McaServerState {
    fn default() -> Self {
        Self {
            local_server_active: AtomicBool::new(false),
            local_player_uuid: RwLock::new(None),
            local_s2c_queue: Mutex::new(Vec::new()),
            local_c2s_queue: Mutex::new(Vec::new()),
            attachments: RwLock::new(None),
            catalog: Arc::new(RwLock::new(McaCatalog::default())),
            next_nonce: AtomicU64::new(0),
            server_ticks: AtomicU64::new(0),
            last_interacted: RwLock::new(HashMap::new()),
            active_interactions: RwLock::new(HashMap::new()),
            active_inv_menus: RwLock::new(HashMap::new()),
            pending_inv_opens: Mutex::new(Vec::new()),
            pending_bp_opens: Mutex::new(Vec::new()),
            pending_destiny_opens: Mutex::new(Vec::new()),
            pending_advancements: Mutex::new(Vec::new()),
            pending_tombstones: Mutex::new(Vec::new()),
            active_reapers: RwLock::new(HashMap::new()),
            trade_armed: RwLock::new(HashMap::new()),
            following_villagers: RwLock::new(HashMap::new()),
            growing_villagers: RwLock::new(HashSet::new()),
            chore_villagers: RwLock::new(HashSet::new()),
            guard_villagers: RwLock::new(HashSet::new()),
            active_nav_targets: RwLock::new(HashMap::new()),
            loaded_villagers: RwLock::new(HashSet::new()),
            loaded_zombies: RwLock::new(HashSet::new()),
            last_villager_hp: RwLock::new(HashMap::new()),
            converting_entities: RwLock::new(HashSet::new()),
            sleeping_states: RwLock::new(HashMap::new()),
            tracked_mobs: RwLock::new(HashMap::new()),
        }
    }
}

pub fn is_mca_villager_kind(kind: &str) -> bool {
    matches!(
        kind,
        "mca:male_villager" | "mca:female_villager" | "minecraft:villager"
    )
}

pub fn is_mca_zombie_villager_kind(kind: &str) -> bool {
    matches!(
        kind,
        "mca:male_zombie_villager" | "mca:female_zombie_villager" | "minecraft:zombie_villager"
    )
}

pub fn is_mca_villager_or_zombie_kind(kind: &str) -> bool {
    is_mca_villager_kind(kind) || is_mca_zombie_villager_kind(kind)
}

fn infer_gender(kind: &str, seed: u64) -> Gender {
    match kind {
        "mca:male_villager" | "mca:male_zombie_villager" => Gender::Male,
        "mca:female_villager" | "mca:female_zombie_villager" => Gender::Female,
        _ => {
            if (seed & 1) == 0 {
                Gender::Male
            } else {
                Gender::Female
            }
        }
    }
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn weapon_damage(item_id: Option<&str>) -> f32 {
    match item_id {
        Some(id) if id.contains("netherite") => 9.0,
        Some(id) if id.contains("diamond") => 8.0,
        Some(id) if id.contains("iron") => 7.0,
        Some(id) if id.contains("stone") => 6.0,
        Some(id) if id.contains("golden") || id.contains("wooden") => 5.0,
        _ => 4.0,
    }
}

fn block_id_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> String {
    let Some(state) = level.block_state(host, pos) else {
        return String::new();
    };
    let Some(s) = host.block_state_string(state) else {
        return String::new();
    };
    s.split('[').next().unwrap_or(&s).to_owned()
}

fn is_air_like(b: &str) -> bool {
    b.is_empty()
        || b == "minecraft:air"
        || b == "minecraft:cave_air"
        || b == "minecraft:void_air"
}

fn is_roof_block(b: &str) -> bool {
    !is_air_like(b)
        && !b.ends_with("torch")
        && !b.ends_with("_leaves")
        && !b.contains("grass")
        && !b.contains("flower")
        && !b.contains("vine")
        && !b.ends_with("_carpet")
}

fn has_roof_above(host: &dyn ServerHost, level: LevelRef, x: i32, y: i32, z: i32) -> Option<i32> {
    for dy in 2..=10 {
        let blk = block_id_at(host, level, [x, y + dy, z]);
        if is_roof_block(&blk) {
            return Some(y + dy);
        }
    }
    None
}

fn is_room_passable(b: &str) -> bool {
    if is_air_like(b) {
        return true;
    }
    if b.ends_with("_door")
        || b.ends_with("_fence_gate")
        || b.ends_with("_fence")
        || b.ends_with("_wall")
    {
        return false;
    }
    b.ends_with("_bed")
        || b.ends_with("_carpet")
        || b.ends_with("torch")
        || b.ends_with("lantern")
        || b.ends_with("_sign")
        || b.ends_with("_banner")
        || b.ends_with("_pressure_plate")
        || b.ends_with("_button")
        || b.ends_with("_trapdoor")
        || b.ends_with("_slab")
        || b.ends_with("_stairs")
        || b.ends_with("_rail")
        || b == "minecraft:ladder"
        || b == "minecraft:lever"
        || b == "minecraft:flower_pot"
        || b.starts_with("minecraft:potted_")
        || b == "minecraft:redstone_wire"
        || b == "minecraft:snow"
}

fn record_scanned_block(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    seen: &mut HashSet<[i32; 3]>,
    counts: &mut BTreeMap<String, usize>,
    head_beds: &mut usize,
    unknown_bed_blocks: &mut usize,
) {
    if !seen.insert(pos) {
        return;
    }
    let blk = block_id_at(host, level, pos);
    if is_air_like(&blk)
        || blk == "minecraft:dirt"
        || blk == "minecraft:grass_block"
        || blk == "minecraft:stone"
    {
        return;
    }
    if blk.ends_with("_bed") {
        match level.block_property(host, pos, "part") {
            Some("head") => {
                *head_beds += 1;
                *counts.entry(blk).or_insert(0) += 1;
            }
            Some("foot") => {}
            _ => {
                *unknown_bed_blocks += 1;
            }
        }
        return;
    }
    *counts.entry(blk).or_insert(0) += 1;
}

fn scan_building_around(
    host: &dyn ServerHost,
    level: LevelRef,
    start: [i32; 3],
    catalog: &McaCatalog,
) -> Result<(crate::core::village::BuildingTypeDef, usize, [i32; 3]), &'static str> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen: HashSet<[i32; 3]> = HashSet::new();
    let mut head_beds = 0usize;
    let mut unknown_bed_blocks = 0usize;

    let Some(_start_ceil) = has_roof_above(host, level, start[0], start[1], start[2]) else {
        for dy in -1..=4 {
            for dx in -6..=6 {
                for dz in -6..=6 {
                    let pos = [start[0] + dx, start[1] + dy, start[2] + dz];
                    let blk = block_id_at(host, level, pos);
                    if blk == "minecraft:bell"
                        || (blk.starts_with("mca:") && blk.ends_with("_headstone"))
                    {
                        *counts.entry(blk).or_insert(0) += 1;
                    }
                }
            }
        }
        if let Some(btype) = classify_building_filtered(&counts, &catalog.building_types, Some(true))
        {
            return Ok((btype, 0, start));
        }
        return Err("Debes estar dentro de un edificio cerrado con techo (o junto a una campana/cementerio).");
    };

    const MAX_RADIUS: i32 = 14;
    const MAX_CELLS: usize = 256;
    const MIN_ROOM_AREA: usize = 4;
    const DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

    let mut queue: VecDeque<[i32; 3]> = VecDeque::new();
    let mut visited: HashSet<[i32; 3]> = HashSet::new();
    queue.push_back(start);
    visited.insert(start);

    let mut open_sky_edges = 0usize;
    let mut sum_x: i64 = 0;
    let mut sum_z: i64 = 0;
    let mut min_y: i32 = start[1];

    while let Some([x, y, z]) = queue.pop_front() {
        let ceil_y = has_roof_above(host, level, x, y, z)
            .unwrap_or(y + 4)
            .min(y + 6);
        sum_x += x as i64;
        sum_z += z as i64;
        min_y = min_y.min(y);

        for by in y..ceil_y {
            record_scanned_block(
                host,
                level,
                [x, by, z],
                &mut seen,
                &mut counts,
                &mut head_beds,
                &mut unknown_bed_blocks,
            );
        }

        for (dx, dz) in DIRS {
            let nx = x + dx;
            let nz = z + dz;
            if (nx - start[0]).abs() > MAX_RADIUS || (nz - start[2]).abs() > MAX_RADIUS {
                continue;
            }
            for by in y..=(y + 2).min(ceil_y) {
                let p = [nx, by, nz];
                let nblk = block_id_at(host, level, p);
                if nblk.ends_with("_bed") && has_roof_above(host, level, nx, by, nz).is_none() {
                    continue;
                }
                record_scanned_block(
                    host,
                    level,
                    p,
                    &mut seen,
                    &mut counts,
                    &mut head_beds,
                    &mut unknown_bed_blocks,
                );
            }

            let cur_blk = block_id_at(host, level, [x, y, z]);
            let can_step_up = cur_blk.ends_with("_stairs")
                || cur_blk.ends_with("_slab")
                || {
                    let next_step = block_id_at(host, level, [nx, y, nz]);
                    next_step.ends_with("_stairs") || next_step.ends_with("_slab")
                };
            let candidate_ys: &[i32] = if can_step_up {
                &[y, y + 1, y - 1]
            } else {
                &[y, y - 1]
            };
            for &ny in candidate_ys {
                let npos = [nx, ny, nz];
                if visited.contains(&npos) {
                    break;
                }
                let floor_below = block_id_at(host, level, [nx, ny - 1, nz]);
                if is_air_like(&floor_below) {
                    continue;
                }
                let b0 = block_id_at(host, level, [nx, ny, nz]);
                let b1 = block_id_at(host, level, [nx, ny + 1, nz]);
                if is_room_passable(&b0) && is_room_passable(&b1) {
                    if has_roof_above(host, level, nx, ny, nz).is_some() {
                        if visited.len() < MAX_CELLS {
                            visited.insert(npos);
                            queue.push_back(npos);
                        }
                    } else {
                        open_sky_edges += 1;
                    }
                    break;
                }
            }
        }
    }

    if visited.len() < MIN_ROOM_AREA {
        return Err("La habitación es demasiado pequeña (mínimo 4 bloques interiores).");
    }
    if visited.len() >= MAX_CELLS {
        return Err("El edificio es demasiado grande o no está cerrado (falta pared o puerta).");
    }
    if open_sky_edges > 6 {
        return Err("El edificio está abierto al exterior (añade techo, paredes o puerta).");
    }

    let fallback_beds = unknown_bed_blocks.div_ceil(2);
    if fallback_beds > 0 {
        *counts.entry("minecraft:white_bed".to_owned()).or_insert(0) += fallback_beds;
    }
    let real_beds = head_beds + fallback_beds;
    let n = visited.len() as i64;
    let room_center = [(sum_x / n) as i32, min_y, (sum_z / n) as i32];
    let Some(btype) = classify_building_filtered(&counts, &catalog.building_types, Some(false))
    else {
        return Err(
            "Habitación cerrada sin bloques de edificio MCA (añade cama, cofres, yunque, horno, librerías, etc.).",
        );
    };
    Ok((btype, real_beds, room_center))
}

struct FnCriterionTest<F>(F);
impl<F: FnMut(&Value) -> bool> CriterionTest for FnCriterionTest<F> {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        Ok((self.0)(criterion.conditions()))
    }
}

fn make_item_stack(host: &dyn ServerHost, item_id: &str, count: u32) -> Option<ItemStack> {
    let id = Identifier::parse(item_id).ok()?;
    let key = host.item_key(&id)?;
    ItemStack::new(key, count)
}

fn item_id_of_key(host: &dyn ServerHost, key: mod_api::ItemKey) -> String {
    key.id(host).map(str::to_owned).unwrap_or_default()
}

fn item_id_of_stack(host: &dyn ServerHost, stack: &ItemStack) -> String {
    item_id_of_key(host, stack.item())
}

fn count_player_item(host: &dyn ServerHost, player: PlayerRef, target_id: &str) -> u32 {
    let mut total = 0u32;
    let _ = player.with_inventory(host, |inv| {
        for (_, view) in inv.iter() {
            if view.item().id(host) == Some(target_id) {
                total = total.saturating_add(view.count());
            }
        }
    });
    total
}

fn take_player_item(host: &mut dyn ServerHost, player: PlayerRef, target_id: &str, mut qty: u32) -> bool {
    if qty == 0 {
        return true;
    }
    let mut edits: Vec<(u32, Option<ItemStack>)> = Vec::new();
    let _ = player.with_inventory(host, |inv| {
        for (slot, view) in inv.iter() {
            if qty == 0 {
                break;
            }
            if view.item().id(host) == Some(target_id) {
                let have = view.count();
                if have <= qty {
                    qty -= have;
                    edits.push((slot, None));
                } else {
                    let rem = have - qty;
                    qty = 0;
                    if let Some(mut st) = view.project() {
                        let _ = st.set_count(rem);
                        edits.push((slot, Some(st)));
                    }
                }
            }
        }
    });
    if qty > 0 {
        return false;
    }
    for (slot, new_stack) in edits {
        let _ = player.set_inventory_slot(host, slot, new_stack);
    }
    true
}

fn tell_player(host: &mut dyn ServerHost, player_uuid: u128, msg: impl Into<String>) {
    if let Some(p) = host.player(player_uuid) {
        let _ = p.tell(host, Text::literal(msg.into()));
    }
}

fn broadcast_text(host: &mut dyn ServerHost, msg: impl Into<String>) {
    let line = msg.into();
    let players = host.players().server_players();
    for p in players {
        let _ = p.tell(host, Text::literal(line.clone()));
    }
}

fn set_block_by_name(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], name: &str) -> bool {
    let Some(state) = host.block_state_id(name) else {
        return false;
    };
    level.place_block(host, pos, state, true).unwrap_or(false)
}

fn summon_lightning(host: &mut dyn ServerHost, pos: [f64; 3]) {
    let _ = host.commands().run_command(&format!(
        "summon minecraft:lightning_bolt {:.2} {:.2} {:.2}",
        pos[0], pos[1], pos[2]
    ));
}

fn apply_visible_name(host: &mut dyn ServerHost, entity_id: u32, name: &str) {
    if let Some(ent) = host.entity(entity_id) {
        let _ = ent.set_custom_name(host, Some(Text::literal(name)));
        let _ = ent.set_custom_name_visible(host, true);
    }
}

fn villager_uuid_hex(host: &mut dyn ServerHost, entity_id: u32) -> String {
    if let Some(ent) = host.entity(entity_id)
        && let Some(u) = ent.uuid(host)
    {
        return uuid_hex(u);
    }
    uuid_hex(entity_id as u128)
}

fn read_vanilla_profession(host: &mut dyn ServerHost, entity_id: u32) -> Option<String> {
    let ent = host.entity(entity_id)?;
    let nbt = ent.nbt(host)?;
    let Tag::Compound(vdata) = nbt.get(&"VillagerData".into())? else {
        return None;
    };
    let Tag::String(prof) = vdata.get(&"profession".into())? else {
        return None;
    };
    Some(normalize_profession(&prof.to_string_lossy()))
}

fn detect_sleeping_facing(host: &dyn ServerHost, entity_id: u32) -> Option<u8> {
    let ent = host.entity(entity_id)?;
    let living = host.living(ent)?;
    if living.is_sleeping(host) != Some(true) {
        return None;
    }
    let level = ent.level(host).or_else(|| host.level(OVERWORLD))?;
    if let Some(bed_pos) = living.sleeping_pos(host) {
        if let Some(facing) = level.block_property(host, bed_pos, "facing") {
            return Some(match facing {
                "north" => 1,
                "south" => 2,
                "west" => 3,
                _ => 4,
            });
        }
    }
    if let Some(pos) = ent.position(host) {
        let bx = pos[0].floor() as i32;
        let by = pos[1].floor() as i32;
        let bz = pos[2].floor() as i32;
        for dy in [0, -1, 1] {
            let p = [bx, by + dy, bz];
            if block_id_at(host, level, p).ends_with("_bed") {
                return Some(match level.block_property(host, p, "facing") {
                    Some("north") => 1,
                    Some("south") => 2,
                    Some("west") => 3,
                    _ => 4,
                });
            }
        }
    }
    Some(1)
}

fn day_time_overworld(host: &dyn ServerHost) -> i64 {
    host.level(OVERWORLD)
        .and_then(|lvl| lvl.day_time(host))
        .unwrap_or(0)
        .max(0)
}

fn build_villager_inventory_items(host: &dyn ServerHost, villager: &VillagerData) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; VILLAGER_INVENTORY_SIZE];
    for (i, st_opt) in villager
        .inventory
        .iter()
        .take(VILLAGER_INVENTORY_SIZE)
        .enumerate()
    {
        if let Some(st) = st_opt
            && st.count > 0
            && let Some(mut stack) = make_item_stack(host, &st.item, st.count)
        {
            if st.damage > 0 {
                let _ = stack.set_damage(st.damage);
            }
            slots[i] = Some(stack);
        }
    }
    slots
}

impl McaServerState {
    pub fn register(&self, registrar: &mut dyn Registrar) {
        let villager_data = registrar.register_attachment_type(
            AttachmentDescriptor::new("mca:villager_data", VillagerData::default)
                .serialize(json_codec()),
        );
        let family_tree = registrar.register_attachment_type(
            AttachmentDescriptor::new("mca:family_tree", FamilyTree::default)
                .serialize(json_codec()),
        );
        let player_family = registrar.register_attachment_type(
            AttachmentDescriptor::new("mca:player_family", PlayerFamilyData::default)
                .serialize(json_codec())
                .copy_on_death(),
        );
        let village_manager = registrar.register_attachment_type(
            AttachmentDescriptor::new("mca:village_manager", VillageManager::default)
                .serialize(json_codec()),
        );
        let graveyard_manager = registrar.register_attachment_type(
            AttachmentDescriptor::new("mca:graveyard_manager", GraveyardManager::default)
                .serialize(json_codec()),
        );
        let crib_manager = registrar.register_attachment_type(
            AttachmentDescriptor::new("mca:crib_manager", CribManager::default)
                .serialize(json_codec()),
        );
        let particle_heart = registrar.particle_key("minecraft:heart");
        let particle_happy = registrar.particle_key("minecraft:happy_villager");
        let particle_angry = registrar.particle_key("minecraft:angry_villager");
        let particle_smoke = registrar.particle_key("minecraft:smoke");
        if let (Ok(vd), Ok(ft), Ok(pf), Ok(vm), Ok(gm), Ok(cm)) = (
            villager_data,
            family_tree,
            player_family,
            village_manager,
            graveyard_manager,
            crib_manager,
        ) && let Ok(mut guard) = self.attachments.write()
        {
            *guard = Some(McaAttachments {
                villager_data: vd,
                family_tree: ft,
                player_family: pf,
                village_manager: vm,
                graveyard_manager: gm,
                crib_manager: cm,
                particle_heart,
                particle_happy,
                particle_angry,
                particle_smoke,
            });
        }
    }

    pub fn add_server_reload_listeners(&self, listeners: &mut dyn ServerReloadListeners) {
        let specs: [(&str, &str, CatalogSection); 10] = [
            ("mca:names", "mca_names", CatalogSection::Names),
            ("mca:clothing", "skins/clothing", CatalogSection::Clothing),
            ("mca:hair_layers", "hair_layers", CatalogSection::HairLayers),
            ("mca:gifts", "gifts", CatalogSection::Gifts),
            ("mca:dialogues", "dialogues", CatalogSection::Dialogues),
            ("mca:lang", "mca_lang", CatalogSection::Lang),
            ("mca:building_types", "building_types", CatalogSection::BuildingTypes),
            ("mca:tasks", "tasks", CatalogSection::Tasks),
            ("mca:villager_trades", "villager_trade", CatalogSection::VillagerTrades),
            ("mca:timeline", "timeline", CatalogSection::Timeline),
        ];
        for (id_str, dir, section) in specs {
            if let Ok(id) = Identifier::parse(id_str)
                && let Ok(conv) = FileToIdConverter::json(dir)
            {
                let listener = Arc::new(CatalogReloadListener {
                    catalog: Arc::clone(&self.catalog),
                    section,
                });
                let _ = listeners.add_listener(id, conv, listener);
            }
        }
    }

    pub fn push_s2c(&self, msg: ServerToClient) {
        if let Ok(mut q) = self.local_s2c_queue.lock() {
            q.push(msg);
        }
    }

    pub fn push_c2s(&self, msg: ClientToServer) {
        let uuid = self
            .local_player_uuid
            .read()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(0);
        if let Ok(mut q) = self.local_c2s_queue.lock() {
            q.push((uuid, msg));
        }
    }

    pub fn drain_s2c(&self) -> Vec<ServerToClient> {
        self.local_s2c_queue
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    fn next_seed(&self, mix: u64) -> u64 {
        let seq = self.next_nonce.fetch_add(1, Ordering::Relaxed) + 1;
        let mut rng = Rng64::new(seq ^ mix.rotate_left(17));
        rng.next_u64()
    }

    // ---- Attachment helpers ----

    fn get_villager(&self, host: &mut dyn ServerHost, entity_id: u32) -> Option<VillagerData> {
        let key = self
            .attachments
            .read()
            .ok()?
            .as_ref()?
            .villager_data
            .clone();
        key.get_existing(host, Holder::Entity(entity_id), |o| o.cloned())
            .ok()
            .flatten()
    }

    fn set_villager(&self, host: &mut dyn ServerHost, entity_id: u32, data: VillagerData) -> bool {
        let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.villager_data.clone()))
        else {
            return false;
        };
        key.set(host, Holder::Entity(entity_id), data).is_ok()
    }

    fn load_family_tree(&self, host: &mut dyn ServerHost) -> FamilyTree {
        let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.family_tree.clone()))
        else {
            return FamilyTree::default();
        };
        key.get_existing(host, Holder::Level, |o| o.cloned())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save_family_tree(&self, host: &mut dyn ServerHost, tree: FamilyTree) {
        if let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.family_tree.clone()))
        {
            let _ = key.set(host, Holder::Level, tree);
        }
    }

    fn load_player_family(&self, host: &mut dyn ServerHost, player_uuid: u128) -> PlayerFamilyData {
        let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.player_family.clone()))
        else {
            return PlayerFamilyData::default();
        };
        key.get_existing(host, Holder::Player(player_uuid), |o| o.cloned())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save_player_family(&self, host: &mut dyn ServerHost, player_uuid: u128, data: PlayerFamilyData) {
        if let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.player_family.clone()))
        {
            let _ = key.set(host, Holder::Player(player_uuid), data);
        }
    }

    fn load_village_manager(&self, host: &mut dyn ServerHost) -> VillageManager {
        let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.village_manager.clone()))
        else {
            return VillageManager::default();
        };
        key.get_existing(host, Holder::Level, |o| o.cloned())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save_village_manager(&self, host: &mut dyn ServerHost, vm: VillageManager) {
        if let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.village_manager.clone()))
        {
            let _ = key.set(host, Holder::Level, vm);
        }
    }

    fn load_graveyard_manager(&self, host: &mut dyn ServerHost) -> GraveyardManager {
        let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.graveyard_manager.clone()))
        else {
            return GraveyardManager::default();
        };
        key.get_existing(host, Holder::Level, |o| o.cloned())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save_graveyard_manager(&self, host: &mut dyn ServerHost, gm: GraveyardManager) {
        if let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.graveyard_manager.clone()))
        {
            let _ = key.set(host, Holder::Level, gm);
        }
    }

    fn load_crib_manager(&self, host: &mut dyn ServerHost) -> CribManager {
        let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.crib_manager.clone()))
        else {
            return CribManager::default();
        };
        key.get_existing(host, Holder::Level, |o| o.cloned())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save_crib_manager(&self, host: &mut dyn ServerHost, cm: CribManager) {
        if let Some(key) = self
            .attachments
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.crib_manager.clone()))
        {
            let _ = key.set(host, Holder::Level, cm);
        }
    }

    // ---- Tracking & Villager Sync ----

    fn queue_advancement(&self, player_uuid: u128, adv: PendingAdvancement) {
        if let Ok(mut q) = self.pending_advancements.lock() {
            q.push((player_uuid, adv));
        }
    }

    fn queue_rank_advancements(&self, player_uuid: u128, rank: Rank) {
        if rank.is_at_least(Rank::Merchant) {
            self.queue_advancement(player_uuid, PendingAdvancement::Rank("merchant"));
        }
        if rank.is_at_least(Rank::Noble) {
            self.queue_advancement(player_uuid, PendingAdvancement::Rank("noble"));
        }
        if rank.is_at_least(Rank::Mayor) {
            self.queue_advancement(player_uuid, PendingAdvancement::Rank("mayor"));
        }
        if rank.is_at_least(Rank::Monarch) {
            self.queue_advancement(player_uuid, PendingAdvancement::Rank("monarch"));
        }
    }

    fn flush_pending_advancements(&self, host: &mut dyn ServerHost) {
        let batch: Vec<(u128, PendingAdvancement)> = self
            .pending_advancements
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (uuid, adv) in batch {
            let Some(player) = host.player(uuid) else {
                continue;
            };
            match adv {
                PendingAdvancement::Generic(event_name) => {
                    if let Ok(trig) = Identifier::parse("mca:generic_event") {
                        let mut test = FnCriterionTest(|cond: &Value| {
                            cond["event"].as_str() == Some(event_name)
                        });
                        let _ = player.trigger_criterion(host, &trig, &mut test);
                    }
                }
                PendingAdvancement::Hearts {
                    hearts,
                    increase,
                    source,
                } => {
                    if let Ok(trig) = Identifier::parse("mca:hearts") {
                        let mut test = FnCriterionTest(|cond: &Value| {
                            if let Some(src) = cond["source"].as_str()
                                && src != source
                            {
                                return false;
                            }
                            if let Some(min_h) = cond["hearts"]["min"].as_i64()
                                && (hearts as i64) < min_h
                            {
                                return false;
                            }
                            if let Some(min_inc) = cond["increase"]["min"].as_i64()
                                && (increase as i64) < min_inc
                            {
                                return false;
                            }
                            true
                        });
                        let _ = player.trigger_criterion(host, &trig, &mut test);
                    }
                }
                PendingAdvancement::Baby { count } => {
                    if let Ok(trig) = Identifier::parse("mca:baby") {
                        let mut test = FnCriterionTest(|cond: &Value| {
                            let req = cond["count"].as_i64().unwrap_or(1);
                            (count as i64) >= req
                        });
                        let _ = player.trigger_criterion(host, &trig, &mut test);
                    }
                }
                PendingAdvancement::Family {
                    children,
                    grandchildren,
                } => {
                    if let Ok(trig) = Identifier::parse("mca:family") {
                        let mut test = FnCriterionTest(|cond: &Value| {
                            if let Some(min_c) = cond["children"]["min"].as_i64()
                                && (children as i64) < min_c
                            {
                                return false;
                            }
                            if let Some(min_g) = cond["grandchildren"]["min"].as_i64()
                                && (grandchildren as i64) < min_g
                            {
                                return false;
                            }
                            true
                        });
                        let _ = player.trigger_criterion(host, &trig, &mut test);
                    }
                }
                PendingAdvancement::ChildAgeState(state_str) => {
                    if let Ok(trig) = Identifier::parse("mca:child_age_state_change") {
                        let mut test = FnCriterionTest(|cond: &Value| {
                            cond["state"].as_str() == Some(state_str)
                        });
                        let _ = player.trigger_criterion(host, &trig, &mut test);
                    }
                }
                PendingAdvancement::Rank(rank_str) => {
                    if let Ok(trig) = Identifier::parse("mca:rank") {
                        let mut test = FnCriterionTest(|cond: &Value| {
                            cond["rank"].as_str() == Some(rank_str)
                        });
                        let _ = player.trigger_criterion(host, &trig, &mut test);
                    }
                }
            }
        }
    }

    fn sync_tracking_sets(&self, entity_id: u32, data: &VillagerData) {
        if let Ok(mut loaded) = self.loaded_villagers.write() {
            loaded.insert(entity_id);
        }
        if let Ok(mut fol) = self.following_villagers.write() {
            if data.move_state == MoveState::Follow
                && let Some(ref phex) = data.follow_player
            {
                fol.insert(entity_id, phex.clone());
            } else {
                fol.remove(&entity_id);
            }
        }
        if let Ok(mut grow) = self.growing_villagers.write() {
            if matches!(
                data.age_stage,
                AgeStage::Baby | AgeStage::Toddler | AgeStage::Child | AgeStage::Teen
            ) && !data.traits.contains(&Trait::NoAging)
            {
                grow.insert(entity_id);
            } else {
                grow.remove(&entity_id);
            }
        }
        if let Ok(mut chores) = self.chore_villagers.write() {
            if data.chore != Chore::None {
                chores.insert(entity_id);
            } else {
                chores.remove(&entity_id);
            }
        }
        if let Ok(mut guards) = self.guard_villagers.write() {
            if data.is_guard {
                guards.insert(entity_id);
            } else {
                guards.remove(&entity_id);
            }
        }
    }

    fn hold_villager(&self, host: &mut dyn ServerHost, entity_id: u32, player_pos: [f64; 3]) {
        let Some(ent) = host.entity(entity_id) else {
            return;
        };
        if let Some(vpos) = ent.position(host) {
            let dx = player_pos[0] - vpos[0];
            let dz = player_pos[2] - vpos[2];
            if dx * dx + dz * dz > 1e-4 {
                let yaw = (-dx).atan2(dz).to_degrees() as f32;
                let _ = ent.set_rotation(host, yaw, 0.0);
                let _ = ent.set_head_yaw(host, yaw);
            }
        }
        if let Some(mob) = host.mob(ent) {
            let _ = mob.set_no_ai(host, true);
        }
    }

    fn release_villager(&self, host: &mut dyn ServerHost, entity_id: u32) {
        let staying = self
            .get_villager(host, entity_id)
            .is_some_and(|d| d.move_state == MoveState::Stay);
        if !staying
            && let Some(ent) = host.entity(entity_id)
            && let Some(mob) = host.mob(ent)
        {
            let _ = mob.set_no_ai(host, false);
        }
    }

    fn broadcast_villager_snapshot(&self, host: &dyn ServerHost, entity_id: u32, data: &VillagerData) {
        let mut villager = data.clone();
        villager.sleeping_facing = if villager.is_zombie {
            None
        } else {
            detect_sleeping_facing(host, entity_id)
        };
        self.push_s2c(ServerToClient::VillagerSnapshot {
            entity_id,
            villager,
        });
    }

    fn convert_villager_to_zombie(
        &self,
        host: &mut dyn ServerHost,
        old_id: u32,
        mut data: VillagerData,
    ) -> Option<u32> {
        let ent = host.entity(old_id)?;
        let pos = ent.position(host)?;
        let level = ent.level(host).or_else(|| host.level(OVERWORLD))?;
        data.is_zombie = true;
        data.infection_progress = 1.0;
        data.cure_ticks = 0;
        data.sleeping_facing = None;
        data.move_state = MoveState::Move;
        data.follow_player = None;
        data.chore = Chore::None;
        data.chore_owner = None;
        data.is_guard = false;

        let kind = data.gender.zombie_entity_kind();
        let new_ent = level.spawn_mob(host, kind, pos, SpawnReason::Event)?;
        let new_id = new_ent.id();
        self.set_villager(host, new_id, data.clone());
        apply_visible_name(host, new_id, &format!("{} (Zombi)", data.name));
        if let Ok(mut z) = self.loaded_zombies.write() {
            z.insert(new_id);
        }
        if let Ok(mut mobs) = self.tracked_mobs.write() {
            mobs.insert(new_id, kind.to_owned());
        }
        if let Ok(mut conv) = self.converting_entities.write() {
            conv.insert(old_id);
        }
        if let Some(old_ent) = host.entity(old_id)
            && let Some(liv) = host.living(old_ent)
        {
            let _ = liv.set_health(host, 0.0);
        }
        self.broadcast_villager_snapshot(host, new_id, &data);
        let _ = level.play_sound(
            host,
            "minecraft:entity.zombie_villager.converted",
            pos,
            SoundSource::Hostile,
            1.0,
            1.0,
            None,
        );
        self.send_mca_particles(
            host,
            level,
            "minecraft:smoke",
            [pos[0], pos[1] + 1.0, pos[2]],
            [0.45, 0.7, 0.45],
            0.03,
            16,
        );
        broadcast_text(
            host,
            format!(
                "[MCA] ☣ ¡{} se ha transformado en aldeano zombi! Usa una Manzana Dorada para curarlo.",
                data.name
            ),
        );
        Some(new_id)
    }

    fn cure_zombie_to_villager(
        &self,
        host: &mut dyn ServerHost,
        old_id: u32,
        mut data: VillagerData,
    ) -> Option<u32> {
        let ent = host.entity(old_id)?;
        let pos = ent.position(host)?;
        let level = ent.level(host).or_else(|| host.level(OVERWORLD))?;
        data.cure();
        let new_ent = level.spawn_mob(host, "minecraft:villager", pos, SpawnReason::Event)?;
        let new_id = new_ent.id();
        let vdata_nbt: Compound = [
            ("profession".into(), Tag::String(data.profession.as_str().into())),
            ("type".into(), Tag::String("minecraft:plains".into())),
            ("level".into(), Tag::Int(1)),
        ]
        .into();
        let _ = new_ent.merge_nbt(host, [("VillagerData".into(), Tag::Compound(vdata_nbt))].into());
        self.set_villager(host, new_id, data.clone());
        apply_visible_name(host, new_id, &data.name);
        self.sync_tracking_sets(new_id, &data);
        self.sync_villager_into_village(host, new_id, &data, None);
        if let Ok(mut conv) = self.converting_entities.write() {
            conv.insert(old_id);
        }
        if let Some(old_ent) = host.entity(old_id)
            && let Some(liv) = host.living(old_ent)
        {
            let _ = liv.set_health(host, 0.0);
        }
        self.broadcast_villager_snapshot(host, new_id, &data);
        let _ = level.play_sound(
            host,
            "minecraft:entity.zombie_villager.converted",
            pos,
            SoundSource::Neutral,
            1.0,
            1.0,
            None,
        );
        self.send_mca_particles(
            host,
            level,
            "minecraft:heart",
            [pos[0], pos[1] + 1.4, pos[2]],
            [0.5, 0.5, 0.5],
            0.05,
            14,
        );
        broadcast_text(
            host,
            format!(
                "[MCA] ♥ ¡{} ha sido curado y recuperó su vida normal!",
                data.name
            ),
        );
        Some(new_id)
    }

    fn spawn_child_from_baby(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        level: LevelRef,
        spawn_pos: [f64; 3],
        baby: &BabyRecord,
        is_sirben: bool,
    ) -> Option<(u32, String)> {
        let viewer = uuid_hex(player_uuid);
        let seed = self.next_seed(baby.id ^ (player_uuid as u64));
        let mut child_data = {
            let cat = self.catalog.read().ok()?;
            baby.into_child_villager(&viewer, &cat, seed)
        };
        if is_sirben && !child_data.traits.contains(&Trait::Sirben) {
            child_data.traits.push(Trait::Sirben);
        }
        let ent = level.spawn_mob(host, "minecraft:villager", spawn_pos, SpawnReason::Event)?;
        let eid = ent.id();
        self.set_villager(host, eid, child_data.clone());
        apply_visible_name(host, eid, &child_data.name);
        self.sync_tracking_sets(eid, &child_data);
        self.broadcast_villager_snapshot(host, eid, &child_data);
        let child_uuid = villager_uuid_hex(host, eid);
        let mut tree = self.load_family_tree(host);
        tree.record_birth(
            &FamilyTree::villager_node_id(&child_uuid),
            &child_data.name,
            child_data.gender,
            child_data.father_id.as_deref(),
            child_data.mother_id.as_deref(),
        );
        self.save_family_tree(host, tree);
        self.emit_reaction_fx(host, player_uuid, spawn_pos, true, false, 15, true, false);
        Some((eid, child_data.name))
    }

    fn ensure_villager_data(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        kind: &str,
        pos_mix: u64,
    ) -> Option<VillagerData> {
        let is_zombie_kind = is_mca_zombie_villager_kind(kind);
        let vanilla_prof = if kind == "minecraft:villager" {
            read_vanilla_profession(host, entity_id)
        } else {
            None
        };

        if let Some(mut existing) = self.get_villager(host, entity_id) {
            if is_zombie_kind && !existing.is_zombie {
                existing.is_zombie = true;
                existing.infection_progress = 1.0;
                self.set_villager(host, entity_id, existing.clone());
            }
            if is_zombie_kind {
                if let Ok(mut z) = self.loaded_zombies.write() {
                    z.insert(entity_id);
                }
            } else {
                if let Some(ref prof) = vanilla_prof
                    && let Ok(cat) = self.catalog.read()
                    && existing.sync_profession(prof, &cat, self.next_seed(entity_id as u64))
                {
                    self.set_villager(host, entity_id, existing.clone());
                }
                self.sync_tracking_sets(entity_id, &existing);
                self.sync_villager_into_village(host, entity_id, &existing, None);
            }
            return Some(existing);
        }

        let seed = self.next_seed(pos_mix ^ (entity_id as u64));
        let gender = infer_gender(kind, seed);
        let prof_str = vanilla_prof.as_deref().unwrap_or("minecraft:none");
        let pos_y = host
            .entity(entity_id)
            .and_then(|r| r.position(host))
            .map(|p| p[1])
            .unwrap_or(64.0);
        let mut data = {
            let cat = self.catalog.read().ok()?;
            VillagerData::generate_in_world(seed, gender, prof_str, &cat, None, pos_y)
        };
        if is_zombie_kind {
            data.is_zombie = true;
            data.infection_progress = 1.0;
        }
        if self.set_villager(host, entity_id, data.clone()) {
            let visible_name = if is_zombie_kind {
                format!("{} (Zombi)", data.name)
            } else {
                data.name.clone()
            };
            apply_visible_name(host, entity_id, &visible_name);
            if is_zombie_kind {
                if let Ok(mut z) = self.loaded_zombies.write() {
                    z.insert(entity_id);
                }
            } else {
                self.sync_tracking_sets(entity_id, &data);
                self.sync_villager_into_village(host, entity_id, &data, None);
            }
            Some(data)
        } else {
            None
        }
    }

    fn sync_villager_into_village(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        data: &VillagerData,
        viewer_hex: Option<&str>,
    ) {
        let Some(ent) = host.entity(entity_id) else {
            return;
        };
        let Some(vpos) = ent.position(host) else {
            return;
        };
        let bpos = [
            vpos[0].floor() as i32,
            vpos[1].floor() as i32,
            vpos[2].floor() as i32,
        ];
        let v_uuid = villager_uuid_hex(host, entity_id);
        let mut vm = self.load_village_manager(host);
        let Some(vid) = vm.find_nearest_id(bpos, VILLAGE_MERGE_RADIUS) else {
            return;
        };
        if let Some(village) = vm.villages.get_mut(&vid) {
            let mut changed = false;
            let resident = VillageResident {
                uuid_hex: v_uuid.clone(),
                name: data.name.clone(),
                profession: data.profession.clone(),
            };
            if village.residents.get(&v_uuid) != Some(&resident) {
                village.residents.insert(v_uuid.clone(), resident);
                changed = true;
            }
            if let Some(phex) = viewer_hex {
                let h = data.hearts_for(phex);
                let prev = village
                    .reputation
                    .get(phex)
                    .and_then(|m| m.get(&v_uuid))
                    .copied();
                if prev != Some(h) {
                    village.set_reputation(phex, &v_uuid, h);
                    changed = true;
                }
            } else {
                for (phex, mem) in &data.memories {
                    let prev = village
                        .reputation
                        .get(phex)
                        .and_then(|m| m.get(&v_uuid))
                        .copied();
                    if prev != Some(mem.hearts) {
                        village.set_reputation(phex, &v_uuid, mem.hearts);
                        changed = true;
                    }
                }
            }
            if changed {
                self.save_village_manager(host, vm);
            }
        }
    }

    fn sync_loaded_villagers_into_village(&self, host: &mut dyn ServerHost, village: &mut Village) {
        let ids: Vec<u32> = self
            .loaded_villagers
            .read()
            .ok()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let max_sq = VILLAGE_MERGE_RADIUS * VILLAGE_MERGE_RADIUS;
        for eid in ids {
            let Some(ent) = host.entity(eid) else {
                continue;
            };
            let Some(vpos) = ent.position(host) else {
                continue;
            };
            let dx = vpos[0] - (village.center[0] as f64);
            let dz = vpos[2] - (village.center[2] as f64);
            if dx * dx + dz * dz > max_sq {
                continue;
            }
            let Some(data) = self.get_villager(host, eid) else {
                continue;
            };
            let v_uuid = villager_uuid_hex(host, eid);
            village.residents.insert(
                v_uuid.clone(),
                VillageResident {
                    uuid_hex: v_uuid.clone(),
                    name: data.name.clone(),
                    profession: data.profession.clone(),
                },
            );
            for (phex, mem) in &data.memories {
                village.set_reputation(phex, &v_uuid, mem.hearts);
            }
        }
    }

    fn send_mca_particles(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        kind: &str,
        at: [f64; 3],
        spread: [f64; 3],
        speed: f64,
        count: i32,
    ) {
        let key = self.attachments.read().ok().and_then(|g| {
            let a = g.as_ref()?;
            Some(match kind {
                "minecraft:heart" => a.particle_heart,
                "minecraft:happy_villager" => a.particle_happy,
                "minecraft:smoke" => a.particle_smoke,
                _ => a.particle_angry,
            })
        });
        if let Some(key) = key {
            let opts = ParticleOptions::simple(key);
            let _ = level.send_particles(host, &opts, None, at, spread, speed, count);
        }
    }

    fn emit_reaction_fx(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        villager_pos: [f64; 3],
        positive: bool,
        negative: bool,
        hearts_delta: i32,
        married_now: bool,
        engaged_now: bool,
    ) {
        let fx_pos = [villager_pos[0], villager_pos[1] + 1.85, villager_pos[2]];
        let level = host.level(OVERWORLD);
        if married_now {
            if let Some(lvl) = level {
                self.send_mca_particles(host, lvl, "minecraft:heart", fx_pos, [0.6, 0.5, 0.6], 0.06, 18);
            }
            if let Some(p) = host.player(player_uuid) {
                let _ = p.play_sound(
                    host,
                    "minecraft:ui.toast.challenge_complete",
                    SoundSource::Neutral,
                    0.9,
                    1.0,
                );
            }
        } else if engaged_now {
            if let Some(lvl) = level {
                self.send_mca_particles(host, lvl, "minecraft:heart", fx_pos, [0.5, 0.45, 0.5], 0.05, 12);
            }
            if let Some(p) = host.player(player_uuid) {
                let _ = p.play_sound(
                    host,
                    "minecraft:entity.player.levelup",
                    SoundSource::Neutral,
                    0.85,
                    1.15,
                );
            }
        } else if positive {
            let ptype = if hearts_delta >= 5 {
                "minecraft:heart"
            } else {
                "minecraft:happy_villager"
            };
            if let Some(lvl) = level {
                self.send_mca_particles(host, lvl, ptype, fx_pos, [0.4, 0.4, 0.4], 0.04, 7);
            }
            if let Some(p) = host.player(player_uuid) {
                let _ = p.play_sound(
                    host,
                    "minecraft:entity.villager.yes",
                    SoundSource::Neutral,
                    0.9,
                    1.0,
                );
            }
        } else if negative {
            if let Some(lvl) = level {
                self.send_mca_particles(host, lvl, "minecraft:angry_villager", fx_pos, [0.4, 0.35, 0.4], 0.04, 5);
            }
            if let Some(p) = host.player(player_uuid) {
                let _ = p.play_sound(
                    host,
                    "minecraft:entity.villager.no",
                    SoundSource::Neutral,
                    0.9,
                    1.0,
                );
            }
        }
    }

    // ---- Server Lifecycle Hooks ----

    pub fn on_server_started(&self) {
        self.local_server_active.store(true, Ordering::Relaxed);
        self.server_ticks.store(0, Ordering::Relaxed);
        if let Ok(mut q) = self.local_s2c_queue.lock() {
            q.clear();
        }
        if let Ok(mut q) = self.local_c2s_queue.lock() {
            q.clear();
        }
    }

    pub fn on_server_stopped(&self) {
        self.local_server_active.store(false, Ordering::Relaxed);
        if let Ok(mut g) = self.local_player_uuid.write() {
            *g = None;
        }
        if let Ok(mut q) = self.local_s2c_queue.lock() {
            q.clear();
        }
        if let Ok(mut q) = self.local_c2s_queue.lock() {
            q.clear();
        }
        if let Ok(mut m) = self.loaded_villagers.write() {
            m.clear();
        }
        if let Ok(mut m) = self.loaded_zombies.write() {
            m.clear();
        }
        if let Ok(mut m) = self.last_villager_hp.write() {
            m.clear();
        }
        if let Ok(mut m) = self.converting_entities.write() {
            m.clear();
        }
        if let Ok(mut m) = self.sleeping_states.write() {
            m.clear();
        }
        if let Ok(mut m) = self.following_villagers.write() {
            m.clear();
        }
        if let Ok(mut m) = self.growing_villagers.write() {
            m.clear();
        }
        if let Ok(mut m) = self.chore_villagers.write() {
            m.clear();
        }
        if let Ok(mut m) = self.guard_villagers.write() {
            m.clear();
        }
        if let Ok(mut m) = self.active_reapers.write() {
            m.clear();
        }
        if let Ok(mut m) = self.active_interactions.write() {
            m.clear();
        }
        if let Ok(mut m) = self.active_inv_menus.write() {
            m.clear();
        }
        if let Ok(mut m) = self.tracked_mobs.write() {
            m.clear();
        }
    }

    pub fn on_player_logged_in(&self, host: &mut dyn ServerHost, player_uuid: u128, name: &str) {
        self.local_server_active.store(true, Ordering::Relaxed);
        if let Ok(mut g) = self.local_player_uuid.write() {
            *g = Some(player_uuid);
        }

        let mut tree = self.load_family_tree(host);
        tree.get_or_create_player(&uuid_hex(player_uuid), name);
        self.save_family_tree(host, tree);

        let mut pf = self.load_player_family(host, player_uuid);
        pf.ensure_genetics(player_uuid as u64);
        let needs_destiny = !pf.destiny_chosen;
        self.save_player_family(host, player_uuid, pf);

        if needs_destiny
            && let Ok(mut q) = self.pending_destiny_opens.lock()
        {
            let now = self.server_ticks.load(Ordering::Relaxed);
            q.push((player_uuid, now + 30));
        }

        tell_player(
            host,
            player_uuid,
            format!(
                "[MCA] Bienvenido, {}! Horizon MCA v{} (Starling Un Jugador 26.3).",
                name, MOD_VERSION
            ),
        );
    }

    pub fn on_player_logged_out(&self, host: &mut dyn ServerHost, player_uuid: u128) {
        let released = self
            .active_interactions
            .write()
            .ok()
            .and_then(|mut map| map.remove(&player_uuid))
            .map(|s| s.entity_id);
        if let Some(eid) = released {
            self.release_villager(host, eid);
        }
        if let Ok(mut map) = self.last_interacted.write() {
            map.remove(&player_uuid);
        }
        if let Ok(mut map) = self.trade_armed.write() {
            map.remove(&player_uuid);
        }
        if let Ok(mut map) = self.active_inv_menus.write() {
            map.remove(&player_uuid);
        }
    }

    pub fn on_entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        kind: &str,
        pos: [f64; 3],
    ) {
        if is_mca_villager_or_zombie_kind(kind) {
            let pos_mix = pos[0].to_bits()
                ^ pos[1].to_bits().rotate_left(13)
                ^ pos[2].to_bits().rotate_left(29);
            if let Some(data) = self.ensure_villager_data(host, entity_id, kind, pos_mix) {
                if is_mca_villager_kind(kind) {
                    self.release_villager(host, entity_id);
                } else if let Ok(mut mobs) = self.tracked_mobs.write() {
                    mobs.insert(entity_id, kind.to_owned());
                }
                self.broadcast_villager_snapshot(host, entity_id, &data);
            }
        } else if kind == "mca:grim_reaper" {
            if let Ok(mut reapers) = self.active_reapers.write() {
                let mut st = ReaperCombatState::default();
                st.last_pos = pos;
                reapers.entry(entity_id).or_insert(st);
            }
        } else if (is_guard_enemy(kind) || is_huntable_animal(kind))
            && let Ok(mut mobs) = self.tracked_mobs.write()
        {
            mobs.insert(entity_id, kind.to_owned());
        }
    }

    pub fn on_entity_leave_level(&self, host: &mut dyn ServerHost, entity_id: u32) {
        if let Ok(mut loaded) = self.loaded_villagers.write() {
            loaded.remove(&entity_id);
        }
        if let Ok(mut z) = self.loaded_zombies.write() {
            z.remove(&entity_id);
        }
        if let Ok(mut hp) = self.last_villager_hp.write() {
            hp.remove(&entity_id);
        }
        if let Ok(mut sleep) = self.sleeping_states.write() {
            sleep.remove(&entity_id);
        }
        if let Ok(mut reapers) = self.active_reapers.write()
            && reapers.remove(&entity_id).is_some()
            && reapers.is_empty()
        {
            drop(reapers);
            self.clear_reaper_boss_bar(host);
        }
        if let Ok(mut mobs) = self.tracked_mobs.write() {
            mobs.remove(&entity_id);
        }
        if let Ok(mut chores) = self.chore_villagers.write() {
            chores.remove(&entity_id);
        }
        if let Ok(mut guards) = self.guard_villagers.write() {
            guards.remove(&entity_id);
        }
        if let Ok(mut fol) = self.following_villagers.write() {
            fol.remove(&entity_id);
        }
        if let Ok(mut grow) = self.growing_villagers.write() {
            grow.remove(&entity_id);
        }
        if let Ok(mut nav) = self.active_nav_targets.write() {
            nav.remove(&entity_id);
        }
    }

    pub fn on_player_start_tracking(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        uuid: u128,
        kind: &str,
    ) {
        if !is_mca_villager_or_zombie_kind(kind) {
            return;
        }
        let Some(mut data) = self.ensure_villager_data(host, entity_id, kind, uuid as u64) else {
            return;
        };
        if !data.is_zombie {
            let sleep_facing = detect_sleeping_facing(host, entity_id);
            data.sleeping_facing = sleep_facing;
            if let Ok(mut sleep) = self.sleeping_states.write() {
                sleep.insert(entity_id, sleep_facing);
            }
        }
        self.push_s2c(ServerToClient::VillagerSnapshot {
            entity_id,
            villager: data,
        });
    }

    pub fn on_player_stop_tracking(&self, entity_id: u32, kind: &str) {
        if is_mca_villager_or_zombie_kind(kind) {
            self.push_s2c(ServerToClient::VillagerUntrack { entity_id });
        }
    }

    pub fn on_player_advancement_progress(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        advancement: &str,
        progress_type: ProgressType,
    ) {
        if !advancement.starts_with("mca:") {
            return;
        }
        let mut pf = self.load_player_family(host, player_uuid);
        match progress_type {
            ProgressType::Grant => {
                if pf.completed_advancements.insert(advancement.to_owned()) {
                    self.save_player_family(host, player_uuid, pf);
                }
            }
            ProgressType::Revoke => {
                let removed = pf.completed_advancements.remove(advancement);
                let removed_legacy = advancement == ADVANCEMENT_GRIM_REAPER
                    && pf.completed_advancements.remove("mca:adventure/grim_reaper");
                if removed || removed_legacy {
                    self.save_player_family(host, player_uuid, pf);
                }
            }
            _ => {}
        }
    }

    pub fn queue_tombstone(&self, pos: [i32; 3], block_id: String) {
        if (is_tombstone_block(&block_id) || is_crib_block(&block_id))
            && let Ok(mut q) = self.pending_tombstones.lock()
        {
            q.push((pos, block_id));
        }
    }

    fn flush_pending_tombstones(&self, host: &mut dyn ServerHost) {
        let items: Vec<([i32; 3], String)> = self
            .pending_tombstones
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        if items.is_empty() {
            return;
        }
        let mut gm = self.load_graveyard_manager(host);
        let mut cm = self.load_crib_manager(host);
        let mut gm_changed = false;
        let mut cm_changed = false;
        let mut announcements = Vec::new();
        for (pos, block_id) in items {
            if is_tombstone_block(&block_id) {
                let existed = gm.get(pos).is_some();
                gm.register_tombstone(pos, block_id);
                gm_changed = true;
                if !existed {
                    announcements.push(format!(
                        "[MCA] Lápida registrada en ({}, {}, {}). Los aldeanos fallecidos serán enterrados aquí.",
                        pos[0], pos[1], pos[2]
                    ));
                }
            } else if is_crib_block(&block_id) {
                let existed = cm.get(pos).is_some();
                cm.register_crib(pos, block_id);
                cm_changed = true;
                if !existed {
                    announcements.push(format!(
                        "[MCA] 🛏️ Cuna colocada en ({}, {}, {}). Haz clic derecho con un bebé para acostarlo aquí.",
                        pos[0], pos[1], pos[2]
                    ));
                }
            }
        }
        if gm_changed {
            self.save_graveyard_manager(host, gm);
        }
        if cm_changed {
            self.save_crib_manager(host, cm);
        }
        for msg in announcements {
            broadcast_text(host, msg);
        }
    }

    pub fn on_player_container_close(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        menu: Option<MenuRef>,
    ) {
        let player_uuid = player.uuid();
        let active = self
            .active_inv_menus
            .write()
            .ok()
            .and_then(|mut m| m.remove(&player_uuid));
        let Some(inv_session) = active else {
            return;
        };
        let menu_ref = menu.unwrap_or(inv_session.menu);
        let Some(mut data) = self.get_villager(host, inv_session.entity_id) else {
            return;
        };
        let mut new_inv: Vec<Option<StoredStack>> = vec![None; VILLAGER_INVENTORY_SIZE];
        for slot in 0..VILLAGER_INVENTORY_SIZE {
            if let Some(Some(stack)) = menu_ref.slot(host, slot) {
                let id = item_id_of_stack(host, &stack);
                if !id.is_empty() && id != "minecraft:air" && stack.count() > 0 {
                    new_inv[slot] = Some(StoredStack {
                        item: id,
                        count: stack.count(),
                        damage: stack.damage(),
                    });
                }
            }
        }
        data.inventory = new_inv;
        self.set_villager(host, inv_session.entity_id, data);
    }

    // ---- Interaction Hooks (guarded to ServerHost) ----

    pub fn on_entity_interact(
        &self,
        host: &mut dyn ServerHost,
        entity: i32,
        kind: &str,
        stack: Option<&ItemStack>,
    ) -> Option<InteractionResult> {
        if !is_mca_villager_or_zombie_kind(kind) {
            return None;
        }
        let entity_id = u32::try_from(entity).ok()?;
        let player = host.players().acting_player()?;
        let player_uuid = player.uuid();
        let player_name = player.name(host).unwrap_or("Jugador").to_owned();
        let player_pos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
        let is_creative = player.is_creative(host).unwrap_or(false);

        let mut data = self.ensure_villager_data(host, entity_id, kind, player_uuid as u64)?;

        let raw_held = stack.map(|s| item_id_of_stack(host, s)).unwrap_or_default();
        if matches!(
            raw_held.as_str(),
            "minecraft:golden_apple" | "minecraft:enchanted_golden_apple"
        ) && (data.is_zombie || data.is_infected())
        {
            let vpos = host
                .entity(entity_id)
                .and_then(|r| r.position(host))
                .unwrap_or(player_pos);
            if let Ok(mut map) = self.last_interacted.write() {
                map.insert(player_uuid, entity_id);
            }
            if data.is_zombie {
                if data.cure_ticks > 0 {
                    let secs = (data.cure_ticks / 20).max(1);
                    tell_player(
                        host,
                        player_uuid,
                        format!(
                            "[MCA] ✨ {} ya está en proceso de curación (~{secs}s restantes)...",
                            data.name
                        ),
                    );
                } else {
                    data.cure_ticks = if raw_held == "minecraft:enchanted_golden_apple" {
                        60
                    } else {
                        ZOMBIE_CURE_TICKS
                    };
                    self.set_villager(host, entity_id, data.clone());
                    self.broadcast_villager_snapshot(host, entity_id, &data);
                    if !is_creative {
                        let _ = take_player_item(host, player, &raw_held, 1);
                    }
                    if let Some(lvl) = host.level(OVERWORLD) {
                        let _ = lvl.play_sound(
                            host,
                            "minecraft:entity.zombie_villager.cure",
                            vpos,
                            SoundSource::Neutral,
                            1.0,
                            1.0,
                            None,
                        );
                        self.send_mca_particles(
                            host,
                            lvl,
                            "minecraft:happy_villager",
                            [vpos[0], vpos[1] + 1.2, vpos[2]],
                            [0.45, 0.6, 0.45],
                            0.05,
                            12,
                        );
                    }
                    tell_player(
                        host,
                        player_uuid,
                        format!(
                            "[MCA] ✨ ¡{} está empezando a curarse! Espera unos segundos...",
                            data.name
                        ),
                    );
                }
            } else {
                let viewer = uuid_hex(player_uuid);
                data.cure();
                data.adjust_hearts(&viewer, 10);
                self.set_villager(host, entity_id, data.clone());
                self.broadcast_villager_snapshot(host, entity_id, &data);
                if !is_creative {
                    let _ = take_player_item(host, player, &raw_held, 1);
                }
                if let Some(lvl) = host.level(OVERWORLD) {
                    let _ = lvl.play_sound(
                        host,
                        "minecraft:entity.zombie_villager.cure",
                        vpos,
                        SoundSource::Neutral,
                        0.9,
                        1.15,
                        None,
                    );
                }
                self.emit_reaction_fx(host, player_uuid, vpos, true, false, 10, false, false);
                tell_player(
                    host,
                    player_uuid,
                    format!(
                        "[MCA] ✨ ¡Has curado la infección de {} con una Manzana Dorada! (+10♥)",
                        data.name
                    ),
                );
            }
            return Some(InteractionResult::Consume);
        }

        if data.is_zombie {
            if let Ok(mut map) = self.last_interacted.write() {
                map.insert(player_uuid, entity_id);
            }
            tell_player(
                host,
                player_uuid,
                format!(
                    "[MCA] ☣ {} está zombificado. Haz clic derecho con una Manzana Dorada para curarlo.",
                    data.name
                ),
            );
            return Some(InteractionResult::Consume);
        }

        let trade_armed_hit = self
            .trade_armed
            .write()
            .ok()
            .and_then(|mut map| {
                if let Some((eid, ts)) = map.get(&player_uuid).copied()
                    && eid == entity_id
                    && ts.elapsed() <= Duration::from_secs(10)
                {
                    map.remove(&player_uuid);
                    Some(true)
                } else {
                    None
                }
            })
            .unwrap_or(false);

        let held_item = stack.and_then(|s| {
            let id = item_id_of_stack(host, s);
            if id.is_empty() || id == "minecraft:air" || s.count() == 0 {
                None
            } else {
                Some((id, s.count()))
            }
        });
        let held_id = held_item.as_ref().map(|(id, _)| id.clone());
        let holding_emerald = held_id.as_deref() == Some("minecraft:emerald");

        if (trade_armed_hit || holding_emerald) && kind == "minecraft:villager" {
            if data.is_special_trader() {
                self.open_special_trades(host, player_uuid, entity_id, &data);
                return Some(InteractionResult::Consume);
            }
            if data.can_trade() {
                return None;
            }
            if holding_emerald {
                tell_player(
                    host,
                    player_uuid,
                    format!(
                        "[MCA] {} todavía no tiene profesión (coloca una mesa de trabajo cerca o usa /mca spawn female librarian).",
                        data.name
                    ),
                );
                return Some(InteractionResult::Consume);
            }
        }

        // Ítems especiales directos sobre aldeanos: Matchmaker's Ring, Pociones de Metamorfosis, Editor completo
        if let Some(ref item_id) = held_id {
            if item_id == "mca:matchmakers_ring" {
                self.handle_matchmakers_ring(host, player, entity_id, is_creative);
                return Some(InteractionResult::Consume);
            }
            if matches!(
                item_id.as_str(),
                "mca:potion_of_femininity" | "mca:potion_of_masculinity"
            ) {
                let target_gender = if item_id == "mca:potion_of_femininity" {
                    Gender::Female
                } else {
                    Gender::Male
                };
                self.apply_metamorphosis_villager(host, player, entity_id, target_gender, item_id, is_creative);
                return Some(InteractionResult::Consume);
            }
        }

        if let Ok(mut map) = self.last_interacted.write() {
            map.insert(player_uuid, entity_id);
        }

        let viewer = uuid_hex(player_uuid);
        let hearts = data.hearts_for(&viewer);
        let relationship = data.relationship_for(&viewer);
        let can_trade = kind == "minecraft:villager" && data.can_trade();
        let emeralds_count = count_player_item(host, player, "minecraft:emerald");

        self.hold_villager(host, entity_id, player_pos);
        if let Ok(mut map) = self.active_interactions.write() {
            map.insert(
                player_uuid,
                ActiveInteraction {
                    entity_id,
                    player_name,
                    is_creative,
                    emeralds_count,
                    held_item,
                },
            );
        }

        if let Some(ref item_id) = held_id
            && matches!(
                item_id.as_str(),
                "mca:comb" | "mca:needle_and_thread" | "mca:villager_editor"
            )
        {
            self.push_s2c(ServerToClient::OpenEditor {
                entity_id,
                villager: data,
                mode: match item_id.as_str() {
                    "mca:comb" => "comb".to_owned(),
                    "mca:needle_and_thread" => "needle".to_owned(),
                    _ => "full".to_owned(),
                },
            });
            return Some(InteractionResult::Consume);
        }

        self.push_s2c(ServerToClient::OpenInteract {
            entity_id,
            spouse_name: data.spouse_name.clone(),
            father_name: data.father_name.clone(),
            mother_name: data.mother_name.clone(),
            move_state: data.move_state,
            chore: data.chore,
            is_guard: data.is_guard,
            villager: data,
            player_hearts: hearts,
            relationship,
            can_trade,
            held_item: held_id,
        });
        Some(InteractionResult::Consume)
    }

    pub fn on_right_click_block(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        pos: [i32; 3],
        stack: Option<&ItemStack>,
    ) -> bool {
        let Some(level) = host.level(OVERWORLD) else {
            return false;
        };
        let clicked = block_id_at(host, level, pos);
        let held = stack.map(|s| item_id_of_stack(host, s)).unwrap_or_default();

        if held == "mca:blueprint" {
            if let Ok(mut q) = self.pending_bp_opens.lock()
                && !q.iter().any(|&(u, is_bp)| u == player_uuid && is_bp)
            {
                q.push((player_uuid, true));
            }
            return true;
        }
        if held == "mca:civil_registry" {
            if let Ok(mut q) = self.pending_bp_opens.lock()
                && !q.iter().any(|&(u, is_bp)| u == player_uuid && !is_bp)
            {
                q.push((player_uuid, false));
            }
            return true;
        }
        if is_lore_book_item(&held) {
            if let Ok(cat) = self.catalog.read()
                && let Some(book) = build_book_view(&held, &cat.lang)
            {
                self.push_s2c(ServerToClient::OpenBook { book });
            }
            return true;
        }
        if held == "mca:villager_tracker" {
            self.open_tracker_screen(host, player_uuid, "tracker");
            return true;
        }
        if held == "mca:whistle" {
            self.open_tracker_screen(host, player_uuid, "whistle");
            return true;
        }

        if clicked == "minecraft:emerald_block"
            && matches!(
                held.as_str(),
                "minecraft:flint_and_steel" | "minecraft:fire_charge"
            )
        {
            return self.try_start_reaper_ritual(host, level, player_uuid, pos);
        }

        if is_tombstone_block(&clicked) {
            let mut gm = self.load_graveyard_manager(host);
            gm.register_tombstone(pos, clicked);

            let is_creative = host
                .player(player_uuid)
                .and_then(|p| p.is_creative(host))
                .unwrap_or(false);

            if held == "mca:staff_of_life" {
                match gm.start_resurrection(pos, true) {
                    Ok(vname) => {
                        self.save_graveyard_manager(host, gm);
                        self.queue_advancement(
                            player_uuid,
                            PendingAdvancement::Generic("staffOfLife"),
                        );
                        if !is_creative
                            && let Some(p) = host.player(player_uuid)
                        {
                            let _ = take_player_item(host, p, "mca:staff_of_life", 1);
                        }
                        summon_lightning(
                            host,
                            [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                        );
                        tell_player(
                            host,
                            player_uuid,
                            format!(
                                "[MCA] ✨ El Báculo de la Vida ha iniciado la resurrección de {vname} (25 segundos)..."
                            ),
                        );
                        return true;
                    }
                    Err(msg) => {
                        self.save_graveyard_manager(host, gm);
                        tell_player(host, player_uuid, format!("[MCA] {msg}"));
                        return true;
                    }
                }
            }

            if held == "mca:scythe" {
                let mut pf = self.load_player_family(host, player_uuid);
                if pf.scythe_has_soul {
                    match gm.start_resurrection(pos, false) {
                        Ok(vname) => {
                            pf.scythe_has_soul = false;
                            self.save_player_family(host, player_uuid, pf);
                            self.save_graveyard_manager(host, gm);
                            self.queue_advancement(
                                player_uuid,
                                PendingAdvancement::Generic("scytheRevive"),
                            );
                            summon_lightning(
                                host,
                                [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                            );
                            tell_player(
                                host,
                                player_uuid,
                                format!(
                                    "[MCA] 💀 La Guadaña libera un alma para resucitar a {vname} (25 segundos)..."
                                ),
                            );
                            return true;
                        }
                        Err(msg) => {
                            self.save_graveyard_manager(host, gm);
                            tell_player(host, player_uuid, format!("[MCA] {msg}"));
                            return true;
                        }
                    }
                }
            }

            let info = match gm.get(pos).and_then(|g| g.occupant.as_ref()) {
                Some(occ) => format!(
                    "[MCA] 🪦 Aquí yace {} ({}). Usa el Báculo de la Vida (mca:staff_of_life) para revivirlo.",
                    occ.name,
                    occ.profession_label_es()
                ),
                None => "[MCA] 🪦 Lápida vacía (lista para enterrar aldeanos fallecidos).".to_owned(),
            };
            self.save_graveyard_manager(host, gm);
            tell_player(host, player_uuid, info);
            return true;
        }

        // Cunas MCA (`mca:*_crib`)
        if is_crib_block(&clicked) {
            let now = self.server_ticks.load(Ordering::Relaxed);
            let mut cm = self.load_crib_manager(host);
            cm.register_crib(pos, clicked.clone());
            let is_creative = host
                .player(player_uuid)
                .and_then(|p| p.is_creative(host))
                .unwrap_or(false);
            let player_name = host
                .player(player_uuid)
                .and_then(|p| p.name(host))
                .unwrap_or("Jugador")
                .to_owned();

            if let Some(slot) = cm.get(pos).cloned()
                && let Some(baby) = slot.baby
            {
                if baby.is_ready(now) {
                    let (_, taken_baby, is_sirben) = cm.take_baby(pos).unwrap();
                    self.save_crib_manager(host, cm);
                    let spawn_pos = [
                        pos[0] as f64 + 0.5,
                        pos[1] as f64 + 0.85,
                        pos[2] as f64 + 0.5,
                    ];
                    if let Some((_, child_name)) = self.spawn_child_from_baby(
                        host,
                        player_uuid,
                        level,
                        spawn_pos,
                        &taken_baby,
                        is_sirben,
                    ) {
                        tell_player(
                            host,
                            player_uuid,
                            format!(
                                "[MCA] ♥ ¡{child_name} ha crecido en su cuna y ya puede caminar!"
                            ),
                        );
                    }
                    return true;
                }

                let pct = baby.progress_percent(now);
                let bname = baby.name.as_deref().unwrap_or("Tu bebé").to_owned();
                if held.is_empty() || held == "minecraft:air" {
                    if let Some((_, taken_baby, is_sirben)) = cm.take_baby(pos) {
                        self.save_crib_manager(host, cm);
                        let item_to_give = baby_item_id(taken_baby.gender, is_sirben);
                        let mut pf = self.load_player_family(host, player_uuid);
                        pf.babies.push(taken_baby);
                        self.save_player_family(host, player_uuid, pf);
                        if let Some(st) = make_item_stack(host, item_to_give, 1)
                            && let Some(p) = host.player(player_uuid)
                        {
                            let _ = p.give_stack(host, st);
                        }
                        tell_player(
                            host,
                            player_uuid,
                            format!(
                                "[MCA] 🛏️ Recogiste a {bname} de la cuna ({pct}% de crecimiento)."
                            ),
                        );
                    }
                } else {
                    self.save_crib_manager(host, cm);
                    tell_player(
                        host,
                        player_uuid,
                        format!(
                            "[MCA] 🛏️ {bname} está durmiendo en la cuna ({pct}%). Toca con la mano vacía para recogerlo, o usa /mca grow."
                        ),
                    );
                }
                return true;
            }

            if let Some((gender, is_sirben)) = parse_baby_item(&held) {
                let viewer = uuid_hex(player_uuid);
                let mut pf = self.load_player_family(host, player_uuid);
                let idx = if is_sirben {
                    None
                } else {
                    pf.babies.iter().position(|b| b.gender == gender)
                };
                let baby = if let Some(i) = idx {
                    pf.babies.remove(i)
                } else {
                    let seed = self.next_seed(player_uuid as u64);
                    let p_gen = pf.ensure_genetics(player_uuid as u64).clone();
                    let p_traits = pf.traits.clone();
                    let mut b = BabyRecord::conceive(
                        seed,
                        FamilyTree::player_node_id(&viewer),
                        player_name,
                        Some(&p_gen),
                        &p_traits,
                        FamilyTree::player_node_id(&viewer),
                        "Padre".to_owned(),
                        &crate::core::villager::Genetics::default(),
                        &[],
                        now,
                        seed,
                    );
                    b.gender = gender;
                    b
                };
                let bname = baby.name.clone().unwrap_or_else(|| "Tu bebé".to_owned());
                self.save_player_family(host, player_uuid, pf);
                if cm.place_baby(pos, clicked, viewer, baby, is_sirben) {
                    self.save_crib_manager(host, cm);
                    if !is_creative
                        && let Some(p) = host.player(player_uuid)
                    {
                        let _ = take_player_item(host, p, &held, 1);
                    }
                    let at = [
                        pos[0] as f64 + 0.5,
                        pos[1] as f64 + 0.8,
                        pos[2] as f64 + 0.5,
                    ];
                    let _ = level.play_sound(
                        host,
                        "minecraft:block.wool.place",
                        at,
                        SoundSource::Blocks,
                        0.9,
                        1.1,
                        None,
                    );
                    self.send_mca_particles(
                        host,
                        level,
                        "minecraft:heart",
                        at,
                        [0.3, 0.3, 0.3],
                        0.02,
                        6,
                    );
                    tell_player(
                        host,
                        player_uuid,
                        format!(
                            "[MCA] 🛏️ Acostaste a {bname} en la cuna. Crecerá seguro aquí (toca con mano vacía para recogerlo)."
                        ),
                    );
                }
                return true;
            }

            self.save_crib_manager(host, cm);
            tell_player(
                host,
                player_uuid,
                "[MCA] 🛏️ Cuna vacía. Toca sosteniendo un bebé para acostarlo aquí.",
            );
            return true;
        }

        false
    }

    pub fn on_right_click_item(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        stack: &ItemStack,
    ) -> bool {
        let item_id = item_id_of_stack(host, stack);
        if is_lore_book_item(&item_id) {
            if let Ok(cat) = self.catalog.read()
                && let Some(book) = build_book_view(&item_id, &cat.lang)
            {
                self.push_s2c(ServerToClient::OpenBook { book });
            }
            return true;
        }
        if !matches!(
            item_id.as_str(),
            "mca:baby_boy"
                | "mca:baby_girl"
                | "mca:sirben_baby_boy"
                | "mca:sirben_baby_girl"
                | "mca:family_tree"
                | "mca:whistle"
                | "mca:villager_tracker"
                | "mca:potion_of_femininity"
                | "mca:potion_of_masculinity"
                | "mca:blueprint"
                | "mca:civil_registry"
        ) {
            return false;
        }
        let Some(player) = host.player(player_uuid) else {
            return false;
        };
        let player_name = player.name(host).unwrap_or("Jugador").to_owned();
        let player_pos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
        let is_creative = player.is_creative(host).unwrap_or(false);
        let viewer = uuid_hex(player_uuid);

        match item_id.as_str() {
            "mca:blueprint" => {
                if let Ok(mut q) = self.pending_bp_opens.lock()
                    && !q.iter().any(|&(u, is_bp)| u == player_uuid && is_bp)
                {
                    q.push((player_uuid, true));
                }
                true
            }
            "mca:civil_registry" => {
                if let Ok(mut q) = self.pending_bp_opens.lock()
                    && !q.iter().any(|&(u, is_bp)| u == player_uuid && !is_bp)
                {
                    q.push((player_uuid, false));
                }
                true
            }
            "mca:family_tree" => {
                let p_node = FamilyTree::player_node_id(&viewer);
                self.tell_family_summary(host, player_uuid, &p_node, &player_name);
                true
            }
            "mca:villager_tracker" => {
                self.open_tracker_screen(host, player_uuid, "tracker");
                true
            }
            "mca:whistle" => {
                self.open_tracker_screen(host, player_uuid, "whistle");
                true
            }
            "mca:potion_of_femininity" | "mca:potion_of_masculinity" => {
                let target_gender = if item_id == "mca:potion_of_femininity" {
                    Gender::Female
                } else {
                    Gender::Male
                };
                let mut pf = self.load_player_family(host, player_uuid);
                pf.destiny_gender = target_gender;
                self.save_player_family(host, player_uuid, pf);
                let mut tree = self.load_family_tree(host);
                let node = tree.get_or_create_player(&viewer, &player_name);
                node.gender = target_gender;
                self.save_family_tree(host, tree);
                if !is_creative {
                    let _ = take_player_item(host, player, &item_id, 1);
                }
                let _ = player.play_sound(
                    host,
                    "minecraft:entity.zombie_villager.converted",
                    SoundSource::Players,
                    1.0,
                    1.0,
                );
                tell_player(
                    host,
                    player_uuid,
                    format!(
                        "[MCA] ✨ Poción de metamorfosis aplicada: tu género ahora es {}.",
                        target_gender.label_es()
                    ),
                );
                true
            }
            "mca:baby_boy"
            | "mca:baby_girl"
            | "mca:sirben_baby_boy"
            | "mca:sirben_baby_girl" => {
                let now = self.server_ticks.load(Ordering::Relaxed);
                let is_sirben = item_id.starts_with("mca:sirben_");
                let gender = if item_id.ends_with("_boy") {
                    Gender::Male
                } else {
                    Gender::Female
                };
                let mut pf = self.load_player_family(host, player_uuid);
                let idx = if is_sirben {
                    None
                } else {
                    pf.babies.iter().position(|b| b.gender == gender)
                };
                let baby = if let Some(i) = idx {
                    if !pf.babies[i].is_ready(now) {
                        let pct = pf.babies[i].progress_percent(now);
                        let bname = pf.babies[i].name.as_deref().unwrap_or("Sin nombre");
                        tell_player(
                            host,
                            player_uuid,
                            format!(
                                "[MCA] Bebé '{bname}' creciendo ({pct}%). Usa /mca name-baby <nombre> o /mca grow para que nazca ahora."
                            ),
                        );
                        return true;
                    }
                    pf.babies.remove(i)
                } else {
                    let seed = self.next_seed(player_uuid as u64);
                    let p_gen = pf.ensure_genetics(player_uuid as u64).clone();
                    let p_traits = pf.traits.clone();
                    let mut b = BabyRecord::conceive(
                        seed,
                        FamilyTree::player_node_id(&viewer),
                        player_name.clone(),
                        Some(&p_gen),
                        &p_traits,
                        FamilyTree::player_node_id(&viewer),
                        player_name.clone(),
                        &crate::core::villager::Genetics::default(),
                        &[],
                        0,
                        seed,
                    );
                    b.gender = gender;
                    b
                };

                self.save_player_family(host, player_uuid, pf);
                let seed = self.next_seed(baby.id ^ (player_uuid as u64));
                let mut child_data = {
                    let Ok(cat) = self.catalog.read() else {
                        return true;
                    };
                    baby.into_child_villager(&viewer, &cat, seed)
                };
                if is_sirben && !child_data.traits.contains(&Trait::Sirben) {
                    child_data.traits.push(Trait::Sirben);
                }

                let spawn_pos = [player_pos[0] + 1.2, player_pos[1], player_pos[2] + 1.2];
                if let Some(level) = player.entity().level(host).or_else(|| host.level(OVERWORLD))
                    && let Some(ent) =
                        level.spawn_mob(host, "minecraft:villager", spawn_pos, SpawnReason::Breeding)
                {
                    let eid = ent.id();
                    self.set_villager(host, eid, child_data.clone());
                    apply_visible_name(host, eid, &child_data.name);
                    self.sync_tracking_sets(eid, &child_data);
                    self.broadcast_villager_snapshot(host, eid, &child_data);
                    let child_uuid = villager_uuid_hex(host, eid);
                    let mut tree = self.load_family_tree(host);
                    tree.record_birth(
                        &FamilyTree::villager_node_id(&child_uuid),
                        &child_data.name,
                        child_data.gender,
                        child_data.father_id.as_deref(),
                        child_data.mother_id.as_deref(),
                    );
                    self.save_family_tree(host, tree);

                    if !is_creative {
                        let _ = take_player_item(host, player, &item_id, 1);
                    }
                    self.emit_reaction_fx(host, player_uuid, spawn_pos, true, false, 15, true, false);
                    tell_player(
                        host,
                        player_uuid,
                        format!(
                            "[MCA] ♥ ¡{} ha crecido a niño/a con rasgos heredados de sus padres y 100 corazones!",
                            child_data.name
                        ),
                    );
                }
                true
            }
            _ => false,
        }
    }

    pub fn on_living_death(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        kind: &str,
        causing: i32,
    ) -> bool {
        if self
            .converting_entities
            .write()
            .ok()
            .is_some_and(|mut s| s.remove(&entity_id))
        {
            return false;
        }
        if is_mca_villager_kind(kind) {
            if let Some(data) = self.get_villager(host, entity_id) {
                let pos = host
                    .entity(entity_id)
                    .and_then(|r| r.position(host))
                    .unwrap_or([0.0, 64.0, 0.0]);
                let bpos = [
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                ];
                let v_uuid = villager_uuid_hex(host, entity_id);

                let mut vm = self.load_village_manager(host);
                if let Some(vid) = vm.find_nearest_id(bpos, VILLAGE_MERGE_RADIUS)
                    && let Some(v) = vm.villages.get_mut(&vid)
                {
                    v.residents.remove(&v_uuid);
                    self.save_village_manager(host, vm);
                }

                let mut gm = self.load_graveyard_manager(host);
                let buried_pos = gm.bury_nearest(bpos, v_uuid, data.clone());
                if buried_pos.is_some() {
                    self.save_graveyard_manager(host, gm);
                }
                let notice = match buried_pos {
                    Some(gp) => format!(
                        "[MCA] 🪦 {} ha fallecido y fue enterrado en la lápida ({}, {}, {}).",
                        data.name, gp[0], gp[1], gp[2]
                    ),
                    None => format!(
                        "[MCA] 🪦 {} ha fallecido (coloca una lápida para poder enterrar y revivir aldeanos).",
                        data.name
                    ),
                };
                broadcast_text(host, notice);

                if causing > 0
                    && let Some(att_ent) = host.entity(causing as u32)
                    && let Some(att_uuid) = att_ent.uuid(host)
                    && let Some(att_player) = host.player(att_uuid)
                    && count_player_item(host, att_player, "mca:scythe") > 0
                {
                    let mut pf = self.load_player_family(host, att_uuid);
                    if !pf.scythe_has_soul {
                        pf.scythe_has_soul = true;
                        self.save_player_family(host, att_uuid, pf);
                        self.queue_advancement(att_uuid, PendingAdvancement::Generic("scytheKill"));
                        let _ = att_player.play_sound(
                            host,
                            "minecraft:block.bell.resonate",
                            SoundSource::Players,
                            1.0,
                            0.9,
                        );
                        tell_player(
                            host,
                            att_uuid,
                            "[MCA] 💀 ¡Tu Guadaña absorbió un alma! Úsala sobre una lápida ocupada para resucitarla.",
                        );
                    }
                }
            }
            return false;
        }

        let is_reaper = kind == "mca:grim_reaper"
            || self
                .active_reapers
                .read()
                .ok()
                .is_some_and(|m| m.contains_key(&entity_id));
        if is_reaper {
            let survive = self.active_reapers.write().ok().and_then(|mut map| {
                let rc = map.get_mut(&entity_id)?;
                let rem_hit = rc.last_entity_hp.max(1.0);
                rc.apply_damage(rem_hit);
                if rc.boss_hp > 0.5 {
                    rc.last_entity_hp = 20.0;
                    Some(rc.boss_hp)
                } else {
                    None
                }
            });
            if survive.is_some() {
                if let Some(ent) = host.entity(entity_id)
                    && let Some(living) = host.living(ent)
                {
                    let _ = living.set_health(host, 20.0);
                }
                return true;
            }
            let rpos = host
                .entity(entity_id)
                .and_then(|r| r.position(host))
                .unwrap_or([0.0, 64.0, 0.0]);
            self.finish_reaper_death(host, entity_id, rpos);
        }
        false
    }

    // ---- Graveyard & Grim Reaper ----

    fn try_start_reaper_ritual(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player_uuid: u128,
        altar_pos: [i32; 3],
    ) -> bool {
        if !is_reaper_night_time(day_time_overworld(host)) {
            tell_player(
                host,
                player_uuid,
                "[MCA] La Parca solo puede invocarse de noche (entre 13:000 y 23:000).",
            );
            return false;
        }
        const HORIZONTALS: [(i32, i32); 4] = [(0, -3), (0, 3), (3, 0), (-3, 0)];
        let ground_y = altar_pos[1] - 1;
        let mut totems = Vec::new();
        for (dx, dz) in HORIZONTALS {
            let px = altar_pos[0] + dx;
            let pz = altar_pos[2] + dz;
            for h in 1..=20 {
                let py = ground_y + h;
                let blk = block_id_at(host, level, [px, py, pz]);
                if blk == "minecraft:obsidian" {
                    continue;
                }
                if blk == "minecraft:fire"
                    || blk == "minecraft:soul_fire"
                    || blk == "mca:infernal_flame"
                {
                    if h - 1 >= 2 {
                        totems.push([px, py, pz]);
                    }
                }
                break;
            }
        }
        if totems.len() < 3 {
            tell_player(
                host,
                player_uuid,
                format!(
                    "[MCA] Altar incompleto: necesitas al menos 3 pilares de obsidiana (>=2 bloques) encendidos a 3 bloques del bloque de esmeralda (detectados: {}).",
                    totems.len()
                ),
            );
            return false;
        }

        let mut gm = self.load_graveyard_manager(host);
        if !gm.start_reaper_ritual(altar_pos, totems.clone()) {
            return false;
        }
        self.save_graveyard_manager(host, gm);

        let _ = set_block_by_name(host, level, altar_pos, "minecraft:soul_soil");
        let fire_above = [altar_pos[0], altar_pos[1] + 1, altar_pos[2]];
        let _ = set_block_by_name(host, level, fire_above, "mca:infernal_flame");
        for t in &totems {
            let _ = set_block_by_name(host, level, *t, "mca:infernal_flame");
        }
        summon_lightning(
            host,
            [
                altar_pos[0] as f64 + 0.5,
                altar_pos[1] as f64,
                altar_pos[2] as f64 + 0.5,
            ],
        );
        broadcast_text(
            host,
            "[MCA] ⚡ ¡El ritual oscuro ha comenzado! La Parca descenderá en 5 segundos...",
        );
        true
    }

    fn clear_reaper_boss_bar(&self, host: &mut dyn ServerHost) {
        if let Some(bar) = host.boss_bar(REAPER_BAR_ID) {
            let _ = bar.remove(host);
        }
    }

    fn finish_reaper_death(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        fallback_pos: [f64; 3],
    ) {
        let removed = self
            .active_reapers
            .write()
            .ok()
            .and_then(|mut m| m.remove(&entity_id));
        let Some(rc) = removed else {
            return;
        };
        let rpos = host
            .entity(entity_id)
            .and_then(|r| r.position(host))
            .unwrap_or(if rc.last_pos != [0.0, 64.0, 0.0] {
                rc.last_pos
            } else {
                fallback_pos
            });
        let still_any = self
            .active_reapers
            .read()
            .ok()
            .is_some_and(|m| !m.is_empty());
        if !still_any {
            self.clear_reaper_boss_bar(host);
        }

        let players = host.players().server_players();
        let mut gave_scythe = false;
        for p in &players {
            let pu = p.uuid();
            let ppos = p.entity().position(host).unwrap_or(rpos);
            let dx = ppos[0] - rpos[0];
            let dz = ppos[2] - rpos[2];
            if dx * dx + dz * dz <= 96.0 * 96.0 || players.len() == 1 {
                let mut pf = self.load_player_family(host, pu);
                pf.completed_advancements
                    .insert(ADVANCEMENT_GRIM_REAPER.to_owned());
                self.save_player_family(host, pu, pf);
                self.queue_advancement(pu, PendingAdvancement::Generic("killGrimReaper"));
                if !gave_scythe {
                    if let Some(stack) = make_item_stack(host, "mca:scythe", 1) {
                        let _ = p.give_stack(host, stack);
                    }
                    gave_scythe = true;
                }
                let _ = p.play_sound(host, "mca:reaper.death", SoundSource::Hostile, 1.0, 1.0);
                let _ = p.tell(
                    host,
                    Text::literal(
                        "[MCA] ⚔ ¡Has derrotado a La Parca! Obtuviste la Guadaña (mca:scythe) y el logro requerido para rango Monarca.",
                    ),
                );
            }
        }
    }

    // ---- Client-to-Server Dispatch (In-Process Singleplayer) ----

    fn resolve_session_player(
        &self,
        host: &dyn ServerHost,
        player_uuid: u128,
        entity_id: u32,
    ) -> Option<(String, [f64; 3], bool, Option<String>, u32)> {
        let session = self
            .active_interactions
            .read()
            .ok()
            .and_then(|map| map.get(&player_uuid).cloned());
        let (player_name, player_pos, is_creative) = if let Some(p) = host.player(player_uuid) {
            (
                p.name(host).unwrap_or("Jugador").to_owned(),
                p.entity().position(host),
                p.is_creative(host).unwrap_or(false),
            )
        } else if let Some(s) = session.as_ref() {
            (s.player_name.clone(), None, s.is_creative)
        } else {
            return None;
        };

        let ent = host.entity(entity_id)?;
        let villager_pos = ent.position(host).or(player_pos).unwrap_or([0.0, 64.0, 0.0]);
        if let Some(ppos) = player_pos
            && dist_sq(ppos, villager_pos) > 64.0
        {
            return None;
        }
        let held_item_id = session
            .as_ref()
            .filter(|s| s.entity_id == entity_id)
            .and_then(|s| s.held_item.as_ref().map(|(id, _)| id.clone()));
        let emeralds_count = session.as_ref().map(|s| s.emeralds_count).unwrap_or(0);
        Some((player_name, villager_pos, is_creative, held_item_id, emeralds_count))
    }

    fn send_feedback(
        &self,
        entity_id: u32,
        data: &VillagerData,
        viewer: &str,
        held_item: Option<String>,
        speech: Option<String>,
        hearts_delta: i32,
        success: bool,
        analysis: Option<crate::core::interaction::Analysis>,
        close_screen: bool,
    ) {
        self.push_s2c(ServerToClient::InteractFeedback {
            entity_id,
            can_trade: data.can_trade(),
            move_state: data.move_state,
            chore: data.chore,
            is_guard: data.is_guard,
            spouse_name: data.spouse_name.clone(),
            villager: data.clone(),
            player_hearts: data.hearts_for(viewer),
            relationship: data.relationship_for(viewer),
            held_item,
            speech,
            hearts_delta,
            success,
            analysis,
            close_screen,
        });
    }

    fn handle_dialogue_step(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        entity_id: u32,
        question_and_answer: Option<(&str, &str)>,
    ) {
        let Some((player_name, villager_pos, _is_creative, held_item_id, emeralds_count)) =
            self.resolve_session_player(host, player_uuid, entity_id)
        else {
            tell_player(host, player_uuid, "[MCA] Estás demasiado lejos del aldeano.");
            return;
        };
        let Some(mut data) = self.get_villager(host, entity_id) else {
            return;
        };

        let viewer = uuid_hex(player_uuid);
        let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
        let day_time = day_time_overworld(host);
        let ctx = EvalContext {
            player_uuid_hex: &viewer,
            player_name: &player_name,
            held_item: held_item_id.as_deref(),
            emeralds_count,
            day_time,
        };

        let mut out = {
            let Ok(cat) = self.catalog.read() else {
                return;
            };
            match question_and_answer {
                None => start_dialogue(&mut data, &ctx, &cat, seed),
                Some((qid, aid)) => select_dialogue_answer(&mut data, &ctx, &cat, qid, aid, seed),
            }
        };
        if data.is_babbling()
            && let Some(ref sp) = out.speech
        {
            out.speech = Some(data.babble_speech(sp));
        }

        if let Some(ref cmd) = out.command
            && matches!(cmd.as_str(), "procreate" | "divorceConfirm" | "trade")
        {
            self.set_villager(host, entity_id, data);
            self.handle_villager_command(host, player_uuid, entity_id, cmd);
            return;
        }

        self.set_villager(host, entity_id, data.clone());
        self.sync_villager_into_village(host, entity_id, &data, Some(&viewer));
        let hearts = data.hearts_for(&viewer);
        let relationship = data.relationship_for(&viewer);
        self.queue_advancement(player_uuid, PendingAdvancement::Generic("root"));
        self.queue_advancement(
            player_uuid,
            PendingAdvancement::Hearts {
                hearts,
                increase: out.hearts_delta,
                source: "talk",
            },
        );

        self.emit_reaction_fx(
            host,
            player_uuid,
            villager_pos,
            out.positive_fx,
            out.negative_fx,
            out.hearts_delta,
            false,
            false,
        );

        if let Some(ref speech) = out.speech
            && out.next_prompt.is_none()
        {
            let delta_str = if out.hearts_delta > 0 {
                format!(" (+{}♥)", out.hearts_delta)
            } else if out.hearts_delta < 0 {
                format!(" ({}♥)", out.hearts_delta)
            } else {
                String::new()
            };
            tell_player(host, player_uuid, format!("<{}> {}{}", data.name, speech, delta_str));
        }

        if let Some(prompt) = out.next_prompt {
            self.push_s2c(ServerToClient::DialoguePrompt {
                entity_id,
                villager: data,
                player_hearts: hearts,
                relationship,
                prompt,
                analysis: out.analysis,
                hearts_delta: out.hearts_delta,
            });
        } else {
            self.send_feedback(
                entity_id,
                &data,
                &viewer,
                held_item_id,
                out.speech,
                out.hearts_delta,
                !out.negative_fx,
                out.analysis,
                out.close_screen,
            );
        }
    }

    fn clear_nav_target(&self, host: &mut dyn ServerHost, entity_id: u32) {
        if let Ok(mut map) = self.active_nav_targets.write() {
            map.remove(&entity_id);
        }
        if let Some(ent) = host.entity(entity_id)
            && let Some(mob) = host.mob(ent)
        {
            let _ = mob.stop(host);
        }
    }

    fn handle_villager_command(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        entity_id: u32,
        command: &str,
    ) {
        let Some((player_name, villager_pos, is_creative, held_item_id, emeralds_count)) =
            self.resolve_session_player(host, player_uuid, entity_id)
        else {
            return;
        };
        let Some(mut data) = self.get_villager(host, entity_id) else {
            return;
        };
        let viewer = uuid_hex(player_uuid);

        match command {
            "follow" | "stay" | "move" => {
                let new_state = match command {
                    "follow" => MoveState::Follow,
                    "stay" => MoveState::Stay,
                    _ => MoveState::Move,
                };
                data.move_state = new_state;
                data.follow_player = if new_state == MoveState::Follow {
                    Some(viewer.clone())
                } else {
                    None
                };
                self.set_villager(host, entity_id, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                self.clear_nav_target(host, entity_id);
                if new_state == MoveState::Stay
                    && let Some(ent) = host.entity(entity_id)
                    && let Some(mob) = host.mob(ent)
                {
                    let _ = mob.set_no_ai(host, true);
                }
                let speech = match new_state {
                    MoveState::Follow => format!("¡Claro, {player_name}! Te sigo adonde vayas."),
                    MoveState::Stay => "Me quedaré justo aquí esperando.".to_owned(),
                    MoveState::Move => "¡Perfecto! Volveré a pasear libremente por la aldea.".to_owned(),
                };
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                );
            }
            "procreate" => {
                let hearts = data.hearts_for(&viewer);
                let rel = data.relationship_for(&viewer);
                let now = self.server_ticks.load(Ordering::Relaxed);
                if rel != RelationshipState::MarriedToPlayer {
                    self.send_feedback(
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some("Primero debemos estar casados para formar una familia.".to_owned()),
                        0,
                        false,
                        None,
                        false,
                    );
                    return;
                }
                if hearts < 100 {
                    self.send_feedback(
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some(format!("Necesitamos al menos 100 corazones juntos ({hearts}/100).")),
                        0,
                        false,
                        None,
                        false,
                    );
                    return;
                }
                if data.traits.contains(&Trait::Infertile) {
                    self.send_feedback(
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some("Lo siento... no podemos tener hijos biológicos (rasgo Infértil).".to_owned()),
                        0,
                        false,
                        None,
                        false,
                    );
                    return;
                }
                if data.last_procreate_tick > 0
                    && now.saturating_sub(data.last_procreate_tick) < PROCREATION_COOLDOWN_TICKS
                {
                    let secs = (PROCREATION_COOLDOWN_TICKS
                        - now.saturating_sub(data.last_procreate_tick))
                        / 20;
                    self.send_feedback(
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some(format!("Esperemos un poco antes de tener otro bebé ({secs}s).")),
                        0,
                        false,
                        None,
                        false,
                    );
                    return;
                }

                let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
                let mut rng = Rng64::new(seed);
                let count = if rng.chance(TWIN_BABY_CHANCE) { 2 } else { 1 };
                let v_uuid = villager_uuid_hex(host, entity_id);
                let p_node = FamilyTree::player_node_id(&viewer);
                let v_node = FamilyTree::villager_node_id(&v_uuid);

                let mut pf = self.load_player_family(host, player_uuid);
                let p_gen = pf.ensure_genetics(player_uuid as u64).clone();
                let p_traits = pf.traits.clone();
                let mut given_labels = Vec::new();

                for i in 0..count {
                    let baby_id = self.next_nonce.fetch_add(1, Ordering::Relaxed) + 1;
                    let baby = BabyRecord::conceive(
                        baby_id,
                        p_node.clone(),
                        player_name.clone(),
                        Some(&p_gen),
                        &p_traits,
                        v_node.clone(),
                        data.name.clone(),
                        &data.genetics,
                        &data.traits,
                        now,
                        seed.wrapping_add(i as u64 * 97),
                    );
                    if let Some(stack) = make_item_stack(host, baby.item_id(), 1)
                        && let Some(p) = host.player(player_uuid)
                        && p.give_stack(host, stack).is_ok()
                    {
                        given_labels.push(baby.gender.label_es());
                        pf.babies.push(baby);
                    }
                }

                if given_labels.is_empty() {
                    self.send_feedback(
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some("¡Tu inventario está lleno! Haz espacio para recibir al bebé.".to_owned()),
                        0,
                        false,
                        None,
                        false,
                    );
                    return;
                }

                data.last_procreate_tick = now;
                self.set_villager(host, entity_id, data.clone());
                let total_children = {
                    let tree = self.load_family_tree(host);
                    tree.nodes.get(&p_node).map(|n| n.children.len()).unwrap_or(0) as i32
                        + pf.babies.len() as i32
                };
                self.save_player_family(host, player_uuid, pf);
                self.queue_advancement(
                    player_uuid,
                    PendingAdvancement::Baby {
                        count: given_labels.len() as i32,
                    },
                );
                self.queue_advancement(
                    player_uuid,
                    PendingAdvancement::Family {
                        children: total_children,
                        grandchildren: 0,
                    },
                );
                self.emit_reaction_fx(host, player_uuid, villager_pos, true, false, 15, true, false);
                let speech = if given_labels.len() == 2 {
                    "♥ ¡Son gemelos! Usa /mca name-baby <nombre> y clic derecho cuando crezcan (o /mca grow).".to_owned()
                } else {
                    format!(
                        "♥ ¡Tenemos un bebé ({})! Usa /mca name-baby <nombre> y clic derecho al crecer (o /mca grow).",
                        given_labels[0]
                    )
                };
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                );
            }
            "divorceConfirm" => {
                if data.relationship_for(&viewer) != RelationshipState::MarriedToPlayer {
                    return;
                }
                let has_papers = held_item_id.as_deref() == Some("mca:divorce_papers");
                let penalty = if has_papers { -20 } else { -200 };
                if has_papers
                    && !is_creative
                    && let Some(p) = host.player(player_uuid)
                {
                    let _ = take_player_item(host, p, "mca:divorce_papers", 1);
                }
                if let Some(mem) = data.memories.get_mut(&viewer) {
                    mem.married = false;
                    mem.engaged = false;
                    mem.promised = false;
                    mem.hearts = (mem.hearts + penalty).clamp(-200, 1000);
                }
                data.spouse_uuid = None;
                data.spouse_name = None;
                data.modify_mood(-5);
                self.set_villager(host, entity_id, data.clone());

                let v_uuid = villager_uuid_hex(host, entity_id);
                let mut tree = self.load_family_tree(host);
                tree.record_divorce(
                    &FamilyTree::player_node_id(&viewer),
                    &FamilyTree::villager_node_id(&v_uuid),
                );
                self.save_family_tree(host, tree);

                let mut pf = self.load_player_family(host, player_uuid);
                pf.spouse_id = None;
                pf.spouse_name = None;
                pf.spouse_is_player = false;
                self.save_player_family(host, player_uuid, pf);

                self.emit_reaction_fx(host, player_uuid, villager_pos, false, true, penalty, false, false);
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some("Se acabó nuestro matrimonio... qué tristeza.".to_owned()),
                    penalty,
                    false,
                    None,
                    false,
                );
            }
            "trade" => {
                if data.is_special_trader() {
                    self.open_special_trades(host, player_uuid, entity_id, &data);
                    return;
                }
                if !data.can_trade() {
                    tell_player(
                        host,
                        player_uuid,
                        format!(
                            "<{}> Todavía no tengo profesión para comerciar. Coloca una mesa de trabajo cerca o usa /mca spawn female librarian.",
                            data.name
                        ),
                    );
                    return;
                }
                if let Ok(mut armed) = self.trade_armed.write() {
                    armed.insert(player_uuid, (entity_id, Instant::now()));
                }
                self.release_villager(host, entity_id);
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    None,
                    0,
                    true,
                    None,
                    true,
                );
                tell_player(
                    host,
                    player_uuid,
                    format!(
                        "[MCA] Comercio listo con {} ({}): toca de nuevo al aldeano para abrir sus ofertas.",
                        data.name,
                        data.profession_label_es()
                    ),
                );
            }
            "gift" => {
                let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
                let day_time = day_time_overworld(host);
                let ctx = EvalContext {
                    player_uuid_hex: &viewer,
                    player_name: &player_name,
                    held_item: held_item_id.as_deref(),
                    emeralds_count,
                    day_time,
                };
                let outcome = {
                    let Ok(cat) = self.catalog.read() else {
                        return;
                    };
                    give_gift(&mut data, &ctx, &cat, seed)
                };

                let mut remaining_held = held_item_id.clone();
                if let Some(ref item_to_consume) = outcome.consume_item
                    && !is_creative
                    && let Some(p) = host.player(player_uuid)
                {
                    let _ = take_player_item(host, p, item_to_consume, 1);
                    if let Ok(mut map) = self.active_interactions.write()
                        && let Some(session) = map.get_mut(&player_uuid)
                        && let Some((ref id, ref mut count)) = session.held_item
                        && id == item_to_consume
                    {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            session.held_item = None;
                            remaining_held = None;
                        }
                    }
                }

                self.set_villager(host, entity_id, data.clone());
                self.sync_villager_into_village(host, entity_id, &data, Some(&viewer));
                self.queue_advancement(player_uuid, PendingAdvancement::Generic("root"));
                self.queue_advancement(
                    player_uuid,
                    PendingAdvancement::Hearts {
                        hearts: data.hearts_for(&viewer),
                        increase: outcome.hearts_delta,
                        source: "gift",
                    },
                );

                if outcome.married_now {
                    self.queue_advancement(player_uuid, PendingAdvancement::Generic("marriage"));
                    let v_uuid = villager_uuid_hex(host, entity_id);
                    let p_node = FamilyTree::player_node_id(&viewer);
                    let v_node = FamilyTree::villager_node_id(&v_uuid);
                    let mut tree = self.load_family_tree(host);
                    tree.get_or_create_player(&viewer, &player_name);
                    tree.get_or_create_villager(&v_uuid, &data);
                    tree.record_marriage(
                        &p_node,
                        &v_node,
                        RelationshipState::MarriedToVillager,
                        RelationshipState::MarriedToPlayer,
                    );
                    self.save_family_tree(host, tree);

                    let mut pf = self.load_player_family(host, player_uuid);
                    pf.spouse_id = Some(v_node);
                    pf.spouse_name = Some(data.name.clone());
                    pf.spouse_is_player = false;
                    self.save_player_family(host, player_uuid, pf);

                    broadcast_text(
                        host,
                        format!("[MCA] ♥ ¡{} y {} se han casado! ¡Felicidades!", player_name, data.name),
                    );
                }

                self.emit_reaction_fx(
                    host,
                    player_uuid,
                    villager_pos,
                    outcome.positive_fx,
                    outcome.negative_fx,
                    outcome.hearts_delta,
                    outcome.married_now,
                    outcome.engaged_now,
                );

                let delta_str = if outcome.hearts_delta > 0 {
                    format!(" (+{}♥)", outcome.hearts_delta)
                } else if outcome.hearts_delta < 0 {
                    format!(" ({}♥)", outcome.hearts_delta)
                } else {
                    String::new()
                };
                tell_player(
                    host,
                    player_uuid,
                    format!("<{}> {}{}", data.name, outcome.speech, delta_str),
                );
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    remaining_held,
                    Some(format!("{}{}", outcome.speech, delta_str)),
                    outcome.hearts_delta,
                    outcome.accepted,
                    outcome.analysis,
                    false,
                );
            }
            "inventory" => {
                if let Ok(mut q) = self.pending_inv_opens.lock() {
                    q.push((player_uuid, entity_id));
                }
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    None,
                    0,
                    true,
                    None,
                    true,
                );
            }
            "guard" => {
                data.is_guard = !data.is_guard;
                if data.is_guard {
                    data.chore = Chore::None;
                    data.chore_owner = None;
                }
                self.set_villager(host, entity_id, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                self.clear_nav_target(host, entity_id);
                let speech = if data.is_guard {
                    "¡A tus órdenes! Vigilaré la aldea y atacaré a los monstruos cercanos.".to_owned()
                } else {
                    "Dejaré de hacer guardia por ahora.".to_owned()
                };
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                );
            }
            cmd if cmd.starts_with("chore.") => {
                let chore = Chore::by_command(cmd.strip_prefix("chore.").unwrap_or("none"))
                    .unwrap_or(Chore::None);
                if chore != Chore::None && inv_find_chore_tool(&data.inventory, chore).is_none() {
                    let speech = format!(
                        "{} (Abre mi Inventario para entregarme la herramienta).",
                        chore.missing_tool_es()
                    );
                    self.send_feedback(
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some(speech),
                        0,
                        false,
                        None,
                        false,
                    );
                    return;
                }
                data.chore = chore;
                data.chore_owner = if chore == Chore::None {
                    None
                } else {
                    Some(viewer.clone())
                };
                if chore != Chore::None {
                    data.move_state = MoveState::Move;
                    data.follow_player = None;
                    self.queue_advancement(player_uuid, PendingAdvancement::Generic("chores"));
                }
                self.set_villager(host, entity_id, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                self.clear_nav_target(host, entity_id);
                let speech = if chore == Chore::None {
                    "He dejado mi tarea actual.".to_owned()
                } else {
                    format!(
                        "¡En marcha! Empezaré a {} y guardaré todo en mi inventario.",
                        chore.label_es().to_lowercase()
                    )
                };
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                );
            }
            "edit.hair_next"
            | "edit.hair_color"
            | "edit.clothing_next"
            | "edit.eye_next"
            | "edit.gender"
            | "edit.personality"
            | "edit.age"
            | "edit.profession"
            | "edit.randomize" => {
                let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
                let mut rng = Rng64::new(seed);
                let speech: String = match command {
                    "edit.hair_next" => {
                        if let Ok(cat) = self.catalog.read() {
                            let pick_opt = |pool: &[String], prob: f32, r: &mut Rng64| {
                                if pool.is_empty() || !r.chance(prob) {
                                    None
                                } else {
                                    Some(pool[r.range_usize(pool.len())].clone())
                                }
                            };
                            data.appearance.hair_base = pick_opt(&cat.hair_layers.base, 1.0, &mut rng);
                            data.appearance.hair_back = pick_opt(&cat.hair_layers.back, 0.75, &mut rng);
                            data.appearance.hair_front = pick_opt(&cat.hair_layers.front, 0.85, &mut rng);
                            data.appearance.hair_bangs = pick_opt(&cat.hair_layers.bangs, 0.80, &mut rng);
                            data.appearance.hair_extra = pick_opt(&cat.hair_layers.extra, 0.25, &mut rng);
                        }
                        "¡Nuevo peinado aplicado!".to_owned()
                    }
                    "edit.hair_color" => {
                        data.genetics.eumelanin = rng.next_f32();
                        data.genetics.pheomelanin = rng.next_f32();
                        "¡Nuevo color de pelo aplicado!".to_owned()
                    }
                    "edit.clothing_next" => {
                        if let Ok(cat) = self.catalog.read() {
                            data.appearance.clothing =
                                cat.pick_clothing(data.gender, &data.profession, &mut rng);
                        }
                        "¡Nueva ropa aplicada!".to_owned()
                    }
                    "edit.eye_next" => {
                        data.appearance.eye_style = (data.appearance.eye_style + 1) % 11;
                        "¡Nuevo estilo de ojos aplicado!".to_owned()
                    }
                    "edit.gender" => {
                        data.gender = match data.gender {
                            Gender::Male => Gender::Female,
                            Gender::Female => Gender::Male,
                        };
                        if let Ok(cat) = self.catalog.read() {
                            data.appearance.clothing =
                                cat.pick_clothing(data.gender, &data.profession, &mut rng);
                        }
                        format!("Género cambiado a {}.", data.gender.label_es())
                    }
                    "edit.personality" => {
                        let idx = Personality::ALL
                            .iter()
                            .position(|&p| p == data.personality)
                            .unwrap_or(0);
                        data.personality = Personality::ALL[(idx + 1) % Personality::ALL.len()];
                        format!("Personalidad cambiada a {}.", data.personality.label_es())
                    }
                    "edit.age" => {
                        data.age_stage = data.age_stage.next();
                        format!("Etapa de edad: {}.", data.age_stage.label_es())
                    }
                    "edit.profession" => {
                        let next_p = next_editor_profession(&data.profession);
                        data.profession = next_p.to_owned();
                        if let Ok(cat) = self.catalog.read() {
                            data.appearance.clothing =
                                cat.pick_clothing(data.gender, &data.profession, &mut rng);
                        }
                        format!("Profesión: {}.", data.profession_label_es())
                    }
                    _ => {
                        if let Ok(cat) = self.catalog.read() {
                            let fresh = VillagerData::generate_in_world(
                                seed,
                                data.gender,
                                &data.profession,
                                &cat,
                                None,
                                villager_pos[1],
                            );
                            data.name = fresh.name;
                            data.genetics = fresh.genetics;
                            data.appearance = fresh.appearance;
                            data.personality = fresh.personality;
                            data.traits = fresh.traits;
                            apply_visible_name(host, entity_id, &data.name);
                        }
                        format!("Aldeano aleatorizado: {}.", data.name)
                    }
                };
                self.set_villager(host, entity_id, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                self.broadcast_villager_snapshot(host, entity_id, &data);
                self.send_feedback(
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                );
            }
            _ => {}
        }
    }

    fn tell_family_summary(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        focus_id: &str,
        fallback_name: &str,
    ) {
        let tree = self.load_family_tree(host);
        let sum = tree.summarize(focus_id, fallback_name);
        tell_player(host, player_uuid, format!("=== Árbol familiar de {} ===", sum.focus_name));
        tell_player(
            host,
            player_uuid,
            format!(
                "  Padres: {} y {}",
                sum.father_name.as_deref().unwrap_or("Desconocido"),
                sum.mother_name.as_deref().unwrap_or("Desconocido")
            ),
        );
        tell_player(
            host,
            player_uuid,
            format!("  Cónyuge: {}", sum.spouse_name.as_deref().unwrap_or("Soltero/a")),
        );
        tell_player(
            host,
            player_uuid,
            format!(
                "  Hijos: {}",
                if sum.children.is_empty() {
                    "Ninguno".to_owned()
                } else {
                    sum.children.join(", ")
                }
            ),
        );
        if !sum.siblings.is_empty() {
            tell_player(host, player_uuid, format!("  Hermanos: {}", sum.siblings.join(", ")));
        }
    }

    fn tell_village_full_report(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        bp: &BlueprintSummary,
    ) {
        tell_player(
            host,
            player_uuid,
            format!(
                "=== Aldea: {} ({}, {}, {}) ===",
                bp.village_name, bp.center[0], bp.center[1], bp.center[2]
            ),
        );
        tell_player(
            host,
            player_uuid,
            format!(
                "  Rango: {} | Reputación: {} | Población: {}/{} camas | Impuestos: {}% ({} esm. pendientes)",
                bp.rank.label_es(),
                bp.reputation,
                bp.population,
                bp.max_population,
                bp.tax_percent,
                bp.pending_tax_emeralds
            ),
        );
        if bp.buildings.is_empty() {
            tell_player(host, player_uuid, "  Edificios: ninguno aún (pulsa 'Escanear aqui').");
        } else {
            let names: Vec<String> = bp
                .buildings
                .iter()
                .map(|(name, _, beds, _)| format!("{name} ({beds}c)"))
                .collect();
            tell_player(host, player_uuid, format!("  Edificios: {}", names.join(", ")));
        }
    }

    fn handle_blueprint_action(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        action: &str,
        report_only: bool,
    ) {
        let player_pos = host
            .player(player_uuid)
            .and_then(|p| p.entity().position(host))
            .unwrap_or([0.0, 64.0, 0.0]);
        let bpos = [
            player_pos[0].floor() as i32,
            player_pos[1].floor() as i32,
            player_pos[2].floor() as i32,
        ];
        let viewer = uuid_hex(player_uuid);
        let seed = self.next_seed(player_uuid as u64);
        let now = self.server_ticks.load(Ordering::Relaxed);

        let mut vm = self.load_village_manager(host);
        let village = vm.get_or_create_near(bpos, seed);
        self.sync_loaded_villagers_into_village(host, village);
        let adv = self.load_player_family(host, player_uuid).completed_advancements;
        let rank = {
            let Ok(cat) = self.catalog.read() else {
                return;
            };
            village.rank_for(&viewer, &cat.rank_tasks, &adv)
        };
        self.queue_advancement(player_uuid, PendingAdvancement::Generic("root"));
        self.queue_rank_advancements(player_uuid, rank);

        let mut notice: Option<String> = None;
        match action {
            "scan" => {
                if let Some(level) = host.level(OVERWORLD) {
                    let scanned = {
                        let Ok(cat) = self.catalog.read() else {
                            return;
                        };
                        scan_building_around(host, level, bpos, &cat)
                    };
                    match scanned {
                        Ok((btype, beds, room_center)) => {
                            let (_, created) = village.upsert_building(&btype, room_center, beds);
                            let verb = if created { "registrado" } else { "actualizado" };
                            notice = Some(format!(
                                "Edificio {verb}: {} ({beds} camas).",
                                building_label_es(&btype.name)
                            ));
                        }
                        Err(reason) => {
                            notice = Some(reason.to_owned());
                        }
                    }
                }
            }
            "tax_down" => {
                if rank.is_at_least(Rank::Merchant) {
                    village.taxes = (village.taxes - 0.1).clamp(0.0, 1.0);
                    notice = Some(format!(
                        "Impuestos ajustados al {}%.",
                        (village.taxes * 100.0).round() as u8
                    ));
                } else {
                    notice = Some("Necesitas rango Comerciante para ajustar impuestos.".to_owned());
                }
            }
            "tax_up" => {
                if rank.is_at_least(Rank::Merchant) {
                    village.taxes = (village.taxes + 0.1).clamp(0.0, 1.0);
                    notice = Some(format!(
                        "Impuestos ajustados al {}%.",
                        (village.taxes * 100.0).round() as u8
                    ));
                } else {
                    notice = Some("Necesitas rango Comerciante para ajustar impuestos.".to_owned());
                }
            }
            "collect" => {
                if village.pending_tax_emeralds == 0 {
                    if village.has_building("storage") && village.population() > 0 {
                        let res = village.run_tax_season(seed ^ now);
                        village.last_tax_tick = now;
                        tell_player(host, player_uuid, res.message_es);
                    } else {
                        notice = Some(
                            "Sin impuestos pendientes (necesitas edificio Almacén y residentes)."
                                .to_owned(),
                        );
                    }
                }
                if village.pending_tax_emeralds > 0 {
                    let qty = village.pending_tax_emeralds.min(64);
                    if let Some(stack) = make_item_stack(host, "minecraft:emerald", qty)
                        && let Some(p) = host.player(player_uuid)
                        && p.give_stack(host, stack).is_ok()
                    {
                        village.pending_tax_emeralds -= qty;
                        notice = Some(format!("Cobradas {qty} esmeraldas de impuestos."));
                    } else {
                        notice = Some("Tu inventario está lleno para cobrar esmeraldas.".to_owned());
                    }
                }
            }
            _ => {}
        }

        let summary = {
            let Ok(cat) = self.catalog.read() else {
                return;
            };
            build_blueprint_summary(village, &viewer, &cat.rank_tasks, &adv)
        };
        self.save_village_manager(host, vm);

        if let Some(ref msg) = notice {
            tell_player(host, player_uuid, format!("[MCA] {msg}"));
        }
        if report_only {
            self.tell_village_full_report(host, player_uuid, &summary);
        } else {
            self.push_s2c(ServerToClient::BlueprintView { summary, notice });
        }
    }

    fn open_destiny_for(&self, host: &mut dyn ServerHost, player_uuid: u128) {
        let Some(p) = host.player(player_uuid) else {
            return;
        };
        let player_name = p.name(host).unwrap_or("Jugador").to_owned();
        let pf = self.load_player_family(host, player_uuid);
        let vm = self.load_village_manager(host);
        let village_name = vm.villages.values().next().map(|v| v.name.clone());
        self.push_s2c(ServerToClient::OpenDestiny {
            player_name,
            gender: pf.destiny_gender,
            village_name,
        });
    }

    fn apply_destiny_choice(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        gender: Gender,
        destination: &str,
    ) {
        let Some(player) = host.player(player_uuid) else {
            return;
        };
        let player_name = player.name(host).unwrap_or("Jugador").to_owned();
        let mut pf = self.load_player_family(host, player_uuid);
        let already_chosen = pf.destiny_chosen;
        pf.destiny_chosen = true;
        pf.destiny_gender = gender;
        if !already_chosen {
            pf.destiny_origin = Some(destination.to_owned());
        }
        self.save_player_family(host, player_uuid, pf);

        let mut tree = self.load_family_tree(host);
        let p_node = tree.get_or_create_player(&uuid_hex(player_uuid), &player_name);
        p_node.gender = gender;
        self.save_family_tree(host, tree);

        if already_chosen {
            tell_player(
                host,
                player_uuid,
                "[MCA] Género actualizado. Tu destino inicial ya fue elegido previamente.",
            );
            return;
        }

        match destination {
            "village" => {
                let vm = self.load_village_manager(host);
                if let Some(v) = vm.villages.values().next() {
                    let _ = player.entity().teleport_to(
                        host,
                        [v.center[0] as f64 + 0.5, (v.center[1] + 2) as f64, v.center[2] as f64 + 0.5],
                        None,
                    );
                    tell_player(
                        host,
                        player_uuid,
                        format!("[MCA] Destino elegido: comienzas tu historia en la aldea {}.", v.name),
                    );
                } else {
                    tell_player(
                        host,
                        player_uuid,
                        "[MCA] Destino guardado. Aún no hay aldeas registradas para teletransportarte.",
                    );
                }
            }
            "cabin" => {
                for (item, cnt) in [
                    ("minecraft:wooden_axe", 1),
                    ("minecraft:bread", 6),
                    ("minecraft:torch", 8),
                ] {
                    if let Some(stack) = make_item_stack(host, item, cnt) {
                        let _ = player.give_stack(host, stack);
                    }
                }
                tell_player(
                    host,
                    player_uuid,
                    "[MCA] Destino elegido: Explorador. Recibiste hacha, antorchas y pan para fundar tu hogar.",
                );
            }
            _ => {
                tell_player(
                    host,
                    player_uuid,
                    "[MCA] Destino elegido: comienzas tu aventura aquí mismo.",
                );
            }
        }
    }

    fn handle_c2s(&self, host: &mut dyn ServerHost, player_uuid: u128, msg: ClientToServer) {
        let player_uuid = if player_uuid != 0 {
            player_uuid
        } else {
            host.players()
                .server_players()
                .first()
                .map(|p| p.uuid())
                .unwrap_or(0)
        };
        if player_uuid == 0 {
            return;
        }
        match msg {
            ClientToServer::HelloAck { .. } => {}
            ClientToServer::Pong { nonce, client_version, .. } => {
                tell_player(
                    host,
                    player_uuid,
                    format!("[MCA] Pong #{nonce} recibido del cliente local v{client_version}."),
                );
            }
            ClientToServer::CloseInteract { entity_id } => {
                if let Ok(mut map) = self.active_interactions.write() {
                    map.remove(&player_uuid);
                }
                self.release_villager(host, entity_id);
            }
            ClientToServer::DialogueInit { entity_id } => {
                self.handle_dialogue_step(host, player_uuid, entity_id, None);
            }
            ClientToServer::DialogueAnswer {
                entity_id,
                question_id,
                answer_id,
            } => {
                self.handle_dialogue_step(
                    host,
                    player_uuid,
                    entity_id,
                    Some((&question_id, &answer_id)),
                );
            }
            ClientToServer::VillagerCommand { entity_id, command } => {
                self.handle_villager_command(host, player_uuid, entity_id, &command);
            }
            ClientToServer::RequestFamilyTree { entity_id } => {
                let v_uuid = villager_uuid_hex(host, entity_id);
                let focus_id = FamilyTree::villager_node_id(&v_uuid);
                let fallback = self
                    .get_villager(host, entity_id)
                    .map(|d| d.name)
                    .unwrap_or_else(|| "Aldeano".to_owned());
                let tree = self.load_family_tree(host);
                let summary = tree.summarize(&focus_id, &fallback);
                self.push_s2c(ServerToClient::FamilyTreeView { entity_id, summary });
            }
            ClientToServer::BlueprintAction { action } => {
                self.handle_blueprint_action(host, player_uuid, &action, false);
            }
            ClientToServer::SelectDestiny { gender, destination } => {
                self.apply_destiny_choice(host, player_uuid, gender, &destination);
            }
            ClientToServer::ExecuteSpecialTrade { entity_id, offer_id } => {
                self.execute_special_trade(host, player_uuid, entity_id, &offer_id);
            }
            ClientToServer::TrackerSelect { entity_id, mode } => {
                self.handle_tracker_select(host, player_uuid, entity_id, &mode);
            }
        }
    }

    // ---- Bloque P1: Matchmaker's Ring, Metamorphosis, Tracker/Whistle & Special Trades ----

    fn handle_matchmakers_ring(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        entity_id: u32,
        is_creative: bool,
    ) {
        let player_uuid = player.uuid();
        if !is_creative && count_player_item(host, player, "mca:matchmakers_ring") < 2 {
            tell_player(
                host,
                player_uuid,
                "[MCA] Necesitas al menos 2 Anillos de Casamentero para casar a dos aldeanos.",
            );
            return;
        }
        let Some(mut v1) = self.get_villager(host, entity_id) else {
            return;
        };
        if v1.spouse_uuid.is_some() || v1.age_stage != AgeStage::Adult {
            tell_player(
                host,
                player_uuid,
                format!("[MCA] {} ya está casado/a o aún no es adulto.", v1.name),
            );
            return;
        }
        let Some(pos1) = host.entity(entity_id).and_then(|e| e.position(host)) else {
            return;
        };
        let v1_uuid = villager_uuid_hex(host, entity_id);
        let v1_node = FamilyTree::villager_node_id(&v1_uuid);
        let tree_ro = self.load_family_tree(host);

        let loaded: Vec<u32> = self
            .loaded_villagers
            .read()
            .ok()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let mut best: Option<(u32, VillagerData, f64)> = None;
        for cand_id in loaded {
            if cand_id == entity_id {
                continue;
            }
            let Some(pos2) = host.entity(cand_id).and_then(|e| e.position(host)) else {
                continue;
            };
            let d2 = dist_sq(pos1, pos2);
            if d2 > 25.0 {
                continue;
            }
            let Some(v2) = self.get_villager(host, cand_id) else {
                continue;
            };
            if v2.spouse_uuid.is_some() || v2.age_stage != AgeStage::Adult {
                continue;
            }
            let v2_uuid = villager_uuid_hex(host, cand_id);
            let v2_node = FamilyTree::villager_node_id(&v2_uuid);
            let is_relative = tree_ro.nodes.get(&v1_node).is_some_and(|n| {
                n.father.as_deref() == Some(v2_node.as_str())
                    || n.mother.as_deref() == Some(v2_node.as_str())
                    || n.children.iter().any(|c| c == &v2_node)
            });
            if is_relative {
                continue;
            }
            if best.as_ref().is_none_or(|(_, _, bd)| d2 < *bd) {
                best = Some((cand_id, v2, d2));
            }
        }

        let Some((partner_id, mut v2, _)) = best else {
            tell_player(
                host,
                player_uuid,
                "[MCA] No hay ningún otro aldeano adulto y soltero a menos de 5 bloques.",
            );
            return;
        };

        let v2_uuid = villager_uuid_hex(host, partner_id);
        let v2_node = FamilyTree::villager_node_id(&v2_uuid);
        v1.spouse_uuid = Some(v2_uuid.clone());
        v1.spouse_name = Some(v2.name.clone());
        v2.spouse_uuid = Some(v1_uuid.clone());
        v2.spouse_name = Some(v1.name.clone());

        self.set_villager(host, entity_id, v1.clone());
        self.set_villager(host, partner_id, v2.clone());
        self.broadcast_villager_snapshot(host, entity_id, &v1);
        self.broadcast_villager_snapshot(host, partner_id, &v2);

        let mut tree = self.load_family_tree(host);
        tree.get_or_create_villager(&v1_uuid, &v1);
        tree.get_or_create_villager(&v2_uuid, &v2);
        tree.record_marriage(
            &v1_node,
            &v2_node,
            RelationshipState::MarriedToVillager,
            RelationshipState::MarriedToVillager,
        );
        self.save_family_tree(host, tree);

        if !is_creative {
            let _ = take_player_item(host, player, "mca:matchmakers_ring", 2);
        }
        self.emit_reaction_fx(host, player_uuid, pos1, true, false, 15, true, false);
        broadcast_text(
            host,
            format!("[MCA] 💍 ¡{} y {} se han casado gracias al Anillo de Casamentero!", v1.name, v2.name),
        );
    }

    fn apply_metamorphosis_villager(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        entity_id: u32,
        target_gender: Gender,
        item_id: &str,
        is_creative: bool,
    ) {
        let Some(mut data) = self.get_villager(host, entity_id) else {
            return;
        };
        let seed = self.next_seed(player.uuid() as u64 ^ entity_id as u64);
        let mut rng = Rng64::new(seed);
        data.gender = target_gender;
        if let Ok(cat) = self.catalog.read() {
            data.appearance.clothing = cat.pick_clothing(data.gender, &data.profession, &mut rng);
        }
        self.set_villager(host, entity_id, data.clone());
        self.broadcast_villager_snapshot(host, entity_id, &data);

        let v_uuid = villager_uuid_hex(host, entity_id);
        let mut tree = self.load_family_tree(host);
        let node = tree.get_or_create_villager(&v_uuid, &data);
        node.gender = target_gender;
        self.save_family_tree(host, tree);

        if !is_creative {
            let _ = take_player_item(host, player, item_id, 1);
        }
        let _ = player.play_sound(
            host,
            "minecraft:entity.zombie_villager.converted",
            SoundSource::Neutral,
            1.0,
            1.0,
        );
        tell_player(
            host,
            player.uuid(),
            format!(
                "[MCA] ✨ Poción de metamorfosis: {} ahora es {}.",
                data.name,
                target_gender.label_es()
            ),
        );
    }

    fn open_tracker_screen(&self, host: &mut dyn ServerHost, player_uuid: u128, mode: &str) {
        let ppos = host
            .player(player_uuid)
            .and_then(|p| p.entity().position(host))
            .unwrap_or([0.0, 64.0, 0.0]);
        let viewer = uuid_hex(player_uuid);
        let pnode = FamilyTree::player_node_id(&viewer);
        let loaded: Vec<u32> = self
            .loaded_villagers
            .read()
            .ok()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let mut entries = Vec::new();
        for eid in loaded {
            let Some(vpos) = host.entity(eid).and_then(|e| e.position(host)) else {
                continue;
            };
            let Some(data) = self.get_villager(host, eid) else {
                continue;
            };
            let rel = data.relationship_for(&viewer);
            let is_child = data.father_id.as_deref() == Some(pnode.as_str())
                || data.mother_id.as_deref() == Some(pnode.as_str());
            let is_following = data.move_state == MoveState::Follow
                && data.follow_player.as_deref() == Some(viewer.as_str());
            if mode == "whistle"
                && rel != RelationshipState::MarriedToPlayer
                && !is_child
                && !is_following
            {
                continue;
            }
            let relation_es = if rel == RelationshipState::MarriedToPlayer {
                "Cónyuge"
            } else if is_child {
                "Hijo/a"
            } else if is_following {
                "Siguiendo"
            } else {
                "Aldeano"
            };
            let distance = dist_sq(ppos, vpos).sqrt().round() as u32;
            entries.push(TrackedVillagerEntry {
                entity_id: eid,
                name: data.name.clone(),
                profession: data.profession_label_es().to_owned(),
                pos: [
                    vpos[0].floor() as i32,
                    vpos[1].floor() as i32,
                    vpos[2].floor() as i32,
                ],
                distance,
                direction_es: cardinal_direction_es(ppos, vpos).to_owned(),
                relation_es: relation_es.to_owned(),
            });
        }
        entries.sort_by_key(|e| e.distance);
        self.push_s2c(ServerToClient::OpenTracker {
            mode: mode.to_owned(),
            entries,
        });
    }

    fn handle_tracker_select(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        entity_id: u32,
        mode: &str,
    ) {
        let Some(player) = host.player(player_uuid) else {
            return;
        };
        let ppos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
        let Some(ent) = host.entity(entity_id) else {
            tell_player(host, player_uuid, "[MCA] Ese aldeano ya no está cargado.");
            return;
        };
        let vname = self
            .get_villager(host, entity_id)
            .map(|d| d.name)
            .unwrap_or_else(|| "Aldeano".to_owned());

        if mode == "whistle" {
            let dest = [ppos[0] + 1.5, ppos[1], ppos[2] + 1.5];
            let _ = ent.teleport_to(host, dest, None);
            let _ = player.play_sound(
                host,
                "minecraft:entity.experience_orb.pickup",
                SoundSource::Neutral,
                1.0,
                1.6,
            );
            tell_player(host, player_uuid, format!("[MCA] Silbato: ¡{vname} acudió a tu lado!"));
        } else if let Some(vpos) = ent.position(host) {
            let dist = dist_sq(ppos, vpos).sqrt().round() as u32;
            let dir = cardinal_direction_es(ppos, vpos);
            let _ = player.play_sound(
                host,
                "minecraft:block.note_block.chime",
                SoundSource::Players,
                1.0,
                1.2,
            );
            tell_player(
                host,
                player_uuid,
                format!(
                    "[MCA] 🧭 {vname} está a {dist} bloques al {dir} en ({}, {}, {}).",
                    vpos[0].floor() as i32,
                    vpos[1].floor() as i32,
                    vpos[2].floor() as i32
                ),
            );
        }
    }

    fn open_special_trades(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        entity_id: u32,
        data: &VillagerData,
    ) {
        let offers = self
            .catalog
            .read()
            .ok()
            .map(|cat| cat.special_trades_for(&data.profession).to_vec())
            .unwrap_or_default();
        if offers.is_empty() {
            tell_player(
                host,
                player_uuid,
                format!("[MCA] {} no tiene ofertas disponibles en este momento.", data.name),
            );
            return;
        }
        self.push_s2c(ServerToClient::OpenSpecialTrades {
            entity_id,
            villager_name: data.name.clone(),
            profession_label: data.profession_label_es().to_owned(),
            offers,
        });
    }

    fn execute_special_trade(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: u128,
        entity_id: u32,
        offer_id: &str,
    ) {
        let Some(player) = host.player(player_uuid) else {
            return;
        };
        let is_creative = player.is_creative(host).unwrap_or(false);
        let Some(data) = self.get_villager(host, entity_id) else {
            return;
        };
        let offer = self
            .catalog
            .read()
            .ok()
            .and_then(|cat| {
                cat.special_trades_for(&data.profession)
                    .iter()
                    .find(|o| o.id == offer_id)
                    .cloned()
            });
        let Some(offer) = offer else {
            return;
        };

        if !is_creative {
            if count_player_item(host, player, &offer.wants_item) < offer.wants_count {
                tell_player(
                    host,
                    player_uuid,
                    format!(
                        "[MCA] Necesitas {}x {} para este intercambio.",
                        offer.wants_count, offer.wants_item
                    ),
                );
                return;
            }
            let _ = take_player_item(host, player, &offer.wants_item, offer.wants_count);
        }
        if let Some(stack) = make_item_stack(host, &offer.gives_item, offer.gives_count) {
            let _ = player.give_stack(host, stack);
        }
        let _ = player.play_sound(
            host,
            "minecraft:entity.villager.yes",
            SoundSource::Neutral,
            1.0,
            1.0,
        );
        tell_player(
            host,
            player_uuid,
            format!(
                "[MCA] Intercambio completado con {}: recibiste {}x {}.",
                data.name, offer.gives_count, offer.gives_item
            ),
        );
    }

    // ---- Main Server Tick ----

    pub fn on_server_tick_end(&self, host: &mut dyn ServerHost) {
        let now = self.server_ticks.fetch_add(1, Ordering::Relaxed) + 1;

        // 0. Drenar mensajes C2S del puente local Un Jugador
        let incoming: Vec<(u128, ClientToServer)> = self
            .local_c2s_queue
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (pu, msg) in incoming {
            self.handle_c2s(host, pu, msg);
        }

        // 1. Disparar logros oficiales MCA y lápidas recién colocadas
        self.flush_pending_advancements(host);
        self.flush_pending_tombstones(host);

        // 2. Abrir inventarios de aldeano diferidos (cofre 3 filas editable!)
        let inv_reqs: Vec<(u128, u32)> = self
            .pending_inv_opens
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (pu, eid) in inv_reqs {
            let Some(data) = self.get_villager(host, eid) else {
                continue;
            };
            let Some(p) = host.player(pu) else {
                continue;
            };
            let title = format!("Inventario de {}", data.name);
            let items = build_villager_inventory_items(host, &data);
            if let Ok(menu) = p.open_chest_menu(host, 3, Text::literal(title), items, MenuReplace::CloseFirst)
                && let Ok(mut map) = self.active_inv_menus.write()
            {
                map.insert(pu, ActiveInventoryMenu { entity_id: eid, menu });
            }
        }

        // 3. Abrir BlueprintScreen / Civil Registry diferidos
        let bp_reqs: Vec<(u128, bool)> = self
            .pending_bp_opens
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (pu, is_bp) in bp_reqs {
            self.handle_blueprint_action(host, pu, "open", !is_bp);
        }

        // 4. Abrir DestinyScreen diferido en el primer ingreso
        let ready_destiny: Vec<u128> = {
            if let Ok(mut q) = self.pending_destiny_opens.lock() {
                if q.is_empty() {
                    Vec::new()
                } else {
                    let mut due = Vec::new();
                    q.retain(|&(pu, at)| {
                        if now >= at {
                            due.push(pu);
                            false
                        } else {
                            true
                        }
                    });
                    due
                }
            } else {
                Vec::new()
            }
        };
        for pu in ready_destiny {
            self.open_destiny_for(host, pu);
        }

        // 5. Temporada automática de impuestos
        if now % 200 == 0 {
            let mut vm = self.load_village_manager(host);
            let mut changed = false;
            let mut announcements = Vec::new();
            for village in vm.villages.values_mut() {
                if village.has_building("storage")
                    && village.population() > 0
                    && now.saturating_sub(village.last_tax_tick) >= TAX_SEASON_TICKS
                {
                    let res = village.run_tax_season(self.next_seed(now ^ village.id as u64));
                    village.last_tax_tick = now;
                    changed = true;
                    announcements.push(res.message_es);
                }
            }
            if changed {
                self.save_village_manager(host, vm);
                for msg in announcements {
                    broadcast_text(host, msg);
                }
            }
        }

        // 6. Resurrecciones en lápidas (500 ticks)
        {
            let mut gm = self.load_graveyard_manager(host);
            if gm.graves.values().any(|g| g.is_resurrecting()) {
                let events = gm.tick_resurrections(now);
                self.save_graveyard_manager(host, gm);
                for ev in events {
                    match ev {
                        ResurrectionTickEvent::Bell { pos, cure } => {
                            let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];
                            if let Some(lvl) = host.level(OVERWORLD) {
                                let snd = if cure {
                                    "minecraft:block.bell.use"
                                } else {
                                    "minecraft:entity.polar_bear.ambient"
                                };
                                let _ = lvl.play_sound(host, snd, at, SoundSource::Blocks, 1.0, 1.0, None);
                                self.send_mca_particles(
                                    host,
                                    lvl,
                                    if cure {
                                        "minecraft:happy_villager"
                                    } else {
                                        "minecraft:angry_villager"
                                    },
                                    at,
                                    [0.35, 0.5, 0.35],
                                    0.02,
                                    6,
                                );
                            }
                        }
                        ResurrectionTickEvent::Lightning { pos } => {
                            summon_lightning(
                                host,
                                [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                            );
                        }
                        ResurrectionTickEvent::Completed { pos, villager, cure } => {
                            let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.6, pos[2] as f64 + 0.5];
                            summon_lightning(
                                host,
                                [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                            );
                            if let Some(lvl) = host.level(OVERWORLD)
                                && let Some(ent) =
                                    lvl.spawn_mob(host, "minecraft:villager", at, SpawnReason::Event)
                            {
                                let eid = ent.id();
                                self.set_villager(host, eid, villager.clone());
                                apply_visible_name(host, eid, &villager.name);
                                self.sync_tracking_sets(eid, &villager);
                                self.sync_villager_into_village(host, eid, &villager, None);
                                self.broadcast_villager_snapshot(host, eid, &villager);
                            }
                            let msg = if cure {
                                format!(
                                    "[MCA] ✨ ¡{} ha resucitado lleno de vida en ({}, {}, {})!",
                                    villager.name, pos[0], pos[1], pos[2]
                                )
                            } else {
                                format!(
                                    "[MCA] 💀 ¡{} ha regresado de entre los muertos en ({}, {}, {})!",
                                    villager.name, pos[0], pos[1], pos[2]
                                )
                            };
                            broadcast_text(host, msg);
                        }
                    }
                }
            }
        }

        // 7. Rituales de invocación de La Parca (100 ticks)
        {
            let mut gm = self.load_graveyard_manager(host);
            if !gm.active_rituals.is_empty()
                && let Some(lvl) = host.level(OVERWORLD)
            {
                let mut to_spawn = Vec::new();
                let mut lightnings = Vec::new();
                gm.active_rituals.retain_mut(|r| {
                    if block_id_at(host, lvl, r.fire_pos) != "mca:infernal_flame" {
                        return false;
                    }
                    r.ticks_remaining = r.ticks_remaining.saturating_sub(1);
                    if r.ticks_remaining % 20 == 0 {
                        lightnings.push(r.spawn_pos);
                    }
                    if r.ticks_remaining == 0 {
                        to_spawn.push(r.spawn_pos);
                        false
                    } else {
                        true
                    }
                });
                self.save_graveyard_manager(host, gm);
                for lp in lightnings {
                    summon_lightning(
                        host,
                        [lp[0] as f64 + 0.5, lp[1] as f64, lp[2] as f64 + 0.5],
                    );
                }
                for sp in to_spawn {
                    let pos = [sp[0] as f64 + 0.5, sp[1] as f64, sp[2] as f64 + 0.5];
                    if let Some(ent) = lvl.spawn_mob(host, "mca:grim_reaper", pos, SpawnReason::Event) {
                        let rid = ent.id();
                        apply_visible_name(host, rid, "La Parca");
                        if let Some(living) = host.living(ent) {
                            let _ = living.set_health(host, 20.0);
                        }
                        if let Ok(mut reapers) = self.active_reapers.write() {
                            let mut st = ReaperCombatState::default();
                            st.last_pos = pos;
                            reapers.insert(rid, st);
                        }
                        let _ = lvl.play_sound(
                            host,
                            "mca:reaper.summon",
                            pos,
                            SoundSource::Hostile,
                            1.0,
                            1.0,
                            None,
                        );
                        broadcast_text(host, "[MCA] ☠ ¡La Parca (Grim Reaper) ha aparecido!");
                    }
                }
            }
        }

        // 8. IA 1:1 y Boss Bar púrpura de La Parca (300 HP virtuales)
        let reaper_ids: Vec<u32> = self
            .active_reapers
            .read()
            .ok()
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default();
        if !reaper_ids.is_empty() {
            let players = host.players().server_players();
            let mut active_viewers: Vec<PlayerRef> = Vec::new();
            let mut primary_hp: Option<i32> = None;
            let mut dead_reapers: Vec<(u32, [f64; 3])> = Vec::new();

            for rid in reaper_ids {
                let Some(r_ent) = host.entity(rid) else {
                    dead_reapers.push((rid, [0.0, 64.0, 0.0]));
                    continue;
                };
                let Some(rpos) = r_ent.position(host) else {
                    dead_reapers.push((rid, [0.0, 64.0, 0.0]));
                    continue;
                };
                let Some(r_living) = host.living(r_ent) else {
                    dead_reapers.push((rid, rpos));
                    continue;
                };
                let Some(cur_ent_hp) = r_living.health(host) else {
                    dead_reapers.push((rid, rpos));
                    continue;
                };

                let mut rc = self
                    .active_reapers
                    .read()
                    .ok()
                    .and_then(|m| m.get(&rid).cloned())
                    .unwrap_or_default();
                rc.last_pos = rpos;
                rc.tick_count = rc.tick_count.saturating_add(1);

                let dmg_taken = (rc.last_entity_hp - cur_ent_hp).max(0.0);
                if dmg_taken > 0.0 {
                    let dealt = rc.apply_damage(dmg_taken);
                    if dealt == 0.0
                        && rc.state == ReaperAttackState::Block
                        && let Some(lvl) = host.level(OVERWORLD)
                    {
                        let _ = lvl.play_sound(
                            host,
                            "mca:reaper.block",
                            rpos,
                            SoundSource::Hostile,
                            1.0,
                            1.0,
                            None,
                        );
                    }
                }

                if rc.boss_hp <= 0.0 || cur_ent_hp <= 0.0 {
                    if cur_ent_hp > 0.0 {
                        let _ = r_living.set_health(host, 0.0);
                    }
                    dead_reapers.push((rid, rpos));
                    continue;
                }

                if rc.boss_hp > 20.0 {
                    if cur_ent_hp < 19.5 {
                        let _ = r_living.set_health(host, 20.0);
                        rc.last_entity_hp = 20.0;
                    } else {
                        rc.last_entity_hp = cur_ent_hp;
                    }
                } else {
                    let target_hp = rc.boss_hp.clamp(1.0, 20.0);
                    if (cur_ent_hp - target_hp).abs() > 0.5 {
                        let _ = r_living.set_health(host, target_hp);
                    }
                    rc.last_entity_hp = target_hp;
                }

                if primary_hp.is_none() {
                    primary_hp = Some(rc.boss_hp.round().clamp(0.0, REAPER_MAX_HEALTH) as i32);
                }

                let mut nearest: Option<(PlayerRef, [f64; 3], f64)> = None;
                for &p in &players {
                    if p.is_spectator(host).unwrap_or(false) {
                        continue;
                    }
                    if let Some(ppos) = p.entity().position(host) {
                        let d2 = dist_sq(ppos, rpos);
                        if d2 <= 48.0 * 48.0 {
                            if !active_viewers.iter().any(|v| v.uuid() == p.uuid()) {
                                active_viewers.push(p);
                            }
                            if nearest.is_none_or(|(_, _, best)| d2 < best) {
                                nearest = Some((p, ppos, d2));
                            }
                        }
                    }
                }

                if rc.should_start_rest(rc.boss_hp) {
                    rc.begin_rest();
                    let _ = r_ent.teleport_to(host, [rpos[0], rpos[1] + 8.0, rpos[2]], None);
                    if let Some(lvl) = host.level(OVERWORLD) {
                        let _ = lvl.play_sound(
                            host,
                            "minecraft:entity.enderman.teleport",
                            rpos,
                            SoundSource::Hostile,
                            1.0,
                            0.8,
                            None,
                        );
                    }
                }

                if rc.healing_ticks > 0 {
                    rc.healing_ticks -= 1;
                    rc.state = ReaperAttackState::Rest;
                    let heal_step = (10 + rc.healing_count * 5).max(1);
                    if rc.healing_ticks % heal_step == 0 {
                        rc.boss_hp = (rc.boss_hp + 1.0).min(REAPER_MAX_HEALTH);
                    }
                    if rc.healing_ticks % 50 == 0 {
                        let seed = self.next_seed(now ^ rid as u64);
                        let dx = ((seed % 17) as i64 - 8) as f64;
                        let dz = (((seed >> 8) % 17) as i64 - 8) as f64;
                        let strike = [rpos[0] + dx, rpos[1] - 6.0, rpos[2] + dz];
                        summon_lightning(host, strike);
                        if rc.healing_ticks % 100 == 0
                            && let Some(lvl) = host.level(OVERWORLD)
                        {
                            let minion = if (seed & 1) == 0 {
                                "minecraft:zombie"
                            } else {
                                "minecraft:skeleton"
                            };
                            let _ = lvl.spawn_mob(host, minion, strike, SpawnReason::Reinforcement);
                        }
                    }
                    if rc.healing_ticks == 0 {
                        rc.state = ReaperAttackState::Idle;
                    }
                } else if let Some((target, tpos, d2)) = nearest {
                    if rc.can_start_melee(d2) {
                        rc.begin_melee();
                    }
                    if rc.block_ticks > 0 {
                        rc.block_ticks -= 1;
                        rc.state = ReaperAttackState::Block;
                        if d2 <= 4.0 {
                            let s = self.next_seed(now ^ rid as u64);
                            let tx = rpos[0] + ((s % 10) as f64 - 5.0);
                            let tz = rpos[2] + (((s >> 8) % 10) as f64 - 5.0);
                            let _ = r_ent.teleport_to(host, [tx, rpos[1] + 2.0, tz], None);
                        }
                    } else if rc.attack_ticks > 0 {
                        rc.attack_ticks -= 1;
                        rc.state = ReaperAttackState::Pre;
                        if now % 4 == 0
                            && let Some(mob) = host.mob(r_ent)
                        {
                            let _ = mob.move_to(host, tpos, 1.35);
                        }
                        if d2 <= 3.2 * 3.2 {
                            rc.attack_ticks = 0;
                            rc.state = ReaperAttackState::Post;
                            let _ = target.play_sound(
                                host,
                                "mca:reaper.scythe_swing",
                                SoundSource::Hostile,
                                1.0,
                                1.0,
                            );
                            if !target.is_creative(host).unwrap_or(false) {
                                let _ = target.entity().hurt(
                                    host,
                                    "minecraft:mob_attack",
                                    REAPER_ATTACK_DAMAGE,
                                    Some(r_ent),
                                    Some(r_ent),
                                );
                                if let Some(tname) = target.name(host).map(str::to_owned) {
                                    let _ = host
                                        .commands()
                                        .run_command(&format!("effect give {tname} minecraft:wither 10 0"));
                                }
                            }
                        }
                    } else if rc.retreat_ticks > 0 {
                        rc.retreat_ticks -= 1;
                        rc.state = ReaperAttackState::Post;
                        if rc.retreat_ticks == 0 {
                            rc.state = ReaperAttackState::Idle;
                        }
                    } else if now % 12 == 0
                        && let Some(mob) = host.mob(r_ent)
                    {
                        let _ = mob.move_to(host, tpos, 1.15);
                    }
                }

                if let Ok(mut reapers) = self.active_reapers.write() {
                    reapers.insert(rid, rc);
                }
            }

            for (did, dpos) in dead_reapers {
                self.finish_reaper_death(host, did, dpos);
            }

            if let Some(hp_val) = primary_hp {
                let bar = host.boss_bar(REAPER_BAR_ID).or_else(|| {
                    let b = host
                        .create_boss_bar(REAPER_BAR_ID, Text::literal("La Parca (Grim Reaper)"))
                        .ok()
                        .flatten()?;
                    let _ = b.set_color(host, BossBarColor::Purple);
                    let _ = b.set_darken_screen(host, true);
                    let _ = b.set_max(host, REAPER_MAX_HEALTH as i32);
                    Some(b)
                });
                if let Some(bar) = bar {
                    let _ = bar.set_value(host, hp_val);
                    for p in active_viewers {
                        let _ = bar.add_player(host, p);
                    }
                }
            } else {
                self.clear_reaper_boss_bar(host);
            }
        }

        // 9. Navegación A* real cada tick para `MoveState::Follow`
        {
            let followers: Vec<(u32, String)> = self
                .following_villagers
                .read()
                .ok()
                .map(|m| m.iter().map(|(&id, p)| (id, p.clone())).collect())
                .unwrap_or_default();
            if !followers.is_empty() {
                let players = host.players().server_players();
                let mut stale = Vec::new();
                for (eid, target_hex) in followers {
                    let Some(ent) = host.entity(eid) else {
                        stale.push(eid);
                        continue;
                    };
                    let Some(vpos) = ent.position(host) else {
                        stale.push(eid);
                        continue;
                    };
                    let Some(player) = players.iter().find(|p| uuid_hex(p.uuid()) == target_hex)
                    else {
                        continue;
                    };
                    let Some(ppos) = player.entity().position(host) else {
                        continue;
                    };
                    let dx = ppos[0] - vpos[0];
                    let dy = ppos[1] - vpos[1];
                    let dz = ppos[2] - vpos[2];
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                    if dist > 22.0 {
                        let tp = [
                            ppos[0] - (dx / dist) * 2.0,
                            ppos[1],
                            ppos[2] - (dz / dist) * 2.0,
                        ];
                        let _ = ent.teleport_to(host, tp, None);
                        if let Some(mob) = host.mob(ent) {
                            let _ = mob.stop(host);
                        }
                    } else if dist > 2.8 {
                        if let Some(mob) = host.mob(ent)
                            && (now % 4 == 0 || mob.is_done(host).unwrap_or(true))
                        {
                            let _ = mob.move_to(host, ppos, 0.72);
                        }
                    } else if let Some(mob) = host.mob(ent) {
                        let _ = mob.stop(host);
                    }
                }
                if !stale.is_empty()
                    && let Ok(mut m) = self.following_villagers.write()
                {
                    for eid in stale {
                        m.remove(&eid);
                    }
                }
            }
        }

        // 10. Mantener navegación A* de tareas y guardias
        {
            let nav_list: Vec<(u32, NavTarget)> = self
                .active_nav_targets
                .read()
                .ok()
                .map(|m| m.iter().map(|(&id, t)| (id, t.clone())).collect())
                .unwrap_or_default();
            let mut stale = Vec::new();
            let mut repathed = Vec::new();
            for (eid, nav) in nav_list {
                let Some(ent) = host.entity(eid) else {
                    stale.push(eid);
                    continue;
                };
                let Some(vpos) = ent.position(host) else {
                    stale.push(eid);
                    continue;
                };
                let dist = dist_sq(vpos, nav.pos).sqrt();
                if let Some(mob) = host.mob(ent) {
                    if dist > nav.stop_dist {
                        if now.saturating_sub(nav.last_path_tick) >= 6
                            || mob.is_done(host).unwrap_or(true)
                        {
                            let _ = mob.move_to(host, nav.pos, nav.speed);
                            repathed.push(eid);
                        }
                    } else {
                        let _ = mob.stop(host);
                    }
                }
            }
            if (!stale.is_empty() || !repathed.is_empty())
                && let Ok(mut map) = self.active_nav_targets.write()
            {
                for eid in stale {
                    map.remove(&eid);
                }
                for eid in repathed {
                    if let Some(t) = map.get_mut(&eid) {
                        t.last_path_tick = now;
                    }
                }
            }
        }

        // 11. Crecimiento natural de hijos (cada 200 ticks)
        if now % 200 == 0 {
            let young: Vec<u32> = self
                .growing_villagers
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for eid in young {
                let Some(mut data) = self.get_villager(host, eid) else {
                    if let Ok(mut s) = self.growing_villagers.write() {
                        s.remove(&eid);
                    }
                    continue;
                };
                if data.traits.contains(&Trait::NoAging) {
                    continue;
                }
                data.age_ticks = data.age_ticks.saturating_add(200);
                let next_stage = match data.age_stage {
                    AgeStage::Baby if data.age_ticks >= AGE_STAGE_TICKS => Some(AgeStage::Toddler),
                    AgeStage::Toddler if data.age_ticks >= AGE_STAGE_TICKS => Some(AgeStage::Child),
                    AgeStage::Child if data.age_ticks >= AGE_STAGE_TICKS * 2 => Some(AgeStage::Teen),
                    AgeStage::Teen if data.age_ticks >= AGE_STAGE_TICKS * 3 => Some(AgeStage::Adult),
                    _ => None,
                };
                if let Some(st) = next_stage {
                    data.age_stage = st;
                    self.sync_tracking_sets(eid, &data);
                    self.set_villager(host, eid, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    let adv_state = match st {
                        AgeStage::Child => Some("CHILD"),
                        AgeStage::Adult => Some("ADULT"),
                        _ => None,
                    };
                    if let Some(st_name) = adv_state {
                        for p in host.players().server_players() {
                            let pnode = FamilyTree::player_node_id(&uuid_hex(p.uuid()));
                            if data.father_id.as_deref() == Some(pnode.as_str())
                                || data.mother_id.as_deref() == Some(pnode.as_str())
                            {
                                self.queue_advancement(
                                    p.uuid(),
                                    PendingAdvancement::ChildAgeState(st_name),
                                );
                            }
                        }
                    }
                } else {
                    self.set_villager(host, eid, data);
                }
            }
        }

        // 12. Sincronización de sueño (acostado en cama) cada 10 ticks
        if now % 10 == 0 {
            let loaded: Vec<u32> = self
                .loaded_villagers
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for eid in loaded {
                let cur = detect_sleeping_facing(host, eid);
                let prev = self
                    .sleeping_states
                    .read()
                    .ok()
                    .and_then(|m| m.get(&eid).copied())
                    .flatten();
                let had_entry = self
                    .sleeping_states
                    .read()
                    .ok()
                    .is_some_and(|m| m.contains_key(&eid));
                if !had_entry || prev != cur {
                    if let Ok(mut m) = self.sleeping_states.write() {
                        m.insert(eid, cur);
                    }
                    if (had_entry || cur.is_some())
                        && let Some(mut data) = self.get_villager(host, eid)
                    {
                        data.sleeping_facing = cur;
                        self.broadcast_villager_snapshot(host, eid, &data);
                    }
                }
            }
        }

        // 12b. Infección progresiva, mordidas zombi y curación de aldeanos zombi (cada 20 ticks)
        if now % 20 == 0 {
            let loaded: Vec<u32> = self
                .loaded_villagers
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            let biters: Vec<[f64; 3]> = self
                .tracked_mobs
                .read()
                .ok()
                .map(|m| {
                    m.iter()
                        .filter(|(_, k)| is_zombie_biter(k))
                        .filter_map(|(&mid, _)| {
                            host.entity(mid).and_then(|r| r.position(host))
                        })
                        .collect()
                })
                .unwrap_or_default();

            for eid in loaded {
                let Some(e_ref) = host.entity(eid) else {
                    continue;
                };
                let Some(vpos) = e_ref.position(host) else {
                    continue;
                };
                let Some(mut data) = self.get_villager(host, eid) else {
                    continue;
                };
                if data.is_zombie {
                    continue;
                }

                if let Some(liv) = host.living(e_ref)
                    && let Some(cur_hp) = liv.health(host)
                {
                    let prev_hp = self
                        .last_villager_hp
                        .write()
                        .ok()
                        .and_then(|mut m| m.insert(eid, cur_hp));
                    if let Some(prev) = prev_hp
                        && prev - cur_hp >= 1.0
                        && !data.is_infected()
                        && biters.iter().any(|&bpos| dist_sq(bpos, vpos) <= 10.24)
                    {
                        let mut rng = Rng64::new(self.next_seed(now ^ (eid as u64)));
                        if rng.chance(ZOMBIE_BITE_INFECTION_CHANCE) && data.infect() {
                            self.set_villager(host, eid, data.clone());
                            self.broadcast_villager_snapshot(host, eid, &data);
                            broadcast_text(
                                host,
                                format!(
                                    "[MCA] ☣ ¡{} fue mordido por un zombi y contrajo la infección! Dale una Manzana Dorada para curarlo.",
                                    data.name
                                ),
                            );
                        }
                    }
                }

                if data.is_infected() {
                    let converted = data.advance_infection(20);
                    if converted {
                        let _ = self.convert_villager_to_zombie(host, eid, data);
                    } else {
                        self.set_villager(host, eid, data.clone());
                        if now % 200 == 0 {
                            self.broadcast_villager_snapshot(host, eid, &data);
                            if data.has_fever()
                                && let Some(lvl) = host.level(OVERWORLD)
                            {
                                let _ = lvl.play_sound(
                                    host,
                                    "minecraft:entity.zombie_villager.ambient",
                                    vpos,
                                    SoundSource::Neutral,
                                    0.55,
                                    1.1,
                                    None,
                                );
                                self.send_mca_particles(
                                    host,
                                    lvl,
                                    "minecraft:smoke",
                                    [vpos[0], vpos[1] + 1.5, vpos[2]],
                                    [0.25, 0.25, 0.25],
                                    0.01,
                                    4,
                                );
                            }
                        }
                    }
                }
            }

            let zombies: Vec<u32> = self
                .loaded_zombies
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for zid in zombies {
                let Some(mut data) = self.get_villager(host, zid) else {
                    continue;
                };
                if data.cure_ticks == 0 {
                    continue;
                }
                data.cure_ticks = data.cure_ticks.saturating_sub(20);
                if data.cure_ticks == 0 {
                    let _ = self.cure_zombie_to_villager(host, zid, data);
                } else {
                    self.set_villager(host, zid, data.clone());
                    if let Some(zpos) = host.entity(zid).and_then(|r| r.position(host))
                        && let Some(lvl) = host.level(OVERWORLD)
                    {
                        self.send_mca_particles(
                            host,
                            lvl,
                            "minecraft:happy_villager",
                            [zpos[0], zpos[1] + 1.2, zpos[2]],
                            [0.35, 0.5, 0.35],
                            0.02,
                            5,
                        );
                    }
                }
            }
        }

        // 12c. Cunas MCA (`CribManager`): detectar cunas rotas, avisar bebés listos y partículas (cada 40 ticks)
        if now % 40 == 0
            && let Some(lvl) = host.level(OVERWORLD)
        {
            let mut cm = self.load_crib_manager(host);
            if !cm.cribs.is_empty() {
                let mut changed = false;
                let all_positions: Vec<[i32; 3]> = cm.cribs.values().map(|s| s.pos).collect();
                for pos in all_positions {
                    let blk = block_id_at(host, lvl, pos);
                    if !blk.is_empty() && !is_crib_block(&blk) {
                        if let Some((owner_hex, baby, is_sirben)) = cm.remove_crib(pos) {
                            let target_pu = owner_hex
                                .as_deref()
                                .and_then(|h| u128::from_str_radix(h, 16).ok())
                                .or_else(|| {
                                    self.local_player_uuid.read().ok().and_then(|g| *g)
                                });
                            if let Some(pu) = target_pu {
                                let item_id = baby_item_id(baby.gender, is_sirben);
                                let bname = baby.name.clone().unwrap_or_else(|| "Tu bebé".to_owned());
                                let mut pf = self.load_player_family(host, pu);
                                pf.babies.push(baby);
                                self.save_player_family(host, pu, pf);
                                if let Some(st) = make_item_stack(host, item_id, 1)
                                    && let Some(p) = host.player(pu)
                                {
                                    let _ = p.give_stack(host, st);
                                }
                                tell_player(
                                    host,
                                    pu,
                                    format!(
                                        "[MCA] 🛏️ La cuna fue retirada: {bname} volvió a salvo a tu inventario."
                                    ),
                                );
                            }
                        }
                        changed = true;
                    }
                }
                let newly_ready = cm.poll_newly_ready(now);
                if !newly_ready.is_empty() {
                    changed = true;
                    for (pos, _owner_hex, bname) in newly_ready {
                        broadcast_text(
                            host,
                            format!(
                                "[MCA] ✨ ¡{bname} ya está listo para crecer! Toca su cuna ({}, {}, {}).",
                                pos[0], pos[1], pos[2]
                            ),
                        );
                    }
                }
                let occupied = cm.occupied_positions(now);
                if changed {
                    self.save_crib_manager(host, cm);
                }
                for (pos, is_ready) in occupied {
                    let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.85, pos[2] as f64 + 0.5];
                    self.send_mca_particles(
                        host,
                        lvl,
                        if is_ready {
                            "minecraft:heart"
                        } else {
                            "minecraft:happy_villager"
                        },
                        at,
                        [0.25, 0.25, 0.25],
                        0.02,
                        if is_ready { 4 } else { 2 },
                    );
                }
            }
        }

        // 13. IA de Guardias cada 10 ticks
        if now % 10 == 0 {
            self.tick_guards(host, now);
        }

        // 14. Tareas autónomas (Chores) cada 20 ticks
        if now % 20 == 0 {
            self.tick_chores(host, now);
        }
    }

    fn set_nav_target(
        &self,
        host: &mut dyn ServerHost,
        entity_id: u32,
        pos: [f64; 3],
        stop_dist: f64,
        speed: f64,
        now: u64,
    ) -> f64 {
        let Some(ent) = host.entity(entity_id) else {
            return f64::MAX;
        };
        let Some(vpos) = ent.position(host) else {
            return f64::MAX;
        };
        let dist = dist_sq(vpos, pos).sqrt();
        if let Some(mob) = host.mob(ent) {
            if dist > stop_dist {
                let _ = mob.move_to(host, pos, speed);
            } else {
                let _ = mob.stop(host);
            }
        }
        if let Ok(mut map) = self.active_nav_targets.write() {
            map.insert(
                entity_id,
                NavTarget {
                    pos,
                    stop_dist,
                    speed,
                    last_path_tick: now,
                },
            );
        }
        dist
    }

    fn tick_guards(&self, host: &mut dyn ServerHost, now: u64) {
        let guards: Vec<u32> = self
            .guard_villagers
            .read()
            .ok()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        if guards.is_empty() {
            return;
        }
        let enemies: Vec<(u32, String)> = self
            .tracked_mobs
            .read()
            .ok()
            .map(|m| {
                m.iter()
                    .filter(|(_, k)| is_guard_enemy(k))
                    .map(|(&id, k)| (id, k.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for gid in guards {
            let Some(g_ent) = host.entity(gid) else {
                continue;
            };
            let Some(gpos) = g_ent.position(host) else {
                continue;
            };
            let Some(data) = self.get_villager(host, gid) else {
                continue;
            };
            let mut nearest: Option<(u32, [f64; 3], f64)> = None;
            for &(eid, _) in &enemies {
                let Some(e_ent) = host.entity(eid) else {
                    continue;
                };
                let Some(epos) = e_ent.position(host) else {
                    continue;
                };
                let d2 = dist_sq(gpos, epos);
                if d2 <= 24.0 * 24.0 && nearest.is_none_or(|(_, _, b)| d2 < b) {
                    nearest = Some((eid, epos, d2));
                }
            }
            if let Some((target_id, tpos, d2)) = nearest {
                self.set_nav_target(host, gid, tpos, 2.2, 0.85, now);
                if d2 <= 3.0 * 3.0
                    && let Some(t_ent) = host.entity(target_id)
                {
                    let dmg = weapon_damage(inv_best_weapon(&data.inventory));
                    let _ = t_ent.hurt(host, "minecraft:mob_attack", dmg, Some(g_ent), Some(g_ent));
                }
            } else {
                self.clear_nav_target(host, gid);
            }
        }
    }

    fn tick_chores(&self, host: &mut dyn ServerHost, now: u64) {
        let workers: Vec<u32> = self
            .chore_villagers
            .read()
            .ok()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        if workers.is_empty() {
            return;
        }
        let Some(level) = host.level(OVERWORLD) else {
            return;
        };
        for wid in workers {
            let Some(w_ent) = host.entity(wid) else {
                continue;
            };
            let Some(vpos) = w_ent.position(host) else {
                continue;
            };
            let Some(mut data) = self.get_villager(host, wid) else {
                continue;
            };
            if data.chore == Chore::None {
                continue;
            }
            if inv_find_chore_tool(&data.inventory, data.chore).is_none() {
                continue;
            }
            let bx = vpos[0].floor() as i32;
            let by = vpos[1].floor() as i32;
            let bz = vpos[2].floor() as i32;

            match data.chore {
                Chore::Harvest => {
                    let mut found = None;
                    'outer: for dx in -6..=6 {
                        for dz in -6..=6 {
                            for dy in -1..=1 {
                                let p = [bx + dx, by + dy, bz + dz];
                                let blk = block_id_at(host, level, p);
                                let age = level.block_property(host, p, "age").unwrap_or("0");
                                if let Some((max_age, replant, drop_item, drop_cnt)) =
                                    harvestable_crop(&blk)
                                    && age == max_age
                                {
                                    found = Some((p, drop_item, drop_cnt, replant));
                                    break 'outer;
                                }
                            }
                        }
                    }
                    if let Some((p, drop_item, drop_cnt, replant)) = found {
                        let d = self.set_nav_target(
                            host,
                            wid,
                            [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5],
                            2.5,
                            0.65,
                            now,
                        );
                        if d <= 3.0 {
                            let _ = set_block_by_name(host, level, p, replant);
                            inv_add_item(&mut data.inventory, drop_item, drop_cnt);
                            self.set_villager(host, wid, data);
                        }
                    }
                }
                Chore::Chop => {
                    let mut found = None;
                    'chop: for dx in -6..=6 {
                        for dz in -6..=6 {
                            for dy in 0..=4 {
                                let p = [bx + dx, by + dy, bz + dz];
                                let blk = block_id_at(host, level, p);
                                if is_log_block(&blk) {
                                    found = Some((p, blk));
                                    break 'chop;
                                }
                            }
                        }
                    }
                    if let Some((p, blk)) = found {
                        let d = self.set_nav_target(
                            host,
                            wid,
                            [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5],
                            2.8,
                            0.65,
                            now,
                        );
                        if d <= 3.5 {
                            let _ = set_block_by_name(host, level, p, "minecraft:air");
                            inv_add_item(&mut data.inventory, &blk, 1);
                            self.set_villager(host, wid, data);
                        }
                    }
                }
                Chore::Fish => {
                    if now % 120 == 0 {
                        let mut near_water = false;
                        'water: for dx in -4..=4 {
                            for dz in -4..=4 {
                                for dy in -2..=0 {
                                    if block_id_at(host, level, [bx + dx, by + dy, bz + dz])
                                        == "minecraft:water"
                                    {
                                        near_water = true;
                                        break 'water;
                                    }
                                }
                            }
                        }
                        if near_water {
                            let mut rng = Rng64::new(self.next_seed(now ^ wid as u64));
                            let catch = roll_fishing_catch(&mut rng);
                            inv_add_item(&mut data.inventory, catch, 1);
                            self.set_villager(host, wid, data);
                        }
                    }
                }
                Chore::Hunt => {
                    let animals: Vec<(u32, String)> = self
                        .tracked_mobs
                        .read()
                        .ok()
                        .map(|m| {
                            m.iter()
                                .filter(|(_, k)| is_huntable_animal(k))
                                .map(|(&id, k)| (id, k.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut target: Option<(u32, String, [f64; 3], f64)> = None;
                    for (aid, akind) in animals {
                        if let Some(ae) = host.entity(aid)
                            && let Some(apos) = ae.position(host)
                        {
                            let d2 = dist_sq(vpos, apos);
                            if d2 <= 20.0 * 20.0 && target.as_ref().is_none_or(|(_, _, _, b)| d2 < *b) {
                                target = Some((aid, akind, apos, d2));
                            }
                        }
                    }
                    if let Some((aid, akind, apos, d2)) = target {
                        self.set_nav_target(host, wid, apos, 2.2, 0.78, now);
                        if d2 <= 3.0 * 3.0
                            && let Some(ae) = host.entity(aid)
                        {
                            let dmg = weapon_damage(inv_best_weapon(&data.inventory));
                            let _ = ae.hurt(host, "minecraft:mob_attack", dmg, Some(w_ent), Some(w_ent));
                            if host
                                .living(ae)
                                .and_then(|l| l.health(host))
                                .is_some_and(|hp| hp <= 0.0)
                            {
                                for (drop, cnt) in hunting_drops(&akind) {
                                    inv_add_item(&mut data.inventory, drop, *cnt);
                                }
                                self.set_villager(host, wid, data);
                            }
                        }
                    }
                }
                Chore::Prospect => {
                    if now % 160 == 0 {
                        let mut found_ore = None;
                        'ore: for dx in -8..=8 {
                            for dz in -8..=8 {
                                for dy in -8..=4 {
                                    let p = [bx + dx, by + dy, bz + dz];
                                    let blk = block_id_at(host, level, p);
                                    if let Some(label) = prospect_ore_label(&blk) {
                                        found_ore = Some((label, p));
                                        break 'ore;
                                    }
                                }
                            }
                        }
                        if let Some((label, p)) = found_ore
                            && let Some(ref owner_hex) = data.chore_owner
                        {
                            for pl in host.players().server_players() {
                                if uuid_hex(pl.uuid()) == *owner_hex {
                                    let _ = pl.tell(
                                        host,
                                        Text::literal(format!(
                                            "<{}> ¡Encontré {label} cerca de ({}, {}, {})!",
                                            data.name, p[0], p[1], p[2]
                                        )),
                                    );
                                }
                            }
                        }
                    }
                }
                Chore::None => {}
            }
        }
    }

    // ---- Commands (`/mca ...`) ----

    pub fn register_commands(
        server: &Arc<McaServerState>,
        commands: &mut Vec<CommandRegistration>,
    ) {
        let usages: [&str; 19] = [
            "mca",
            "mca version",
            "mca stats",
            "mca help",
            "mca destiny",
            "mca spawn",
            "mca spawn <gender:word>",
            "mca spawn <gender:word> <profession:word>",
            "mca inspect",
            "mca set-hearts <amount:integer>",
            "mca family",
            "mca name-baby <name:word>",
            "mca grow",
            "mca inv",
            "mca guard",
            "mca infect",
            "mca cure",
            "mca village",
            "mca summon-reaper",
        ];
        for usage in usages {
            let st = Arc::clone(server);
            let reg = Command::new(usage).executes(move |host, source, inv| {
                st.execute_command(host, source, inv)
            });
            commands.push(reg);
        }
    }

    fn execute_command(
        &self,
        host: &mut dyn ServerHost,
        source: &CommandSource,
        inv: &CommandInvocation,
    ) -> Result<i32, Box<Text>> {
        let CommandSource::Player { player, .. } = source else {
            return Err(Box::new(Text::literal("[MCA] Este comando requiere un jugador.")));
        };
        let player = *player;
        let player_id = player.uuid();
        let player_name = player.name(host).unwrap_or("Jugador").to_owned();
        let player_pos = player.entity().position(host).unwrap_or([0.0, 64.0, 0.0]);
        let viewer = uuid_hex(player_id);
        let sub = inv.literals.get(1).map(String::as_str).unwrap_or("help");

        match sub {
            "version" => {
                tell_player(
                    host,
                    player_id,
                    format!(
                        "[MCA] Horizon MCA v{} (proto {}, Starling Un Jugador 26.3).",
                        MOD_VERSION, PROTOCOL_VERSION
                    ),
                );
            }
            "stats" => {
                let st = self.catalog.read().map(|c| c.stats()).unwrap_or_default();
                let tree = self.load_family_tree(host);
                tell_player(
                    host,
                    player_id,
                    format!(
                        "[MCA] Catálogo — Nombres: {}H/{}M | Ropa: {}H/{}M | Pelo: {} | Regalos: {} | Diálogos: {} | ES: {} | Nodos Familia: {}",
                        st.male_names,
                        st.female_names,
                        st.male_clothing,
                        st.female_clothing,
                        st.hair_textures,
                        st.gift_rules,
                        st.dialogues,
                        st.lang_keys,
                        tree.nodes.len()
                    ),
                );
            }
            "destiny" => {
                self.open_destiny_for(host, player_id);
            }
            "spawn" => {
                let gender_arg = inv.arguments.first().and_then(|a| match &a.value {
                    CommandArgumentValue::String(s) => Some(s.to_ascii_lowercase()),
                    _ => None,
                });
                let prof_arg = inv.arguments.get(1).and_then(|a| match &a.value {
                    CommandArgumentValue::String(s) => Some(s.to_ascii_lowercase()),
                    _ => None,
                });
                let seed = self.next_seed(player_id as u64);
                let gender = match gender_arg.as_deref() {
                    Some("male" | "m" | "hombre") => Gender::Male,
                    Some("female" | "f" | "mujer") => Gender::Female,
                    _ => {
                        if (seed & 1) == 0 {
                            Gender::Male
                        } else {
                            Gender::Female
                        }
                    }
                };
                let spawn_zombie = prof_arg.as_deref() == Some("zombie");
                let prof = if spawn_zombie {
                    "minecraft:none".to_owned()
                } else {
                    prof_arg
                        .map(|p| normalize_profession(&p))
                        .unwrap_or_else(|| "minecraft:none".to_owned())
                };
                let mut data = {
                    let Ok(cat) = self.catalog.read() else {
                        return Ok(0);
                    };
                    VillagerData::generate_in_world(seed, gender, &prof, &cat, None, player_pos[1])
                };
                let spawn_pos = [player_pos[0] + 1.5, player_pos[1], player_pos[2]];
                if spawn_zombie {
                    data.is_zombie = true;
                    data.infection_progress = 1.0;
                    let kind = data.gender.zombie_entity_kind();
                    if let Some(level) = player.entity().level(host).or_else(|| host.level(OVERWORLD))
                        && let Some(ent) = level.spawn_mob(host, kind, spawn_pos, SpawnReason::Command)
                    {
                        let eid = ent.id();
                        self.set_villager(host, eid, data.clone());
                        apply_visible_name(host, eid, &format!("{} (Zombi)", data.name));
                        if let Ok(mut z) = self.loaded_zombies.write() {
                            z.insert(eid);
                        }
                        if let Ok(mut map) = self.last_interacted.write() {
                            map.insert(player_id, eid);
                        }
                        self.broadcast_villager_snapshot(host, eid, &data);
                        tell_player(
                            host,
                            player_id,
                            format!(
                                "[MCA] ☣ Aldeano Zombi generado (#{eid}): {} ({}). Dale una Manzana Dorada o usa /mca cure.",
                                data.name,
                                data.gender.label_es()
                            ),
                        );
                    }
                    return Ok(1);
                }
                if let Some(level) = player.entity().level(host).or_else(|| host.level(OVERWORLD))
                    && let Some(ent) =
                        level.spawn_mob(host, "minecraft:villager", spawn_pos, SpawnReason::Command)
                {
                    let eid = ent.id();
                    let vdata_nbt: Compound = [
                        ("profession".into(), Tag::String(data.profession.as_str().into())),
                        ("type".into(), Tag::String("minecraft:plains".into())),
                        ("level".into(), Tag::Int(1)),
                    ]
                    .into();
                    let nbt: Compound = [("VillagerData".into(), Tag::Compound(vdata_nbt))].into();
                    let _ = ent.merge_nbt(host, nbt);
                    self.set_villager(host, eid, data.clone());
                    apply_visible_name(host, eid, &data.name);
                    self.sync_tracking_sets(eid, &data);
                    self.broadcast_villager_snapshot(host, eid, &data);
                    if let Ok(mut map) = self.last_interacted.write() {
                        map.insert(player_id, eid);
                    }
                    tell_player(
                        host,
                        player_id,
                        format!(
                            "[MCA] Aldeano generado (#{eid}): {} ({}, {}, {}, ánimo {}).",
                            data.name,
                            data.gender.label_es(),
                            data.profession_label_es(),
                            data.personality.label_es(),
                            data.mood.label_es()
                        ),
                    );
                }
            }
            "inspect" => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    tell_player(host, player_id, "[MCA] Primero interactúa con un aldeano o usa /mca spawn.");
                    return Ok(0);
                };
                if let Some(data) = self.get_villager(host, eid) {
                    for line in data.format_summary(Some(&viewer)) {
                        tell_player(host, player_id, line);
                    }
                } else {
                    tell_player(host, player_id, "[MCA] El último aldeano ya no está cargado.");
                }
            }
            "set-hearts" => {
                let amount = inv
                    .arguments
                    .first()
                    .and_then(|a| match a.value {
                        CommandArgumentValue::Integer(n) => Some(n),
                        _ => None,
                    })
                    .unwrap_or(100);
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    tell_player(host, player_id, "[MCA] Primero interactúa con un aldeano.");
                    return Ok(0);
                };
                if let Some(mut data) = self.get_villager(host, eid) {
                    let new_val = data.set_hearts(&viewer, amount);
                    let name = data.name.clone();
                    self.set_villager(host, eid, data.clone());
                    self.sync_villager_into_village(host, eid, &data, Some(&viewer));
                    tell_player(
                        host,
                        player_id,
                        format!("[MCA] Corazones con {name} actualizados a {new_val}."),
                    );
                }
            }
            "family" => {
                let p_node = FamilyTree::player_node_id(&viewer);
                self.tell_family_summary(host, player_id, &p_node, &player_name);
            }
            "name-baby" => {
                let Some(name) = inv.arguments.first().and_then(|a| match &a.value {
                    CommandArgumentValue::String(s) => Some(s.clone()),
                    _ => None,
                }) else {
                    return Ok(0);
                };
                let mut pf = self.load_player_family(host, player_id);
                let idx = pf
                    .babies
                    .iter()
                    .position(|b| b.name.is_none())
                    .or_else(|| pf.babies.len().checked_sub(1));
                if let Some(i) = idx {
                    pf.babies[i].name = Some(name.clone());
                    self.save_player_family(host, player_id, pf);
                    tell_player(host, player_id, format!("[MCA] Bebé nombrado: {name}."));
                } else {
                    tell_player(host, player_id, "[MCA] No tienes ningún bebé pendiente de nombrar.");
                }
            }
            "grow" => {
                let mut pf = self.load_player_family(host, player_id);
                let mut ready = 0usize;
                for baby in &mut pf.babies {
                    baby.grow_ticks = 0;
                    ready += 1;
                }
                if ready > 0 {
                    self.save_player_family(host, player_id, pf);
                    tell_player(
                        host,
                        player_id,
                        format!("[MCA] {ready} bebé(s) listo(s) para nacer: usa el ítem del bebé en tu mano."),
                    );
                } else {
                    let mut cm = self.load_crib_manager(host);
                    let mut crib_grown = 0usize;
                    for slot in cm.cribs.values_mut() {
                        if let Some(ref mut b) = slot.baby
                            && b.grow_ticks > 0
                        {
                            b.grow_ticks = 0;
                            crib_grown += 1;
                        }
                    }
                    if crib_grown > 0 {
                        self.save_crib_manager(host, cm);
                        tell_player(
                            host,
                            player_id,
                            format!(
                                "[MCA] 🛏️ ¡{crib_grown} bebé(s) en cuna ya están listos! Toca su cuna para que nazcan."
                            ),
                        );
                        return Ok(1);
                    }
                    if let Some(eid) = self
                        .last_interacted
                        .read()
                        .ok()
                        .and_then(|m| m.get(&player_id).copied())
                        && let Some(mut data) = self.get_villager(host, eid)
                    {
                        let next = match data.age_stage {
                            AgeStage::Baby => Some(AgeStage::Toddler),
                            AgeStage::Toddler => Some(AgeStage::Child),
                            AgeStage::Child => Some(AgeStage::Teen),
                            AgeStage::Teen => Some(AgeStage::Adult),
                            AgeStage::Adult => None,
                        };
                        if let Some(st) = next {
                            data.age_stage = st;
                            let name = data.name.clone();
                            self.set_villager(host, eid, data.clone());
                            self.sync_tracking_sets(eid, &data);
                            self.broadcast_villager_snapshot(host, eid, &data);
                            let stage_lbl = match st {
                                AgeStage::Baby => "Bebé",
                                AgeStage::Toddler => "Infante",
                                AgeStage::Child => "Niño/a",
                                AgeStage::Teen => "Adolescente",
                                AgeStage::Adult => "Adulto/a",
                            };
                            tell_player(
                                host,
                                player_id,
                                format!("[MCA] {name} creció a etapa {stage_lbl}."),
                            );
                        } else {
                            tell_player(host, player_id, "[MCA] Ese aldeano ya es adulto.");
                        }
                    } else {
                        tell_player(host, player_id, "[MCA] No tienes bebés ni hijos seleccionados para hacer crecer.");
                    }
                }
            }
            "inv" => {
                if let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                    && let Ok(mut q) = self.pending_inv_opens.lock()
                {
                    q.push((player_id, eid));
                } else {
                    tell_player(host, player_id, "[MCA] Primero interactúa con un aldeano.");
                }
            }
            "guard" => {
                if let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                {
                    self.handle_villager_command(host, player_id, eid, "guard");
                } else {
                    tell_player(host, player_id, "[MCA] Primero interactúa con un aldeano.");
                }
            }
            "infect" => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    tell_player(host, player_id, "[MCA] Primero interactúa con un aldeano o usa /mca spawn.");
                    return Ok(0);
                };
                let Some(mut data) = self.get_villager(host, eid) else {
                    tell_player(host, player_id, "[MCA] El último aldeano ya no está cargado.");
                    return Ok(0);
                };
                if data.is_zombie {
                    tell_player(host, player_id, format!("[MCA] {} ya es un aldeano zombi.", data.name));
                } else if data.infection_progress < 0.25 {
                    data.infection_progress = 0.25;
                    self.set_villager(host, eid, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    tell_player(
                        host,
                        player_id,
                        format!(
                            "[MCA] ☣ {} ahora tiene infección al 25% (fiebre). Repite /mca infect para avanzar o dale una Manzana Dorada.",
                            data.name
                        ),
                    );
                } else if data.infection_progress < 0.70 {
                    data.infection_progress = 0.70;
                    self.set_villager(host, eid, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    tell_player(
                        host,
                        player_id,
                        format!(
                            "[MCA] ☣ {} ahora tiene infección al 70% (balbuceo y piel verdosa). Usa /mca infect una vez más para zombificarlo.",
                            data.name
                        ),
                    );
                } else {
                    let _ = self.convert_villager_to_zombie(host, eid, data);
                }
            }
            "cure" => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    tell_player(host, player_id, "[MCA] Primero interactúa con un aldeano o aldeano zombi.");
                    return Ok(0);
                };
                let Some(mut data) = self.get_villager(host, eid) else {
                    tell_player(host, player_id, "[MCA] El último aldeano ya no está cargado.");
                    return Ok(0);
                };
                if data.is_zombie {
                    let _ = self.cure_zombie_to_villager(host, eid, data);
                } else {
                    data.cure();
                    self.set_villager(host, eid, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    tell_player(host, player_id, format!("[MCA] ✨ {} ha sido curado por completo.", data.name));
                }
            }
            "village" => {
                self.handle_blueprint_action(host, player_id, "open", false);
            }
            "summon-reaper" => {
                let spawn_pos = [player_pos[0] + 4.0, player_pos[1], player_pos[2]];
                if let Some(lvl) = player.entity().level(host).or_else(|| host.level(OVERWORLD))
                    && let Some(ent) = lvl.spawn_mob(host, "mca:grim_reaper", spawn_pos, SpawnReason::Command)
                {
                    let rid = ent.id();
                    apply_visible_name(host, rid, "La Parca");
                    if let Some(living) = host.living(ent) {
                        let _ = living.set_health(host, 20.0);
                    }
                    if let Ok(mut reapers) = self.active_reapers.write() {
                        let mut st = ReaperCombatState::default();
                        st.last_pos = spawn_pos;
                        reapers.insert(rid, st);
                    }
                    broadcast_text(host, "[MCA] ☠ ¡La Parca (Grim Reaper) ha aparecido!");
                }
            }
            _ => {
                tell_player(
                    host,
                    player_id,
                    "[MCA] Comandos: /mca version | stats | destiny | spawn [male|female] [oficio|zombie] | inspect | infect | cure | set-hearts <n> | family | name-baby <nombre> | grow | inv | guard | village | summon-reaper",
                );
            }
        }
        Ok(1)
    }
}
