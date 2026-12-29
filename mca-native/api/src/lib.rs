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

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use horizon_client::mod_api::{
    AddServerReloadListenersEvent, AttachmentCodec, AttachmentError, AttachmentType, Compound,
    EntityJoinLevelEvent, Flow, FrameEvent, Holder, Hooks, Host, InteractEntityEvent, ItemStack,
    MenuClickedEvent, MenuClosedEvent, MobSubmitEvent, NativeCommand, NativeReloadListener,
    NetFromClientEvent, NetFromServerEvent, ParticleOptions, ParticleType, PerformCommandEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerStartTrackingEvent, PlayerStopTrackingEvent,
    RegisterCommandsEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenRenderPostEvent, ServerReloadListenerApplyEvent, StackData, Tag, Text, TickEvent,
    UseItemEvent,
};
use mca_core::catalog::{McaCatalog, Rng64};
use mca_core::family::{
    BabyRecord, FamilyTree, MoveState, PROCREATION_COOLDOWN_TICKS, PlayerFamilyData,
    TWIN_BABY_CHANCE,
};
use mca_core::interaction::{
    DialoguePromptData, EvalContext, STARLING_CHEST_ACTIONS, StarlingSlotAction, give_gift,
    select_dialogue_answer, start_dialogue,
};
use mca_core::villager::{AgeStage, Gender, RelationshipState, VillagerData, normalize_profession};
use mca_core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, McaCommand, PROTOCOL_VERSION,
    ServerToClient, decode_message, encode_message, parse_command, uuid_hex,
};

use crate::ui::{InteractUiState, KeyResult, MOD_SCREEN_ID, PendingClientAction, ScreenPage};

const LISTENER_NAMES: &str = "mca:names";
const LISTENER_CLOTHING: &str = "mca:clothing";
const LISTENER_HAIR: &str = "mca:hair_layers";
const LISTENER_GIFTS: &str = "mca:gifts";
const LISTENER_DIALOGUES: &str = "mca:dialogues";
const LISTENER_LANG: &str = "mca:lang";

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

pub fn hooks() -> Box<dyn Hooks> {
    Box::new(McaMod::default())
}

#[derive(Clone, Debug)]
struct ActiveInteraction {
    entity_id: u32,
    player_name: String,
    is_creative: bool,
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
    entity_id: u32,
    held_item: Option<(String, u32)>,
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
    /// Ventana temporal para abrir el comercio vanilla al pulsar `Comerciar`.
    trade_armed: RwLock<HashMap<u128, (u32, Instant)>>,
    /// Aldeanos activos con `MoveState::Follow` (`entity_id -> target_player_uuid_hex`).
    following_villagers: RwLock<HashMap<u32, String>>,
    /// Aldeanos jóvenes (`Child`/`Teen`) rastreados para crecimiento progresivo en `tick()`.
    growing_villagers: RwLock<HashSet<u32>>,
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

fn infer_gender(kind: &str, seed: u64) -> Gender {
    match kind {
        "mca:male_villager" => Gender::Male,
        "mca:female_villager" => Gender::Female,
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
        };
        slots[slot_idx] = Some(named_stack(icon, &label));
    }

    slots[CHEST_CLOSE_SLOT] = Some(named_stack("minecraft:barrier", "Cerrar conversacion"));
    slots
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

