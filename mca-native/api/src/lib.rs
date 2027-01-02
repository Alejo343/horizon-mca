//! Punto de entrada del Native Trait Mod `mca` para Horizon 26.3.
//!
//! Fase 5A (`v0.6.0-alpha.0`):
//! - Todo el motor 1:1 de MCA Reborn 8.2.3+26.3 (`Dialogues`, `GiftType`, `GiftSaturation`,
//!   `SpecialCaseGift`, `Analysis`, `InteractScreen`, profesiones y comercio vanilla).
//! - Menú cofre Starling (Android) completo con navegación de **sub-opciones de diálogo**
//!   (chistes, historias, rumores, presentación inicial, procrear, divorcio + botón Volver).
//! - Árbol genealógico persistente (`FAMILY_TREE` en `Holder::Level`) + estado familiar del
//!   jugador (`PLAYER_FAMILY` en `Holder::Player` con `copy_on_death: true`).
//! - Procreación, bebés heredables (`mca:baby_boy` / `mca:baby_girl`), nombrado (`/mca name-baby`),
//!   crecimiento (`Baby -> Child -> Teen -> Adult`) con herencia genética real y silbato (`mca:whistle`).
//! - Estados de movimiento (`Follow` / `Stay` / `Move`) con seguimiento activo en `tick()`.
//! - Matrimonio entre jugadores (`/mca propose <jugador>`, `/mca accept`, `/mca divorce`).

mod renderer;
mod ui;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use horizon_client::mod_api::{
    AddServerReloadListenersEvent, AttachmentCodec, AttachmentError, AttachmentType,
    BlockPlaceEvent, Compound, EntityJoinLevelEvent, EntityLeaveLevelEvent, Flow, FrameEvent,
    Holder, Hooks, Host, InteractEntityEvent, ItemStack, LivingDeathEvent, MenuClickedEvent,
    MenuClosedEvent, MobSubmitEvent, NativeBlockEdit, NativeBlockRun, NativeBossBar, NativeCommand,
    NativeCriterion, NativeReloadListener, NetFromClientEvent, NetFromServerEvent, ParticleOptions,
    ParticleType, PerformCommandEvent, PlayerAdvancementProgressEvent, PlayerLoggedInEvent,
    PlayerLoggedOutEvent, PlayerStartTrackingEvent, PlayerStopTrackingEvent,
    RegisterCommandsEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent, ServerReloadListenerApplyEvent,
    StackData, Tag, Text, TickEvent, UseItemEvent, UseItemOnEvent,
};
use mca_core::books::{build_book_view, is_lore_book_item};
use mca_core::catalog::{McaCatalog, Rng64};
use mca_core::chores::{
    Chore, StoredStack, VILLAGER_INVENTORY_SIZE, harvestable_crop, hunting_drops, inv_add_item,
    inv_best_weapon, inv_find_chore_tool, is_guard_enemy, is_huntable_animal, is_log_block,
    is_zombie_biter, prospect_ore_label, roll_fishing_catch,
};
use mca_core::crib::{CribManager, baby_item_id, is_crib_block, parse_baby_item};
use mca_core::family::{
    AGE_STAGE_TICKS, BabyRecord, FamilyTree, MoveState, PROCREATION_COOLDOWN_TICKS,
    PlayerFamilyData, TWIN_BABY_CHANCE,
};
use mca_core::graveyard::{
    ADVANCEMENT_GRIM_REAPER, GraveyardManager, REAPER_ATTACK_DAMAGE, REAPER_MAX_HEALTH,
    ReaperAttackState, ReaperCombatState, ResurrectionTickEvent, is_reaper_night_time,
    is_tombstone_block,
};
use mca_core::interaction::{
    DialoguePromptData, EvalContext, STARLING_CHEST_ACTIONS, StarlingSlotAction, give_gift,
    select_dialogue_answer, start_dialogue,
};
use mca_core::village::{
    BlueprintSummary, Rank, TAX_SEASON_TICKS, VILLAGE_MERGE_RADIUS, Village, VillageManager,
    VillageResident, build_blueprint_summary, building_label_es, classify_building_filtered,
};
use mca_core::villager::{
    AgeStage, Gender, Personality, RelationshipState, Trait, VillagerData,
    ZOMBIE_BITE_INFECTION_CHANCE, ZOMBIE_CURE_TICKS, next_editor_profession, normalize_profession,
};
use mca_core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, McaCommand, PROTOCOL_VERSION,
    ServerToClient, TrackedVillagerEntry, cardinal_direction_es, decode_message, encode_message,
    parse_command, uuid_hex,
};

use crate::ui::{
    BookUiState, DestinyUiState, InteractUiState, KeyResult, MOD_SCREEN_ID, PendingClientAction,
    ScreenPage, SpecialTradeUiState, TrackerUiState,
};

const LISTENER_NAMES: &str = "mca:names";
const LISTENER_CLOTHING: &str = "mca:clothing";
const LISTENER_HAIR: &str = "mca:hair_layers";
const LISTENER_GIFTS: &str = "mca:gifts";
const LISTENER_DIALOGUES: &str = "mca:dialogues";
const LISTENER_LANG: &str = "mca:lang";
const LISTENER_BUILDINGS: &str = "mca:building_types";
const LISTENER_TASKS: &str = "mca:tasks";
const LISTENER_TRADES: &str = "mca:villager_trades";
const LISTENER_TIMELINE: &str = "mca:timeline";

const CHEST_INFO_SLOT: usize = 4;
const CHEST_BACK_SLOT: usize = 18;
const CHEST_CLOSE_SLOT: usize = 26;
/// Slots disponibles en el menú cofre de 3 filas para mostrar sub-opciones de diálogo.
const CHEST_SUB_SLOTS: &[usize] = &[10, 11, 12, 13, 14, 15, 16, 19, 20, 21, 22, 23, 24];

/// Attachment sincronizado y persistido en disco para cada aldeano MCA.
pub static VILLAGER_DATA: AttachmentType<VillagerData> = AttachmentType {
    namespace: "mca",
    name: "villager_data",
    default: VillagerData::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok([("json".into(), Tag::String(json.as_str().into()))].into())
        },
        decode: |data: &Compound| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: true,
};

/// Árbol genealógico persistido a nivel de mundo (`Holder::Level`).
pub static FAMILY_TREE: AttachmentType<FamilyTree> = AttachmentType {
    namespace: "mca",
    name: "family_tree",
    default: FamilyTree::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok([("json".into(), Tag::String(json.as_str().into()))].into())
        },
        decode: |data: &Compound| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Estado familiar del jugador (`Holder::Player`, sobrevive a la muerte).
pub static PLAYER_FAMILY: AttachmentType<PlayerFamilyData> = AttachmentType {
    namespace: "mca",
    name: "player_family",
    default: PlayerFamilyData::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok([("json".into(), Tag::String(json.as_str().into()))].into())
        },
        decode: |data: &Compound| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: true,
    sync: false,
};

/// Gestor persistente de aldeas, edificios, reputación e impuestos (`Holder::Level`).
pub static VILLAGE_MANAGER: AttachmentType<VillageManager> = AttachmentType {
    namespace: "mca",
    name: "village_manager",
    default: VillageManager::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok([("json".into(), Tag::String(json.as_str().into()))].into())
        },
        decode: |data: &Compound| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Gestor global de cementerios, lápidas y rituales de la Parca (`GraveyardManager.java`, `Holder::Level`).
pub static GRAVEYARD_MANAGER: AttachmentType<GraveyardManager> = AttachmentType {
    namespace: "mca",
    name: "graveyard_manager",
    default: GraveyardManager::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok([("json".into(), Tag::String(json.as_str().into()))].into())
        },
        decode: |data: &Compound| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Gestor global de cunas MCA y bebés durmiendo en ellas (`CribManager`, `Holder::Level`).
pub static CRIB_MANAGER: AttachmentType<CribManager> = AttachmentType {
    namespace: "mca",
    name: "crib_manager",
    default: CribManager::default,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let json = serde_json::to_string(v).map_err(|_| AttachmentError::Encode)?;
            Ok([("json".into(), Tag::String(json.as_str().into()))].into())
        },
        decode: |data: &Compound| match data.get(&"json".into()) {
            Some(Tag::String(s)) => {
                serde_json::from_str(&s.to_string_lossy()).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    }),
    copy_on_death: false,
    sync: false,
};

const REAPER_BOSS_BAR_ID: u128 = 0x4D43_415F_5245_4150_4552_0000_0000_0001;

pub fn hooks() -> Box<dyn Hooks> {
    Box::new(McaMod::default())
}

#[derive(Clone, Debug)]
struct ActiveInteraction {
    entity_id: u32,
    player_name: String,
    is_creative: bool,
    emeralds_count: u32,
    held_item: Option<(String, u32)>,
    chest_window: Option<i32>,
    /// Sub-pregunta activa en el menú cofre de Starling (Android), si corresponde.
    chest_prompt: Option<DialoguePromptData>,
}

#[derive(Clone, Debug)]
struct PendingChestOpen {
    player_uuid: u128,
    player_name: String,
    is_creative: bool,
    emeralds_count: u32,
    entity_id: u32,
    held_item: Option<(String, u32)>,
}

#[derive(Clone, Debug)]
struct PendingInventoryOpen {
    player_uuid: u128,
    player_name: String,
    entity_id: u32,
}

#[derive(Clone, Debug)]
struct ActiveInventoryMenu {
    entity_id: u32,
    player_name: String,
    window: i32,
}

/// Destino persistente de navegación A* para tareas autónomas (`Chore`) y guardias (`Guard`).
#[derive(Clone, Debug)]
struct NavTarget {
    pos: [f64; 3],
    look_at: [f64; 3],
    reach: i32,
    stop_dist: f64,
    speed: f64,
    last_path_tick: u64,
}

/// Evento de logro oficial MCA diferido a `tick()` para que `host.trigger_criterion`
/// siempre encuentre al jugador fuera de `acting_player`.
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

#[derive(Default)]
struct McaMod {
    next_nonce: AtomicU64,
    server_ticks: AtomicU64,
    catalog: RwLock<McaCatalog>,
    last_interacted: RwLock<HashMap<u128, u32>>,
    /// Jugadores que respondieron `HelloAck` (cliente Horizon nativo PC con `InteractScreen`).
    native_clients: RwLock<HashSet<u128>>,
    /// Sesiones de interacción activas en servidor.
    active_interactions: RwLock<HashMap<u128, ActiveInteraction>>,
    /// Cola diferida 1 tick para abrir menús cofre (Horizon no permite `open_menu` dentro de `interact_entity`).
    pending_chest_opens: Mutex<Vec<PendingChestOpen>>,
    /// Cola diferida 1 tick para abrir el inventario persistente de 27 slots de un aldeano.
    pending_inv_opens: Mutex<Vec<PendingInventoryOpen>>,
    /// Sesiones activas de menú de inventario de aldeano (`player_uuid -> ActiveInventoryMenu`).
    active_inv_menus: RwLock<HashMap<u128, ActiveInventoryMenu>>,
    /// Cola diferida 1 tick para abrir el Plano de Aldea (`mca:blueprint`, `true`) o Registro Civil (`false`).
    /// Horizon intercambia al jugador fuera de `server_players` durante `use_item`, por lo que `net_send_to_player`
    /// y `open_menu` deben ejecutarse en `tick()`.
    pending_bp_opens: Mutex<Vec<(u128, bool)>>,
    /// Cola diferida 1 tick para abrir libros de lore MCA (`mca:book_*`).
    pending_book_opens: Mutex<Vec<(u128, String)>>,
    /// Cola diferida 1 tick para abrir Rastreador (`tracker`) o Silbato (`whistle`).
    pending_tracker_opens: Mutex<Vec<(u128, String)>>,
    /// Ventana activa del menú cofre de Plano de Aldea en Starling (`player_uuid -> window_id`).
    active_bp_menus: RwLock<HashMap<u128, i32>>,
    /// Cola diferida `(player_uuid, trigger_tick)` para abrir `DestinyScreen` (PC) o menú Destino (Starling).
    pending_destiny_opens: Mutex<Vec<(u128, u64)>>,
    /// Menú cofre activo de `Destiny` en Starling Android (`player_uuid -> (window_id, gender)`).
    active_destiny_menus: RwLock<HashMap<u128, (i32, Gender)>>,
    /// Instancias vivas del boss `mca:grim_reaper` (`entity_id -> ReaperCombatState`).
    active_reapers: RwLock<HashMap<u32, ReaperCombatState>>,
    /// Jugadores viendo actualmente la barra de boss púrpura de la Parca.
    reaper_bar_viewers: RwLock<HashSet<u128>>,
    /// Ventana temporal para abrir el comercio vanilla al pulsar `Comerciar`.
    trade_armed: RwLock<HashMap<u128, (u32, Instant)>>,
    /// Aldeanos activos con `MoveState::Follow` (`entity_id -> target_player_uuid_hex`).
    following_villagers: RwLock<HashMap<u32, String>>,
    /// Aldeanos jóvenes (`Baby`/`Toddler`/`Child`/`Teen`) rastreados para crecimiento progresivo en `tick()`.
    growing_villagers: RwLock<HashSet<u32>>,
    /// Aldeanos ejecutando una tarea autónoma (`Chore != None`).
    chore_villagers: RwLock<HashSet<u32>>,
    /// Aldeanos en modo guardia (`is_guard == true`).
    guard_villagers: RwLock<HashSet<u32>>,
    /// Destinos activos de navegación A* real (`mob_navigate` / `mob_stop` / `mob_look_at`).
    active_nav_targets: RwLock<HashMap<u32, NavTarget>>,
    /// Todos los aldeanos MCA actualmente cargados en el mundo (para sincronizar residentes de aldeas).
    loaded_villagers: RwLock<HashSet<u32>>,
    /// Aldeanos zombi MCA cargados (para temporizador de curación y render zombificado).
    loaded_zombies: RwLock<HashSet<u32>>,
    /// Última vida registrada por aldeano vivo para detectar mordidas de zombi (`ZOMBIE_BITE_INFECTION_CHANCE`).
    last_villager_hp: RwLock<HashMap<u32, f32>>,
    /// Entidades en conversión aldeano <-> zombi para no enterrarlas en lápidas al reemplazarlas.
    converting_entities: RwLock<HashSet<u32>>,
    /// Último estado de sueño sincronizado por aldeano (`1=north, 2=south, 3=west, 4=east`, `None`=despierto).
    sleeping_states: RwLock<HashMap<u32, Option<u8>>>,
    /// Cola diferida de criterios de logros oficiales MCA (`data/mca/advancement/*.json`) drenada en `tick()`.
    pending_advancements: Mutex<Vec<(u128, PendingAdvancement)>>,
    /// Mobs vivos rastreados (`entity_id -> kind`) para caza (`Hunt`) y combate de guardias (`Guard`).
    tracked_mobs: RwLock<HashMap<u32, String>>,
    /// Caché cliente de aldeanos visibles para render humanoide 64x64.
    client_villagers: RwLock<HashMap<u32, VillagerData>>,
    /// Estado cliente de `InteractScreen` abierto.
    client_ui: RwLock<Option<InteractUiState>>,
    /// Cola de acciones cliente encoladas desde hooks `&dyn Host` y drenadas en `frame`.
    pending_client: Mutex<Vec<PendingClientAction>>,
}

fn is_mca_villager_kind(kind: &str) -> bool {
    matches!(
        kind,
        "mca:male_villager" | "mca:female_villager" | "minecraft:villager"
    )
}

fn is_mca_zombie_villager_kind(kind: &str) -> bool {
    matches!(
        kind,
        "mca:male_zombie_villager" | "mca:female_zombie_villager" | "minecraft:zombie_villager"
    )
}

fn is_mca_villager_or_zombie_kind(kind: &str) -> bool {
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

fn apply_visible_name(host: &mut dyn Host, entity_id: u32, name: &str) {
    if let Some(entity_ref) = host.entity(entity_id) {
        let nbt: Compound = [
            ("CustomName".into(), Tag::String(name.into())),
            ("CustomNameVisible".into(), Tag::Byte(1)),
        ]
        .into();
        let _ = host.entity_merge_nbt(entity_ref, nbt);
    }
}

fn villager_uuid_hex(host: &mut dyn Host, entity_id: u32) -> String {
    if let Some(ent_ref) = host.entity(entity_id)
        && let Some(u) = host.entity_uuid(ent_ref)
    {
        return uuid_hex(u);
    }
    uuid_hex(entity_id as u128)
}

fn hold_villager_for_interaction(host: &mut dyn Host, entity_id: u32, player_pos: [f64; 3]) {
    let Some(entity_ref) = host.entity(entity_id) else {
        return;
    };
    if let Some(vpos) = host.entity_position(entity_ref) {
        let dx = player_pos[0] - vpos[0];
        let dz = player_pos[2] - vpos[2];
        if dx * dx + dz * dz > 1e-4 {
            let yaw = (-dx).atan2(dz).to_degrees() as f32;
            let _ = host.entity_set_rotation(entity_ref, yaw, 0.0);
            let _ = host.entity_set_head_yaw(entity_ref, yaw);
        }
    }
    let nbt: Compound = [("NoAI".into(), Tag::Byte(1))].into();
    let _ = host.entity_merge_nbt(entity_ref, nbt);
}

fn release_villager_from_interaction(host: &mut dyn Host, entity_id: u32) {
    // Si el aldeano está en modo `Stay`, mantener `NoAI: 1`.
    let staying = VILLAGER_DATA
        .get_existing(host, Holder::Entity(entity_id))
        .ok()
        .flatten()
        .is_some_and(|d| d.move_state == MoveState::Stay);
    if !staying
        && let Some(entity_ref) = host.entity(entity_id)
    {
        let nbt: Compound = [("NoAI".into(), Tag::Byte(0))].into();
        let _ = host.entity_merge_nbt(entity_ref, nbt);
    }
}

fn read_vanilla_profession(host: &mut dyn Host, entity_id: u32) -> Option<String> {
    let entity_ref = host.entity(entity_id)?;
    let nbt = host.entity_nbt(entity_ref)?;
    let Tag::Compound(vdata) = nbt.get(&"VillagerData".into())? else {
        return None;
    };
    let Tag::String(prof) = vdata.get(&"profession".into())? else {
        return None;
    };
    Some(normalize_profession(&prof.to_string_lossy()))
}

/// Detecta si un aldeano está en pose `sleeping` y devuelve la orientación de su cama
/// (`1=north`, `2=south`, `3=west`, `4=east`) igual que `villager::bed_facing_code`.
fn detect_sleeping_facing(host: &dyn Host, entity_id: u32) -> Option<u8> {
    let ent_ref = host.entity(entity_id)?;
    if host.entity_pose(ent_ref) != Some("sleeping") {
        return None;
    }
    let pos = host.entity_position(ent_ref)?;
    let bx = pos[0].floor() as i32;
    let by = pos[1].floor() as i32;
    let bz = pos[2].floor() as i32;
    for dy in [0, -1, 1] {
        let p = [bx, by + dy, bz];
        if host.block(p).ends_with("_bed") {
            return Some(match host.block_property(p, "facing").as_deref() {
                Some("north") => 1,
                Some("south") => 2,
                Some("west") => 3,
                _ => 4,
            });
        }
    }
    Some(1)
}

fn named_stack(item_id: &str, label: &str) -> ItemStack {
    let mut stack = ItemStack::new(item_id, 1);
    let data = StackData {
        custom_name: Some(Tag::String(label.into())),
        ..Default::default()
    };
    stack.extra = Some(Box::new(data));
    stack
}

fn build_starling_chest_items(
    villager: &VillagerData,
    hearts: i32,
    viewer_hex: &str,
    held_item: Option<&str>,
) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; 27];
    let rel = villager.relationship_for(viewer_hex);
    let info_label = format!(
        "{} ({}, {}) | {}♥ | {}",
        villager.name,
        villager.profession_label_es(),
        villager.move_state.label_es(),
        hearts,
        rel.label_es(villager.spouse_name.as_deref())
    );
    slots[CHEST_INFO_SLOT] = Some(named_stack("minecraft:paper", &info_label));

    for &(slot_idx, action) in STARLING_CHEST_ACTIONS {
        let (icon, label) = match action {
            StarlingSlotAction::MainAnswer(_, title, icon) => (icon, title.to_owned()),
            StarlingSlotAction::Gift => {
                if let Some(item_id) = held_item {
                    let short = item_id
                        .split(':')
                        .nth(1)
                        .unwrap_or(item_id)
                        .replace('_', " ");
                    (item_id, format!("Regalar: {short}"))
                } else {
                    ("minecraft:emerald", "Regalar (mano vacia)".to_owned())
                }
            }
            StarlingSlotAction::Trade => {
                if villager.can_trade() {
                    (
                        "minecraft:emerald",
                        format!("Comerciar ({})", villager.profession_label_es()),
                    )
                } else {
                    (
                        "minecraft:gray_stained_glass_pane",
                        "Comerciar (sin profesion)".to_owned(),
                    )
                }
            }
            StarlingSlotAction::CycleMove => {
                let next_lbl = match villager.move_state {
                    MoveState::Move => "Orden: Seguir (ahora Libre)",
                    MoveState::Follow => "Orden: Quedarse (ahora Siguiendo)",
                    MoveState::Stay => "Orden: Moverse libre (ahora Quieto)",
                };
                ("minecraft:lead", next_lbl.to_owned())
            }
            StarlingSlotAction::FamilyTree => ("mca:family_tree", "Ver arbol familiar".to_owned()),
            StarlingSlotAction::Procreate => {
                if rel == RelationshipState::MarriedToPlayer {
                    ("mca:baby_boy", "Procrear (tener bebe)".to_owned())
                } else {
                    (
                        "minecraft:gray_stained_glass_pane",
                        "Procrear (requiere estar casados)".to_owned(),
                    )
                }
            }
            StarlingSlotAction::Inventory => {
                ("minecraft:chest", "Abrir inventario del aldeano".to_owned())
            }
            StarlingSlotAction::CycleChore => (
                "minecraft:iron_hoe",
                format!("Tarea: {} (toca para cambiar)", villager.chore.label_es()),
            ),
            StarlingSlotAction::ToggleGuard => (
                "minecraft:iron_sword",
                if villager.is_guard {
                    "Guardia: ACTIVO (toca para desactivar)".to_owned()
                } else {
                    "Guardia: INACTIVO (toca para activar)".to_owned()
                },
            ),
        };
        slots[slot_idx] = Some(named_stack(icon, &label));
    }

    slots[CHEST_CLOSE_SLOT] = Some(named_stack("minecraft:barrier", "Cerrar conversacion"));
    slots
}

/// Convierte el inventario persistente de 27 slots de un aldeano a `Vec<Option<ItemStack>>`.
fn build_villager_inventory_items(villager: &VillagerData) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; VILLAGER_INVENTORY_SIZE];
    for (i, st_opt) in villager
        .inventory
        .iter()
        .take(VILLAGER_INVENTORY_SIZE)
        .enumerate()
    {
        if let Some(st) = st_opt
            && st.count > 0
        {
            let mut stack = ItemStack::new(&st.item, st.count);
            stack.damage = st.damage;
            slots[i] = Some(stack);
        }
    }
    slots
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

fn read_entity_health_opt(host: &mut dyn Host, entity_id: u32) -> Option<f32> {
    let ent_ref = host.entity(entity_id)?;
    let nbt = host.entity_nbt(ent_ref)?;
    match nbt.get(&"Health".into()) {
        Some(Tag::Float(bits)) => Some(f32::from_bits(*bits)),
        Some(Tag::Double(bits)) => Some(f64::from_bits(*bits) as f32),
        Some(Tag::Int(hp)) => Some(*hp as f32),
        _ => None,
    }
}

fn read_entity_health(host: &mut dyn Host, entity_id: u32) -> f32 {
    read_entity_health_opt(host, entity_id).unwrap_or(0.0)
}

fn set_single_block(host: &mut dyn Host, dim: &str, pos: [i32; 3], block_state: &str) -> bool {
    let mut edit = NativeBlockEdit::default();
    edit.palette.push(block_state.to_owned());
    edit.runs.push(NativeBlockRun {
        x: pos[0],
        y: pos[1],
        z: pos[2],
        height: 1,
        surface: None,
        block: 0,
        only: None,
    });
    host.edit_blocks(dim, &edit).is_ok()
}

/// Registra o actualiza un destino de navegación A* real (`mob_navigate` + `mob_look_at`)
/// para que el aldeano camine hacia el objetivo cada tick sin pelear contra su Brain vanilla.
fn set_nav_target(
    targets: &RwLock<HashMap<u32, NavTarget>>,
    host: &mut dyn Host,
    entity_id: u32,
    pos: [f64; 3],
    look_at: [f64; 3],
    reach: i32,
    stop_dist: f64,
    speed: f64,
    now: u64,
) -> f64 {
    let Some(ent_ref) = host.entity(entity_id) else {
        return f64::MAX;
    };
    let Some(vpos) = host.entity_position(ent_ref) else {
        return f64::MAX;
    };
    let dist = dist_sq(vpos, pos).sqrt();
    let need_repath = if let Ok(map) = targets.read() {
        match map.get(&entity_id) {
            Some(prev) => dist_sq(prev.pos, pos) > 1.0 || now.saturating_sub(prev.last_path_tick) >= 10,
            None => true,
        }
    } else {
        true
    };
    if dist > stop_dist {
        if need_repath || !host.mob_navigating("minecraft:overworld", entity_id) {
            let _ = host.mob_navigate("minecraft:overworld", entity_id, pos, reach, speed);
        }
    } else {
        let _ = host.mob_stop("minecraft:overworld", entity_id);
    }
    let _ = host.mob_look_at("minecraft:overworld", entity_id, look_at);
    if let Ok(mut map) = targets.write() {
        map.insert(
            entity_id,
            NavTarget {
                pos,
                look_at,
                reach,
                stop_dist,
                speed,
                last_path_tick: now,
            },
        );
    }
    dist
}

fn clear_nav_target(targets: &RwLock<HashMap<u32, NavTarget>>, host: &mut dyn Host, entity_id: u32) {
    if let Ok(mut map) = targets.write() {
        map.remove(&entity_id);
    }
    let _ = host.mob_stop("minecraft:overworld", entity_id);
}