    fn sync_tracking_sets(&self, entity_id: u32, data: &VillagerData) {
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
            ) {
                grow.insert(entity_id);
            } else {
                grow.remove(&entity_id);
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
        let vanilla_prof = if kind == "minecraft:villager" {
            read_vanilla_profession(host, entity_id)
        } else {
            None
        };

        if let Ok(Some(mut existing)) = VILLAGER_DATA.get_existing(host, holder) {
            if let Some(ref prof) = vanilla_prof
                && let Ok(cat) = self.catalog.read()
                && existing.sync_profession(prof, &cat, self.next_seed(entity_id as u64))
            {
                let _ = VILLAGER_DATA.set(host, holder, existing.clone());
            }
            self.sync_tracking_sets(entity_id, &existing);
            return Some(existing);
        }

        let seed = self.next_seed(pos_mix ^ (entity_id as u64));
        let gender = infer_gender(kind, seed);
        let prof_str = vanilla_prof.as_deref().unwrap_or("minecraft:none");
        let data = {
            let cat = self.catalog.read().ok()?;
            VillagerData::generate(seed, gender, prof_str, &cat)
        };

        if VILLAGER_DATA.set(host, holder, data.clone()).is_ok() {
            apply_visible_name(host, entity_id, &data.name);
            self.sync_tracking_sets(entity_id, &data);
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
    ) -> Option<(String, [f64; 3], bool, Option<String>, bool)> {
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
        let is_chest = session
            .as_ref()
            .is_some_and(|s| s.chest_window.is_some());

        Some((player_name, villager_pos, is_creative, held_item_id, is_chest))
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
        let snap = ServerToClient::VillagerSnapshot {
            entity_id,
            villager: data.clone(),
        };
        if let Ok(bytes) = encode_message(&snap) {
            for p in host.server_players() {
                let _ = host.net_send_to_player(p.uuid, CHANNEL_S2C, &bytes);
            }
        }
    }

    fn handle_dialogue_step(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        question_and_answer: Option<(&str, &str)>,
        via_chest_menu: bool,
    ) {
        let Some((player_name, villager_pos, _is_creative, held_item_id, _)) =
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
        let ctx = EvalContext {
            player_uuid_hex: &viewer,
            player_name: &player_name,
            held_item: held_item_id.as_deref(),
            emeralds_count: 0,
            day_time: 6000,
        };

        let out = {
            let Ok(cat) = self.catalog.read() else {
                return;
            };
            match question_and_answer {
                None => start_dialogue(&mut data, &ctx, &cat, seed),
                Some((qid, aid)) => select_dialogue_answer(&mut data, &ctx, &cat, qid, aid, seed),
            }
        };

        // Si el diálogo emitió un comando especial (`procreate`, `divorceConfirm`, `trade`), delegar!
        if let Some(ref cmd) = out.command
            && matches!(cmd.as_str(), "procreate" | "divorceConfirm" | "trade")
        {
            let _ = VILLAGER_DATA.set(host, holder, data);
            self.handle_villager_command(host, player_uuid, entity_id, cmd, via_chest_menu);
            return;
        }

        let _ = VILLAGER_DATA.set(host, holder, data.clone());
        let hearts = data.hearts_for(&viewer);
        let relationship = data.relationship_for(&viewer);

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
        let Some((player_name, villager_pos, is_creative, held_item_id, _)) =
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
                let mut given_labels = Vec::new();

                for i in 0..count {
                    let baby_id = self.next_nonce.fetch_add(1, Ordering::Relaxed) + 1;
                    let baby = BabyRecord::conceive(
                        baby_id,
                        p_node.clone(),
                        player_name.clone(),
                        None,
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
                save_player_family(host, player_uuid, pf);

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
                let ctx = EvalContext {
                    player_uuid_hex: &viewer,
                    player_name: &player_name,
                    held_item: held_item_id.as_deref(),
                    emeralds_count: 0,
                    day_time: 6000,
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

                // Registrar matrimonio en `FamilyTree` + `PlayerFamilyData`
                if outcome.married_now {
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

        let msg = format!(
            "[MCA] Bienvenido, {}! Horizon MCA v{} (Fase 5A: Familia, Bebés, Árbol y Seguir/Quedarse).",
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
    }

    fn entity_join_level(
        &self,
        host: &mut dyn Host,
        event: &mut EntityJoinLevelEvent<'_>,
    ) -> Flow {
        if is_mca_villager_kind(event.kind) {
            let pos_mix = (event.pos[0].to_bits())
                ^ (event.pos[1].to_bits().rotate_left(13))
                ^ (event.pos[2].to_bits().rotate_left(29));
            let _ = self.ensure_villager_data(host, event.entity, event.kind, pos_mix);
            release_villager_from_interaction(host, event.entity);
        }
        Flow::Continue
    }

    fn player_start_tracking(
        &self,
        host: &mut dyn Host,
        event: &mut PlayerStartTrackingEvent<'_>,
    ) {
        if !is_mca_villager_kind(event.kind) {
            return;
        }
        let Some(data) =
            self.ensure_villager_data(host, event.entity, event.kind, event.uuid as u64)
        else {
            return;
        };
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
        if !is_mca_villager_kind(event.kind) {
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
        if !is_mca_villager_kind(event.mob.kind) {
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

    fn use_item(&self, host: &mut dyn Host, event: &mut UseItemEvent<'_>) -> Flow {
        let item_id = event.stack.item.as_ref();
        if !matches!(
            item_id,
            "mca:baby_boy" | "mca:baby_girl" | "mca:family_tree" | "mca:whistle"
        ) {
            return Flow::Continue;
        }
        let Some(player) = host.acting_player() else {
            return Flow::Continue;
        };
        let viewer = uuid_hex(player.uuid);

        match item_id {
            "mca:family_tree" => {
                let p_node = FamilyTree::player_node_id(&viewer);
                self.tell_family_summary(host, player.uuid, &p_node, &player.name);
                Flow::Cancel
            }
            "mca:whistle" => {
                let ids: Vec<u32> = self
                    .following_villagers
                    .read()
                    .ok()
                    .map(|m| {
                        m.iter()
                            .filter(|(_, p)| p.as_str() == viewer.as_str())
                            .map(|(&eid, _)| eid)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut called = 0u32;
                for eid in ids {
                    if let Some(ent_ref) = host.entity(eid) {
                        let offset = [
                            player.position[0] + 1.5,
                            player.position[1],
                            player.position[2] + 1.5,
                        ];
                        if host.entity_teleport_to(ent_ref, offset, None) {
                            called += 1;
                        }
                    }
                }
                let _ = host.play_sound_to(
                    player.uuid,
                    "minecraft:entity.experience_orb.pickup",
                    "neutral",
                    Some(player.position),
                    1.0,
                    1.6,
                );
                host.tell(
                    player.uuid,
                    Text::literal(if called > 0 {
                        format!("[MCA] Silbato: {called} aldeano(s) que te siguen acudieron a tu lado.")
                    } else {
                        "[MCA] Silbato: no tienes aldeanos en modo Seguir cargados cerca.".to_owned()
                    }),
                );
                Flow::Cancel
            }
            "mca:baby_boy" | "mca:baby_girl" => {
                let now = self.server_ticks.load(Ordering::Relaxed);
                let gender = if item_id == "mca:baby_boy" {
                    Gender::Male
                } else {
                    Gender::Female
                };
                let mut pf = load_player_family(host, player.uuid);
                let idx = pf.babies.iter().position(|b| b.gender == gender);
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
                    let mut b = BabyRecord::conceive(
                        seed,
                        FamilyTree::player_node_id(&viewer),
                        player.name.clone(),
                        None,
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
                let child_data = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    baby.into_child_villager(&viewer, &cat, seed)
                };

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
        if !is_mca_villager_kind(event.kind) {
            return Flow::Continue;
        }

        let Ok(entity_id) = u32::try_from(event.entity) else {
            return Flow::Continue;
        };
        let Some(player) = host.acting_player() else {
            return Flow::Continue;
        };

        let Some(data) = self.ensure_villager_data(host, entity_id, event.kind, player.uuid as u64)
        else {
            return Flow::Continue;
        };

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

        let is_native = self
            .native_clients
            .read()
            .ok()
            .is_some_and(|set| set.contains(&player.uuid));

        if is_native {
            hold_villager_for_interaction(host, entity_id, player.position);
            if let Ok(mut map) = self.active_interactions.write() {
                map.insert(
                    player.uuid,
                    ActiveInteraction {
                        entity_id,
                        player_name: player.name.clone(),
                        is_creative: player.game_mode == 1,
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
                    entity_id,
                    held_item,
                });
            }
        }

        Flow::Cancel
    }

    fn tick(&self, host: &mut dyn Host, _event: &mut TickEvent) {
        let now = self.server_ticks.fetch_add(1, Ordering::Relaxed) + 1;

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

        // 2. IA de seguimiento (`MoveState::Follow`) cada 6 ticks (~0.3s)
        if now % 6 == 0 {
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
                    let dx = player.position[0] - vpos[0];
                    let dy = player.position[1] - vpos[1];
                    let dz = player.position[2] - vpos[2];
                    let horiz_sq = dx * dx + dz * dz;
                    if horiz_sq > 0.04 {
                        let yaw = (-dx).atan2(dz).to_degrees() as f32;
                        let _ = host.entity_set_rotation(ent_ref, yaw, 0.0);
                        let _ = host.entity_set_head_yaw(ent_ref, yaw);
                    }
                    let dist = (horiz_sq + dy * dy).sqrt();
                    if dist > 22.0 {
                        let tp_pos = [
                            player.position[0] - (dx / dist) * 2.0,
                            player.position[1],
                            player.position[2] - (dz / dist) * 2.0,
                        ];
                        let _ = host.entity_teleport_to(ent_ref, tp_pos, None);
                    } else if dist > 2.8 {
                        let hdist = horiz_sq.sqrt().max(0.1);
                        let boost_y = if dy > 0.5 { 0.32 } else { 0.02 };
                        let _ = host.entity_push(
                            ent_ref,
                            [(dx / hdist) * 0.24, boost_y, (dz / hdist) * 0.24],
                        );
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

        // 3. Crecimiento natural de hijos (`Child -> Teen -> Adult`) cada 200 ticks (10s)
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
                data.age_ticks = data.age_ticks.saturating_add(200);
                let next_stage = match data.age_stage {
                    AgeStage::Child if data.age_ticks >= 12_000 => Some(AgeStage::Teen),
                    AgeStage::Teen if data.age_ticks >= 24_000 => Some(AgeStage::Adult),
                    _ => None,
                };
                if let Some(st) = next_stage {
                    data.age_stage = st;
                    self.sync_tracking_sets(eid, &data);
                    let _ = VILLAGER_DATA.set(host, holder, data.clone());
                    self.broadcast_villager_snapshot(host, eid, &data);
                } else {
                    let _ = VILLAGER_DATA.set(host, holder, data);
                }
            }
        }
    }

    fn menu_clicked(&self, host: &mut dyn Host, event: &mut MenuClickedEvent) {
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
            }
        }
    }

    fn menu_closed(&self, host: &mut dyn Host, event: &mut MenuClosedEvent) {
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
                        "[MCA] Horizon MCA v{} (proto {}, Fase 5A: Familia, Bebés, Árbol y Seguir/Quedarse).",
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
                let prof = profession.unwrap_or_else(|| "minecraft:none".to_owned());
                let data = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    VillagerData::generate(seed, gender, &prof, &cat)
                };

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

                let pos = [
                    event.player.position[0] + 1.5,
                    event.player.position[1],
                    event.player.position[2],
                ];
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
                        let _ = VILLAGER_DATA.set(host, holder, data);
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
                // Si no lleva bebé, hacer crecer al último niño/adolescente interactuado
                if let Some(eid) = self
                    .last_interacted
                    .read()
                    .ok()
                    .and_then(|m| m.get(&player_id).copied())
                    && let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, Holder::Entity(eid))
                {
                    let next = match data.age_stage {
                        AgeStage::Baby | AgeStage::Toddler => Some(AgeStage::Child),
                        AgeStage::Child => Some(AgeStage::Teen),
                        AgeStage::Teen => Some(AgeStage::Adult),
                        AgeStage::Adult => None,
                    };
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
            McaCommand::Help => {
                host.tell(
                    player_id,
                    Text::literal(
                        "[MCA] Comandos: /mca spawn [male|female] [oficio] | /mca family | /mca name-baby <nombre> | /mca grow | /mca propose <jugador> | /mca accept | /mca divorce | /mca set-hearts <n> | /mca inspect | /mca stats",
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
                        held_item,
                        page: ScreenPage::Main,
                        in_gift_mode: false,
                        dialogue: None,
                        family_tree: None,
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
        }
    }

    fn net_from_client(&self, host: &mut dyn Host, event: &mut NetFromClientEvent<'_>) {
        if event.channel != CHANNEL_C2S {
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
            ClientToServer::CloseInteract { entity_id } => {
                release_villager_from_interaction(host, entity_id);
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