/// Construye el menú cofre de sub-opciones para un `DialoguePromptData` en Starling (Android).
fn build_starling_subprompt_items(
    villager: &VillagerData,
    prompt: &DialoguePromptData,
) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; 27];
    let header = if prompt.question_text.is_empty() {
        format!("{}: elige una opcion", villager.name)
    } else {
        format!("{}: {}", villager.name, prompt.question_text)
    };
    slots[CHEST_INFO_SLOT] = Some(named_stack("minecraft:writable_book", &header));

    for (idx, (_ans_id, label)) in prompt.answers.iter().enumerate() {
        let Some(&slot_idx) = CHEST_SUB_SLOTS.get(idx) else {
            break;
        };
        slots[slot_idx] = Some(named_stack("minecraft:paper", label));
    }

    slots[CHEST_BACK_SLOT] = Some(named_stack("minecraft:arrow", "< Volver al menu principal"));
    slots[CHEST_CLOSE_SLOT] = Some(named_stack("minecraft:barrier", "Cerrar conversacion"));
    slots
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn load_family_tree(host: &mut dyn Host) -> FamilyTree {
    FAMILY_TREE
        .get_existing(host, Holder::Level)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn save_family_tree(host: &mut dyn Host, tree: FamilyTree) {
    let _ = FAMILY_TREE.set(host, Holder::Level, tree);
}

fn load_player_family(host: &mut dyn Host, player_uuid: u128) -> PlayerFamilyData {
    PLAYER_FAMILY
        .get_existing(host, Holder::Player(player_uuid))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn save_player_family(host: &mut dyn Host, player_uuid: u128, data: PlayerFamilyData) {
    let _ = PLAYER_FAMILY.set(host, Holder::Player(player_uuid), data);
}

fn load_village_manager(host: &mut dyn Host) -> VillageManager {
    VILLAGE_MANAGER
        .get_existing(host, Holder::Level)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn save_village_manager(host: &mut dyn Host, vm: VillageManager) {
    let _ = VILLAGE_MANAGER.set(host, Holder::Level, vm);
}

fn load_graveyard_manager(host: &mut dyn Host) -> GraveyardManager {
    GRAVEYARD_MANAGER
        .get_existing(host, Holder::Level)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn save_graveyard_manager(host: &mut dyn Host, gm: GraveyardManager) {
    let _ = GRAVEYARD_MANAGER.set(host, Holder::Level, gm);
}

fn load_crib_manager(host: &mut dyn Host) -> CribManager {
    CRIB_MANAGER
        .get_existing(host, Holder::Level)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn save_crib_manager(host: &mut dyn Host, cm: CribManager) {
    let _ = CRIB_MANAGER.set(host, Holder::Level, cm);
}

/// Construye el menú cofre de 3 filas de `Destiny` para Starling (Android).
fn build_starling_destiny_items(gender: Gender, village_name: Option<&str>) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; 27];
    let g_lbl = match gender {
        Gender::Male => "Genero: Hombre (toca para cambiar)",
        Gender::Female => "Genero: Mujer (toca para cambiar)",
    };
    slots[4] = Some(named_stack("mca:family_tree", g_lbl));
    if let Some(vn) = village_name {
        slots[11] = Some(named_stack("minecraft:emerald", &format!("Empezar en la aldea ({vn})")));
    } else {
        slots[11] = Some(named_stack("minecraft:gray_dye", "Aldea (aun no descubierta)"));
    }
    slots[13] = Some(named_stack("minecraft:compass", "Quedarse aqui (En algun lugar)"));
    slots[15] = Some(named_stack("minecraft:wooden_axe", "Explorador (+equipo inicial)"));
    slots[CHEST_CLOSE_SLOT] = Some(named_stack("minecraft:barrier", "Decidir mas tarde"));
    slots
}

/// Construye el menú cofre de 3 filas del Plano de Aldea (`mca:blueprint`) para Starling (Android).
fn build_starling_blueprint_items(bp: &BlueprintSummary) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; 27];
    let info = format!(
        "{} | Rango: {} | Rep: {} | Pob: {}/{} | Imp: {}%",
        bp.village_name,
        bp.rank.label_es(),
        bp.reputation,
        bp.population,
        bp.max_population,
        bp.tax_percent
    );
    slots[4] = Some(named_stack("mca:blueprint", &info));
    slots[11] = Some(named_stack("minecraft:oak_door", "Escanear edificio aqui"));
    slots[12] = Some(named_stack("minecraft:red_dye", "Bajar impuestos (-10%)"));
    slots[13] = Some(named_stack("minecraft:lime_dye", "Subir impuestos (+10%)"));
    slots[14] = Some(named_stack(
        "minecraft:emerald",
        &format!("Cobrar impuestos ({} esmeraldas)", bp.pending_tax_emeralds),
    ));
    slots[15] = Some(named_stack(
        "mca:civil_registry",
        "Ver edificios, rangos y residentes en chat",
    ));
    slots[CHEST_CLOSE_SLOT] = Some(named_stack("minecraft:barrier", "Cerrar plano"));
    slots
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

/// Comprueba si la columna `(x, y, z)` tiene techo sólido entre `y+2..=y+10` (fiel a `FloorGeometry`).
fn has_roof_above(host: &dyn Host, x: i32, y: i32, z: i32) -> Option<i32> {
    for dy in 2..=10 {
        let blk = host.block([x, y + dy, z]);
        if is_roof_block(&blk) {
            return Some(y + dy);
        }
    }
    None
}

/// Bloques transitables dentro de una habitación (las paredes, puertas, cercas y muebles bloquean el BFS
/// para no cruzar a pasillos exteriores ni a casas vecinas).
fn is_room_passable(b: &str) -> bool {
    if is_air_like(b) {
        return true;
    }
    if b.ends_with("_door") || b.ends_with("_fence_gate") || b.ends_with("_fence") || b.ends_with("_wall") {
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
    host: &dyn Host,
    pos: [i32; 3],
    seen: &mut HashSet<[i32; 3]>,
    counts: &mut BTreeMap<String, usize>,
    head_beds: &mut usize,
    unknown_bed_blocks: &mut usize,
) {
    if !seen.insert(pos) {
        return;
    }
    let blk = host.block(pos);
    if is_air_like(&blk)
        || blk == "minecraft:dirt"
        || blk == "minecraft:grass_block"
        || blk == "minecraft:stone"
    {
        return;
    }
    // Conteo exacto 1:1 de camas por cabecera (`Building.java`: `BedBlock.PART == BedPart.HEAD`).
    if blk.ends_with("_bed") {
        match host.block_property(pos, "part").as_deref() {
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

/// Escáner 1:1 de habitación cerrada por flood-fill (`Building.java` / `RoomPartitioner` / `FloorGeometry`).
/// - En exteriores (sin techo): solo detecta edificios `grouped: true` (`town_center` campana, `graveyard` lápidas).
/// - En interiores (con techo): expande BFS dentro de paredes y puertas (`MIN_ROOM_AREA = 4`, máx 256 celdas)
///   sin atravesar paredes hacia casas vecinas, y cuenta camas exactas por `part=head`.
fn scan_building_around(
    host: &dyn Host,
    start: [i32; 3],
    catalog: &McaCatalog,
) -> Result<(mca_core::village::BuildingTypeDef, usize, [i32; 3]), &'static str> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen: HashSet<[i32; 3]> = HashSet::new();
    let mut head_beds = 0usize;
    let mut unknown_bed_blocks = 0usize;

    let Some(_start_ceil) = has_roof_above(host, start[0], start[1], start[2]) else {
        // Exterior sin techo: solo estructuras exteriores oficiales (`grouped: true`: campana / cementerio)
        for dy in -1..=4 {
            for dx in -6..=6 {
                for dz in -6..=6 {
                    let pos = [start[0] + dx, start[1] + dy, start[2] + dz];
                    let blk = host.block(pos);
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
        let ceil_y = has_roof_above(host, x, y, z).unwrap_or(y + 4).min(y + 6);
        sum_x += x as i64;
        sum_z += z as i64;
        min_y = min_y.min(y);

        // Registrar bloques interiores de esta columna desde el suelo hasta el techo
        for by in y..ceil_y {
            record_scanned_block(
                host,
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

            // Registrar bloques perimetrales (mesas de trabajo, cofres, hornos, librerías, puertas, barrotes...)
            // sin cruzar paredes ni contar camas fuera del techo.
            for by in y..=(y + 2).min(ceil_y) {
                let p = [nx, by, nz];
                let nblk = host.block(p);
                if nblk.ends_with("_bed") && has_roof_above(host, nx, by, nz).is_none() {
                    continue;
                }
                record_scanned_block(
                    host,
                    p,
                    &mut seen,
                    &mut counts,
                    &mut head_beds,
                    &mut unknown_bed_blocks,
                );
            }

            // Expandir solo por celdas transitables (puertas y paredes cortan el flood-fill;
            // solo sube a `y + 1` por escaleras/losas para no colarse por ventanas abiertas).
            let cur_blk = host.block([x, y, z]);
            let can_step_up = cur_blk.ends_with("_stairs")
                || cur_blk.ends_with("_slab")
                || {
                    let next_step = host.block([nx, y, nz]);
                    next_step.ends_with("_stairs") || next_step.ends_with("_slab")
                };
            let candidate_ys: &[i32] = if can_step_up { &[y, y + 1, y - 1] } else { &[y, y - 1] };
            for &ny in candidate_ys {
                let npos = [nx, ny, nz];
                if visited.contains(&npos) {
                    break;
                }
                let floor_below = host.block([nx, ny - 1, nz]);
                if is_air_like(&floor_below) {
                    continue;
                }
                let b0 = host.block([nx, ny, nz]);
                let b1 = host.block([nx, ny + 1, nz]);
                if is_room_passable(&b0) && is_room_passable(&b1) {
                    if has_roof_above(host, nx, ny, nz).is_some() {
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

impl McaMod {
    fn next_seed(&self, mix: u64) -> u64 {
        let seq = self.next_nonce.fetch_add(1, Ordering::Relaxed) + 1;
        let mut rng = Rng64::new(seq ^ mix.rotate_left(17));
        rng.next_u64()
    }

    fn queue_client_action(&self, action: PendingClientAction) {
        if let Ok(mut queue) = self.pending_client.lock() {
            queue.push(action);
        }
    }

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

    fn flush_pending_advancements(&self, host: &mut dyn Host) {
        let batch: Vec<(u128, PendingAdvancement)> = {
            if let Ok(mut q) = self.pending_advancements.lock() {
                if q.is_empty() {
                    return;
                }
                std::mem::take(&mut *q)
            } else {
                return;
            }
        };
        for (uuid, adv) in batch {
            match adv {
                PendingAdvancement::Generic(event_name) => {
                    let test = |c: &NativeCriterion<'_>| {
                        c.conditions["event"].as_str() == Some(event_name)
                    };
                    let _ = host.trigger_criterion(uuid, "mca:generic_event", &test);
                }
                PendingAdvancement::Hearts {
                    hearts,
                    increase,
                    source,
                } => {
                    let test = |c: &NativeCriterion<'_>| {
                        if let Some(src) = c.conditions["source"].as_str()
                            && src != source
                        {
                            return false;
                        }
                        if let Some(min_h) = c.conditions["hearts"]["min"].as_i64()
                            && (hearts as i64) < min_h
                        {
                            return false;
                        }
                        if let Some(min_inc) = c.conditions["increase"]["min"].as_i64()
                            && (increase as i64) < min_inc
                        {
                            return false;
                        }
                        true
                    };
                    let _ = host.trigger_criterion(uuid, "mca:hearts", &test);
                }
                PendingAdvancement::Baby { count } => {
                    let test = |c: &NativeCriterion<'_>| {
                        let req = c.conditions["count"].as_i64().unwrap_or(1);
                        (count as i64) >= req
                    };
                    let _ = host.trigger_criterion(uuid, "mca:baby", &test);
                }
                PendingAdvancement::Family {
                    children,
                    grandchildren,
                } => {
                    let test = |c: &NativeCriterion<'_>| {
                        if let Some(min_c) = c.conditions["children"]["min"].as_i64()
                            && (children as i64) < min_c
                        {
                            return false;
                        }
                        if let Some(min_g) = c.conditions["grandchildren"]["min"].as_i64()
                            && (grandchildren as i64) < min_g
                        {
                            return false;
                        }
                        true
                    };
                    let _ = host.trigger_criterion(uuid, "mca:family", &test);
                }
                PendingAdvancement::ChildAgeState(state_str) => {
                    let test = |c: &NativeCriterion<'_>| {
                        c.conditions["state"].as_str() == Some(state_str)
                    };
                    let _ = host.trigger_criterion(uuid, "mca:child_age_state_change", &test);
                }
                PendingAdvancement::Rank(rank_str) => {
                    let test = |c: &NativeCriterion<'_>| {
                        c.conditions["rank"].as_str() == Some(rank_str)
                    };
                    let _ = host.trigger_criterion(uuid, "mca:rank", &test);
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

    fn ensure_villager_data(
        &self,
        host: &mut dyn Host,
        entity_id: u32,
        kind: &str,
        pos_mix: u64,
    ) -> Option<VillagerData> {
        let holder = Holder::Entity(entity_id);
        let is_zombie_kind = is_mca_zombie_villager_kind(kind);
        let vanilla_prof = if kind == "minecraft:villager" {
            read_vanilla_profession(host, entity_id)
        } else {
            None
        };

        if let Ok(Some(mut existing)) = VILLAGER_DATA.get_existing(host, holder) {
            if is_zombie_kind && !existing.is_zombie {
                existing.is_zombie = true;
                existing.infection_progress = 1.0;
                let _ = VILLAGER_DATA.set(host, holder, existing.clone());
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
                    let _ = VILLAGER_DATA.set(host, holder, existing.clone());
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
            .and_then(|r| host.entity_position(r))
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

        if VILLAGER_DATA.set(host, holder, data.clone()).is_ok() {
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

    fn resolve_session_player(
        &self,
        host: &dyn Host,
        player_uuid: u128,
        entity_id: u32,
    ) -> Option<(String, [f64; 3], bool, Option<String>, u32)> {
        let players = host.server_players();
        let session = self
            .active_interactions
            .read()
            .ok()
            .and_then(|map| map.get(&player_uuid).cloned());

        let (player_name, player_pos, is_creative) =
            if let Some(p) = players.iter().find(|p| p.uuid == player_uuid) {
                (p.name.clone(), Some(p.position), p.game_mode == 1)
            } else if let Some(s) = session.as_ref() {
                (s.player_name.clone(), None, s.is_creative)
            } else {
                return None;
            };

        let ent_ref = host.entity(entity_id)?;
        let villager_pos = host
            .entity_position(ent_ref)
            .or(player_pos)
            .unwrap_or([0.0, 64.0, 0.0]);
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

    fn emit_reaction_fx(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        villager_pos: [f64; 3],
        positive: bool,
        negative: bool,
        hearts_delta: i32,
        married_now: bool,
        engaged_now: bool,
    ) {
        let fx_pos = [villager_pos[0], villager_pos[1] + 1.85, villager_pos[2]];
        if married_now {
            let _ = host.send_particles_to(
                player_uuid,
                &ParticleOptions::simple(ParticleType::Heart),
                None,
                fx_pos,
                [0.6, 0.5, 0.6],
                0.06,
                18,
                false,
            );
            let _ = host.play_sound_to(
                player_uuid,
                "minecraft:ui.toast.challenge_complete",
                "neutral",
                Some(fx_pos),
                0.9,
                1.0,
            );
        } else if engaged_now {
            let _ = host.send_particles_to(
                player_uuid,
                &ParticleOptions::simple(ParticleType::Heart),
                None,
                fx_pos,
                [0.5, 0.45, 0.5],
                0.05,
                12,
                false,
            );
            let _ = host.play_sound_to(
                player_uuid,
                "minecraft:entity.player.levelup",
                "neutral",
                Some(fx_pos),
                0.85,
                1.15,
            );
        } else if positive {
            let ptype = if hearts_delta >= 5 {
                ParticleType::Heart
            } else {
                ParticleType::HappyVillager
            };
            let _ = host.send_particles_to(
                player_uuid,
                &ParticleOptions::simple(ptype),
                None,
                fx_pos,
                [0.4, 0.4, 0.4],
                0.04,
                7,
                false,
            );
            let _ = host.play_sound_to(
                player_uuid,
                "minecraft:entity.villager.yes",
                "neutral",
                Some(fx_pos),
                0.9,
                1.0,
            );
        } else if negative {
            let _ = host.send_particles_to(
                player_uuid,
                &ParticleOptions::simple(ParticleType::AngryVillager),
                None,
                fx_pos,
                [0.4, 0.35, 0.4],
                0.04,
                5,
                false,
            );
            let _ = host.play_sound_to(
                player_uuid,
                "minecraft:entity.villager.no",
                "neutral",
                Some(fx_pos),
                0.9,
                1.0,
            );
        }
    }

    fn broadcast_villager_snapshot(&self, host: &mut dyn Host, entity_id: u32, data: &VillagerData) {
        let mut villager = data.clone();
        villager.sleeping_facing = if villager.is_zombie {
            None
        } else {
            detect_sleeping_facing(host, entity_id)
        };
        let snap = ServerToClient::VillagerSnapshot {
            entity_id,
            villager,
        };
        if let Ok(bytes) = encode_message(&snap) {
            for p in host.server_players() {
                let _ = host.net_send_to_player(p.uuid, CHANNEL_S2C, &bytes);
            }
        }
    }

    /// Convierte un aldeano vivo infectado en `mca:male_zombie_villager` / `mca:female_zombie_villager`
    /// preservando toda su identidad, genética, ropa, inventario y recuerdos (`Infectable.java`).
    fn convert_villager_to_zombie(
        &self,
        host: &mut dyn Host,
        old_id: u32,
        mut data: VillagerData,
    ) -> Option<u32> {
        let pos = host
            .entity(old_id)
            .and_then(|r| host.entity_position(r))?;
        data.is_zombie = true;
        data.infection_progress = 1.0;
        data.cure_ticks = 0;
        data.sleeping_facing = None;
        data.move_state = MoveState::Move;
        data.follow_player = None;
        data.chore = Chore::None;
        data.chore_owner = None;
        data.is_guard = false;

        let z_name = format!("{} (Zombi)", data.name);
        let nbt: Compound = [
            ("CustomName".into(), Tag::String(z_name.as_str().into())),
            ("CustomNameVisible".into(), Tag::Byte(1)),
        ]
        .into();
        let kind = data.gender.zombie_entity_kind();
        let new_id = host.summon("minecraft:overworld", kind, pos, nbt)?;
        let _ = VILLAGER_DATA.set(host, Holder::Entity(new_id), data.clone());
        if let Ok(mut z) = self.loaded_zombies.write() {
            z.insert(new_id);
        }
        if let Ok(mut mobs) = self.tracked_mobs.write() {
            mobs.insert(new_id, kind.to_owned());
        }
        if let Ok(mut conv) = self.converting_entities.write() {
            conv.insert(old_id);
        }
        let _ = host.kill_mob("minecraft:overworld", old_id);
        self.broadcast_villager_snapshot(host, new_id, &data);

        for p in host.server_players() {
            if dist_sq(p.position, pos) <= 48.0 * 48.0 {
                let _ = host.play_sound_to(
                    p.uuid,
                    "minecraft:entity.zombie_villager.converted",
                    "hostile",
                    Some(pos),
                    1.0,
                    1.0,
                );
                let _ = host.send_particles_to(
                    p.uuid,
                    &ParticleOptions::simple(ParticleType::Smoke),
                    None,
                    [pos[0], pos[1] + 1.0, pos[2]],
                    [0.45, 0.7, 0.45],
                    0.03,
                    16,
                    false,
                );
                host.tell(
                    p.uuid,
                    Text::literal(format!(
                        "[MCA] ☣ ¡{} se ha transformado en aldeano zombi! Usa una Manzana Dorada para curarlo.",
                        data.name
                    )),
                );
            }
        }
        Some(new_id)
    }

    /// Convierte un aldeano zombi curado de vuelta a `minecraft:villager` vivo preservando su `VillagerData` completo.
    fn cure_zombie_to_villager(
        &self,
        host: &mut dyn Host,
        old_id: u32,
        mut data: VillagerData,
    ) -> Option<u32> {
        let pos = host
            .entity(old_id)
            .and_then(|r| host.entity_position(r))?;
        data.cure();
        let vdata_nbt: Compound = [
            ("profession".into(), Tag::String(data.profession.as_str().into())),
            ("type".into(), Tag::String("minecraft:plains".into())),
            ("level".into(), Tag::Int(1)),
        ]
        .into();
        let nbt: Compound = [
            ("CustomName".into(), Tag::String(data.name.as_str().into())),
            ("CustomNameVisible".into(), Tag::Byte(1)),
            ("VillagerData".into(), Tag::Compound(vdata_nbt)),
        ]
        .into();
        let new_id = host.summon("minecraft:overworld", "minecraft:villager", pos, nbt)?;
        let _ = VILLAGER_DATA.set(host, Holder::Entity(new_id), data.clone());
        self.sync_tracking_sets(new_id, &data);
        self.sync_villager_into_village(host, new_id, &data, None);
        if let Ok(mut conv) = self.converting_entities.write() {
            conv.insert(old_id);
        }
        let _ = host.kill_mob("minecraft:overworld", old_id);
        self.broadcast_villager_snapshot(host, new_id, &data);

        for p in host.server_players() {
            if dist_sq(p.position, pos) <= 48.0 * 48.0 {
                let _ = host.play_sound_to(
                    p.uuid,
                    "minecraft:entity.zombie_villager.converted",
                    "neutral",
                    Some(pos),
                    1.0,
                    1.0,
                );
                let _ = host.send_particles_to(
                    p.uuid,
                    &ParticleOptions::simple(ParticleType::Heart),
                    None,
                    [pos[0], pos[1] + 1.4, pos[2]],
                    [0.5, 0.5, 0.5],
                    0.05,
                    14,
                    false,
                );
                host.tell(
                    p.uuid,
                    Text::literal(format!(
                        "[MCA] ♥ ¡{} ha sido curado y recuperó su vida normal!",
                        data.name
                    )),
                );
            }
        }
        Some(new_id)
    }

    /// Hace nacer un bebé (`BabyRecord`) como infante (`AgeStage::Toddler`) en `spawn_pos`, registrándolo en `FamilyTree`.
    fn spawn_child_from_baby(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        dimension: &str,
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

        let vdata_nbt: Compound = [
            ("profession".into(), Tag::String("minecraft:none".into())),
            ("type".into(), Tag::String("minecraft:plains".into())),
            ("level".into(), Tag::Int(1)),
        ]
        .into();
        let nbt: Compound = [
            ("CustomName".into(), Tag::String(child_data.name.as_str().into())),
            ("CustomNameVisible".into(), Tag::Byte(1)),
            ("VillagerData".into(), Tag::Compound(vdata_nbt)),
        ]
        .into();
        let eid = host.summon(dimension, "minecraft:villager", spawn_pos, nbt)?;
        let _ = VILLAGER_DATA.set(host, Holder::Entity(eid), child_data.clone());
        self.sync_tracking_sets(eid, &child_data);
        self.broadcast_villager_snapshot(host, eid, &child_data);
        let child_uuid = villager_uuid_hex(host, eid);
        let mut tree = load_family_tree(host);
        tree.record_birth(
            &FamilyTree::villager_node_id(&child_uuid),
            &child_data.name,
            child_data.gender,
            child_data.father_id.as_deref(),
            child_data.mother_id.as_deref(),
        );
        save_family_tree(host, tree);
        self.emit_reaction_fx(host, player_uuid, spawn_pos, true, false, 15, true, false);
        Some((eid, child_data.name))
    }

    fn handle_dialogue_step(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        question_and_answer: Option<(&str, &str)>,
        via_chest_menu: bool,
    ) {
        let Some((player_name, villager_pos, _is_creative, held_item_id, emeralds_count)) =
            self.resolve_session_player(host, player_uuid, entity_id)
        else {
            host.tell(
                player_uuid,
                Text::literal("[MCA] Estás demasiado lejos del aldeano."),
            );
            if via_chest_menu {
                host.close_menu(player_uuid);
            }
            return;
        };

        let holder = Holder::Entity(entity_id);
        let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
            return;
        };

        let viewer = uuid_hex(player_uuid);
        let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
        let day_time = host.day_time();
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
        if data.is_babbling() {
            if let Some(ref sp) = out.speech {
                out.speech = Some(data.babble_speech(sp));
            }
        }

        // Si el diálogo emitió un comando especial (`procreate`, `divorceConfirm`, `trade`), delegar!
        if let Some(ref cmd) = out.command
            && matches!(cmd.as_str(), "procreate" | "divorceConfirm" | "trade")
        {
            let _ = VILLAGER_DATA.set(host, holder, data);
            self.handle_villager_command(host, player_uuid, entity_id, cmd, via_chest_menu);
            return;
        }

        let _ = VILLAGER_DATA.set(host, holder, data.clone());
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
            host.tell(
                player_uuid,
                Text::literal(format!("<{}> {}{}", data.name, speech, delta_str)),
            );
        }

        if via_chest_menu {
            if let Some(prompt) = out.next_prompt {
                if !prompt.silent && !prompt.question_text.is_empty() {
                    host.tell(
                        player_uuid,
                        Text::literal(format!("<{}> {}", data.name, prompt.question_text)),
                    );
                }
                let sub_items = build_starling_subprompt_items(&data, &prompt);
                if let Ok(mut map) = self.active_interactions.write()
                    && let Some(session) = map.get_mut(&player_uuid)
                {
                    session.chest_prompt = Some(prompt);
                }
                host.set_menu_items(player_uuid, sub_items);
            } else {
                if let Ok(mut map) = self.active_interactions.write()
                    && let Some(session) = map.get_mut(&player_uuid)
                {
                    session.chest_prompt = None;
                }
                let items =
                    build_starling_chest_items(&data, hearts, &viewer, held_item_id.as_deref());
                host.set_menu_items(player_uuid, items);
            }
            return;
        }

        if let Some(prompt) = out.next_prompt {
            let msg = ServerToClient::DialoguePrompt {
                entity_id,
                villager: data,
                player_hearts: hearts,
                relationship,
                prompt,
                analysis: out.analysis,
                hearts_delta: out.hearts_delta,
            };
            if let Ok(bytes) = encode_message(&msg) {
                let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
            }
        } else {
            let msg = ServerToClient::InteractFeedback {
                entity_id,
                can_trade: data.can_trade(),
                move_state: data.move_state,
                chore: data.chore,
                is_guard: data.is_guard,
                spouse_name: data.spouse_name.clone(),
                villager: data,
                player_hearts: hearts,
                relationship,
                held_item: held_item_id,
                speech: out.speech,
                hearts_delta: out.hearts_delta,
                success: !out.negative_fx,
                analysis: out.analysis,
                close_screen: out.close_screen,
            };
            if let Ok(bytes) = encode_message(&msg) {
                let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
            }
        }
    }

    fn send_feedback(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        data: &VillagerData,
        viewer: &str,
        held_item: Option<String>,
        speech: Option<String>,
        hearts_delta: i32,
        success: bool,
        analysis: Option<mca_core::interaction::Analysis>,
        close_screen: bool,
        via_chest_menu: bool,
    ) {
        let hearts = data.hearts_for(viewer);
        let relationship = data.relationship_for(viewer);
        if via_chest_menu {
            if let Some(ref sp) = speech {
                host.tell(player_uuid, Text::literal(format!("<{}> {}", data.name, sp)));
            }
            if close_screen {
                host.close_menu(player_uuid);
            } else {
                if let Ok(mut map) = self.active_interactions.write()
                    && let Some(s) = map.get_mut(&player_uuid)
                {
                    s.chest_prompt = None;
                }
                let items = build_starling_chest_items(data, hearts, viewer, held_item.as_deref());
                host.set_menu_items(player_uuid, items);
            }
            return;
        }
        let msg = ServerToClient::InteractFeedback {
            entity_id,
            can_trade: data.can_trade(),
            move_state: data.move_state,
            chore: data.chore,
            is_guard: data.is_guard,
            spouse_name: data.spouse_name.clone(),
            villager: data.clone(),
            player_hearts: hearts,
            relationship,
            held_item,
            speech,
            hearts_delta,
            success,
            analysis,
            close_screen,
        };
        if let Ok(bytes) = encode_message(&msg) {
            let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
        }
    }

    fn handle_villager_command(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        command: &str,
        via_chest_menu: bool,
    ) {
        let Some((player_name, villager_pos, is_creative, held_item_id, emeralds_count)) =
            self.resolve_session_player(host, player_uuid, entity_id)
        else {
            return;
        };

        let holder = Holder::Entity(entity_id);
        let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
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
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                // Cancelar inmediatamente cualquier ruta previa del Brain vanilla
                clear_nav_target(&self.active_nav_targets, host, entity_id);
                if new_state == MoveState::Stay {
                    if let Some(ent_ref) = host.entity(entity_id) {
                        let _ = host.entity_merge_nbt(ent_ref, [("NoAI".into(), Tag::Byte(1))].into());
                    }
                } else if new_state == MoveState::Move && via_chest_menu {
                    // Se libera al cerrar menú
                }
                let speech = match new_state {
                    MoveState::Follow => format!("¡Claro, {player_name}! Te sigo adonde vayas."),
                    MoveState::Stay => "Me quedaré justo aquí esperando.".to_owned(),
                    MoveState::Move => "¡Perfecto! Volveré a pasear libremente por la aldea.".to_owned(),
                };
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                    via_chest_menu,
                );
            }
            "procreate" => {
                let hearts = data.hearts_for(&viewer);
                let rel = data.relationship_for(&viewer);
                let now = self.server_ticks.load(Ordering::Relaxed);
                if rel != RelationshipState::MarriedToPlayer {
                    self.send_feedback(
                        host,
                        player_uuid,
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some("Primero debemos estar casados para formar una familia.".to_owned()),
                        0,
                        false,
                        None,
                        false,
                        via_chest_menu,
                    );
                    return;
                }
                if hearts < 100 {
                    self.send_feedback(
                        host,
                        player_uuid,
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some(format!(
                            "Necesitamos al menos 100 corazones juntos ({hearts}/100)."
                        )),
                        0,
                        false,
                        None,
                        false,
                        via_chest_menu,
                    );
                    return;
                }
                if data.traits.contains(&Trait::Infertile) {
                    self.send_feedback(
                        host,
                        player_uuid,
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some("Lo siento... no podemos tener hijos biológicos (rasgo Infértil).".to_owned()),
                        0,
                        false,
                        None,
                        false,
                        via_chest_menu,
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
                        host,
                        player_uuid,
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some(format!(
                            "Esperemos un poco antes de tener otro bebé ({secs}s)."
                        )),
                        0,
                        false,
                        None,
                        false,
                        via_chest_menu,
                    );
                    return;
                }

                let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
                let mut rng = Rng64::new(seed);
                let count = if rng.chance(TWIN_BABY_CHANCE) { 2 } else { 1 };
                let v_uuid = villager_uuid_hex(host, entity_id);
                let p_node = FamilyTree::player_node_id(&viewer);
                let v_node = FamilyTree::villager_node_id(&v_uuid);

                let mut pf = load_player_family(host, player_uuid);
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
                    // Usar stack plano (sin `custom_name`) para que `host.take_items` lo consuma
                    // limpiamente en Supervivencia cuando nazca el niño en `use_item`.
                    let stack = ItemStack::new(baby.item_id(), 1);
                    if host.give_stack(player_uuid, stack).is_none() {
                        given_labels.push(baby.gender.label_es());
                        pf.babies.push(baby);
                    }
                }

                if given_labels.is_empty() {
                    self.send_feedback(
                        host,
                        player_uuid,
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some("¡Tu inventario está lleno! Haz espacio para recibir al bebé.".to_owned()),
                        0,
                        false,
                        None,
                        false,
                        via_chest_menu,
                    );
                    return;
                }

                data.last_procreate_tick = now;
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                let total_children = {
                    let tree = load_family_tree(host);
                    tree.nodes.get(&p_node).map(|n| n.children.len()).unwrap_or(0) as i32
                        + pf.babies.len() as i32
                };
                save_player_family(host, player_uuid, pf);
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
                    "♥ ¡Son gemelos! Usa /mca name-baby <nombre> para nombrarlos y clic derecho cuando crezcan (o /mca grow).".to_owned()
                } else {
                    format!(
                        "♥ ¡Tenemos un bebé ({})! Usa /mca name-baby <nombre> para nombrarlo y clic derecho al crecer (o /mca grow).",
                        given_labels[0]
                    )
                };
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                    via_chest_menu,
                );
            }
            "divorceConfirm" => {
                if data.relationship_for(&viewer) != RelationshipState::MarriedToPlayer {
                    return;
                }
                let has_papers = held_item_id.as_deref() == Some("mca:divorce_papers");
                let penalty = if has_papers { -20 } else { -200 };
                if has_papers && !is_creative {
                    let _ = host.run_command(&format!("clear {player_name} mca:divorce_papers 1"));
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
                let _ = VILLAGER_DATA.set(host, holder, data.clone());

                let v_uuid = villager_uuid_hex(host, entity_id);
                let mut tree = load_family_tree(host);
                tree.record_divorce(
                    &FamilyTree::player_node_id(&viewer),
                    &FamilyTree::villager_node_id(&v_uuid),
                );
                save_family_tree(host, tree);

                let mut pf = load_player_family(host, player_uuid);
                pf.spouse_id = None;
                pf.spouse_name = None;
                pf.spouse_is_player = false;
                save_player_family(host, player_uuid, pf);

                self.emit_reaction_fx(host, player_uuid, villager_pos, false, true, penalty, false, false);
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some("Se acabó nuestro matrimonio... qué tristeza.".to_owned()),
                    penalty,
                    false,
                    None,
                    false,
                    via_chest_menu,
                );
            }
            "trade" => {
                if data.is_special_trader() {
                    self.open_special_trades(host, player_uuid, entity_id, &data);
                    return;
                }
                if !data.can_trade() {
                    let msg = format!(
                        "<{}> Todavía no tengo profesión para comerciar. Coloca una mesa de trabajo cerca o genera un aldeano con oficio (/mca spawn female librarian).",
                        data.name
                    );
                    host.tell(player_uuid, Text::literal(msg));
                    return;
                }
                if let Ok(mut armed) = self.trade_armed.write() {
                    armed.insert(player_uuid, (entity_id, Instant::now()));
                }
                release_villager_from_interaction(host, entity_id);
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    None,
                    0,
                    true,
                    None,
                    true,
                    via_chest_menu,
                );
                host.tell(
                    player_uuid,
                    Text::literal(format!(
                        "[MCA] Comercio listo con {} ({}): haz clic derecho ahora para abrir sus ofertas.",
                        data.name,
                        data.profession_label_es()
                    )),
                );
            }
            "gift" => {
                let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
                let day_time = host.day_time();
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
                {
                    let _ = host.run_command(&format!("clear {player_name} {item_to_consume} 1"));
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

                let _ = VILLAGER_DATA.set(host, holder, data.clone());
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

                // Registrar matrimonio en `FamilyTree` + `PlayerFamilyData`
                if outcome.married_now {
                    self.queue_advancement(player_uuid, PendingAdvancement::Generic("marriage"));
                    let v_uuid = villager_uuid_hex(host, entity_id);
                    let p_node = FamilyTree::player_node_id(&viewer);
                    let v_node = FamilyTree::villager_node_id(&v_uuid);
                    let mut tree = load_family_tree(host);
                    tree.get_or_create_player(&viewer, &player_name);
                    tree.get_or_create_villager(&v_uuid, &data);
                    tree.record_marriage(
                        &p_node,
                        &v_node,
                        RelationshipState::MarriedToVillager,
                        RelationshipState::MarriedToPlayer,
                    );
                    save_family_tree(host, tree);

                    let mut pf = load_player_family(host, player_uuid);
                    pf.spouse_id = Some(v_node);
                    pf.spouse_name = Some(data.name.clone());
                    pf.spouse_is_player = false;
                    save_player_family(host, player_uuid, pf);

                    let announcement = format!(
                        "[MCA] ♥ ¡{} y {} se han casado! ¡Felicidades!",
                        player_name, data.name
                    );
                    for p in host.server_players() {
                        host.tell(p.uuid, Text::literal(announcement.clone()));
                    }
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
                if !via_chest_menu {
                    host.tell(
                        player_uuid,
                        Text::literal(format!("<{}> {}{}", data.name, outcome.speech, delta_str)),
                    );
                }

                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    remaining_held,
                    Some(format!("{}{}", outcome.speech, delta_str)),
                    outcome.hearts_delta,
                    outcome.accepted,
                    outcome.analysis,
                    false,
                    via_chest_menu,
                );
            }
            "inventory" => {
                if let Ok(mut q) = self.pending_inv_opens.lock() {
                    q.push(PendingInventoryOpen {
                        player_uuid,
                        player_name: player_name.clone(),
                        entity_id,
                    });
                }
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    None,
                    0,
                    true,
                    None,
                    true,
                    via_chest_menu,
                );
            }
            "guard" => {
                data.is_guard = !data.is_guard;
                if data.is_guard {
                    data.chore = Chore::None;
                    data.chore_owner = None;
                }
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                clear_nav_target(&self.active_nav_targets, host, entity_id);
                let speech = if data.is_guard {
                    "¡A tus órdenes! Vigilaré la aldea y atacaré a los monstruos cercanos.".to_owned()
                } else {
                    "Dejaré de hacer guardia por ahora.".to_owned()
                };
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                    via_chest_menu,
                );
            }
            cmd if cmd.starts_with("chore.") => {
                let chore = Chore::by_command(cmd.strip_prefix("chore.").unwrap_or("none"))
                    .unwrap_or(Chore::None);
                if chore != Chore::None && inv_find_chore_tool(&data.inventory, chore).is_none() {
                    let speech = format!(
                        "{} (Abre mi Inventario y haz clic en la herramienta para entregármela).",
                        chore.missing_tool_es()
                    );
                    self.send_feedback(
                        host,
                        player_uuid,
                        entity_id,
                        &data,
                        &viewer,
                        held_item_id,
                        Some(speech),
                        0,
                        false,
                        None,
                        false,
                        via_chest_menu,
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
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                clear_nav_target(&self.active_nav_targets, host, entity_id);
                let speech = if chore == Chore::None {
                    "He dejado mi tarea actual.".to_owned()
                } else {
                    format!(
                        "¡En marcha! Empezaré a {} y guardaré todo en mi inventario.",
                        chore.label_es().to_lowercase()
                    )
                };
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                    via_chest_menu,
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
                        "¡Nuevo color de pelo (ColorPalette.HAIR) aplicado!".to_owned()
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
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                self.sync_tracking_sets(entity_id, &data);
                self.broadcast_villager_snapshot(host, entity_id, &data);
                self.send_feedback(
                    host,
                    player_uuid,
                    entity_id,
                    &data,
                    &viewer,
                    held_item_id,
                    Some(speech),
                    0,
                    true,
                    None,
                    false,
                    via_chest_menu,
                );
            }
            _ => {}
        }
    }

    fn tell_family_summary(&self, host: &mut dyn Host, player_uuid: u128, focus_id: &str, fallback_name: &str) {
        let tree = load_family_tree(host);
        let sum = tree.summarize(focus_id, fallback_name);
        host.tell(
            player_uuid,
            Text::literal(format!("=== Árbol familiar de {} ===", sum.focus_name)),
        );
        host.tell(
            player_uuid,
            Text::literal(format!(
                "  Padres: {} y {}",
                sum.father_name.as_deref().unwrap_or("Desconocido"),
                sum.mother_name.as_deref().unwrap_or("Desconocido")
            )),
        );
        host.tell(
            player_uuid,
            Text::literal(format!(
                "  Cónyuge: {}",
                sum.spouse_name.as_deref().unwrap_or("Soltero/a")
            )),
        );
        host.tell(
            player_uuid,
            Text::literal(format!(
                "  Hijos: {}",
                if sum.children.is_empty() {
                    "Ninguno".to_owned()
                } else {
                    sum.children.join(", ")
                }
            )),
        );
        if !sum.siblings.is_empty() {
            host.tell(
                player_uuid,
                Text::literal(format!("  Hermanos: {}", sum.siblings.join(", "))),
            );
        }
    }

    /// Registra o actualiza un aldeano dentro de su aldea más cercana y sincroniza corazones en `reputation`.
    fn sync_villager_into_village(
        &self,
        host: &mut dyn Host,
        entity_id: u32,
        data: &VillagerData,
        viewer_hex: Option<&str>,
    ) {
        let Some(ent_ref) = host.entity(entity_id) else {
            return;
        };
        let Some(vpos) = host.entity_position(ent_ref) else {
            return;
        };
        let bpos = [
            vpos[0].floor() as i32,
            vpos[1].floor() as i32,
            vpos[2].floor() as i32,
        ];
        let v_uuid = villager_uuid_hex(host, entity_id);
        let mut vm = load_village_manager(host);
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
                save_village_manager(host, vm);
            }
        }
    }

    /// Incorpora todos los aldeanos cargados dentro de `VILLAGE_MERGE_RADIUS` al registro civil de la aldea.
    fn sync_loaded_villagers_into_village(&self, host: &mut dyn Host, village: &mut Village) {
        let ids: Vec<u32> = self
            .loaded_villagers
            .read()
            .ok()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let max_sq = VILLAGE_MERGE_RADIUS * VILLAGE_MERGE_RADIUS;
        for eid in ids {
            let Some(ent_ref) = host.entity(eid) else {
                continue;
            };
            let Some(vpos) = host.entity_position(ent_ref) else {
                continue;
            };
            let dx = vpos[0] - (village.center[0] as f64);
            let dz = vpos[2] - (village.center[2] as f64);
            if dx * dx + dz * dz > max_sq {
                continue;
            }
            let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(eid)) else {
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

    fn tell_village_full_report(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        bp: &BlueprintSummary,
    ) {
        host.tell(
            player_uuid,
            Text::literal(format!(
                "=== Aldea: {} ({}, {}, {}) ===",
                bp.village_name, bp.center[0], bp.center[1], bp.center[2]
            )),
        );
        host.tell(
            player_uuid,
            Text::literal(format!(
                "  Rango: {} | Reputación: {} | Población: {}/{} camas | Impuestos: {}% ({} esm. pendientes)",
                bp.rank.label_es(),
                bp.reputation,
                bp.population,
                bp.max_population,
                bp.tax_percent,
                bp.pending_tax_emeralds
            )),
        );
        if bp.buildings.is_empty() {
            host.tell(
                player_uuid,
                Text::literal("  Edificios: Ninguno escaneado aún (usa /mca village scan o el Plano)."),
            );
        } else {
            let b_str = bp
                .buildings
                .iter()
                .map(|(lbl, _, beds, _)| {
                    if *beds > 0 {
                        format!("{lbl}({beds}c)")
                    } else {
                        lbl.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            host.tell(player_uuid, Text::literal(format!("  Edificios: {b_str}")));
        }
        let next_tasks: Vec<String> = bp
            .tasks
            .iter()
            .filter(|(_, _, done)| !*done)
            .take(4)
            .map(|(r, t, _)| format!("{r}: {t}"))
            .collect();
        if !next_tasks.is_empty() {
            host.tell(
                player_uuid,
                Text::literal(format!("  Próximos requisitos: {}", next_tasks.join(" | "))),
            );
        }
        if !bp.residents.is_empty() {
            let r_str = bp
                .residents
                .iter()
                .take(12)
                .map(|(n, p)| format!("{n} ({p})"))
                .collect::<Vec<_>>()
                .join(", ");
            host.tell(
                player_uuid,
                Text::literal(format!("  Registro Civil ({}): {r_str}", bp.residents.len())),
            );
        }
    }

    fn handle_blueprint_action(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        action: &str,
        via_chest: bool,
    ) {
        let (player_name, player_pos) = host
            .server_players()
            .into_iter()
            .find(|p| p.uuid == player_uuid)
            .map(|p| (Some(p.name), p.position))
            .or_else(|| host.acting_player().map(|p| (Some(p.name), p.position)))
            .unwrap_or((None, [0.0, 64.0, 0.0]));
        let bpos = [
            player_pos[0].floor() as i32,
            player_pos[1].floor() as i32,
            player_pos[2].floor() as i32,
        ];
        let viewer = uuid_hex(player_uuid);
        let seed = self.next_seed(player_uuid as u64);
        let now = self.server_ticks.load(Ordering::Relaxed);

        let mut vm = load_village_manager(host);
        let village = vm.get_or_create_near(bpos, seed);
        self.sync_loaded_villagers_into_village(host, village);
        let adv = load_player_family(host, player_uuid).completed_advancements;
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
                let scanned = {
                    let Ok(cat) = self.catalog.read() else {
                        return;
                    };
                    scan_building_around(host, bpos, &cat)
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
                    // Si la aldea tiene almacén y población, permite recaudar manualmente temporada
                    if village.has_building("storage") && village.population() > 0 {
                        let res = village.run_tax_season(seed ^ now);
                        village.last_tax_tick = now;
                        host.tell(player_uuid, Text::literal(res.message_es.clone()));
                    } else {
                        notice = Some(
                            "Sin impuestos pendientes (necesitas edificio Almacén y residentes)."
                                .to_owned(),
                        );
                    }
                }
                if village.pending_tax_emeralds > 0 {
                    let qty = village.pending_tax_emeralds.min(64);
                    let stack = ItemStack::new("minecraft:emerald", qty);
                    let given = if host.give_stack(player_uuid, stack).is_none() {
                        true
                    } else if let Some(ref pname) = player_name
                        && host.acting_player().is_some_and(|p| p.uuid == player_uuid)
                    {
                        let _ = host.run_command(&format!("give {pname} minecraft:emerald {qty}"));
                        true
                    } else {
                        false
                    };
                    if given {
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
        save_village_manager(host, vm);

        if let Some(ref msg) = notice {
            host.tell(player_uuid, Text::literal(format!("[MCA] {msg}")));
        }

        if via_chest {
            if action == "report" {
                self.tell_village_full_report(host, player_uuid, &summary);
            }
            host.set_menu_items(player_uuid, build_starling_blueprint_items(&summary));
        } else {
            let pkt = ServerToClient::BlueprintView { summary, notice };
            if let Ok(bytes) = encode_message(&pkt) {
                let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
            }
        }
    }

    fn open_destiny_for(&self, host: &mut dyn Host, player_uuid: u128) {
        let Some(player) = host
            .server_players()
            .into_iter()
            .find(|p| p.uuid == player_uuid)
        else {
            return;
        };
        let pf = load_player_family(host, player_uuid);
        let vm = load_village_manager(host);
        let village_name = vm.villages.values().next().map(|v| v.name.clone());
        let is_native = self
            .native_clients
            .read()
            .ok()
            .is_some_and(|set| set.contains(&player_uuid));
        if is_native {
            let pkt = ServerToClient::OpenDestiny {
                player_name: player.name,
                gender: pf.destiny_gender,
                village_name,
            };
            if let Ok(bytes) = encode_message(&pkt) {
                let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
            }
        } else {
            let items = build_starling_destiny_items(pf.destiny_gender, village_name.as_deref());
            if let Some(window) = host.open_menu(
                player_uuid,
                3,
                Text::literal("MCA: Elige tu Destino"),
                items,
            ) && let Ok(mut map) = self.active_destiny_menus.write()
            {
                map.insert(player_uuid, (window, pf.destiny_gender));
            }
        }
    }

    fn apply_destiny_choice(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        gender: Gender,
        destination: &str,
    ) {
        let Some(player) = host
            .server_players()
            .into_iter()
            .find(|p| p.uuid == player_uuid)
        else {
            return;
        };
        let mut pf = load_player_family(host, player_uuid);
        let already_chosen = pf.destiny_chosen;
        pf.destiny_chosen = true;
        pf.destiny_gender = gender;
        if !already_chosen {
            pf.destiny_origin = Some(destination.to_owned());
        }
        save_player_family(host, player_uuid, pf);

        let mut tree = load_family_tree(host);
        let p_node = tree.get_or_create_player(&uuid_hex(player_uuid), &player.name);
        p_node.gender = gender;
        save_family_tree(host, tree);

        if already_chosen {
            host.tell(
                player_uuid,
                Text::literal(
                    "[MCA] Género actualizado. Tu destino inicial ya fue elegido previamente (el equipo/teletransporte inicial solo se otorga una vez).",
                ),
            );
            return;
        }

        match destination {
            "village" => {
                let vm = load_village_manager(host);
                if let Some(v) = vm.villages.values().next() {
                    let _ = host.run_command(&format!(
                        "tp {} {} {} {}",
                        player.name,
                        v.center[0],
                        v.center[1] + 2,
                        v.center[2]
                    ));
                    host.tell(
                        player_uuid,
                        Text::literal(format!(
                            "[MCA] Destino elegido: comienzas tu historia en la aldea {}.",
                            v.name
                        )),
                    );
                } else {
                    host.tell(
                        player_uuid,
                        Text::literal("[MCA] Destino guardado. Aún no hay aldeas registradas para teletransportarte."),
                    );
                }
            }
            "cabin" => {
                let _ = host.run_command(&format!("give {} minecraft:wooden_axe 1", player.name));
                let _ = host.run_command(&format!("give {} minecraft:bread 6", player.name));
                let _ = host.run_command(&format!("give {} minecraft:torch 8", player.name));
                host.tell(
                    player_uuid,
                    Text::literal(
                        "[MCA] Destino elegido: Explorador. Recibiste hacha, antorchas y pan para fundar tu hogar.",
                    ),
                );
            }
            _ => {
                host.tell(
                    player_uuid,
                    Text::literal("[MCA] Destino elegido: comienzas tu aventura aquí mismo."),
                );
            }
        }
    }

    /// Réplica 1:1 de `ReaperSpawner.trySpawnReaper` (`ReaperSpawner.java` L103-195).
    fn try_start_reaper_ritual(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        altar_pos: [i32; 3],
    ) -> bool {
        if !is_reaper_night_time(host.day_time()) {
            host.tell(
                player_uuid,
                Text::literal("[MCA] La Parca solo puede invocarse de noche (entre 13:000 y 23:000)."),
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
                let blk = host.block([px, py, pz]);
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
            host.tell(
                player_uuid,
                Text::literal(format!(
                    "[MCA] Altar incompleto: necesitas al menos 3 pilares de obsidiana (>=2 bloques) encendidos a 3 bloques del bloque de esmeralda (detectados: {}).",
                    totems.len()
                )),
            );
            return false;
        }

        let mut gm = load_graveyard_manager(host);
        if !gm.start_reaper_ritual(altar_pos, totems.clone()) {
            return false;
        }
        save_graveyard_manager(host, gm);

        // Transformar altar -> soul_soil + mca:infernal_flame arriba y en cada tótem
        let _ = set_single_block(host, "minecraft:overworld", altar_pos, "minecraft:soul_soil");
        let fire_above = [altar_pos[0], altar_pos[1] + 1, altar_pos[2]];
        let _ = set_single_block(host, "minecraft:overworld", fire_above, "mca:infernal_flame");
        for t in &totems {
            let _ = set_single_block(host, "minecraft:overworld", *t, "mca:infernal_flame");
        }

        let _ = host.summon(
            "minecraft:overworld",
            "minecraft:lightning_bolt",
            [altar_pos[0] as f64 + 0.5, altar_pos[1] as f64, altar_pos[2] as f64 + 0.5],
            Compound::default(),
        );
        for p in host.server_players() {
            host.tell(
                p.uuid,
                Text::literal("[MCA] ⚡ ¡El ritual oscuro ha comenzado! La Parca descenderá en 5 segundos..."),
            );
        }
        true
    }

    fn clear_reaper_boss_bars(&self, host: &mut dyn Host) {
        let viewers: Vec<u128> = self
            .reaper_bar_viewers
            .write()
            .ok()
            .map(|mut s| s.drain().collect())
            .unwrap_or_default();
        for pu in viewers {
            let _ = host.boss_bar(pu, REAPER_BOSS_BAR_ID, None);
        }
        // También limpiar a cualquier jugador conectado por si quedó residual
        for p in host.server_players() {
            let _ = host.boss_bar(p.uuid, REAPER_BOSS_BAR_ID, None);
        }
    }

    /// Entrega recompensas (`mca:scythe` + logro `grim_reaper` para Monarca) y limpia la Boss Bar
    /// una sola vez por entidad de `mca:grim_reaper`.
    fn finish_reaper_death(&self, host: &mut dyn Host, entity_id: u32, fallback_pos: [f64; 3]) {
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
            .and_then(|r| host.entity_position(r))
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
            self.clear_reaper_boss_bars(host);
        }

        let mut gave_scythe = false;
        let players = host.server_players();
        for p in &players {
            let dx = p.position[0] - rpos[0];
            let dz = p.position[2] - rpos[2];
            if dx * dx + dz * dz <= 96.0 * 96.0 || players.len() == 1 {
                let mut pf = load_player_family(host, p.uuid);
                pf.completed_advancements
                    .insert(ADVANCEMENT_GRIM_REAPER.to_owned());
                save_player_family(host, p.uuid, pf);
                self.queue_advancement(p.uuid, PendingAdvancement::Generic("killGrimReaper"));
                if !gave_scythe {
                    let stack = ItemStack::new("mca:scythe", 1);
                    if host.give_stack(p.uuid, stack).is_some() {
                        let _ = host.run_command(&format!("give {} mca:scythe 1", p.name));
                    }
                    gave_scythe = true;
                }
                let _ = host.play_sound_to(
                    p.uuid,
                    "mca:reaper.death",
                    "hostile",
                    Some(rpos),
                    1.0,
                    1.0,
                );
                host.tell(
                    p.uuid,
                    Text::literal(
                        "[MCA] ⚔ ¡Has derrotado a La Parca! Obtuviste la Guadaña (mca:scythe) y el logro requerido para rango Monarca.",
                    ),
                );
            }
        }
    }

    // ---- Bloque P1: Matchmaker's Ring, Metamorphosis, Tracker/Whistle & Special Trades ----

    fn handle_matchmakers_ring(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        is_creative: bool,
    ) {
        if !is_creative && host.count_items("mca:matchmakers_ring") < 2 {
            host.tell(
                player_uuid,
                Text::literal("[MCA] Necesitas al menos 2 Anillos de Casamentero para casar a dos aldeanos."),
            );
            return;
        }
        let Ok(Some(mut v1)) = VILLAGER_DATA.get_existing(host, Holder::Entity(entity_id)) else {
            return;
        };
        if v1.spouse_uuid.is_some() || v1.age_stage != AgeStage::Adult {
            host.tell(
                player_uuid,
                Text::literal(format!("[MCA] {} ya está casado/a o aún no es adulto.", v1.name)),
            );
            return;
        }
        let Some(pos1) = host.entity(entity_id).and_then(|e| host.entity_position(e)) else {
            return;
        };
        let v1_uuid = villager_uuid_hex(host, entity_id);
        let v1_node = FamilyTree::villager_node_id(&v1_uuid);
        let tree_ro = load_family_tree(host);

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
            let Some(pos2) = host.entity(cand_id).and_then(|e| host.entity_position(e)) else {
                continue;
            };
            let d2 = dist_sq(pos1, pos2);
            if d2 > 25.0 {
                continue;
            }
            let Ok(Some(v2)) = VILLAGER_DATA.get_existing(host, Holder::Entity(cand_id)) else {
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
            host.tell(
                player_uuid,
                Text::literal("[MCA] No hay ningún otro aldeano adulto y soltero a menos de 5 bloques."),
            );
            return;
        };

        let v2_uuid = villager_uuid_hex(host, partner_id);
        let v2_node = FamilyTree::villager_node_id(&v2_uuid);
        v1.spouse_uuid = Some(v2_uuid.clone());
        v1.spouse_name = Some(v2.name.clone());
        v2.spouse_uuid = Some(v1_uuid.clone());
        v2.spouse_name = Some(v1.name.clone());

        let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), v1.clone());
        let _ = VILLAGER_DATA.set(host, Holder::Entity(partner_id), v2.clone());
        self.broadcast_villager_snapshot(host, entity_id, &v1);
        self.broadcast_villager_snapshot(host, partner_id, &v2);

        let mut tree = load_family_tree(host);
        tree.get_or_create_villager(&v1_uuid, &v1);
        tree.get_or_create_villager(&v2_uuid, &v2);
        tree.record_marriage(
            &v1_node,
            &v2_node,
            RelationshipState::MarriedToVillager,
            RelationshipState::MarriedToVillager,
        );
        save_family_tree(host, tree);

        if !is_creative {
            let _ = host.take_items("mca:matchmakers_ring", 2);
        }
        self.emit_reaction_fx(host, player_uuid, pos1, true, false, 15, true, false);
        let msg = format!(
            "[MCA] 💍 ¡{} y {} se han casado gracias al Anillo de Casamentero!",
            v1.name, v2.name
        );
        for p in host.server_players() {
            host.tell(p.uuid, Text::literal(msg.clone()));
        }
    }

    fn apply_metamorphosis_villager(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        player_pos: [f64; 3],
        entity_id: u32,
        target_gender: Gender,
        item_id: &str,
        is_creative: bool,
    ) {
        let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(entity_id)) else {
            return;
        };
        let seed = self.next_seed(player_uuid as u64 ^ entity_id as u64);
        let mut rng = Rng64::new(seed);
        data.gender = target_gender;
        if let Ok(cat) = self.catalog.read() {
            data.appearance.clothing = cat.pick_clothing(data.gender, &data.profession, &mut rng);
        }
        let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), data.clone());
        self.broadcast_villager_snapshot(host, entity_id, &data);

        let v_uuid = villager_uuid_hex(host, entity_id);
        let mut tree = load_family_tree(host);
        let node = tree.get_or_create_villager(&v_uuid, &data);
        node.gender = target_gender;
        save_family_tree(host, tree);

        if !is_creative {
            let _ = host.take_items(item_id, 1);
        }
        let _ = host.play_sound_to(
            player_uuid,
            "minecraft:entity.zombie_villager.converted",
            "neutral",
            Some(player_pos),
            1.0,
            1.0,
        );
        host.tell(
            player_uuid,
            Text::literal(format!(
                "[MCA] ✨ Poción de metamorfosis: {} ahora es {}.",
                data.name,
                target_gender.label_es()
            )),
        );
    }

    fn open_tracker_screen(&self, host: &mut dyn Host, player_uuid: u128, mode: &str) {
        let ppos = host
            .server_players()
            .into_iter()
            .find(|p| p.uuid == player_uuid)
            .map(|p| p.position)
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
            let Some(vpos) = host.entity(eid).and_then(|e| host.entity_position(e)) else {
                continue;
            };
            let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(eid)) else {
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
        let pkt = ServerToClient::OpenTracker {
            mode: mode.to_owned(),
            entries,
        };
        if let Ok(bytes) = encode_message(&pkt) {
            let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
        }
    }

    fn handle_tracker_select(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        mode: &str,
    ) {
        let ppos = host
            .server_players()
            .into_iter()
            .find(|p| p.uuid == player_uuid)
            .map(|p| p.position)
            .unwrap_or([0.0, 64.0, 0.0]);
        let Some(ent_ref) = host.entity(entity_id) else {
            host.tell(player_uuid, Text::literal("[MCA] Ese aldeano ya no está cargado."));
            return;
        };
        let vname = VILLAGER_DATA
            .get_existing(host, Holder::Entity(entity_id))
            .ok()
            .flatten()
            .map(|d| d.name)
            .unwrap_or_else(|| "Aldeano".to_owned());

        if mode == "whistle" {
            let dest = [ppos[0] + 1.5, ppos[1], ppos[2] + 1.5];
            let _ = host.entity_teleport_to(ent_ref, dest, None);
            let _ = host.play_sound_to(
                player_uuid,
                "minecraft:entity.experience_orb.pickup",
                "neutral",
                Some(ppos),
                1.0,
                1.6,
            );
            host.tell(
                player_uuid,
                Text::literal(format!("[MCA] Silbato: ¡{vname} acudió a tu lado!")),
            );
        } else if let Some(vpos) = host.entity_position(ent_ref) {
            let dist = dist_sq(ppos, vpos).sqrt().round() as u32;
            let dir = cardinal_direction_es(ppos, vpos);
            let _ = host.play_sound_to(
                player_uuid,
                "minecraft:block.note_block.chime",
                "players",
                Some(ppos),
                1.0,
                1.2,
            );
            host.tell(
                player_uuid,
                Text::literal(format!(
                    "[MCA] 🧭 {vname} está a {dist} bloques al {dir} en ({}, {}, {}).",
                    vpos[0].floor() as i32,
                    vpos[1].floor() as i32,
                    vpos[2].floor() as i32
                )),
            );
        }
    }

    fn open_special_trades(
        &self,
        host: &mut dyn Host,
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
            host.tell(
                player_uuid,
                Text::literal(format!(
                    "[MCA] {} no tiene ofertas disponibles en este momento.",
                    data.name
                )),
            );
            return;
        }
        let pkt = ServerToClient::OpenSpecialTrades {
            entity_id,
            villager_name: data.name.clone(),
            profession_label: data.profession_label_es().to_owned(),
            offers,
        };
        if let Ok(bytes) = encode_message(&pkt) {
            let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
        }
    }

    fn execute_special_trade(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        offer_id: &str,
    ) {
        let Some(player) = host
            .server_players()
            .into_iter()
            .find(|p| p.uuid == player_uuid)
        else {
            return;
        };
        let is_creative = player.game_mode == 1;
        let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(entity_id)) else {
            return;
        };
        let offer = self.catalog.read().ok().and_then(|cat| {
            cat.special_trades_for(&data.profession)
                .iter()
                .find(|o| o.id == offer_id)
                .cloned()
        });
        let Some(offer) = offer else {
            return;
        };
        if !is_creative {
            let have: u32 = host
                .player_stacks(player_uuid)
                .map(|stacks| {
                    stacks
                        .iter()
                        .filter_map(|s| s.as_ref())
                        .filter(|s| &*s.item == offer.wants_item.as_str())
                        .map(|s| s.count as u32)
                        .sum()
                })
                .unwrap_or(0);
            if have < offer.wants_count {
                host.tell(
                    player_uuid,
                    Text::literal(format!(
                        "[MCA] Necesitas {}x {} para este intercambio.",
                        offer.wants_count, offer.wants_item
                    )),
                );
                return;
            }
            let _ = host.run_command(&format!(
                "clear {} {} {}",
                player.name, offer.wants_item, offer.wants_count
            ));
        }
        let stack = ItemStack::new(&offer.gives_item, offer.gives_count);
        if host.give_stack(player_uuid, stack).is_some() {
            let _ = host.run_command(&format!(
                "give {} {} {}",
                player.name, offer.gives_item, offer.gives_count
            ));
        }
        let _ = host.play_sound_to(
            player_uuid,
            "minecraft:entity.villager.yes",
            "neutral",
            Some(player.position),
            1.0,
            1.0,
        );
        host.tell(
            player_uuid,
            Text::literal(format!(
                "[MCA] Intercambio completado con {}: recibiste {}x {}.",
                data.name, offer.gives_count, offer.gives_item
            )),
        );
    }
}

impl Hooks for McaMod {
    fn add_server_reload_listeners(
        &self,
        _host: &mut dyn Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_NAMES, "mca_names"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_CLOTHING, "skins/clothing"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_HAIR, "hair_layers"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_GIFTS, "gifts"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_DIALOGUES, "dialogues"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_LANG, "mca_lang"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_BUILDINGS, "building_types"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_TASKS, "tasks"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_TRADES, "villager_trade"));
        event
            .listeners
            .push(NativeReloadListener::json(LISTENER_TIMELINE, "timeline"));
    }

    fn server_reload_listener_apply(
        &self,
        _host: &mut dyn Host,
        event: &mut ServerReloadListenerApplyEvent<'_>,
    ) {
        let Ok(mut cat) = self.catalog.write() else {
            return;
        };
        match event.listener.id.as_str() {
            LISTENER_NAMES => cat.load_names(event.files),
            LISTENER_CLOTHING => cat.load_clothing(event.files),
            LISTENER_HAIR => cat.load_hair_layers(event.files),
            LISTENER_GIFTS => cat.load_gifts(event.files),
            LISTENER_DIALOGUES => cat.load_dialogues(event.files),
            LISTENER_LANG => cat.load_lang(event.files),
            LISTENER_BUILDINGS => cat.load_building_types(event.files),
            LISTENER_TASKS => cat.load_tasks(event.files),
            LISTENER_TRADES => cat.load_villager_trades(event.files),
            LISTENER_TIMELINE => cat.load_schedules(event.files),
            _ => {}
        }
    }

    fn player_logged_in(&self, host: &mut dyn Host, event: &mut PlayerLoggedInEvent<'_>) {
        let hello = ServerToClient::Hello {
            protocol: PROTOCOL_VERSION,
        };
        if let Ok(bytes) = encode_message(&hello) {
            let _ = host.net_send_to_player(event.player, CHANNEL_S2C, &bytes);
        }
        let mut tree = load_family_tree(host);
        tree.get_or_create_player(&uuid_hex(event.player), event.name);
        save_family_tree(host, tree);

        // Garantizar genoma persistente del jugador para que sus hijos hereden de la misma genética.
        let mut pf = load_player_family(host, event.player);
        pf.ensure_genetics(event.player as u64);
        let needs_destiny = !pf.destiny_chosen;
        save_player_family(host, event.player, pf);

        if needs_destiny && let Ok(mut q) = self.pending_destiny_opens.lock() {
            let now = self.server_ticks.load(Ordering::Relaxed);
            q.push((event.player, now + 30));
        }

        let msg = format!(
            "[MCA] Bienvenido, {}! Horizon MCA v{} (Minecraft 26.3 — Estable).",
            event.name, MOD_VERSION
        );
        host.tell(event.player, Text::literal(msg));
    }

    fn player_logged_out(&self, host: &mut dyn Host, event: &mut PlayerLoggedOutEvent<'_>) {
        if let Ok(mut set) = self.native_clients.write() {
            set.remove(&event.player);
        }
        let released = self
            .active_interactions
            .write()
            .ok()
            .and_then(|mut map| map.remove(&event.player))
            .map(|s| s.entity_id);
        if let Some(eid) = released {
            release_villager_from_interaction(host, eid);
        }
        if let Ok(mut map) = self.last_interacted.write() {
            map.remove(&event.player);
        }
        if let Ok(mut map) = self.trade_armed.write() {
            map.remove(&event.player);
        }
        if let Ok(mut map) = self.active_inv_menus.write() {
            map.remove(&event.player);
        }
        if let Ok(mut map) = self.active_bp_menus.write() {
            map.remove(&event.player);
        }
        if let Ok(mut map) = self.active_destiny_menus.write() {
            map.remove(&event.player);
        }
        if let Ok(mut set) = self.reaper_bar_viewers.write()
            && set.remove(&event.player)
        {
            let _ = host.boss_bar(event.player, REAPER_BOSS_BAR_ID, None);
        }
    }

    fn entity_join_level(
        &self,
        host: &mut dyn Host,
        event: &mut EntityJoinLevelEvent<'_>,
    ) -> Flow {
        if is_mca_villager_or_zombie_kind(event.kind) {
            let pos_mix = (event.pos[0].to_bits())
                ^ (event.pos[1].to_bits().rotate_left(13))
                ^ (event.pos[2].to_bits().rotate_left(29));
            let _ = self.ensure_villager_data(host, event.entity, event.kind, pos_mix);
            if is_mca_villager_kind(event.kind) {
                release_villager_from_interaction(host, event.entity);
            } else if let Ok(mut mobs) = self.tracked_mobs.write() {
                mobs.insert(event.entity, event.kind.to_owned());
            }
        } else if event.kind == "mca:grim_reaper" {
            if let Ok(mut reapers) = self.active_reapers.write() {
                reapers.entry(event.entity).or_default();
            }
        } else if (is_guard_enemy(event.kind) || is_huntable_animal(event.kind))
            && let Ok(mut mobs) = self.tracked_mobs.write()
        {
            mobs.insert(event.entity, event.kind.to_owned());
        }
        Flow::Continue
    }

    fn entity_leave_level(
        &self,
        host: &mut dyn Host,
        event: &mut EntityLeaveLevelEvent<'_>,
    ) {
        if let Ok(mut loaded) = self.loaded_villagers.write() {
            loaded.remove(&event.entity);
        }
        if let Ok(mut z) = self.loaded_zombies.write() {
            z.remove(&event.entity);
        }
        if let Ok(mut hp) = self.last_villager_hp.write() {
            hp.remove(&event.entity);
        }
        if let Ok(mut sleep) = self.sleeping_states.write() {
            sleep.remove(&event.entity);
        }
        if let Ok(mut reapers) = self.active_reapers.write()
            && reapers.remove(&event.entity).is_some()
            && reapers.is_empty()
        {
            drop(reapers);
            self.clear_reaper_boss_bars(host);
        }
        if let Ok(mut mobs) = self.tracked_mobs.write() {
            mobs.remove(&event.entity);
        }
        if let Ok(mut chores) = self.chore_villagers.write() {
            chores.remove(&event.entity);
        }
        if let Ok(mut guards) = self.guard_villagers.write() {
            guards.remove(&event.entity);
        }
        if let Ok(mut fol) = self.following_villagers.write() {
            fol.remove(&event.entity);
        }
        if let Ok(mut grow) = self.growing_villagers.write() {
            grow.remove(&event.entity);
        }
        if let Ok(mut nav) = self.active_nav_targets.write() {
            nav.remove(&event.entity);
        }
    }

    fn player_advancement_progress(
        &self,
        host: &mut dyn Host,
        event: &mut PlayerAdvancementProgressEvent<'_>,
    ) {
        if !event.advancement.starts_with("mca:") {
            return;
        }
        let mut pf = load_player_family(host, event.player);
        if event.granted {
            if pf.completed_advancements.insert(event.advancement.to_owned()) {
                save_player_family(host, event.player, pf);
            }
        } else {
            let removed = pf.completed_advancements.remove(event.advancement);
            let removed_legacy = event.advancement == ADVANCEMENT_GRIM_REAPER
                && pf
                    .completed_advancements
                    .remove("mca:adventure/grim_reaper");
            if removed || removed_legacy {
                save_player_family(host, event.player, pf);
            }
        }
    }

    fn player_start_tracking(
        &self,
        host: &mut dyn Host,
        event: &mut PlayerStartTrackingEvent<'_>,
    ) {
        if !is_mca_villager_or_zombie_kind(event.kind) {
            return;
        }
        let Some(mut data) =
            self.ensure_villager_data(host, event.entity, event.kind, event.uuid as u64)
        else {
            return;
        };
        if !data.is_zombie {
            let sleep_facing = detect_sleeping_facing(host, event.entity);
            data.sleeping_facing = sleep_facing;
            if let Ok(mut sleep) = self.sleeping_states.write() {
                sleep.insert(event.entity, sleep_facing);
            }
        }
        let snapshot = ServerToClient::VillagerSnapshot {
            entity_id: event.entity,
            villager: data,
        };
        if let Ok(bytes) = encode_message(&snapshot) {
            let _ = host.net_send_to_player(event.player, CHANNEL_S2C, &bytes);
        }
    }

    fn player_stop_tracking(
        &self,
        host: &mut dyn Host,
        event: &mut PlayerStopTrackingEvent<'_>,
    ) {
        if !is_mca_villager_or_zombie_kind(event.kind) {
            return;
        }
        let msg = ServerToClient::VillagerUntrack {
            entity_id: event.entity,
        };
        if let Ok(bytes) = encode_message(&msg) {
            let _ = host.net_send_to_player(event.player, CHANNEL_S2C, &bytes);
        }
    }

    fn mob_submit(&self, host: &dyn Host, event: &mut MobSubmitEvent<'_>) -> Flow {
        if event.mob.kind == "mca:grim_reaper" {
            return if renderer::submit_grim_reaper(host, event.draw, event.mob) {
                Flow::Cancel
            } else {
                Flow::Continue
            };
        }
        if !is_mca_villager_or_zombie_kind(event.mob.kind) {
            return Flow::Continue;
        }
        let data = self
            .client_villagers
            .read()
            .ok()
            .and_then(|cache| cache.get(&event.mob.id).cloned())
            .unwrap_or_else(|| VillagerData::fallback_for_entity(event.mob.id, event.mob.kind));

        if renderer::render_villager(host, event.mob, event.draw, &data) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn block_place(&self, host: &mut dyn Host, event: &mut BlockPlaceEvent<'_>) -> Flow {
        let item_id: &str = &*event.stack.item;
        if is_tombstone_block(item_id) {
            let mut gm = load_graveyard_manager(host);
            gm.register_tombstone(event.pos, item_id.to_owned());
            save_graveyard_manager(host, gm);
            host.tell(
                event.player,
                Text::literal(format!(
                    "[MCA] Lápida registrada en ({}, {}, {}). Los aldeanos fallecidos serán enterrados aquí.",
                    event.pos[0], event.pos[1], event.pos[2]
                )),
            );
        } else if is_crib_block(item_id) {
            let mut cm = load_crib_manager(host);
            cm.register_crib(event.pos, item_id.to_owned());
            save_crib_manager(host, cm);
            host.tell(
                event.player,
                Text::literal(format!(
                    "[MCA] 🛏️ Cuna colocada en ({}, {}, {}). Haz clic derecho con un bebé para acostarlo aquí.",
                    event.pos[0], event.pos[1], event.pos[2]
                )),
            );
        }
        Flow::Continue
    }

    fn use_item_on(&self, host: &mut dyn Host, event: &mut UseItemOnEvent<'_>) -> Flow {
        let Some(player) = host.acting_player() else {
            return Flow::Continue;
        };
        let clicked = host.block(event.pos);
        let held: &str = &*event.stack.item;

        // 0. Plano de Aldea y Registro Civil también deben abrir al hacer clic derecho apuntando a un bloque
        // (en Horizon multijugador y singleplayer loopback, `GuestUse::OnBlock` solo invoca `use_item_on`).
        if held == "mca:blueprint" {
            if let Ok(mut q) = self.pending_bp_opens.lock()
                && !q.iter().any(|&(u, is_bp)| u == player.uuid && is_bp)
            {
                q.push((player.uuid, true));
            }
            return Flow::Cancel;
        }
        if held == "mca:civil_registry" {
            if let Ok(mut q) = self.pending_bp_opens.lock()
                && !q.iter().any(|&(u, is_bp)| u == player.uuid && !is_bp)
            {
                q.push((player.uuid, false));
            }
            return Flow::Cancel;
        }
        if is_lore_book_item(held) {
            if let Ok(mut q) = self.pending_book_opens.lock()
                && !q.iter().any(|(u, _)| *u == player.uuid)
            {
                q.push((player.uuid, held.to_owned()));
            }
            return Flow::Cancel;
        }
        if matches!(held, "mca:villager_tracker" | "mca:whistle") {
            let mode = if held == "mca:whistle" { "whistle" } else { "tracker" };
            if let Ok(mut q) = self.pending_tracker_opens.lock()
                && !q.iter().any(|(u, _)| *u == player.uuid)
            {
                q.push((player.uuid, mode.to_owned()));
            }
            return Flow::Cancel;
        }

        // 1. Ritual oficial de invocación de La Parca (`ReaperSpawner.java`): encender bloque de esmeralda
        if clicked == "minecraft:emerald_block"
            && matches!(held, "minecraft:flint_and_steel" | "minecraft:fire_charge")
        {
            if self.try_start_reaper_ritual(host, player.uuid, event.pos) {
                return Flow::Cancel;
            }
            return Flow::Continue;
        }

        // 2. Interacción con lápidas (`#mca:tombstones`): Báculo de la Vida, Guadaña o leer epitafio
        if is_tombstone_block(&clicked) {
            let mut gm = load_graveyard_manager(host);
            gm.register_tombstone(event.pos, clicked.clone());

            if held == "mca:staff_of_life" {
                match gm.start_resurrection(event.pos, true) {
                    Ok(vname) => {
                        save_graveyard_manager(host, gm);
                        self.queue_advancement(
                            player.uuid,
                            PendingAdvancement::Generic("staffOfLife"),
                        );
                        if player.game_mode != 1 {
                            let _ = host.take_items("mca:staff_of_life", 1);
                        }
                        let _ = host.summon(
                            "minecraft:overworld",
                            "minecraft:lightning_bolt",
                            [event.pos[0] as f64 + 0.5, event.pos[1] as f64, event.pos[2] as f64 + 0.5],
                            Compound::default(),
                        );
                        host.tell(
                            player.uuid,
                            Text::literal(format!(
                                "[MCA] ✨ El Báculo de la Vida ha iniciado la resurrección de {vname} (25 segundos)..."
                            )),
                        );
                        return Flow::Cancel;
                    }
                    Err(msg) => {
                        save_graveyard_manager(host, gm);
                        host.tell(player.uuid, Text::literal(format!("[MCA] {msg}")));
                        return Flow::Cancel;
                    }
                }
            }

            if held == "mca:scythe" {
                let mut pf = load_player_family(host, player.uuid);
                if pf.scythe_has_soul {
                    match gm.start_resurrection(event.pos, false) {
                        Ok(vname) => {
                            pf.scythe_has_soul = false;
                            save_player_family(host, player.uuid, pf);
                            save_graveyard_manager(host, gm);
                            self.queue_advancement(
                                player.uuid,
                                PendingAdvancement::Generic("scytheRevive"),
                            );
                            let _ = host.summon(
                                "minecraft:overworld",
                                "minecraft:lightning_bolt",
                                [event.pos[0] as f64 + 0.5, event.pos[1] as f64, event.pos[2] as f64 + 0.5],
                                Compound::default(),
                            );
                            host.tell(
                                player.uuid,
                                Text::literal(format!(
                                    "[MCA] 💀 La Guadaña libera un alma para resucitar a {vname} (25 segundos)..."
                                )),
                            );
                            return Flow::Cancel;
                        }
                        Err(msg) => {
                            save_graveyard_manager(host, gm);
                            host.tell(player.uuid, Text::literal(format!("[MCA] {msg}")));
                            return Flow::Cancel;
                        }
                    }
                }
            }

            let info = match gm.get(event.pos).and_then(|g| g.occupant.as_ref()) {
                Some(occ) => format!(
                    "[MCA] 🪦 Aquí yace {} ({}). Usa el Báculo de la Vida (mca:staff_of_life) para revivirlo.",
                    occ.name,
                    occ.profession_label_es()
                ),
                None => "[MCA] 🪦 Lápida vacía (lista para enterrar aldeanos fallecidos).".to_owned(),
            };
            save_graveyard_manager(host, gm);
            host.tell(player.uuid, Text::literal(info));
            return Flow::Cancel;
        }

        // 3. Interacción con Cunas MCA (`mca:*_crib`): acostar bebé, comprobar crecimiento, recoger o hacer nacer
        if is_crib_block(&clicked) {
            let now = self.server_ticks.load(Ordering::Relaxed);
            let mut cm = load_crib_manager(host);
            cm.register_crib(event.pos, clicked.clone());

            if let Some(slot) = cm.get(event.pos).cloned()
                && let Some(baby) = slot.baby
            {
                if baby.is_ready(now) {
                    let (_, taken_baby, is_sirben) = cm.take_baby(event.pos).unwrap();
                    save_crib_manager(host, cm);
                    let spawn_pos = [
                        event.pos[0] as f64 + 0.5,
                        event.pos[1] as f64 + 0.85,
                        event.pos[2] as f64 + 0.5,
                    ];
                    if let Some((_, child_name)) = self.spawn_child_from_baby(
                        host,
                        player.uuid,
                        &player.dimension,
                        spawn_pos,
                        &taken_baby,
                        is_sirben,
                    ) {
                        host.tell(
                            player.uuid,
                            Text::literal(format!(
                                "[MCA] ♥ ¡{child_name} ha crecido en su cuna y ya puede caminar!"
                            )),
                        );
                    }
                    return Flow::Cancel;
                }

                let pct = baby.progress_percent(now);
                let bname = baby.name.as_deref().unwrap_or("Tu bebé").to_owned();
                if held.is_empty() || held == "minecraft:air" {
                    if let Some((_, taken_baby, is_sirben)) = cm.take_baby(event.pos) {
                        save_crib_manager(host, cm);
                        let item_to_give = baby_item_id(taken_baby.gender, is_sirben);
                        let mut pf = load_player_family(host, player.uuid);
                        pf.babies.push(taken_baby);
                        save_player_family(host, player.uuid, pf);
                        let _ = host.give_stack(player.uuid, ItemStack::new(item_to_give, 1));
                        host.tell(
                            player.uuid,
                            Text::literal(format!(
                                "[MCA] 🛏️ Recogiste a {bname} de la cuna ({pct}% de crecimiento)."
                            )),
                        );
                    }
                } else {
                    save_crib_manager(host, cm);
                    host.tell(
                        player.uuid,
                        Text::literal(format!(
                            "[MCA] 🛏️ {bname} está durmiendo en la cuna ({pct}%). Haz clic derecho con la mano vacía para recogerlo, o usa /mca grow."
                        )),
                    );
                }
                return Flow::Cancel;
            }

            if let Some((gender, is_sirben)) = parse_baby_item(held) {
                let viewer = uuid_hex(player.uuid);
                let mut pf = load_player_family(host, player.uuid);
                let idx = if is_sirben {
                    None
                } else {
                    pf.babies.iter().position(|b| b.gender == gender)
                };
                let baby = if let Some(i) = idx {
                    pf.babies.remove(i)
                } else {
                    let seed = self.next_seed(player.uuid as u64);
                    let p_gen = pf.ensure_genetics(player.uuid as u64).clone();
                    let p_traits = pf.traits.clone();
                    let mut b = BabyRecord::conceive(
                        seed,
                        FamilyTree::player_node_id(&viewer),
                        player.name.clone(),
                        Some(&p_gen),
                        &p_traits,
                        FamilyTree::player_node_id(&viewer),
                        player.name.clone(),
                        &mca_core::villager::Genetics::default(),
                        &[],
                        now,
                        seed,
                    );
                    b.gender = gender;
                    b
                };
                let bname = baby.name.clone().unwrap_or_else(|| "Tu bebé".to_owned());
                save_player_family(host, player.uuid, pf);
                if cm.place_baby(event.pos, clicked, viewer, baby, is_sirben) {
                    save_crib_manager(host, cm);
                    if player.game_mode != 1 {
                        let _ = host.take_items(held, 1);
                    }
                    let at = [
                        event.pos[0] as f64 + 0.5,
                        event.pos[1] as f64 + 0.8,
                        event.pos[2] as f64 + 0.5,
                    ];
                    let _ = host.play_sound_to(
                        player.uuid,
                        "minecraft:block.wool.place",
                        "blocks",
                        Some(at),
                        0.9,
                        1.1,
                    );
                    let _ = host.send_particles_to(
                        player.uuid,
                        &ParticleOptions::simple(ParticleType::Heart),
                        None,
                        at,
                        [0.3, 0.3, 0.3],
                        0.02,
                        6,
                        false,
                    );
                    host.tell(
                        player.uuid,
                        Text::literal(format!(
                            "[MCA] 🛏️ Acostaste a {bname} en la cuna. Crecerá seguro aquí (clic derecho con mano vacía para recogerlo)."
                        )),
                    );
                }
                return Flow::Cancel;
            }

            save_crib_manager(host, cm);
            host.tell(
                player.uuid,
                Text::literal("[MCA] 🛏️ Cuna vacía. Haz clic derecho sosteniendo un bebé para acostarlo aquí."),
            );
            return Flow::Cancel;
        }

        Flow::Continue
    }

    fn living_death(&self, host: &mut dyn Host, event: &mut LivingDeathEvent<'_>) -> Flow {
        if self
            .converting_entities
            .write()
            .ok()
            .is_some_and(|mut s| s.remove(&event.entity))
        {
            return Flow::Continue;
        }
        // 1. Muerte de aldeano MCA: enterrar en lápida más cercana + cargar alma si murió por Guadaña
        if is_mca_villager_kind(event.kind) {
            if let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(event.entity)) {
                let pos = host
                    .entity(event.entity)
                    .and_then(|r| host.entity_position(r))
                    .unwrap_or([0.0, 64.0, 0.0]);
                let bpos = [pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32];
                let v_uuid = villager_uuid_hex(host, event.entity);

                // Retirar residente fallecido de su aldea
                let mut vm = load_village_manager(host);
                if let Some(vid) = vm.find_nearest_id(bpos, VILLAGE_MERGE_RADIUS)
                    && let Some(v) = vm.villages.get_mut(&vid)
                {
                    v.residents.remove(&v_uuid);
                    save_village_manager(host, vm);
                }

                // Enterrar en la lápida libre más cercana (`GraveyardManager`)
                let mut gm = load_graveyard_manager(host);
                let buried_pos = gm.bury_nearest(bpos, v_uuid, data.clone());
                if buried_pos.is_some() {
                    save_graveyard_manager(host, gm);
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
                for p in host.server_players() {
                    host.tell(p.uuid, Text::literal(notice.clone()));
                }

                // Si el atacante es un jugador con `mca:scythe`, absorber alma (`ScytheItem.java` L145)
                if event.attacker != 0
                    && let Some(att_uuid) = host.entity(event.attacker).and_then(|r| host.entity_uuid(r))
                    && host.player_stacks(att_uuid).is_some_and(|stacks| {
                        stacks
                            .iter()
                            .take(9)
                            .any(|s| s.as_ref().is_some_and(|st| &*st.item == "mca:scythe"))
                    })
                {
                    let mut pf = load_player_family(host, att_uuid);
                    if !pf.scythe_has_soul {
                        pf.scythe_has_soul = true;
                        save_player_family(host, att_uuid, pf);
                        self.queue_advancement(
                            att_uuid,
                            PendingAdvancement::Generic("scytheKill"),
                        );
                        let _ = host.play_sound_to(
                            att_uuid,
                            "minecraft:block.bell.resonate",
                            "players",
                            Some(pos),
                            1.0,
                            0.9,
                        );
                        host.tell(
                            att_uuid,
                            Text::literal(
                                "[MCA] 💀 ¡Tu Guadaña absorbió un alma! Úsala sobre una lápida ocupada para resucitarla.",
                            ),
                        );
                    }
                }
            }
            return Flow::Continue;
        }

        // 2. Muerte del boss `mca:grim_reaper` (también por entidad rastreada si la plantilla `zombie` reporta `minecraft:zombie`):
        // Si todavía le queda vida virtual > 20 HP, cancelar la muerte prematura y descontar 20 HP;
        // si ya agotó sus 300 HP, otorgar `mca:scythe` + logro `grim_reaper` y limpiar la Boss Bar.
        let is_reaper = event.kind == "mca:grim_reaper"
            || self
                .active_reapers
                .read()
                .ok()
                .is_some_and(|m| m.contains_key(&event.entity));
        if is_reaper {
            let survive_hp = self.active_reapers.write().ok().and_then(|mut map| {
                let rc = map.get_mut(&event.entity)?;
                let rem_hit = rc.last_entity_hp.max(1.0);
                rc.apply_damage(rem_hit);
                if rc.boss_hp > 0.5 {
                    rc.last_entity_hp = 20.0;
                    Some(rc.boss_hp)
                } else {
                    None
                }
            });
            if survive_hp.is_some() {
                let _ = host.set_mob_health("minecraft:overworld", event.entity, 20.0);
                return Flow::Cancel;
            }
            let rpos = host
                .entity(event.entity)
                .and_then(|r| host.entity_position(r))
                .unwrap_or([0.0, 64.0, 0.0]);
            self.finish_reaper_death(host, event.entity, rpos);
        }
        Flow::Continue
    }

    fn use_item(&self, host: &mut dyn Host, event: &mut UseItemEvent<'_>) -> Flow {
        let item_id = event.stack.item.as_ref();
        if is_lore_book_item(item_id) {
            if let Some(player) = host.acting_player()
                && let Ok(mut q) = self.pending_book_opens.lock()
                && !q.iter().any(|(u, _)| *u == player.uuid)
            {
                q.push((player.uuid, item_id.to_owned()));
            }
            return Flow::Cancel;
        }
        if !matches!(
            item_id,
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
            return Flow::Continue;
        }
        let Some(player) = host.acting_player() else {
            return Flow::Continue;
        };
        let viewer = uuid_hex(player.uuid);

        match item_id {
            "mca:blueprint" => {
                if let Ok(mut q) = self.pending_bp_opens.lock()
                    && !q.iter().any(|&(u, is_bp)| u == player.uuid && is_bp)
                {
                    q.push((player.uuid, true));
                }
                Flow::Cancel
            }
            "mca:civil_registry" => {
                if let Ok(mut q) = self.pending_bp_opens.lock()
                    && !q.iter().any(|&(u, is_bp)| u == player.uuid && !is_bp)
                {
                    q.push((player.uuid, false));
                }
                Flow::Cancel
            }
            "mca:family_tree" => {
                let p_node = FamilyTree::player_node_id(&viewer);
                self.tell_family_summary(host, player.uuid, &p_node, &player.name);
                Flow::Cancel
            }
            "mca:villager_tracker" => {
                if let Ok(mut q) = self.pending_tracker_opens.lock()
                    && !q.iter().any(|(u, _)| *u == player.uuid)
                {
                    q.push((player.uuid, "tracker".to_owned()));
                }
                Flow::Cancel
            }
            "mca:whistle" => {
                if let Ok(mut q) = self.pending_tracker_opens.lock()
                    && !q.iter().any(|(u, _)| *u == player.uuid)
                {
                    q.push((player.uuid, "whistle".to_owned()));
                }
                Flow::Cancel
            }
            "mca:potion_of_femininity" | "mca:potion_of_masculinity" => {
                let target_gender = if item_id == "mca:potion_of_femininity" {
                    Gender::Female
                } else {
                    Gender::Male
                };
                let mut pf = load_player_family(host, player.uuid);
                pf.destiny_gender = target_gender;
                save_player_family(host, player.uuid, pf);
                let mut tree = load_family_tree(host);
                let node = tree.get_or_create_player(&viewer, &player.name);
                node.gender = target_gender;
                save_family_tree(host, tree);
                if player.game_mode != 1 {
                    let _ = host.take_items(item_id, 1);
                }
                let _ = host.play_sound_to(
                    player.uuid,
                    "minecraft:entity.zombie_villager.converted",
                    "players",
                    Some(player.position),
                    1.0,
                    1.0,
                );
                host.tell(
                    player.uuid,
                    Text::literal(format!(
                        "[MCA] ✨ Poción de metamorfosis aplicada: tu género ahora es {}.",
                        target_gender.label_es()
                    )),
                );
                Flow::Cancel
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
                let mut pf = load_player_family(host, player.uuid);
                let idx = if is_sirben {
                    None
                } else {
                    pf.babies.iter().position(|b| b.gender == gender)
                };
                let baby = if let Some(i) = idx {
                    if !pf.babies[i].is_ready(now) {
                        let pct = pf.babies[i].progress_percent(now);
                        let bname = pf.babies[i]
                            .name
                            .as_deref()
                            .unwrap_or("Sin nombre");
                        host.tell(
                            player.uuid,
                            Text::literal(format!(
                                "[MCA] Bebé '{bname}' creciendo ({pct}%). Usa /mca name-baby <nombre> o /mca grow para que nazca ahora."
                            )),
                        );
                        return Flow::Cancel;
                    }
                    pf.babies.remove(i)
                } else {
                    // Bebé sacado de Creativo sin registro previo: nace de inmediato
                    let seed = self.next_seed(player.uuid as u64);
                    let p_gen = pf.ensure_genetics(player.uuid as u64).clone();
                    let p_traits = pf.traits.clone();
                    let mut b = BabyRecord::conceive(
                        seed,
                        FamilyTree::player_node_id(&viewer),
                        player.name.clone(),
                        Some(&p_gen),
                        &p_traits,
                        FamilyTree::player_node_id(&viewer),
                        player.name.clone(),
                        &mca_core::villager::Genetics::default(),
                        &[],
                        0,
                        seed,
                    );
                    b.gender = gender;
                    b
                };

                save_player_family(host, player.uuid, pf);
                let seed = self.next_seed(baby.id ^ (player.uuid as u64));
                let mut child_data = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    baby.into_child_villager(&viewer, &cat, seed)
                };
                if is_sirben && !child_data.traits.contains(&Trait::Sirben) {
                    child_data.traits.push(Trait::Sirben);
                }

                let vdata_nbt: Compound = [
                    ("profession".into(), Tag::String("minecraft:none".into())),
                    ("type".into(), Tag::String("minecraft:plains".into())),
                    ("level".into(), Tag::Int(1)),
                ]
                .into();
                let nbt: Compound = [
                    ("CustomName".into(), Tag::String(child_data.name.as_str().into())),
                    ("CustomNameVisible".into(), Tag::Byte(1)),
                    ("VillagerData".into(), Tag::Compound(vdata_nbt)),
                ]
                .into();
                let spawn_pos = [
                    player.position[0] + 1.2,
                    player.position[1],
                    player.position[2] + 1.2,
                ];
                if let Some(eid) = host.summon(&player.dimension, "minecraft:villager", spawn_pos, nbt) {
                    let _ = VILLAGER_DATA.set(host, Holder::Entity(eid), child_data.clone());
                    self.sync_tracking_sets(eid, &child_data);
                    let child_uuid = villager_uuid_hex(host, eid);
                    let mut tree = load_family_tree(host);
                    tree.record_birth(
                        &FamilyTree::villager_node_id(&child_uuid),
                        &child_data.name,
                        child_data.gender,
                        child_data.father_id.as_deref(),
                        child_data.mother_id.as_deref(),
                    );
                    save_family_tree(host, tree);

                    if player.game_mode != 1 {
                        let _ = host.take_items(item_id, 1);
                    }
                    self.emit_reaction_fx(host, player.uuid, spawn_pos, true, false, 15, true, false);
                    host.tell(
                        player.uuid,
                        Text::literal(format!(
                            "[MCA] ♥ ¡{} ha crecido a niño/a con rasgos heredados de sus padres y 100 corazones!",
                            child_data.name
                        )),
                    );
                }
                Flow::Cancel
            }
            _ => Flow::Continue,
        }
    }

    fn interact_entity(
        &self,
        host: &mut dyn Host,
        event: &mut InteractEntityEvent<'_>,
    ) -> Flow {
        if !is_mca_villager_or_zombie_kind(event.kind) {
            return Flow::Continue;
        }

        let Ok(entity_id) = u32::try_from(event.entity) else {
            return Flow::Continue;
        };
        let Some(player) = host.acting_player() else {
            return Flow::Continue;
        };

        let Some(mut data) =
            self.ensure_villager_data(host, entity_id, event.kind, player.uuid as u64)
        else {
            return Flow::Continue;
        };

        let raw_held = event.stack.map(|s| s.item.as_ref()).unwrap_or("");
        if matches!(
            raw_held,
            "minecraft:golden_apple" | "minecraft:enchanted_golden_apple"
        ) && (data.is_zombie || data.is_infected())
        {
            let vpos = host
                .entity(entity_id)
                .and_then(|r| host.entity_position(r))
                .unwrap_or(player.position);
            if let Ok(mut map) = self.last_interacted.write() {
                map.insert(player.uuid, entity_id);
            }
            if data.is_zombie {
                if data.cure_ticks > 0 {
                    let secs = (data.cure_ticks / 20).max(1);
                    host.tell(
                        player.uuid,
                        Text::literal(format!(
                            "[MCA] ✨ {} ya está en proceso de curación (~{secs}s restantes)...",
                            data.name
                        )),
                    );
                } else {
                    data.cure_ticks = if raw_held == "minecraft:enchanted_golden_apple" {
                        60
                    } else {
                        ZOMBIE_CURE_TICKS
                    };
                    let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), data.clone());
                    self.broadcast_villager_snapshot(host, entity_id, &data);
                    if player.game_mode != 1 {
                        let _ = host.take_items(raw_held, 1);
                    }
                    let _ = host.play_sound_to(
                        player.uuid,
                        "minecraft:entity.zombie_villager.cure",
                        "neutral",
                        Some(vpos),
                        1.0,
                        1.0,
                    );
                    let _ = host.send_particles_to(
                        player.uuid,
                        &ParticleOptions::simple(ParticleType::HappyVillager),
                        None,
                        [vpos[0], vpos[1] + 1.2, vpos[2]],
                        [0.45, 0.6, 0.45],
                        0.05,
                        12,
                        false,
                    );
                    host.tell(
                        player.uuid,
                        Text::literal(format!(
                            "[MCA] ✨ ¡{} está empezando a curarse! Espera unos segundos...",
                            data.name
                        )),
                    );
                }
            } else {
                let viewer = uuid_hex(player.uuid);
                data.cure();
                data.adjust_hearts(&viewer, 10);
                let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), data.clone());
                self.broadcast_villager_snapshot(host, entity_id, &data);
                if player.game_mode != 1 {
                    let _ = host.take_items(raw_held, 1);
                }
                let _ = host.play_sound_to(
                    player.uuid,
                    "minecraft:entity.zombie_villager.cure",
                    "neutral",
                    Some(vpos),
                    0.9,
                    1.15,
                );
                self.emit_reaction_fx(host, player.uuid, vpos, true, false, 10, false, false);
                host.tell(
                    player.uuid,
                    Text::literal(format!(
                        "[MCA] ✨ ¡Has curado la infección de {} con una Manzana Dorada! (+10♥)",
                        data.name
                    )),
                );
            }
            return Flow::Cancel;
        }

        if data.is_zombie {
            if let Ok(mut map) = self.last_interacted.write() {
                map.insert(player.uuid, entity_id);
            }
            host.tell(
                player.uuid,
                Text::literal(format!(
                    "[MCA] ☣ {} está zombificado. Haz clic derecho con una Manzana Dorada para curarlo.",
                    data.name
                )),
            );
            return Flow::Cancel;
        }

        let trade_armed_hit = self
            .trade_armed
            .write()
            .ok()
            .and_then(|mut map| {
                if let Some((eid, ts)) = map.get(&player.uuid).copied()
                    && eid == entity_id
                    && ts.elapsed() <= Duration::from_secs(10)
                {
                    map.remove(&player.uuid);
                    Some(true)
                } else {
                    None
                }
            })
            .unwrap_or(false);

        let holding_emerald = event
            .stack
            .is_some_and(|s| s.item.as_ref() == "minecraft:emerald");

        if (trade_armed_hit || holding_emerald) && event.kind == "minecraft:villager" {
            if data.is_special_trader() {
                self.open_special_trades(host, player.uuid, entity_id, &data);
                return Flow::Cancel;
            }
            if data.can_trade() {
                return Flow::Continue;
            }
            if holding_emerald {
                host.tell(
                    player.uuid,
                    Text::literal(format!(
                        "[MCA] {} todavía no tiene profesión (coloca una mesa de trabajo cerca o usa /mca spawn female librarian).",
                        data.name
                    )),
                );
                return Flow::Cancel;
            }
        }

        if let Ok(mut map) = self.last_interacted.write() {
            map.insert(player.uuid, entity_id);
        }

        let held_item = event.stack.and_then(|s| {
            let id = s.item.as_ref();
            if id.is_empty() || id == "minecraft:air" || s.count == 0 {
                None
            } else {
                Some((id.to_owned(), s.count as u32))
            }
        });
        let held_id = held_item.as_ref().map(|(id, _)| id.clone());

        let viewer = uuid_hex(player.uuid);
        let hearts = data.hearts_for(&viewer);
        let relationship = data.relationship_for(&viewer);
        let can_trade = event.kind == "minecraft:villager" && data.can_trade();
        let emeralds_count = host.count_items("minecraft:emerald");

        let is_native = self
            .native_clients
            .read()
            .ok()
            .is_some_and(|set| set.contains(&player.uuid));

        // Uso directo de `mca:matchmakers_ring`, `mca:potion_of_*`, `mca:villager_editor`, `mca:comb`, `mca:needle_and_thread`
        if let Some(ref item_id) = held_id {
            if item_id == "mca:matchmakers_ring" {
                self.handle_matchmakers_ring(host, player.uuid, entity_id, player.game_mode == 1);
                return Flow::Cancel;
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
                self.apply_metamorphosis_villager(
                    host,
                    player.uuid,
                    player.position,
                    entity_id,
                    target_gender,
                    item_id,
                    player.game_mode == 1,
                );
                return Flow::Cancel;
            }
        }

        if let Some(ref item_id) = held_id
            && matches!(
                item_id.as_str(),
                "mca:comb" | "mca:needle_and_thread" | "mca:villager_editor"
            )
        {
            if is_native {
                hold_villager_for_interaction(host, entity_id, player.position);
                if let Ok(mut map) = self.active_interactions.write() {
                    map.insert(
                        player.uuid,
                        ActiveInteraction {
                            entity_id,
                            player_name: player.name.clone(),
                            is_creative: player.game_mode == 1,
                            emeralds_count,
                            held_item,
                            chest_window: None,
                            chest_prompt: None,
                        },
                    );
                }
                let msg = ServerToClient::OpenEditor {
                    entity_id,
                    villager: data,
                    mode: match item_id.as_str() {
                        "mca:comb" => "comb".to_owned(),
                        "mca:needle_and_thread" => "needle".to_owned(),
                        _ => "full".to_owned(),
                    },
                };
                if let Ok(bytes) = encode_message(&msg) {
                    let _ = host.net_send_to_player(player.uuid, CHANNEL_S2C, &bytes);
                }
            } else {
                // En Starling Android aplica cambio inmediato de pelo o ropa
                let mut edited = data;
                let seed = self.next_seed(player.uuid as u64 ^ (entity_id as u64));
                let mut rng = Rng64::new(seed);
                if item_id == "mca:comb" {
                    if let Ok(cat) = self.catalog.read() {
                        let pick_opt = |pool: &[String], prob: f32, r: &mut Rng64| {
                            if pool.is_empty() || !r.chance(prob) {
                                None
                            } else {
                                Some(pool[r.range_usize(pool.len())].clone())
                            }
                        };
                        edited.appearance.hair_base = pick_opt(&cat.hair_layers.base, 1.0, &mut rng);
                        edited.appearance.hair_back = pick_opt(&cat.hair_layers.back, 0.75, &mut rng);
                        edited.appearance.hair_front = pick_opt(&cat.hair_layers.front, 0.85, &mut rng);
                        edited.appearance.hair_bangs = pick_opt(&cat.hair_layers.bangs, 0.80, &mut rng);
                    }
                    host.tell(player.uuid, Text::literal(format!("[MCA] Peinado cambiado a {}.", edited.name)));
                } else {
                    if let Ok(cat) = self.catalog.read() {
                        edited.appearance.clothing =
                            cat.pick_clothing(edited.gender, &edited.profession, &mut rng);
                    }
                    host.tell(player.uuid, Text::literal(format!("[MCA] Ropa cambiada a {}.", edited.name)));
                }
                let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), edited.clone());
                self.broadcast_villager_snapshot(host, entity_id, &edited);
            }
            return Flow::Cancel;
        }

        if is_native {
            hold_villager_for_interaction(host, entity_id, player.position);
            if let Ok(mut map) = self.active_interactions.write() {
                map.insert(
                    player.uuid,
                    ActiveInteraction {
                        entity_id,
                        player_name: player.name.clone(),
                        is_creative: player.game_mode == 1,
                        emeralds_count,
                        held_item,
                        chest_window: None,
                        chest_prompt: None,
                    },
                );
            }
            let open = ServerToClient::OpenInteract {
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
            };
            if let Ok(bytes) = encode_message(&open) {
                let _ = host.net_send_to_player(player.uuid, CHANNEL_S2C, &bytes);
            }
        } else {
            // Respaldo universal para Starling (Android): diferido 1 tick a `tick()`
            hold_villager_for_interaction(host, entity_id, player.position);
            if let Ok(mut q) = self.pending_chest_opens.lock() {
                q.push(PendingChestOpen {
                    player_uuid: player.uuid,
                    player_name: player.name.clone(),
                    is_creative: player.game_mode == 1,
                    emeralds_count,
                    entity_id,
                    held_item,
                });
            }
        }

        Flow::Cancel
    }

    fn tick(&self, host: &mut dyn Host, _event: &mut TickEvent) {
        let now = self.server_ticks.fetch_add(1, Ordering::Relaxed) + 1;

        // 0. Disparar logros oficiales MCA diferidos (fuera de `acting_player`, con toasts y recompensas reales)
        self.flush_pending_advancements(host);

        // 1. Abrir menús cofre diferidos (Starling Android)
        let pending: Vec<PendingChestOpen> = {
            if let Ok(mut q) = self.pending_chest_opens.lock() {
                if q.is_empty() {
                    Vec::new()
                } else {
                    std::mem::take(&mut *q)
                }
            } else {
                Vec::new()
            }
        };
        for req in pending {
            let holder = Holder::Entity(req.entity_id);
            let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, holder) else {
                release_villager_from_interaction(host, req.entity_id);
                continue;
            };
            let viewer = uuid_hex(req.player_uuid);
            let hearts = data.hearts_for(&viewer);
            let held_id = req.held_item.as_ref().map(|(id, _)| id.clone());
            let title = format!(
                "MCA: {} ({}, {}♥)",
                data.name,
                data.profession_label_es(),
                hearts
            );
            let items = build_starling_chest_items(&data, hearts, &viewer, held_id.as_deref());
            let window_id = host.open_menu(req.player_uuid, 3, Text::literal(title), items);
            if window_id.is_some() {
                if let Ok(mut map) = self.active_interactions.write() {
                    map.insert(
                        req.player_uuid,
                        ActiveInteraction {
                            entity_id: req.entity_id,
                            player_name: req.player_name,
                            is_creative: req.is_creative,
                            emeralds_count: req.emeralds_count,
                            held_item: req.held_item,
                            chest_window: window_id,
                            chest_prompt: None,
                        },
                    );
                }
            } else {
                release_villager_from_interaction(host, req.entity_id);
            }
        }

        // 1B. Abrir menús de inventario de aldeano diferidos (PC y Starling Android)
        let inv_reqs: Vec<PendingInventoryOpen> = {
            if let Ok(mut q) = self.pending_inv_opens.lock() {
                if q.is_empty() {
                    Vec::new()
                } else {
                    std::mem::take(&mut *q)
                }
            } else {
                Vec::new()
            }
        };
        for req in inv_reqs {
            let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(req.entity_id))
            else {
                continue;
            };
            let title = format!("Inventario de {} (clic para dar/sacar)", data.name);
            let items = build_villager_inventory_items(&data);
            if let Some(window) = host.open_menu(req.player_uuid, 3, Text::literal(title), items) {
                if let Ok(mut map) = self.active_inv_menus.write() {
                    map.insert(
                        req.player_uuid,
                        ActiveInventoryMenu {
                            entity_id: req.entity_id,
                            player_name: req.player_name,
                            window,
                        },
                    );
                }
            }
        }

        // 1C. Abrir Plano de Aldea (`mca:blueprint`) o Registro Civil (`mca:civil_registry`) diferidos 1 tick
        let bp_reqs: Vec<(u128, bool)> = {
            if let Ok(mut q) = self.pending_bp_opens.lock() {
                if q.is_empty() {
                    Vec::new()
                } else {
                    std::mem::take(&mut *q)
                }
            } else {
                Vec::new()
            }
        };
        for (pu, is_blueprint) in bp_reqs {
            if is_blueprint {
                let is_native = self
                    .native_clients
                    .read()
                    .ok()
                    .is_some_and(|set| set.contains(&pu));
                if is_native {
                    self.handle_blueprint_action(host, pu, "open", false);
                    continue;
                }
            }
            let ppos = host
                .server_players()
                .into_iter()
                .find(|p| p.uuid == pu)
                .map(|p| p.position)
                .unwrap_or([0.0, 64.0, 0.0]);
            let bpos = [
                ppos[0].floor() as i32,
                ppos[1].floor() as i32,
                ppos[2].floor() as i32,
            ];
            let viewer = uuid_hex(pu);
            let mut vm = load_village_manager(host);
            let village = vm.get_or_create_near(bpos, self.next_seed(pu as u64));
            self.sync_loaded_villagers_into_village(host, village);
            let adv = load_player_family(host, pu).completed_advancements;
            let bp = {
                let Ok(cat) = self.catalog.read() else {
                    continue;
                };
                build_blueprint_summary(village, &viewer, &cat.rank_tasks, &adv)
            };
            save_village_manager(host, vm);
            if !is_blueprint {
                self.tell_village_full_report(host, pu, &bp);
                continue;
            }
            let title = format!("Plano: {} ({})", bp.village_name, bp.rank.label_es());
            let items = build_starling_blueprint_items(&bp);
            if let Some(window) = host.open_menu(pu, 3, Text::literal(title), items)
                && let Ok(mut map) = self.active_bp_menus.write()
            {
                map.insert(pu, window);
            }
        }

        // 1C-bis. Abrir libros de lore MCA (`mca:book_*`) diferidos 1 tick
        let book_reqs: Vec<(u128, String)> = {
            if let Ok(mut q) = self.pending_book_opens.lock() {
                if q.is_empty() {
                    Vec::new()
                } else {
                    std::mem::take(&mut *q)
                }
            } else {
                Vec::new()
            }
        };
        for (pu, item_id) in book_reqs {
            let book_opt = self
                .catalog
                .read()
                .ok()
                .and_then(|cat| build_book_view(&item_id, &cat.lang));
            if let Some(book) = book_opt {
                let is_native = self
                    .native_clients
                    .read()
                    .ok()
                    .is_some_and(|set| set.contains(&pu));
                if is_native {
                    let pkt = ServerToClient::OpenBook { book };
                    if let Ok(bytes) = encode_message(&pkt) {
                        let _ = host.net_send_to_player(pu, CHANNEL_S2C, &bytes);
                    }
                } else {
                    host.tell(
                        pu,
                        Text::literal(format!("=== {} (por {}) ===", book.title, book.author)),
                    );
                    for (idx, p) in book.pages.iter().skip(1).take(3).enumerate() {
                        host.tell(
                            pu,
                            Text::literal(format!("[Pág. {}] {}", idx + 1, p.replace('\n', " "))),
                        );
                    }
                }
            }
        }

        // 1C-ter. Abrir Rastreador / Silbato (`mca:villager_tracker` / `mca:whistle`) diferidos 1 tick
        let tracker_reqs: Vec<(u128, String)> = {
            if let Ok(mut q) = self.pending_tracker_opens.lock() {
                if q.is_empty() {
                    Vec::new()
                } else {
                    std::mem::take(&mut *q)
                }
            } else {
                Vec::new()
            }
        };
        for (pu, mode) in tracker_reqs {
            self.open_tracker_screen(host, pu, &mode);
        }

        // 1D. Temporada automática de impuestos (`VillageTaxesManager`: cada `taxSeason = 168_000` ticks)
        if now % 200 == 0 {
            let mut vm = load_village_manager(host);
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
                save_village_manager(host, vm);
                for msg in announcements {
                    for p in host.server_players() {
                        host.tell(p.uuid, Text::literal(msg.clone()));
                    }
                }
            }
        }

        // 1E. Abrir `DestinyScreen` / menú Destino diferido (tras `HelloAck`)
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

        // 1F. Resurrecciones activas en lápidas (`TombstoneBlock.Data.tick`: 500 ticks)
        {
            let mut gm = load_graveyard_manager(host);
            let has_active_res = gm.graves.values().any(|g| g.is_resurrecting());
            if has_active_res {
                let events = gm.tick_resurrections(now);
                save_graveyard_manager(host, gm);
                for ev in events {
                    match ev {
                        ResurrectionTickEvent::Bell { pos, cure } => {
                            let snd = if cure {
                                "minecraft:block.bell.use"
                            } else {
                                "minecraft:entity.polar_bear.ambient"
                            };
                            let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];
                            for p in host.server_players() {
                                let _ = host.play_sound_to(p.uuid, snd, "blocks", Some(at), 1.0, 1.0);
                                let _ = host.send_particles_to(
                                    p.uuid,
                                    &ParticleOptions::simple(if cure {
                                        ParticleType::HappyVillager
                                    } else {
                                        ParticleType::AngryVillager
                                    }),
                                    None,
                                    at,
                                    [0.35, 0.5, 0.35],
                                    0.02,
                                    6,
                                    false,
                                );
                            }
                        }
                        ResurrectionTickEvent::Lightning { pos } => {
                            let _ = host.summon(
                                "minecraft:overworld",
                                "minecraft:lightning_bolt",
                                [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                                Compound::default(),
                            );
                        }
                        ResurrectionTickEvent::Completed { pos, villager, cure } => {
                            let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.6, pos[2] as f64 + 0.5];
                            let _ = host.summon(
                                "minecraft:overworld",
                                "minecraft:lightning_bolt",
                                [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5],
                                Compound::default(),
                            );
                            let vdata_nbt: Compound = [
                                ("profession".into(), Tag::String(villager.profession.as_str().into())),
                                ("type".into(), Tag::String("minecraft:plains".into())),
                                ("level".into(), Tag::Int(1)),
                            ]
                            .into();
                            let nbt: Compound = [
                                ("CustomName".into(), Tag::String(villager.name.as_str().into())),
                                ("CustomNameVisible".into(), Tag::Byte(1)),
                                ("VillagerData".into(), Tag::Compound(vdata_nbt)),
                            ]
                            .into();
                            if let Some(eid) =
                                host.summon("minecraft:overworld", "minecraft:villager", at, nbt)
                            {
                                let _ = VILLAGER_DATA.set(host, Holder::Entity(eid), villager.clone());
                                apply_visible_name(host, eid, &villager.name);
                                self.sync_tracking_sets(eid, &villager);
                                self.sync_villager_into_village(host, eid, &villager, None);
                            }
                            let msg = if cure {
                                format!("[MCA] ✨ ¡{} ha resucitado lleno de vida en ({}, {}, {})!", villager.name, pos[0], pos[1], pos[2])
                            } else {
                                format!("[MCA] 💀 ¡{} ha regresado de entre los muertos en ({}, {}, {})!", villager.name, pos[0], pos[1], pos[2])
                            };
                            for p in host.server_players() {
                                host.tell(p.uuid, Text::literal(msg.clone()));
                            }
                        }
                    }
                }
            }
        }

        // 1G. Rituales de invocación de La Parca (`ReaperSpawner.ActiveSummon`: 100 ticks)
        {
            let mut gm = load_graveyard_manager(host);
            if !gm.active_rituals.is_empty() {
                let mut to_spawn = Vec::new();
                let mut lightnings = Vec::new();
                gm.active_rituals.retain_mut(|r| {
                    if host.block(r.fire_pos) != "mca:infernal_flame" {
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
                save_graveyard_manager(host, gm);
                for lp in lightnings {
                    let _ = host.summon(
                        "minecraft:overworld",
                        "minecraft:lightning_bolt",
                        [lp[0] as f64 + 0.5, lp[1] as f64, lp[2] as f64 + 0.5],
                        Compound::default(),
                    );
                }
                for sp in to_spawn {
                    let pos = [sp[0] as f64 + 0.5, sp[1] as f64, sp[2] as f64 + 0.5];
                    let nbt: Compound = [
                        ("CustomName".into(), Tag::String("La Parca".into())),
                        ("CustomNameVisible".into(), Tag::Byte(1)),
                    ]
                    .into();
                    if let Some(rid) = host.summon("minecraft:overworld", "mca:grim_reaper", pos, nbt) {
                        let _ = host.set_mob_health("minecraft:overworld", rid, 20.0);
                        if let Ok(mut reapers) = self.active_reapers.write() {
                            let mut st = ReaperCombatState::default();
                            st.last_pos = pos;
                            reapers.insert(rid, st);
                        }
                        for p in host.server_players() {
                            let _ = host.play_sound_to(
                                p.uuid,
                                "mca:reaper.summon",
                                "hostile",
                                Some(pos),
                                1.0,
                                1.0,
                            );
                            host.tell(
                                p.uuid,
                                Text::literal("[MCA] ☠ ¡La Parca (Grim Reaper) ha aparecido!"),
                            );
                        }
                    }
                }
            }
        }

        // 1H. IA 1:1 y Boss Bar púrpura de `mca:grim_reaper` (300 HP virtuales reales + `MeleeGoal` + `RestGoal`)
        let reaper_ids: Vec<u32> = self
            .active_reapers
            .read()
            .ok()
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default();
        if !reaper_ids.is_empty() {
            let players = host.server_players();
            let mut active_viewers: HashSet<u128> = HashSet::new();
            let mut primary_progress: Option<f32> = None;
            let mut dead_reapers: Vec<(u32, [f64; 3])> = Vec::new();

            for rid in reaper_ids {
                let Some(r_ref) = host.entity(rid) else {
                    dead_reapers.push((rid, [0.0, 64.0, 0.0]));
                    continue;
                };
                let Some(rpos) = host.entity_position(r_ref) else {
                    dead_reapers.push((rid, [0.0, 64.0, 0.0]));
                    continue;
                };
                let Some(cur_ent_hp) = read_entity_health_opt(host, rid) else {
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

                // Descontar daño recibido en la entidad subyacente sobre los 300 HP reales del boss
                let dmg_taken = (rc.last_entity_hp - cur_ent_hp).max(0.0);
                if dmg_taken > 0.0 {
                    let dealt = rc.apply_damage(dmg_taken);
                    if dealt == 0.0 && rc.state == ReaperAttackState::Block {
                        for p in &players {
                            let _ = host.play_sound_to(
                                p.uuid,
                                "mca:reaper.block",
                                "hostile",
                                Some(rpos),
                                1.0,
                                1.0,
                            );
                        }
                    }
                }

                if rc.boss_hp <= 0.0 || cur_ent_hp <= 0.0 {
                    if cur_ent_hp > 0.0 {
                        let _ = host.kill_mob("minecraft:overworld", rid);
                    }
                    dead_reapers.push((rid, rpos));
                    continue;
                }

                // Mantener viva la entidad base (20 HP) mientras le queden > 20 HP de boss;
                // por debajo de 20 HP sincronizamos su salud real con `boss_hp`.
                if rc.boss_hp > 20.0 {
                    if cur_ent_hp < 19.5 {
                        let _ = host.set_mob_health("minecraft:overworld", rid, 20.0);
                        rc.last_entity_hp = 20.0;
                    } else {
                        rc.last_entity_hp = cur_ent_hp;
                    }
                } else {
                    let target_hp = rc.boss_hp.clamp(1.0, 20.0);
                    if (cur_ent_hp - target_hp).abs() > 0.5 {
                        let _ = host.set_mob_health("minecraft:overworld", rid, target_hp);
                    }
                    rc.last_entity_hp = target_hp;
                }

                let progress = (rc.boss_hp / REAPER_MAX_HEALTH).clamp(0.0, 1.0);
                if primary_progress.is_none() {
                    primary_progress = Some(progress);
                }

                // Jugador más cercano dentro de 48 bloques
                let nearest_player = players
                    .iter()
                    .filter(|p| p.game_mode != 3)
                    .filter_map(|p| {
                        let dx = p.position[0] - rpos[0];
                        let dy = p.position[1] - rpos[1];
                        let dz = p.position[2] - rpos[2];
                        let d2 = dx * dx + dy * dy + dz * dz;
                        if d2 <= 48.0 * 48.0 {
                            active_viewers.insert(p.uuid);
                            Some((p, d2))
                        } else {
                            None
                        }
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));

                // Fase `Rest` (`GrimReaperRestGoal`: cada 20% HP perdido -> 240, 180, 120, 60)
                if rc.should_start_rest(rc.boss_hp) {
                    rc.begin_rest();
                    let _ = host.entity_teleport_to(r_ref, [rpos[0], rpos[1] + 8.0, rpos[2]], None);
                    for p in &players {
                        let _ = host.play_sound_to(
                            p.uuid,
                            "minecraft:entity.enderman.teleport",
                            "hostile",
                            Some(rpos),
                            1.0,
                            0.8,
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
                        let _ = host.summon(
                            "minecraft:overworld",
                            "minecraft:lightning_bolt",
                            strike,
                            Compound::default(),
                        );
                        if rc.healing_ticks % 100 == 0 {
                            let minion = if (seed & 1) == 0 {
                                "minecraft:zombie"
                            } else {
                                "minecraft:skeleton"
                            };
                            let _ = host.summon(
                                "minecraft:overworld",
                                minion,
                                strike,
                                Compound::default(),
                            );
                        }
                    }
                    if rc.healing_ticks == 0 {
                        rc.state = ReaperAttackState::Idle;
                    }
                } else if let Some((target, d2)) = nearest_player {
                    let tpos = target.position;
                    let _ = host.mob_look_at("minecraft:overworld", rid, [tpos[0], tpos[1] + 1.5, tpos[2]]);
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
                            let _ = host.entity_teleport_to(r_ref, [tx, rpos[1] + 2.0, tz], None);
                        }
                    } else if rc.attack_ticks > 0 {
                        rc.attack_ticks -= 1;
                        rc.state = ReaperAttackState::Pre;
                        if now % 4 == 0 {
                            let _ = host.mob_navigate("minecraft:overworld", rid, tpos, 1, 1.35);
                        }
                        if d2 <= 3.2 * 3.2 {
                            rc.attack_ticks = 0;
                            rc.state = ReaperAttackState::Post;
                            let _ = host.play_sound_to(
                                target.uuid,
                                "mca:reaper.scythe_swing",
                                "hostile",
                                Some(tpos),
                                1.0,
                                1.0,
                            );
                            if target.game_mode != 1 {
                                let _ = host.run_command(&format!(
                                    "damage {} {} minecraft:mob_attack",
                                    target.name, REAPER_ATTACK_DAMAGE
                                ));
                                let _ = host.run_command(&format!(
                                    "effect give {} minecraft:wither 10 0",
                                    target.name
                                ));
                            }
                        }
                    } else if rc.retreat_ticks > 0 {
                        rc.retreat_ticks -= 1;
                        rc.state = ReaperAttackState::Post;
                        if rc.retreat_ticks == 0 {
                            rc.state = ReaperAttackState::Idle;
                        }
                    } else if now % 12 == 0 {
                        let _ = host.mob_navigate("minecraft:overworld", rid, tpos, 2, 1.15);
                    }
                }

                if let Ok(mut reapers) = self.active_reapers.write() {
                    reapers.insert(rid, rc);
                }
            }

            for (did, dpos) in dead_reapers {
                self.finish_reaper_death(host, did, dpos);
            }

            // Sincronizar Boss Bar púrpura (`BossBarColor.PURPLE = 5`, `darken = true`)
            if let Some(progress) = primary_progress {
                let bar = NativeBossBar {
                    name: Text::literal("La Parca (Grim Reaper)"),
                    progress,
                    color: 5,
                    overlay: 0,
                    darken: true,
                    music: false,
                    fog: false,
                };
                for &pu in &active_viewers {
                    let _ = host.boss_bar(pu, REAPER_BOSS_BAR_ID, Some(&bar));
                }
                let removed: Vec<u128> = self
                    .reaper_bar_viewers
                    .write()
                    .ok()
                    .map(|mut prev| {
                        let gone: Vec<u128> = prev.difference(&active_viewers).copied().collect();
                        *prev = active_viewers;
                        gone
                    })
                    .unwrap_or_default();
                for pu in removed {
                    let _ = host.boss_bar(pu, REAPER_BOSS_BAR_ID, None);
                }
            } else {
                self.clear_reaper_boss_bars(host);
            }
        }

        // 2. Navegación A* real cada tick para `MoveState::Follow` (`mob_navigate` + `mob_stop` + `mob_look_at`)
        // Al ejecutarse cada tick y sustituir la ruta de `PathNavigation`, el Brain vanilla nunca pelea
        // ni camina hacia atrás mirando a su antiguo punto de aldea.
        {
            let followers: Vec<(u32, String)> = self
                .following_villagers
                .read()
                .ok()
                .map(|m| m.iter().map(|(&id, p)| (id, p.clone())).collect())
                .unwrap_or_default();

            if !followers.is_empty() {
                let players = host.server_players();
                let mut stale = Vec::new();
                for (eid, target_hex) in followers {
                    let Some(ent_ref) = host.entity(eid) else {
                        stale.push(eid);
                        continue;
                    };
                    let Some(vpos) = host.entity_position(ent_ref) else {
                        stale.push(eid);
                        continue;
                    };
                    let Some(player) = players.iter().find(|p| uuid_hex(p.uuid) == target_hex)
                    else {
                        continue;
                    };
                    let ppos = player.position;
                    let peye = [ppos[0], ppos[1] + 1.62, ppos[2]];
                    let dx = ppos[0] - vpos[0];
                    let dy = ppos[1] - vpos[1];
                    let dz = ppos[2] - vpos[2];
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                    if dist > 22.0 {
                        let tp_pos = [
                            ppos[0] - (dx / dist) * 2.0,
                            ppos[1],
                            ppos[2] - (dz / dist) * 2.0,
                        ];
                        let _ = host.entity_teleport_to(ent_ref, tp_pos, None);
                        let _ = host.mob_stop("minecraft:overworld", eid);
                    } else if dist > 2.8 {
                        if now % 4 == 0 || !host.mob_navigating("minecraft:overworld", eid) {
                            let _ = host.mob_navigate("minecraft:overworld", eid, ppos, 2, 0.72);
                        }
                    } else {
                        // Llegó junto al jugador: frenar navegación para anular cualquier WalkTarget vanilla
                        let _ = host.mob_stop("minecraft:overworld", eid);
                    }
                    let _ = host.mob_look_at("minecraft:overworld", eid, peye);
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

        // 2B. Mantener cada tick la navegación A* activa de Tareas y Guardias (evita que retrocedan)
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
                let Some(ent_ref) = host.entity(eid) else {
                    stale.push(eid);
                    continue;
                };
                let Some(vpos) = host.entity_position(ent_ref) else {
                    stale.push(eid);
                    continue;
                };
                let dist = dist_sq(vpos, nav.pos).sqrt();
                if dist > nav.stop_dist {
                    if now.saturating_sub(nav.last_path_tick) >= 6
                        || !host.mob_navigating("minecraft:overworld", eid)
                    {
                        let _ = host.mob_navigate(
                            "minecraft:overworld",
                            eid,
                            nav.pos,
                            nav.reach,
                            nav.speed,
                        );
                        repathed.push(eid);
                    }
                } else {
                    let _ = host.mob_stop("minecraft:overworld", eid);
                }
                let _ = host.mob_look_at("minecraft:overworld", eid, nav.look_at);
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

        // 3. Crecimiento natural oficial (`AgeState.java`: 4 etapas × 96.000 ticks, respeta `NoAging`)
        if now % 200 == 0 {
            let young: Vec<u32> = self
                .growing_villagers
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for eid in young {
                let holder = Holder::Entity(eid);
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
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
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    let adv_state = match st {
                        AgeStage::Child => Some("CHILD"),
                        AgeStage::Adult => Some("ADULT"),
                        _ => None,
                    };
                    if let Some(st_name) = adv_state {
                        for p in host.server_players() {
                            let pnode = FamilyTree::player_node_id(&uuid_hex(p.uuid));
                            if data.father_id.as_deref() == Some(pnode.as_str())
                                || data.mother_id.as_deref() == Some(pnode.as_str())
                            {
                                self.queue_advancement(
                                    p.uuid,
                                    PendingAdvancement::ChildAgeState(st_name),
                                );
                            }
                        }
                    }
                } else {
                    let _ = VILLAGER_DATA.set(host, holder, data);
                }
            }
        }

        // 3b. Sincronizar estado de sueño (acostado en cama) hacia clientes PC y Starling Android cada 10 ticks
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
                    if had_entry || cur.is_some() {
                        if let Ok(Some(mut data)) =
                            VILLAGER_DATA.get_existing(host, Holder::Entity(eid))
                        {
                            data.sleeping_facing = cur;
                            self.broadcast_villager_snapshot(host, eid, &data);
                        }
                    }
                }
            }
        }

        // 3c. Infección progresiva (`Infectable.java`), contagio por mordida zombi y curación de aldeanos zombi (cada 20 ticks)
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
                            host.entity(mid).and_then(|r| host.entity_position(r))
                        })
                        .collect()
                })
                .unwrap_or_default();

            for eid in loaded {
                let holder = Holder::Entity(eid);
                let Some(e_ref) = host.entity(eid) else {
                    continue;
                };
                let Some(vpos) = host.entity_position(e_ref) else {
                    continue;
                };
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    continue;
                };
                if data.is_zombie {
                    continue;
                }

                if let Some(cur_hp) = read_entity_health_opt(host, eid) {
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
                            let _ = VILLAGER_DATA.set(host, holder, data.clone());
                            self.broadcast_villager_snapshot(host, eid, &data);
                            for p in host.server_players() {
                                if dist_sq(p.position, vpos) <= 32.0 * 32.0 {
                                    host.tell(
                                        p.uuid,
                                        Text::literal(format!(
                                            "[MCA] ☣ ¡{} fue mordido por un zombi y contrajo la infección! Dale una Manzana Dorada para curarlo.",
                                            data.name
                                        )),
                                    );
                                }
                            }
                        }
                    }
                }

                if data.is_infected() {
                    let converted = data.advance_infection(20);
                    if converted {
                        let _ = self.convert_villager_to_zombie(host, eid, data);
                    } else {
                        let _ = VILLAGER_DATA.set(host, holder, data.clone());
                        if now % 200 == 0 {
                            self.broadcast_villager_snapshot(host, eid, &data);
                            if data.has_fever() {
                                for p in host.server_players() {
                                    if dist_sq(p.position, vpos) <= 24.0 * 24.0 {
                                        let _ = host.play_sound_to(
                                            p.uuid,
                                            "minecraft:entity.zombie_villager.ambient",
                                            "neutral",
                                            Some(vpos),
                                            0.55,
                                            1.1,
                                        );
                                        let _ = host.send_particles_to(
                                            p.uuid,
                                            &ParticleOptions::simple(ParticleType::Smoke),
                                            None,
                                            [vpos[0], vpos[1] + 1.5, vpos[2]],
                                            [0.25, 0.25, 0.25],
                                            0.01,
                                            4,
                                            false,
                                        );
                                    }
                                }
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
                let holder = Holder::Entity(zid);
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    continue;
                };
                if data.cure_ticks == 0 {
                    continue;
                }
                data.cure_ticks = data.cure_ticks.saturating_sub(20);
                if data.cure_ticks == 0 {
                    let _ = self.cure_zombie_to_villager(host, zid, data);
                } else {
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    if let Some(zpos) = host.entity(zid).and_then(|r| host.entity_position(r)) {
                        for p in host.server_players() {
                            if dist_sq(p.position, zpos) <= 32.0 * 32.0 {
                                let _ = host.send_particles_to(
                                    p.uuid,
                                    &ParticleOptions::simple(ParticleType::HappyVillager),
                                    None,
                                    [zpos[0], zpos[1] + 1.2, zpos[2]],
                                    [0.35, 0.5, 0.35],
                                    0.02,
                                    5,
                                    false,
                                );
                            }
                        }
                    }
                }
            }
        }

        // 3d. Cunas MCA (`CribManager`): recuperar bebé si se rompe la cuna, avisar cuando esté listo y partículas
        if now % 40 == 0 {
            let mut cm = load_crib_manager(host);
            if !cm.cribs.is_empty() {
                let mut changed = false;
                let all_positions: Vec<[i32; 3]> = cm.cribs.values().map(|s| s.pos).collect();
                for pos in all_positions {
                    let blk = host.block(pos);
                    if !blk.is_empty() && !is_crib_block(&blk) {
                        if let Some((owner_hex, baby, is_sirben)) = cm.remove_crib(pos) {
                            let target_pu = owner_hex
                                .as_deref()
                                .and_then(|h| u128::from_str_radix(h, 16).ok())
                                .or_else(|| host.server_players().first().map(|p| p.uuid));
                            if let Some(pu) = target_pu {
                                let item_id = baby_item_id(baby.gender, is_sirben);
                                let bname = baby.name.clone().unwrap_or_else(|| "Tu bebé".to_owned());
                                let mut pf = load_player_family(host, pu);
                                pf.babies.push(baby);
                                save_player_family(host, pu, pf);
                                let _ = host.give_stack(pu, ItemStack::new(item_id, 1));
                                host.tell(
                                    pu,
                                    Text::literal(format!(
                                        "[MCA] 🛏️ La cuna fue retirada: {bname} volvió a salvo a tu inventario."
                                    )),
                                );
                            }
                        }
                        changed = true;
                    }
                }
                let newly_ready = cm.poll_newly_ready(now);
                if !newly_ready.is_empty() {
                    changed = true;
                    for (pos, owner_hex, bname) in newly_ready {
                        let msg = format!(
                            "[MCA] ✨ ¡{bname} ya está listo para crecer! Haz clic derecho en su cuna ({}, {}, {}).",
                            pos[0], pos[1], pos[2]
                        );
                        if let Some(pu) = owner_hex
                            .as_deref()
                            .and_then(|h| u128::from_str_radix(h, 16).ok())
                        {
                            host.tell(pu, Text::literal(msg));
                        } else {
                            for p in host.server_players() {
                                host.tell(p.uuid, Text::literal(msg.clone()));
                            }
                        }
                    }
                }
                let occupied = cm.occupied_positions(now);
                if changed {
                    save_crib_manager(host, cm);
                }
                for (pos, is_ready) in occupied {
                    let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.85, pos[2] as f64 + 0.5];
                    let pt = if is_ready {
                        ParticleType::Heart
                    } else {
                        ParticleType::HappyVillager
                    };
                    for p in host.server_players() {
                        if dist_sq(p.position, at) <= 24.0 * 24.0 {
                            let _ = host.send_particles_to(
                                p.uuid,
                                &ParticleOptions::simple(pt),
                                None,
                                at,
                                [0.25, 0.25, 0.25],
                                0.02,
                                if is_ready { 4 } else { 2 },
                                false,
                            );
                        }
                    }
                }
            }
        }

        // 4. IA de Guardias cada 10 ticks (0.5s): defiende contra mobs hostiles a ≤ 32 bloques (`GuardEnemiesSensor`)
        if now % 10 == 0 {
            let guards: Vec<u32> = self
                .guard_villagers
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            if !guards.is_empty() {
                let mobs_snapshot: Vec<(u32, String)> = self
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
                let mut dead_mobs = Vec::new();
                for gid in guards {
                    let Some(g_ref) = host.entity(gid) else {
                        continue;
                    };
                    let Some(gpos) = host.entity_position(g_ref) else {
                        continue;
                    };
                    let Ok(Some(data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(gid))
                    else {
                        continue;
                    };
                    if !data.is_guard {
                        continue;
                    }
                    let mut best: Option<(u32, [f64; 3], f64)> = None;
                    for &(mid, _) in &mobs_snapshot {
                        let Some(m_ref) = host.entity(mid) else {
                            dead_mobs.push(mid);
                            continue;
                        };
                        let Some(mpos) = host.entity_position(m_ref) else {
                            continue;
                        };
                        let d2 = dist_sq(gpos, mpos);
                        if d2 <= 32.0 * 32.0 && best.is_none_or(|(_, _, bd2)| d2 < bd2) {
                            best = Some((mid, mpos, d2));
                        }
                    }
                    if let Some((target_id, tpos, _)) = best {
                        let look = [tpos[0], tpos[1] + 1.1, tpos[2]];
                        let dist = set_nav_target(
                            &self.active_nav_targets,
                            host,
                            gid,
                            tpos,
                            look,
                            1,
                            2.4,
                            0.78,
                            now,
                        );
                        if dist <= 3.3 {
                            let dmg = weapon_damage(inv_best_weapon(&data.inventory));
                            let hp = read_entity_health(host, target_id);
                            let new_hp = hp - dmg;
                            if new_hp <= 0.0 {
                                let _ = host.kill_mob("minecraft:overworld", target_id);
                                dead_mobs.push(target_id);
                                clear_nav_target(&self.active_nav_targets, host, gid);
                            } else {
                                let _ = host.set_mob_health("minecraft:overworld", target_id, new_hp);
                                let dx = tpos[0] - gpos[0];
                                let dz = tpos[2] - gpos[2];
                                let hd = (dx * dx + dz * dz).sqrt().max(0.1);
                                let _ = host.push_mob(
                                    "minecraft:overworld",
                                    target_id,
                                    [(dx / hd) * 0.35, 0.25, (dz / hd) * 0.35],
                                );
                            }
                            for p in host.server_players() {
                                if dist_sq(p.position, tpos) < 400.0 {
                                    let _ = host.play_sound_to(
                                        p.uuid,
                                        "minecraft:entity.player.attack.strong",
                                        "neutral",
                                        Some(tpos),
                                        0.85,
                                        1.0,
                                    );
                                }
                            }
                        }
                    } else {
                        clear_nav_target(&self.active_nav_targets, host, gid);
                    }
                }
                if !dead_mobs.is_empty()
                    && let Ok(mut mobs) = self.tracked_mobs.write()
                {
                    for mid in dead_mobs {
                        mobs.remove(&mid);
                    }
                }
            }
        }

        // 5. IA de Tareas Autónomas (`Chore`: Harvest, Chop, Hunt, Fish, Prospect) cada 15 ticks (0.75s)
        if now % 15 == 0 {
            let workers: Vec<u32> = self
                .chore_villagers
                .read()
                .ok()
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for wid in workers {
                let holder = Holder::Entity(wid);
                let Some(w_ref) = host.entity(wid) else {
                    continue;
                };
                let Some(wpos) = host.entity_position(w_ref) else {
                    continue;
                };
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    continue;
                };
                if data.chore == Chore::None {
                    self.sync_tracking_sets(wid, &data);
                    clear_nav_target(&self.active_nav_targets, host, wid);
                    continue;
                }
                let owner_uuid = data
                    .chore_owner
                    .as_deref()
                    .and_then(|hex| u128::from_str_radix(hex, 16).ok());

                if inv_find_chore_tool(&data.inventory, data.chore).is_none() {
                    let msg = format!("<{}> {}", data.name, data.chore.missing_tool_es());
                    data.chore = Chore::None;
                    data.chore_owner = None;
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    self.sync_tracking_sets(wid, &data);
                    clear_nav_target(&self.active_nav_targets, host, wid);
                    if let Some(pu) = owner_uuid {
                        host.tell(pu, Text::literal(msg));
                    }
                    continue;
                }

                let bx = wpos[0].floor() as i32;
                let by = wpos[1].floor() as i32;
                let bz = wpos[2].floor() as i32;

                match data.chore {
                    Chore::Harvest => {
                        let mut best: Option<([i32; 3], &'static str, &'static str, u32, i32)> = None;
                        for dy in -1..=2 {
                            for dx in -8..=8 {
                                for dz in -8..=8 {
                                    let p = [bx + dx, by + dy, bz + dz];
                                    let d2 = dx * dx + dy * dy + dz * dz;
                                    if best.is_some_and(|b| d2 >= b.4) {
                                        continue;
                                    }
                                    let blk = host.block(p);
                                    if let Some((max_age, replant, drop_item, qty)) =
                                        harvestable_crop(&blk)
                                        && host.block_property(p, "age").as_deref() == Some(max_age)
                                    {
                                        best = Some((p, replant, drop_item, qty, d2));
                                    }
                                }
                            }
                        }
                        if let Some((cpos, replant, drop_item, qty, _)) = best {
                            let target = [cpos[0] as f64 + 0.5, cpos[1] as f64, cpos[2] as f64 + 0.5];
                            let d = set_nav_target(
                                &self.active_nav_targets,
                                host,
                                wid,
                                target,
                                target,
                                1,
                                2.2,
                                0.65,
                                now,
                            );
                            if d <= 3.2 && set_single_block(host, "minecraft:overworld", cpos, replant) {
                                inv_add_item(&mut data.inventory, drop_item, qty);
                                let _ = VILLAGER_DATA.set(host, holder, data);
                            }
                        } else {
                            clear_nav_target(&self.active_nav_targets, host, wid);
                        }
                    }
                    Chore::Chop => {
                        let mut best: Option<([i32; 3], String, i32)> = None;
                        for dy in -1..=4 {
                            for dx in -10..=10 {
                                for dz in -10..=10 {
                                    let p = [bx + dx, by + dy, bz + dz];
                                    let d2 = dx * dx + dy * dy + dz * dz;
                                    if best.as_ref().is_some_and(|b| d2 >= b.2) {
                                        continue;
                                    }
                                    let blk = host.block(p);
                                    if is_log_block(&blk) {
                                        best = Some((p, blk, d2));
                                    }
                                }
                            }
                        }
                        if let Some((lpos, log_id, _)) = best {
                            let walk_to = [lpos[0] as f64 + 0.5, wpos[1], lpos[2] as f64 + 0.5];
                            let look = [lpos[0] as f64 + 0.5, lpos[1] as f64 + 0.5, lpos[2] as f64 + 0.5];
                            let d = set_nav_target(
                                &self.active_nav_targets,
                                host,
                                wid,
                                walk_to,
                                look,
                                1,
                                2.4,
                                0.68,
                                now,
                            );
                            let full_d = dist_sq(wpos, look).sqrt();
                            if (d <= 3.4 || full_d <= 4.2)
                                && set_single_block(host, "minecraft:overworld", lpos, "minecraft:air")
                            {
                                inv_add_item(&mut data.inventory, &log_id, 1);
                                let _ = VILLAGER_DATA.set(host, holder, data);
                            }
                        } else {
                            clear_nav_target(&self.active_nav_targets, host, wid);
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
                        let mut best: Option<(u32, String, [f64; 3], f64)> = None;
                        for (aid, akind) in animals {
                            let Some(a_ref) = host.entity(aid) else {
                                continue;
                            };
                            let Some(apos) = host.entity_position(a_ref) else {
                                continue;
                            };
                            let d2 = dist_sq(wpos, apos);
                            if d2 <= 16.0 * 16.0 && best.as_ref().is_none_or(|b| d2 < b.3) {
                                best = Some((aid, akind, apos, d2));
                            }
                        }
                        if let Some((aid, akind, apos, _)) = best {
                            let look = [apos[0], apos[1] + 0.8, apos[2]];
                            let d = set_nav_target(
                                &self.active_nav_targets,
                                host,
                                wid,
                                apos,
                                look,
                                1,
                                2.2,
                                0.72,
                                now,
                            );
                            if d <= 3.5 {
                                let dmg = weapon_damage(inv_best_weapon(&data.inventory));
                                let new_hp = read_entity_health(host, aid) - dmg;
                                if new_hp <= 0.0 {
                                    let _ = host.kill_mob("minecraft:overworld", aid);
                                    for &(drop_item, qty) in hunting_drops(&akind) {
                                        inv_add_item(&mut data.inventory, drop_item, qty);
                                    }
                                    let _ = VILLAGER_DATA.set(host, holder, data);
                                    if let Ok(mut mobs) = self.tracked_mobs.write() {
                                        mobs.remove(&aid);
                                    }
                                    clear_nav_target(&self.active_nav_targets, host, wid);
                                } else {
                                    let _ = host.set_mob_health("minecraft:overworld", aid, new_hp);
                                }
                            }
                        } else {
                            clear_nav_target(&self.active_nav_targets, host, wid);
                        }
                    }
                    Chore::Fish => {
                        let mut best_water: Option<([i32; 3], i32)> = None;
                        for dy in -2..=1 {
                            for dx in -10..=10 {
                                for dz in -10..=10 {
                                    let p = [bx + dx, by + dy, bz + dz];
                                    let d2 = dx * dx + dy * dy + dz * dz;
                                    if best_water.is_some_and(|b| d2 >= b.1) {
                                        continue;
                                    }
                                    if host.block(p) == "minecraft:water" {
                                        best_water = Some((p, d2));
                                    }
                                }
                            }
                        }
                        if let Some((wblk, _)) = best_water {
                            let target = [wblk[0] as f64 + 0.5, wblk[1] as f64 + 1.0, wblk[2] as f64 + 0.5];
                            let d = set_nav_target(
                                &self.active_nav_targets,
                                host,
                                wid,
                                target,
                                target,
                                2,
                                3.0,
                                0.62,
                                now,
                            );
                            if d <= 4.8 && now % 90 == 0 {
                                let mut rng = Rng64::new(self.next_seed(now ^ wid as u64));
                                let catch = roll_fishing_catch(&mut rng);
                                inv_add_item(&mut data.inventory, catch, 1);
                                let _ = VILLAGER_DATA.set(host, holder, data);
                                if let Some(pu) = owner_uuid {
                                    let _ = host.play_sound_to(
                                        pu,
                                        "minecraft:entity.fishing_bobber.splash",
                                        "neutral",
                                        Some(target),
                                        0.7,
                                        1.1,
                                    );
                                }
                            }
                        }
                    }
                    Chore::Prospect => {
                        if now % 90 == 0 {
                            let mut found_ore = None;
                            'scan_ore: for dy in -4..=3 {
                                for dx in -6..=6 {
                                    for dz in -6..=6 {
                                        let p = [bx + dx, by + dy, bz + dz];
                                        let blk = host.block(p);
                                        if let Some(ore_lbl) = prospect_ore_label(&blk) {
                                            found_ore = Some((p, ore_lbl));
                                            break 'scan_ore;
                                        }
                                    }
                                }
                            }
                            if let Some(pu) = owner_uuid {
                                if let Some((opos, lbl)) = found_ore {
                                    host.tell(
                                        pu,
                                        Text::literal(format!(
                                            "<{}> ¡Detecté mena de {} cerca de ({}, {}, {})!",
                                            data.name, lbl, opos[0], opos[1], opos[2]
                                        )),
                                    );
                                } else {
                                    host.tell(
                                        pu,
                                        Text::literal(format!(
                                            "<{}> No encuentro minerales cerca de aquí.",
                                            data.name
                                        )),
                                    );
                                }
                            }
                        }
                    }
                    Chore::None => {}
                }
            }
        }
    }

    fn menu_clicked(&self, host: &mut dyn Host, event: &mut MenuClickedEvent) {
        // 0A. Menú cofre de Destino (`Destiny`) en Starling (Android)
        let dest_sess = self
            .active_destiny_menus
            .read()
            .ok()
            .and_then(|map| map.get(&event.uuid).copied());
        if let Some((win, cur_gender)) = dest_sess
            && win == event.window
        {
            let Ok(slot) = usize::try_from(event.slot) else {
                return;
            };
            match slot {
                4 => {
                    let next_g = match cur_gender {
                        Gender::Male => Gender::Female,
                        Gender::Female => Gender::Male,
                    };
                    if let Ok(mut map) = self.active_destiny_menus.write() {
                        map.insert(event.uuid, (win, next_g));
                    }
                    let vm = load_village_manager(host);
                    let vn = vm.villages.values().next().map(|v| v.name.clone());
                    host.set_menu_items(
                        event.uuid,
                        build_starling_destiny_items(next_g, vn.as_deref()),
                    );
                }
                11 => {
                    host.close_menu(event.uuid);
                    self.apply_destiny_choice(host, event.uuid, cur_gender, "village");
                }
                13 => {
                    host.close_menu(event.uuid);
                    self.apply_destiny_choice(host, event.uuid, cur_gender, "somewhere");
                }
                15 => {
                    host.close_menu(event.uuid);
                    self.apply_destiny_choice(host, event.uuid, cur_gender, "cabin");
                }
                s if s == CHEST_CLOSE_SLOT => host.close_menu(event.uuid),
                _ => {}
            }
            return;
        }

        // 0B. Menú cofre de Plano de Aldea (`mca:blueprint`) en Starling (Android)
        let bp_window = self
            .active_bp_menus
            .read()
            .ok()
            .and_then(|map| map.get(&event.uuid).copied());
        if bp_window == Some(event.window) {
            let Ok(slot) = usize::try_from(event.slot) else {
                return;
            };
            match slot {
                11 => self.handle_blueprint_action(host, event.uuid, "scan", true),
                12 => self.handle_blueprint_action(host, event.uuid, "tax_down", true),
                13 => self.handle_blueprint_action(host, event.uuid, "tax_up", true),
                14 => self.handle_blueprint_action(host, event.uuid, "collect", true),
                15 => self.handle_blueprint_action(host, event.uuid, "report", true),
                s if s == CHEST_CLOSE_SLOT => host.close_menu(event.uuid),
                _ => {}
            }
            return;
        }

        // 1. Menú de inventario persistente del aldeano (PC y Starling Android)
        let inv_session = self
            .active_inv_menus
            .read()
            .ok()
            .and_then(|map| map.get(&event.uuid).cloned());
        if let Some(inv_sess) = inv_session
            && inv_sess.window == event.window
        {
            let Ok(slot) = usize::try_from(event.slot) else {
                return;
            };
            let holder = Holder::Entity(inv_sess.entity_id);
            let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                host.close_menu(event.uuid);
                return;
            };
            if data.inventory.len() < VILLAGER_INVENTORY_SIZE {
                data.inventory.resize(VILLAGER_INVENTORY_SIZE, None);
            }

            if slot < VILLAGER_INVENTORY_SIZE {
                // Retirar stack del aldeano hacia el jugador
                if let Some(st) = data.inventory[slot].take() {
                    let mut give = ItemStack::new(&st.item, st.count);
                    give.damage = st.damage;
                    if let Some(leftover) = host.give_stack(event.uuid, give) {
                        data.inventory[slot] = Some(StoredStack {
                            item: leftover.item.to_string(),
                            count: leftover.count,
                            damage: leftover.damage,
                        });
                    }
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    host.set_menu_items(event.uuid, build_villager_inventory_items(&data));
                }
            } else if slot < VILLAGER_INVENTORY_SIZE + 36 {
                // Depositar stack desde el inventario del jugador hacia el aldeano
                let p_idx = if slot < VILLAGER_INVENTORY_SIZE + 27 {
                    slot - VILLAGER_INVENTORY_SIZE + 9
                } else {
                    slot - (VILLAGER_INVENTORY_SIZE + 27)
                };
                if let Some(stacks) = host.player_stacks(event.uuid)
                    && let Some(Some(st)) = stacks.get(p_idx)
                    && st.count > 0
                {
                    let item_id = st.item.to_string();
                    let qty = st.count;
                    if inv_add_item(&mut data.inventory, &item_id, qty) {
                        let _ = host.run_command(&format!(
                            "clear {} {} {}",
                            inv_sess.player_name, item_id, qty
                        ));
                        let _ = VILLAGER_DATA.set(host, holder, data.clone());
                        host.set_menu_items(event.uuid, build_villager_inventory_items(&data));
                    } else {
                        host.tell(
                            event.uuid,
                            Text::literal(format!(
                                "[MCA] El inventario de {} está lleno.",
                                data.name
                            )),
                        );
                    }
                }
            }
            return;
        }

        // 2. Menú cofre social de Starling (Android)
        let session = self
            .active_interactions
            .read()
            .ok()
            .and_then(|map| map.get(&event.uuid).cloned());
        let Some(session) = session else {
            return;
        };
        if session.chest_window != Some(event.window) {
            return;
        }
        let Ok(slot) = usize::try_from(event.slot) else {
            return;
        };

        if slot == CHEST_CLOSE_SLOT {
            host.close_menu(event.uuid);
            return;
        }

        // Si estamos dentro de una sub-pregunta de diálogo (chistes, historias, rumores, etc.)
        if let Some(ref prompt) = session.chest_prompt {
            if slot == CHEST_BACK_SLOT {
                if let Ok(mut map) = self.active_interactions.write()
                    && let Some(s) = map.get_mut(&event.uuid)
                {
                    s.chest_prompt = None;
                }
                if let Ok(Some(data)) =
                    VILLAGER_DATA.get_existing(host, Holder::Entity(session.entity_id))
                {
                    let viewer = uuid_hex(event.uuid);
                    let hearts = data.hearts_for(&viewer);
                    let held = session.held_item.as_ref().map(|(id, _)| id.as_str());
                    let items = build_starling_chest_items(&data, hearts, &viewer, held);
                    host.set_menu_items(event.uuid, items);
                }
                return;
            }
            if let Some(ans_idx) = CHEST_SUB_SLOTS.iter().position(|&s| s == slot)
                && let Some((ans_id, _)) = prompt.answers.get(ans_idx)
            {
                let qid = prompt.question_id.clone();
                let aid = ans_id.clone();
                self.handle_dialogue_step(
                    host,
                    event.uuid,
                    session.entity_id,
                    Some((&qid, &aid)),
                    true,
                );
            }
            return;
        }

        if let Some(&(_, action)) = STARLING_CHEST_ACTIONS.iter().find(|&&(s, _)| s == slot) {
            match action {
                StarlingSlotAction::MainAnswer(ans_id, _, _) => {
                    self.handle_dialogue_step(
                        host,
                        event.uuid,
                        session.entity_id,
                        Some(("main", ans_id)),
                        true,
                    );
                }
                StarlingSlotAction::Gift => {
                    self.handle_villager_command(host, event.uuid, session.entity_id, "gift", true);
                }
                StarlingSlotAction::Trade => {
                    self.handle_villager_command(
                        host,
                        event.uuid,
                        session.entity_id,
                        "trade",
                        true,
                    );
                }
                StarlingSlotAction::CycleMove => {
                    let current = VILLAGER_DATA
                        .get_existing(host, Holder::Entity(session.entity_id))
                        .ok()
                        .flatten()
                        .map(|d| d.move_state)
                        .unwrap_or(MoveState::Move);
                    let next_cmd = match current {
                        MoveState::Move => "follow",
                        MoveState::Follow => "stay",
                        MoveState::Stay => "move",
                    };
                    self.handle_villager_command(
                        host,
                        event.uuid,
                        session.entity_id,
                        next_cmd,
                        true,
                    );
                }
                StarlingSlotAction::FamilyTree => {
                    let v_uuid = villager_uuid_hex(host, session.entity_id);
                    let v_name = VILLAGER_DATA
                        .get_existing(host, Holder::Entity(session.entity_id))
                        .ok()
                        .flatten()
                        .map(|d| d.name)
                        .unwrap_or_else(|| "Aldeano".to_owned());
                    let node_id = FamilyTree::villager_node_id(&v_uuid);
                    self.tell_family_summary(host, event.uuid, &node_id, &v_name);
                }
                StarlingSlotAction::Procreate => {
                    self.handle_villager_command(
                        host,
                        event.uuid,
                        session.entity_id,
                        "procreate",
                        true,
                    );
                }
                StarlingSlotAction::Inventory => {
                    self.handle_villager_command(
                        host,
                        event.uuid,
                        session.entity_id,
                        "inventory",
                        true,
                    );
                }
                StarlingSlotAction::CycleChore => {
                    let current = VILLAGER_DATA
                        .get_existing(host, Holder::Entity(session.entity_id))
                        .ok()
                        .flatten()
                        .map(|d| d.chore)
                        .unwrap_or(Chore::None);
                    let next_cmd = match current {
                        Chore::None => "chore.harvest",
                        Chore::Harvest => "chore.chop",
                        Chore::Chop => "chore.hunt",
                        Chore::Hunt => "chore.fish",
                        Chore::Fish => "chore.prospect",
                        Chore::Prospect => "chore.none",
                    };
                    self.handle_villager_command(
                        host,
                        event.uuid,
                        session.entity_id,
                        next_cmd,
                        true,
                    );
                }
                StarlingSlotAction::ToggleGuard => {
                    self.handle_villager_command(
                        host,
                        event.uuid,
                        session.entity_id,
                        "guard",
                        true,
                    );
                }
            }
        }
    }

    fn menu_closed(&self, host: &mut dyn Host, event: &mut MenuClosedEvent) {
        if let Ok(mut map) = self.active_destiny_menus.write()
            && map.get(&event.uuid).is_some_and(|&(w, _)| w == event.window)
        {
            map.remove(&event.uuid);
        }
        if let Ok(mut map) = self.active_bp_menus.write()
            && map.get(&event.uuid) == Some(&event.window)
        {
            map.remove(&event.uuid);
        }
        if let Ok(mut map) = self.active_inv_menus.write()
            && map.get(&event.uuid).is_some_and(|s| s.window == event.window)
        {
            map.remove(&event.uuid);
        }
        let released = self.active_interactions.write().ok().and_then(|mut map| {
            if map
                .get(&event.uuid)
                .is_some_and(|s| s.chest_window == Some(event.window))
            {
                map.remove(&event.uuid).map(|s| s.entity_id)
            } else {
                None
            }
        });
        if let Some(eid) = released {
            release_villager_from_interaction(host, eid);
        }
    }

    fn frame(&self, host: &mut dyn Host, _event: &mut FrameEvent) {
        let actions: Vec<PendingClientAction> = {
            let Ok(mut q) = self.pending_client.lock() else {
                return;
            };
            std::mem::take(&mut *q)
        };

        let mut opened_this_frame = false;
        for action in actions {
            match action {
                PendingClientAction::OpenScreen => {
                    if host.mod_screen() != Some(MOD_SCREEN_ID) {
                        let _ = host.mod_screen_open(MOD_SCREEN_ID);
                    }
                    opened_this_frame = true;
                }
                PendingClientAction::CloseScreen => {
                    let closed_entity = self
                        .client_ui
                        .write()
                        .ok()
                        .and_then(|mut ui| ui.take().map(|s| s.entity_id));
                    host.mod_screen_close(MOD_SCREEN_ID);
                    if let Some(entity_id) = closed_entity {
                        let msg = ClientToServer::CloseInteract { entity_id };
                        if let Ok(bytes) = encode_message(&msg) {
                            let _ = host.net_send_to_server(CHANNEL_C2S, &bytes);
                        }
                    }
                }
                PendingClientAction::Send(msg) => {
                    if let Ok(bytes) = encode_message(&msg) {
                        let _ = host.net_send_to_server(CHANNEL_C2S, &bytes);
                    }
                }
            }
        }

        if !opened_this_frame && host.mod_screen() != Some(MOD_SCREEN_ID) {
            let stale_entity = self
                .client_ui
                .write()
                .ok()
                .and_then(|mut ui| ui.take().map(|s| s.entity_id));
            if let Some(entity_id) = stale_entity {
                let msg = ClientToServer::CloseInteract { entity_id };
                if let Ok(bytes) = encode_message(&msg) {
                    let _ = host.net_send_to_server(CHANNEL_C2S, &bytes);
                }
            }
        }
    }

    fn screen_render_post(&self, host: &dyn Host, event: &mut ScreenRenderPostEvent<'_>) {
        if event.screen.id != "mod" || host.mod_screen() != Some(MOD_SCREEN_ID) {
            return;
        }
        let Ok(guard) = self.client_ui.read() else {
            return;
        };
        if let Some(state) = guard.as_ref() {
            ui::render_interact_screen(host, event.batch, event.screen, state);
        }
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        if event.screen.id != "mod" || host.mod_screen() != Some(MOD_SCREEN_ID) {
            return Flow::Continue;
        }
        let action = {
            let Ok(mut guard) = self.client_ui.write() else {
                return Flow::Cancel;
            };
            guard
                .as_mut()
                .and_then(|state| ui::handle_click(event.screen, state, event.button))
        };
        if let Some(act) = action {
            self.queue_client_action(act);
        }
        Flow::Cancel
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        if event.screen.id != "mod" || host.mod_screen() != Some(MOD_SCREEN_ID) {
            return Flow::Continue;
        }
        let decision = {
            let Ok(mut guard) = self.client_ui.write() else {
                return Flow::Continue;
            };
            match guard.as_mut() {
                Some(state) => ui::handle_key(state, event.key, event.repeat),
                None => KeyResult::PassThrough,
            }
        };
        match decision {
            KeyResult::PassThrough => Flow::Continue,
            KeyResult::Consume(act) => {
                if let Some(a) = act {
                    self.queue_client_action(a);
                }
                Flow::Cancel
            }
        }
    }

    fn register_commands(&self, _host: &mut dyn Host, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(NativeCommand::new("mca"));
        event.commands.push(NativeCommand::new("mca version"));
        event.commands.push(NativeCommand::new("mca ping"));
        event.commands.push(NativeCommand::new("mca stats"));
        event.commands.push(NativeCommand::new("mca spawn"));
        event
            .commands
            .push(NativeCommand::new("mca spawn <gender:word>"));
        event.commands.push(NativeCommand::new(
            "mca spawn <gender:word> <profession:word>",
        ));
        event.commands.push(NativeCommand::new("mca inspect"));
        event
            .commands
            .push(NativeCommand::new("mca set-hearts <amount:integer>"));
        event.commands.push(NativeCommand::new("mca family"));
        event
            .commands
            .push(NativeCommand::new("mca name-baby <name:word>"));
        event.commands.push(NativeCommand::new("mca grow"));
        event
            .commands
            .push(NativeCommand::new("mca propose <target:word>"));
        event.commands.push(NativeCommand::new("mca accept"));
        event.commands.push(NativeCommand::new("mca divorce"));
        event
            .commands
            .push(NativeCommand::new("mca chore <task:word>"));
        event.commands.push(NativeCommand::new("mca guard"));
        event.commands.push(NativeCommand::new("mca inv"));
        event.commands.push(NativeCommand::new("mca infect"));
        event.commands.push(NativeCommand::new("mca cure"));
        event.commands.push(NativeCommand::new("mca village"));
        event
            .commands
            .push(NativeCommand::new("mca village <sub:word>"));
        event
            .commands
            .push(NativeCommand::new("mca village <sub:word> <arg:word>"));
        event.commands.push(NativeCommand::new("mca help"));
    }

    fn perform_command(
        &self,
        host: &mut dyn Host,
        event: &mut PerformCommandEvent<'_>,
    ) -> Flow {
        let Some(cmd) = parse_command(event.command) else {
            return Flow::Continue;
        };

        let player_id = event.player.uuid;
        let player_name = event.player.name.clone();
        let viewer = uuid_hex(player_id);

        match cmd {
            McaCommand::Version => {
                host.tell(
                    player_id,
                    Text::literal(format!(
                        "[MCA] Horizon MCA v{} (proto {}, Minecraft 26.3 — Estable).",
                        MOD_VERSION, PROTOCOL_VERSION
                    )),
                );
            }
            McaCommand::Ping => {
                let nonce = self.next_nonce.fetch_add(1, Ordering::Relaxed) + 1;
                let packet = ServerToClient::Ping {
                    nonce,
                    server_version: MOD_VERSION.to_owned(),
                };
                match encode_message(&packet).and_then(|bytes| {
                    host.net_send_to_player(player_id, CHANNEL_S2C, &bytes)
                        .map_err(mca_core::WireError::Encode)
                }) {
                    Ok(()) => {
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] Ping #{nonce} enviado al cliente por {CHANNEL_S2C}..."
                            )),
                        );
                    }
                    Err(err) => {
                        host.tell(
                            player_id,
                            Text::literal(format!("[MCA] No se pudo enviar ping: {err}")),
                        );
                    }
                }
            }
            McaCommand::Stats => {
                let st = self
                    .catalog
                    .read()
                    .map(|c| c.stats())
                    .unwrap_or_default();
                let tree = load_family_tree(host);
                host.tell(
                    player_id,
                    Text::literal(format!(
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
                    )),
                );
            }
            McaCommand::Spawn { gender, profession } => {
                let seed = self.next_seed(player_id as u64);
                let gender = gender.unwrap_or_else(|| {
                    if (seed & 1) == 0 {
                        Gender::Male
                    } else {
                        Gender::Female
                    }
                });
                let spawn_zombie = profession
                    .as_deref()
                    .is_some_and(|p| p.ends_with("zombie"));
                let prof = if spawn_zombie {
                    "minecraft:none".to_owned()
                } else {
                    profession.unwrap_or_else(|| "minecraft:none".to_owned())
                };
                let mut data = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    VillagerData::generate_in_world(
                        seed,
                        gender,
                        &prof,
                        &cat,
                        None,
                        event.player.position[1],
                    )
                };
                let pos = [
                    event.player.position[0] + 1.5,
                    event.player.position[1],
                    event.player.position[2],
                ];
                if spawn_zombie {
                    data.is_zombie = true;
                    data.infection_progress = 1.0;
                    let z_name = format!("{} (Zombi)", data.name);
                    let nbt: Compound = [
                        ("CustomName".into(), Tag::String(z_name.as_str().into())),
                        ("CustomNameVisible".into(), Tag::Byte(1)),
                    ]
                    .into();
                    let kind = data.gender.zombie_entity_kind();
                    if let Some(entity_id) = host.summon(&event.player.dimension, kind, pos, nbt) {
                        let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), data.clone());
                        if let Ok(mut z) = self.loaded_zombies.write() {
                            z.insert(entity_id);
                        }
                        if let Ok(mut map) = self.last_interacted.write() {
                            map.insert(player_id, entity_id);
                        }
                        self.broadcast_villager_snapshot(host, entity_id, &data);
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] ☣ Aldeano Zombi generado (id #{entity_id}): {} ({}). Dale una Manzana Dorada o usa /mca cure.",
                                data.name,
                                data.gender.label_es()
                            )),
                        );
                    }
                    return Flow::Cancel;
                }

                let vdata_nbt: Compound = [
                    ("profession".into(), Tag::String(data.profession.as_str().into())),
                    ("type".into(), Tag::String("minecraft:plains".into())),
                    ("level".into(), Tag::Int(1)),
                ]
                .into();
                let nbt: Compound = [
                    ("CustomName".into(), Tag::String(data.name.as_str().into())),
                    ("CustomNameVisible".into(), Tag::Byte(1)),
                    ("VillagerData".into(), Tag::Compound(vdata_nbt)),
                ]
                .into();

                match host.summon(&event.player.dimension, "minecraft:villager", pos, nbt) {
                    Some(entity_id) => {
                        let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), data.clone());
                        if let Ok(mut map) = self.last_interacted.write() {
                            map.insert(player_id, entity_id);
                        }
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] Aldeano generado (id #{entity_id}): {} ({}, {}, {}, ánimo {}).",
                                data.name,
                                data.gender.label_es(),
                                data.profession_label_es(),
                                data.personality.label_es(),
                                data.mood.label_es()
                            )),
                        );
                    }
                    None => {
                        host.tell(
                            player_id,
                            Text::literal("[MCA] No se pudo invocar el aldeano en esta posición."),
                        );
                    }
                }
            }
            McaCommand::Inspect => {
                let entity_id = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied());
                let Some(entity_id) = entity_id else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho sobre un aldeano o usa /mca spawn."),
                    );
                    return Flow::Cancel;
                };
                match VILLAGER_DATA.get_existing(host, Holder::Entity(entity_id)) {
                    Ok(Some(data)) => {
                        for line in data.format_summary(Some(&viewer)) {
                            host.tell(player_id, Text::literal(line));
                        }
                    }
                    _ => {
                        host.tell(
                            player_id,
                            Text::literal("[MCA] El último aldeano ya no está cargado."),
                        );
                    }
                }
            }
            McaCommand::SetHearts(amount) => {
                let entity_id = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied());
                let Some(entity_id) = entity_id else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho sobre un aldeano o usa /mca spawn."),
                    );
                    return Flow::Cancel;
                };
                let holder = Holder::Entity(entity_id);
                match VILLAGER_DATA.get_existing(host, holder) {
                    Ok(Some(mut data)) => {
                        let new_val = data.set_hearts(&viewer, amount);
                        let name = data.name.clone();
                        let _ = VILLAGER_DATA.set(host, holder, data.clone());
                        self.sync_villager_into_village(host, entity_id, &data, Some(&viewer));
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] Corazones con {name} actualizados a {new_val}."
                            )),
                        );
                    }
                    _ => {
                        host.tell(
                            player_id,
                            Text::literal("[MCA] El último aldeano ya no está cargado."),
                        );
                    }
                }
            }
            McaCommand::Family => {
                let p_node = FamilyTree::player_node_id(&viewer);
                self.tell_family_summary(host, player_id, &p_node, &player_name);
                let pf = load_player_family(host, player_id);
                if !pf.babies.is_empty() {
                    let now = self.server_ticks.load(Ordering::Relaxed);
                    for (i, b) in pf.babies.iter().enumerate() {
                        let bname = b.name.as_deref().unwrap_or("Sin nombre");
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "  Bebé #{}: {} ({}, crecimiento {}%)",
                                i + 1,
                                bname,
                                b.gender.label_es(),
                                b.progress_percent(now)
                            )),
                        );
                    }
                }
            }
            McaCommand::NameBaby(name) => {
                let mut pf = load_player_family(host, player_id);
                if let Some(baby) = pf.babies.last_mut() {
                    baby.name = Some(name.clone());
                    save_player_family(host, player_id, pf);
                    host.tell(
                        player_id,
                        Text::literal(format!("[MCA] Tu bebé ahora se llama '{name}'.")),
                    );
                } else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] No llevas ningún bebé pendiente de nombrar."),
                    );
                }
            }
            McaCommand::Grow => {
                let mut pf = load_player_family(host, player_id);
                if let Some(baby) = pf.babies.last_mut() {
                    baby.grow_ticks = 0;
                    let bname = baby.name.clone().unwrap_or_else(|| "Tu bebé".to_owned());
                    save_player_family(host, player_id, pf);
                    host.tell(
                        player_id,
                        Text::literal(format!(
                            "[MCA] ¡{bname} ya está listo para nacer! Haz clic derecho con el ítem de bebé."
                        )),
                    );
                    return Flow::Cancel;
                }
                let mut cm = load_crib_manager(host);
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
                    save_crib_manager(host, cm);
                    host.tell(
                        player_id,
                        Text::literal(format!(
                            "[MCA] 🛏️ ¡{crib_grown} bebé(s) en cuna ya están listos! Haz clic derecho en su cuna para que nazcan."
                        )),
                    );
                    return Flow::Cancel;
                }
                // Si no lleva bebé, hacer crecer al último niño/adolescente interactuado
                if let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                    && let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(eid))
                {
                    let next = data.age_stage.next_stage();
                    if let Some(st) = next {
                        data.age_stage = st;
                        let name = data.name.clone();
                        self.sync_tracking_sets(eid, &data);
                        let _ = VILLAGER_DATA.set(host, Holder::Entity(eid), data.clone());
                        self.broadcast_villager_snapshot(host, eid, &data);
                        host.tell(
                            player_id,
                            Text::literal(format!("[MCA] ¡{name} ha crecido a etapa {:?}!", st)),
                        );
                    } else {
                        host.tell(
                            player_id,
                            Text::literal(format!("[MCA] {} ya es adulto.", data.name)),
                        );
                    }
                } else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] No tienes ningún bebé ni niño seleccionado."),
                    );
                }
            }
            McaCommand::Propose(target_name) => {
                let players = host.server_players();
                let Some(target) = players
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&target_name) && p.uuid != player_id)
                else {
                    host.tell(
                        player_id,
                        Text::literal(format!("[MCA] Jugador '{target_name}' no está conectado.")),
                    );
                    return Flow::Cancel;
                };
                let mut tf = load_player_family(host, target.uuid);
                tf.pending_proposal_from = Some((viewer.clone(), player_name.clone()));
                save_player_family(host, target.uuid, tf);
                host.tell(
                    player_id,
                    Text::literal(format!(
                        "[MCA] ♥ Has enviado una propuesta de matrimonio a {}.",
                        target.name
                    )),
                );
                host.tell(
                    target.uuid,
                    Text::literal(format!(
                        "[MCA] ♥ ¡{} te ha propuesto matrimonio! Escribe /mca accept para aceptar.",
                        player_name
                    )),
                );
            }
            McaCommand::Accept => {
                let mut pf = load_player_family(host, player_id);
                let Some((from_hex, from_name)) = pf.pending_proposal_from.take() else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] No tienes ninguna propuesta de matrimonio pendiente."),
                    );
                    return Flow::Cancel;
                };
                let from_uuid = u128::from_str_radix(&from_hex, 16).ok();
                let node_a = FamilyTree::player_node_id(&from_hex);
                let node_b = FamilyTree::player_node_id(&viewer);

                pf.spouse_id = Some(node_a.clone());
                pf.spouse_name = Some(from_name.clone());
                pf.spouse_is_player = true;
                save_player_family(host, player_id, pf);

                if let Some(fu) = from_uuid {
                    let mut ff = load_player_family(host, fu);
                    ff.spouse_id = Some(node_b.clone());
                    ff.spouse_name = Some(player_name.clone());
                    ff.spouse_is_player = true;
                    save_player_family(host, fu, ff);
                }

                let mut tree = load_family_tree(host);
                tree.get_or_create_player(&from_hex, &from_name);
                tree.get_or_create_player(&viewer, &player_name);
                tree.record_marriage(
                    &node_a,
                    &node_b,
                    RelationshipState::MarriedToPlayer,
                    RelationshipState::MarriedToPlayer,
                );
                save_family_tree(host, tree);

                let announcement = format!(
                    "[MCA] ♥ ¡{} y {} se han casado! ¡Felicidades!",
                    from_name, player_name
                );
                for p in host.server_players() {
                    host.tell(p.uuid, Text::literal(announcement.clone()));
                }
            }
            McaCommand::Divorce => {
                let mut pf = load_player_family(host, player_id);
                let Some(sp_id) = pf.spouse_id.take() else {
                    host.tell(player_id, Text::literal("[MCA] No estás casado/a."));
                    return Flow::Cancel;
                };
                let sp_name = pf.spouse_name.take().unwrap_or_else(|| "tu pareja".to_owned());
                let was_player = pf.spouse_is_player;
                pf.spouse_is_player = false;
                save_player_family(host, player_id, pf);

                let p_node = FamilyTree::player_node_id(&viewer);
                let mut tree = load_family_tree(host);
                tree.record_divorce(&p_node, &sp_id);
                save_family_tree(host, tree);

                if was_player
                    && let Some(hex) = sp_id.strip_prefix("p:")
                    && let Ok(sp_uuid) = u128::from_str_radix(hex, 16)
                {
                    let mut sf = load_player_family(host, sp_uuid);
                    sf.spouse_id = None;
                    sf.spouse_name = None;
                    sf.spouse_is_player = false;
                    save_player_family(host, sp_uuid, sf);
                    host.tell(
                        sp_uuid,
                        Text::literal(format!("[MCA] {} ha terminado vuestro matrimonio.", player_name)),
                    );
                }
                host.tell(
                    player_id,
                    Text::literal(format!("[MCA] Te has divorciado de {sp_name}.")),
                );
            }
            McaCommand::Chore(chore) => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho en un aldeano."),
                    );
                    return Flow::Cancel;
                };
                let holder = Holder::Entity(eid);
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    return Flow::Cancel;
                };
                if chore != Chore::None && inv_find_chore_tool(&data.inventory, chore).is_none() {
                    host.tell(
                        player_id,
                        Text::literal(format!("<{}> {}", data.name, chore.missing_tool_es())),
                    );
                    return Flow::Cancel;
                }
                data.chore = chore;
                data.chore_owner = if chore == Chore::None {
                    None
                } else {
                    Some(viewer.clone())
                };
                let vname = data.name.clone();
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                self.sync_tracking_sets(eid, &data);
                clear_nav_target(&self.active_nav_targets, host, eid);
                host.tell(
                    player_id,
                    Text::literal(format!(
                        "[MCA] Tarea de {vname} cambiada a: {}.",
                        chore.label_es()
                    )),
                );
            }
            McaCommand::Guard => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho en un aldeano."),
                    );
                    return Flow::Cancel;
                };
                let holder = Holder::Entity(eid);
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    return Flow::Cancel;
                };
                data.is_guard = !data.is_guard;
                let state_str = if data.is_guard { "ACTIVO" } else { "INACTIVO" };
                let vname = data.name.clone();
                let _ = VILLAGER_DATA.set(host, holder, data.clone());
                self.sync_tracking_sets(eid, &data);
                clear_nav_target(&self.active_nav_targets, host, eid);
                host.tell(
                    player_id,
                    Text::literal(format!("[MCA] Modo Guardia de {vname}: {state_str}.")),
                );
            }
            McaCommand::Inventory => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho en un aldeano."),
                    );
                    return Flow::Cancel;
                };
                if let Ok(mut q) = self.pending_inv_opens.lock() {
                    q.push(PendingInventoryOpen {
                        player_uuid: player_id,
                        player_name: player_name.clone(),
                        entity_id: eid,
                    });
                }
            }
            McaCommand::VillageInfo => {
                let bpos = [
                    event.player.position[0].floor() as i32,
                    event.player.position[1].floor() as i32,
                    event.player.position[2].floor() as i32,
                ];
                let mut vm = load_village_manager(host);
                let village = vm.get_or_create_near(bpos, self.next_seed(player_id as u64));
                self.sync_loaded_villagers_into_village(host, village);
                let adv = load_player_family(host, player_id).completed_advancements;
                let bp = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    build_blueprint_summary(village, &viewer, &cat.rank_tasks, &adv)
                };
                save_village_manager(host, vm);
                self.tell_village_full_report(host, player_id, &bp);
            }
            McaCommand::VillageScan => {
                let bpos = [
                    event.player.position[0].floor() as i32,
                    event.player.position[1].floor() as i32,
                    event.player.position[2].floor() as i32,
                ];
                let scanned = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    scan_building_around(host, bpos, &cat)
                };
                let mut vm = load_village_manager(host);
                let village = vm.get_or_create_near(bpos, self.next_seed(player_id as u64));
                self.sync_loaded_villagers_into_village(host, village);
                match scanned {
                    Ok((btype, beds, room_center)) => {
                        let (_, created) = village.upsert_building(&btype, room_center, beds);
                        let verb = if created { "registrado" } else { "actualizado" };
                        let vname = village.name.clone();
                        save_village_manager(host, vm);
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] Edificio {verb} en {vname}: {} ({beds} camas).",
                                building_label_es(&btype.name)
                            )),
                        );
                    }
                    Err(reason) => {
                        host.tell(player_id, Text::literal(format!("[MCA] {reason}")));
                    }
                }
            }
            McaCommand::VillageRename(new_name) => {
                let bpos = [
                    event.player.position[0].floor() as i32,
                    event.player.position[1].floor() as i32,
                    event.player.position[2].floor() as i32,
                ];
                let mut vm = load_village_manager(host);
                let village = vm.get_or_create_near(bpos, self.next_seed(player_id as u64));
                village.name = new_name.trim().to_owned();
                let vname = village.name.clone();
                save_village_manager(host, vm);
                host.tell(
                    player_id,
                    Text::literal(format!("[MCA] Aldea renombrada a '{vname}'.")),
                );
            }
            McaCommand::VillageTax(pct) => {
                let bpos = [
                    event.player.position[0].floor() as i32,
                    event.player.position[1].floor() as i32,
                    event.player.position[2].floor() as i32,
                ];
                let mut vm = load_village_manager(host);
                let village = vm.get_or_create_near(bpos, self.next_seed(player_id as u64));
                village.taxes = (pct.min(100) as f32) / 100.0;
                let vname = village.name.clone();
                save_village_manager(host, vm);
                host.tell(
                    player_id,
                    Text::literal(format!("[MCA] Impuestos de {vname} establecidos al {pct}%.")),
                );
            }
            McaCommand::VillageCollect => {
                self.handle_blueprint_action(host, player_id, "collect", false);
            }
            McaCommand::VillageClear => {
                let bpos = [
                    event.player.position[0].floor() as i32,
                    event.player.position[1].floor() as i32,
                    event.player.position[2].floor() as i32,
                ];
                let mut vm = load_village_manager(host);
                let village = vm.get_or_create_near(bpos, self.next_seed(player_id as u64));
                let cleared = village.buildings.len();
                village.buildings.clear();
                let vname = village.name.clone();
                save_village_manager(host, vm);
                host.tell(
                    player_id,
                    Text::literal(format!(
                        "[MCA] Limpiados {cleared} edificios escaneados en {vname}. Entra a cada casa y escanea de nuevo."
                    )),
                );
            }
            McaCommand::Destiny => {
                if let Ok(mut q) = self.pending_destiny_opens.lock() {
                    q.push((player_id, self.server_ticks.load(Ordering::Relaxed)));
                }
            }
            McaCommand::Graves => {
                let gm = load_graveyard_manager(host);
                if gm.graves.is_empty() {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] No hay lápidas registradas todavía. Coloca cualquier lápida (mca:*_headstone) para crear un cementerio."),
                    );
                } else {
                    host.tell(
                        player_id,
                        Text::literal(format!("=== Cementerio ({} lápidas) ===", gm.graves.len())),
                    );
                    for g in gm.graves.values().take(12) {
                        let status = match &g.occupant {
                            Some(v) if g.is_resurrecting() => format!("Resucitando a {}...", v.name),
                            Some(v) => format!("Ocupada: {} ({})", v.name, v.profession_label_es()),
                            None => "Vacía".to_owned(),
                        };
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "  ({}, {}, {}) — {}",
                                g.pos[0], g.pos[1], g.pos[2], status
                            )),
                        );
                    }
                }
            }
            McaCommand::SummonReaper => {
                let pos = [
                    event.player.position[0] + 4.0,
                    event.player.position[1] + 4.0,
                    event.player.position[2],
                ];
                let nbt: Compound = [
                    ("CustomName".into(), Tag::String("La Parca".into())),
                    ("CustomNameVisible".into(), Tag::Byte(1)),
                ]
                .into();
                if let Some(rid) = host.summon("minecraft:overworld", "mca:grim_reaper", pos, nbt) {
                    let _ = host.set_mob_health("minecraft:overworld", rid, 20.0);
                    if let Ok(mut reapers) = self.active_reapers.write() {
                        let mut st = ReaperCombatState::default();
                        st.last_pos = pos;
                        reapers.insert(rid, st);
                    }
                    host.tell(
                        player_id,
                        Text::literal("[MCA] ☠ ¡La Parca (300 HP) ha sido invocada! (Ritual survival: bloque de esmeralda + 3 pilares de obsidiana encendidos de noche)."),
                    );
                }
            }
            McaCommand::Infect => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho en un aldeano o usa /mca spawn."),
                    );
                    return Flow::Cancel;
                };
                let holder = Holder::Entity(eid);
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] El último aldeano ya no está cargado."),
                    );
                    return Flow::Cancel;
                };
                if data.is_zombie {
                    host.tell(
                        player_id,
                        Text::literal(format!("[MCA] {} ya es un aldeano zombi.", data.name)),
                    );
                } else if data.infection_progress < 0.25 {
                    data.infection_progress = 0.25;
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    host.tell(
                        player_id,
                        Text::literal(format!(
                            "[MCA] ☣ {} ahora tiene infección al 25% (fiebre). Vuelve a usar /mca infect para avanzar o dale una Manzana Dorada.",
                            data.name
                        )),
                    );
                } else if data.infection_progress < 0.70 {
                    data.infection_progress = 0.70;
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    host.tell(
                        player_id,
                        Text::literal(format!(
                            "[MCA] ☣ {} ahora tiene infección al 70% (balbuceo y piel verdosa). Usa /mca infect una vez más para zombificarlo.",
                            data.name
                        )),
                    );
                } else {
                    let _ = self.convert_villager_to_zombie(host, eid, data);
                }
            }
            McaCommand::Cure => {
                let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] Primero haz clic derecho en un aldeano o aldeano zombi."),
                    );
                    return Flow::Cancel;
                };
                let holder = Holder::Entity(eid);
                let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
                    host.tell(
                        player_id,
                        Text::literal("[MCA] El último aldeano ya no está cargado."),
                    );
                    return Flow::Cancel;
                };
                if data.is_zombie {
                    let _ = self.cure_zombie_to_villager(host, eid, data);
                } else {
                    data.cure();
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                    host.tell(
                        player_id,
                        Text::literal(format!("[MCA] ✨ {} ha sido curado por completo.", data.name)),
                    );
                }
            }
            McaCommand::Help => {
                host.tell(
                    player_id,
                    Text::literal(
                        "[MCA] Comandos: /mca destiny | /mca graves | /mca reaper | /mca village [scan|clear|rename|tax|collect] | /mca family | /mca spawn [male|female] [prof|zombie] | /mca infect | /mca cure | /mca grow",
                    ),
                );
            }
        }

        Flow::Cancel
    }

    fn net_from_server(&self, host: &mut dyn Host, event: &mut NetFromServerEvent<'_>) {
        if event.channel != CHANNEL_S2C {
            return;
        }
        let Ok(msg) = decode_message::<ServerToClient>(event.data) else {
            return;
        };
        match msg {
            ServerToClient::Hello { .. } => {
                let ack = ClientToServer::HelloAck {
                    protocol: PROTOCOL_VERSION,
                };
                if let Ok(bytes) = encode_message(&ack) {
                    let _ = host.net_send_to_server(CHANNEL_C2S, &bytes);
                }
            }
            ServerToClient::Ping { nonce, .. } => {
                let reply = ClientToServer::Pong {
                    nonce,
                    client_version: MOD_VERSION.to_owned(),
                    protocol: PROTOCOL_VERSION,
                };
                if let Ok(bytes) = encode_message(&reply) {
                    let _ = host.net_send_to_server(CHANNEL_C2S, &bytes);
                }
            }
            ServerToClient::VillagerSnapshot {
                entity_id,
                villager,
            } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.insert(entity_id, villager);
                }
            }
            ServerToClient::VillagerUntrack { entity_id } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.remove(&entity_id);
                }
            }
            ServerToClient::OpenInteract {
                entity_id,
                villager,
                player_hearts,
                relationship,
                spouse_name,
                father_name,
                mother_name,
                can_trade,
                move_state,
                chore,
                is_guard,
                held_item,
            } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.insert(entity_id, villager.clone());
                }
                let prev_analysis = self
                    .client_ui
                    .read()
                    .ok()
                    .and_then(|u| u.as_ref().and_then(|s| s.last_analysis.clone()));
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id,
                        villager,
                        player_hearts,
                        relationship,
                        spouse_name,
                        father_name,
                        mother_name,
                        can_trade,
                        move_state,
                        chore,
                        is_guard,
                        held_item,
                        page: ScreenPage::Main,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: None,
                        blueprint_tab: 0,
                        destiny: None,
                        book: None,
                        tracker: None,
                        special_trade: None,
                        editor_full: false,
                        last_speech: None,
                        last_delta: None,
                        last_analysis: prev_analysis,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::DialoguePrompt {
                entity_id,
                villager,
                player_hearts,
                relationship,
                prompt,
                analysis,
                hearts_delta,
            } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.insert(entity_id, villager.clone());
                }
                if let Ok(mut ui_guard) = self.client_ui.write()
                    && let Some(state) = ui_guard.as_mut()
                    && state.entity_id == entity_id
                {
                    state.villager = villager;
                    state.player_hearts = player_hearts;
                    state.relationship = relationship;
                    state.page = ScreenPage::Dialogue;
                    state.dialogue = Some(prompt);
                    if analysis.is_some() {
                        state.last_analysis = analysis;
                    }
                    if hearts_delta != 0 {
                        state.last_delta = Some((hearts_delta, hearts_delta > 0));
                    }
                }
            }
            ServerToClient::InteractFeedback {
                entity_id,
                villager,
                player_hearts,
                relationship,
                spouse_name,
                can_trade,
                move_state,
                chore,
                is_guard,
                held_item,
                speech,
                hearts_delta,
                success,
                analysis,
                close_screen,
            } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.insert(entity_id, villager.clone());
                }
                if close_screen {
                    if let Ok(mut ui_guard) = self.client_ui.write() {
                        *ui_guard = None;
                    }
                    host.mod_screen_close(MOD_SCREEN_ID);
                    return;
                }
                if let Ok(mut ui_guard) = self.client_ui.write()
                    && let Some(state) = ui_guard.as_mut()
                    && state.entity_id == entity_id
                {
                    state.villager = villager;
                    state.player_hearts = player_hearts;
                    state.relationship = relationship;
                    state.spouse_name = spouse_name;
                    state.can_trade = can_trade;
                    state.move_state = move_state;
                    state.chore = chore;
                    state.is_guard = is_guard;
                    state.held_item = held_item;
                    state.dialogue = None;
                    if state.page == ScreenPage::Dialogue {
                        state.page = ScreenPage::Main;
                    }
                    if let Some(sp) = speech {
                        state.last_speech = Some(sp);
                    }
                    if hearts_delta != 0 || !success {
                        state.last_delta = Some((hearts_delta, success));
                    }
                    if analysis.is_some() {
                        state.last_analysis = analysis;
                    }
                }
            }
            ServerToClient::FamilyTreeView { entity_id, summary } => {
                if let Ok(mut ui_guard) = self.client_ui.write()
                    && let Some(state) = ui_guard.as_mut()
                    && state.entity_id == entity_id
                {
                    state.family_tree = Some(summary);
                    state.page = ScreenPage::FamilyTree;
                }
            }
            ServerToClient::OpenEditor {
                entity_id,
                villager,
                mode,
            } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.insert(entity_id, villager.clone());
                }
                let is_full = mode == "full";
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id,
                        spouse_name: villager.spouse_name.clone(),
                        father_name: villager.father_name.clone(),
                        mother_name: villager.mother_name.clone(),
                        can_trade: villager.can_trade(),
                        move_state: villager.move_state,
                        chore: villager.chore,
                        is_guard: villager.is_guard,
                        villager,
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        held_item: None,
                        page: ScreenPage::Editor,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: None,
                        blueprint_tab: 0,
                        destiny: None,
                        book: None,
                        tracker: None,
                        special_trade: None,
                        editor_full: is_full,
                        last_speech: Some(if is_full {
                            "Editor creativo: modifica apariencia, genero, personalidad, edad o profesion.".to_owned()
                        } else {
                            "Editor de apariencia: elige pelo, color, ropa u ojos.".to_owned()
                        }),
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::BlueprintView { summary, notice } => {
                let prev_tab = self
                    .client_ui
                    .read()
                    .ok()
                    .and_then(|u| u.as_ref().map(|s| s.blueprint_tab))
                    .unwrap_or(0);
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id: 0,
                        villager: VillagerData::default(),
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        spouse_name: None,
                        father_name: None,
                        mother_name: None,
                        can_trade: false,
                        move_state: MoveState::Move,
                        chore: mca_core::chores::Chore::None,
                        is_guard: false,
                        held_item: None,
                        page: ScreenPage::Blueprint,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: Some(summary),
                        blueprint_tab: prev_tab,
                        destiny: None,
                        book: None,
                        tracker: None,
                        special_trade: None,
                        editor_full: false,
                        last_speech: notice,
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::OpenDestiny {
                player_name,
                gender,
                village_name,
            } => {
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id: 0,
                        villager: VillagerData::default(),
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        spouse_name: None,
                        father_name: None,
                        mother_name: None,
                        can_trade: false,
                        move_state: MoveState::Move,
                        chore: mca_core::chores::Chore::None,
                        is_guard: false,
                        held_item: None,
                        page: ScreenPage::Destiny,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: None,
                        blueprint_tab: 0,
                        destiny: Some(DestinyUiState {
                            player_name,
                            gender,
                            village_name,
                        }),
                        book: None,
                        tracker: None,
                        special_trade: None,
                        editor_full: false,
                        last_speech: None,
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::OpenBook { book } => {
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id: 0,
                        villager: VillagerData::default(),
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        spouse_name: None,
                        father_name: None,
                        mother_name: None,
                        can_trade: false,
                        move_state: MoveState::Move,
                        chore: mca_core::chores::Chore::None,
                        is_guard: false,
                        held_item: None,
                        page: ScreenPage::Book,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: None,
                        blueprint_tab: 0,
                        destiny: None,
                        book: Some(BookUiState {
                            data: book,
                            page_index: 0,
                        }),
                        tracker: None,
                        special_trade: None,
                        editor_full: false,
                        last_speech: None,
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::OpenTracker { mode, entries } => {
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id: 0,
                        villager: VillagerData::default(),
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        spouse_name: None,
                        father_name: None,
                        mother_name: None,
                        can_trade: false,
                        move_state: MoveState::Move,
                        chore: mca_core::chores::Chore::None,
                        is_guard: false,
                        held_item: None,
                        page: ScreenPage::Tracker,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: None,
                        blueprint_tab: 0,
                        destiny: None,
                        book: None,
                        tracker: Some(TrackerUiState {
                            mode,
                            entries,
                            page_index: 0,
                        }),
                        special_trade: None,
                        editor_full: false,
                        last_speech: None,
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::OpenSpecialTrades {
                entity_id,
                villager_name,
                profession_label,
                offers,
            } => {
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id,
                        villager: VillagerData::default(),
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        spouse_name: None,
                        father_name: None,
                        mother_name: None,
                        can_trade: false,
                        move_state: MoveState::Move,
                        chore: mca_core::chores::Chore::None,
                        is_guard: false,
                        held_item: None,
                        page: ScreenPage::SpecialTrade,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
                        blueprint: None,
                        blueprint_tab: 0,
                        destiny: None,
                        book: None,
                        tracker: None,
                        special_trade: Some(SpecialTradeUiState {
                            entity_id,
                            villager_name,
                            profession_label,
                            offers,
                            page_index: 0,
                        }),
                        editor_full: false,
                        last_speech: None,
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
        }
    }

    fn net_from_client(&self, host: &mut dyn Host, event: &mut NetFromClientEvent<'_>) {
        if event.channel != CHANNEL_C2S || event.data.len() > 8192 {
            return;
        }
        let Ok(msg) = decode_message::<ClientToServer>(event.data) else {
            return;
        };
        match msg {
            ClientToServer::HelloAck { .. } => {
                if let Ok(mut set) = self.native_clients.write() {
                    set.insert(event.player);
                }
            }
            ClientToServer::Pong {
                nonce,
                client_version,
                protocol,
            } => {
                host.tell(
                    event.player,
                    Text::literal(format!(
                        "[MCA] Pong #{nonce} recibido del cliente (v{client_version}, proto {protocol})."
                    )),
                );
            }
            ClientToServer::DialogueInit { entity_id } => {
                self.handle_dialogue_step(host, event.player, entity_id, None, false);
            }
            ClientToServer::DialogueAnswer {
                entity_id,
                question_id,
                answer_id,
            } => {
                self.handle_dialogue_step(
                    host,
                    event.player,
                    entity_id,
                    Some((&question_id, &answer_id)),
                    false,
                );
            }
            ClientToServer::VillagerCommand { entity_id, command } => {
                self.handle_villager_command(host, event.player, entity_id, &command, false);
            }
            ClientToServer::RequestFamilyTree { entity_id } => {
                let v_uuid = villager_uuid_hex(host, entity_id);
                let v_name = VILLAGER_DATA
                    .get_existing(host, Holder::Entity(entity_id))
                    .ok()
                    .flatten()
                    .map(|d| d.name)
                    .unwrap_or_else(|| "Aldeano".to_owned());
                let tree = load_family_tree(host);
                let summary = tree.summarize(&FamilyTree::villager_node_id(&v_uuid), &v_name);
                let reply = ServerToClient::FamilyTreeView { entity_id, summary };
                if let Ok(bytes) = encode_message(&reply) {
                    let _ = host.net_send_to_player(event.player, CHANNEL_S2C, &bytes);
                }
            }
            ClientToServer::BlueprintAction { action } => {
                self.handle_blueprint_action(host, event.player, &action, false);
            }
            ClientToServer::SelectDestiny {
                gender,
                destination,
            } => {
                self.apply_destiny_choice(host, event.player, gender, &destination);
                let close_pkt = ServerToClient::InteractFeedback {
                    entity_id: 0,
                    villager: VillagerData::default(),
                    player_hearts: 0,
                    relationship: RelationshipState::Single,
                    spouse_name: None,
                    can_trade: false,
                    move_state: MoveState::Move,
                    chore: Chore::None,
                    is_guard: false,
                    held_item: None,
                    speech: None,
                    hearts_delta: 0,
                    success: true,
                    analysis: None,
                    close_screen: true,
                };
                if let Ok(bytes) = encode_message(&close_pkt) {
                    let _ = host.net_send_to_player(event.player, CHANNEL_S2C, &bytes);
                }
            }
            ClientToServer::ExecuteSpecialTrade { entity_id, offer_id } => {
                self.execute_special_trade(host, event.player, entity_id, &offer_id);
            }
            ClientToServer::TrackerSelect { entity_id, mode } => {
                self.handle_tracker_select(host, event.player, entity_id, &mode);
            }
            ClientToServer::CloseInteract { entity_id } => {
                if entity_id != 0 {
                    release_villager_from_interaction(host, entity_id);
                }
                if let Ok(mut map) = self.active_interactions.write()
                    && map
                        .get(&event.player)
                        .is_some_and(|s| s.entity_id == entity_id && s.chest_window.is_none())
                {
                    map.remove(&event.player);
                }
            }
        }
    }
}
