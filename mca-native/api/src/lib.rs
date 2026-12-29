//! Punto de entrada del Native Trait Mod `mca` para Horizon 26.3.
//!
//! Fase 4 (Port fiel 1:1 de MCA Reborn 8.2.3+26.3):
//! - `AttachmentType<VillagerData>` en `Holder::Entity` con persistencia NBT y `sync: true`.
//! - Sincronización real de profesiones vanilla (`VillagerData.profession`) y ropa por profesión.
//! - Renderizado humanoide 64x64 (`mob_submit`) con piel, iris genético, parpadeo, ropa y pelo.
//! - Motor 1:1 de `Dialogues` (`data/mca/dialogues/*.json`), `GiftType` (`data/mca/gifts/*.json`),
//!   `GiftSaturation`, `SpecialCaseGift` (ramo y anillos), `Analysis` y traducciones oficiales
//!   de `mca_lang/es_es.json` (2.500+ líneas de diálogo reales).
//! - Pantalla nativa fiel `InteractScreen` (`Screen::Mod` id `"mca"`): sin fondo tapando al aldeano,
//!   popups arriba a la izquierda, íconos reales de `textures/gui.png`, botones vanilla a la derecha
//!   (`Hablar`, `Interactuar`, `Comerciar`, `Regalar`) y diálogo interactivo centrado.
//! - Comercio vanilla funcional sobre `minecraft:villager` con profesión (desde el botón `Comerciar`
//!   o sosteniendo esmeralda).
//! - Respaldo automático con menú cofre de 3 filas para Starling (Android).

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
};
use mca_core::catalog::{McaCatalog, Rng64};
use mca_core::interaction::{
    EvalContext, STARLING_CHEST_ACTIONS, StarlingSlotAction, give_gift, select_dialogue_answer,
    start_dialogue,
};
use mca_core::villager::{Gender, VillagerData, normalize_profession};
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
const CHEST_CLOSE_SLOT: usize = 26;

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
    catalog: RwLock<McaCatalog>,
    last_interacted: RwLock<HashMap<u128, u32>>,
    /// Jugadores que respondieron `HelloAck` (cliente Horizon nativo PC con `InteractScreen`).
    native_clients: RwLock<HashSet<u128>>,
    /// Sesiones de interacción activas en servidor.
    active_interactions: RwLock<HashMap<u128, ActiveInteraction>>,
    /// Cola diferida 1 tick para abrir menús cofre (Horizon no permite `open_menu` dentro de `interact_entity`).
    pending_chest_opens: Mutex<Vec<PendingChestOpen>>,
    /// Ventana temporal para abrir el comercio vanilla al pulsar `Comerciar` en `InteractScreen`.
    trade_armed: RwLock<HashMap<u128, (u32, Instant)>>,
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

/// Detiene al aldeano y lo gira mirando directamente al jugador mientras `InteractScreen` está abierto
/// (equivalente a `InteractTask.java` en MCA Reborn).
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

/// Libera al aldeano para que vuelva a caminar normalmente al cerrar la interacción.
fn release_villager_from_interaction(host: &mut dyn Host, entity_id: u32) {
    if let Some(entity_ref) = host.entity(entity_id) {
        let nbt: Compound = [("NoAI".into(), Tag::Byte(0))].into();
        let _ = host.entity_merge_nbt(entity_ref, nbt);
    }
}

/// Lee `VillagerData.profession` desde el NBT real del aldeano vanilla en Horizon.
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
        "{} ({}) | {} corazones | {} | {}",
        villager.name,
        villager.profession_label_es(),
        hearts,
        villager.personality.label_es(),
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
        };
        slots[slot_idx] = Some(named_stack(icon, &label));
    }

    slots[CHEST_CLOSE_SLOT] = Some(named_stack("minecraft:barrier", "Cerrar conversacion"));
    slots
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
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

    /// Garantiza que la entidad tiene `VillagerData` inicializado, con profesión sincronizada
    /// desde el NBT vanilla real, guardado y sincronizado.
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

        // Si el aldeano dijo una frase final (no silenciosa), mostrarla en chat como MCA Reborn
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
            let items = build_starling_chest_items(&data, hearts, &viewer, held_item_id.as_deref());
            host.set_menu_items(player_uuid, items);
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
                if via_chest_menu {
                    host.close_menu(player_uuid);
                } else {
                    let close = ServerToClient::InteractFeedback {
                        entity_id,
                        can_trade: true,
                        spouse_name: data.spouse_name.clone(),
                        villager: data.clone(),
                        player_hearts: data.hearts_for(&viewer),
                        relationship: data.relationship_for(&viewer),
                        held_item: held_item_id,
                        speech: None,
                        hearts_delta: 0,
                        success: true,
                        analysis: None,
                        close_screen: true,
                    };
                    if let Ok(bytes) = encode_message(&close) {
                        let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
                    }
                }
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
                let hearts = data.hearts_for(&viewer);
                let relationship = data.relationship_for(&viewer);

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

                if outcome.married_now {
                    let announcement = format!(
                        "[MCA] ♥ ¡{} y {} se han casado! ¡Felicidades!",
                        player_name, data.name
                    );
                    for p in host.server_players() {
                        host.tell(p.uuid, Text::literal(announcement.clone()));
                    }
                }

                let delta_str = if outcome.hearts_delta > 0 {
                    format!(" (+{}♥)", outcome.hearts_delta)
                } else if outcome.hearts_delta < 0 {
                    format!(" ({}♥)", outcome.hearts_delta)
                } else {
                    String::new()
                };
                host.tell(
                    player_uuid,
                    Text::literal(format!("<{}> {}{}", data.name, outcome.speech, delta_str)),
                );

                if via_chest_menu {
                    let items =
                        build_starling_chest_items(&data, hearts, &viewer, remaining_held.as_deref());
                    host.set_menu_items(player_uuid, items);
                } else {
                    let msg = ServerToClient::InteractFeedback {
                        entity_id,
                        can_trade: data.can_trade(),
                        spouse_name: data.spouse_name.clone(),
                        villager: data,
                        player_hearts: hearts,
                        relationship,
                        held_item: remaining_held,
                        speech: Some(outcome.speech),
                        hearts_delta: outcome.hearts_delta,
                        success: outcome.accepted,
                        analysis: outcome.analysis,
                        close_screen: false,
                    };
                    if let Ok(bytes) = encode_message(&msg) {
                        let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
                    }
                }
            }
            _ => {}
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
        let msg = format!(
            "[MCA] Bienvenido, {}! Horizon MCA v{} (proto {}) activo. Clic derecho en un aldeano para interactuar.",
            event.name, MOD_VERSION, PROTOCOL_VERSION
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
            // Garantizar que ningún aldeano quede con NoAI tras un reinicio inesperado del servidor.
            release_villager_from_interaction(host, event.entity);
            let pos_mix = (event.pos[0].to_bits())
                ^ (event.pos[1].to_bits().rotate_left(13))
                ^ (event.pos[2].to_bits().rotate_left(29));
            let _ = self.ensure_villager_data(host, event.entity, event.kind, pos_mix);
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

        // 1. Si el jugador pulsó "Comerciar" en InteractScreen hace < 10s, dejar pasar el clic
        //    para que Horizon abra la pantalla nativa de ofertas vanilla (`interact_trader`).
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
                    },
                );
            }
            let open = ServerToClient::OpenInteract {
                entity_id,
                spouse_name: data.spouse_name.clone(),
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
            // Respaldo universal para Starling (Android) y clientes sin mod nativo:
            // Horizon prohíbe `open_menu` mientras el estado del jugador está cargado en `interact_entity`,
            // así que lo encolamos para abrirlo en el siguiente `tick` (50 ms después).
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
        let pending: Vec<PendingChestOpen> = {
            let Ok(mut q) = self.pending_chest_opens.lock() else {
                return;
            };
            if q.is_empty() {
                return;
            }
            std::mem::take(&mut *q)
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
                        },
                    );
                }
            } else {
                release_villager_from_interaction(host, req.entity_id);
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
        match cmd {
            McaCommand::Version => {
                host.tell(
                    player_id,
                    Text::literal(format!(
                        "[MCA] Horizon MCA v{} (protocolo {}, motor 1:1 MCA Reborn 8.2.3+26.3).",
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
                host.tell(
                    player_id,
                    Text::literal(format!(
                        "[MCA] Catálogo — Nombres: {}H/{}M | Ropa: {}H/{}M | Pelo: {} | Regalos: {} | Diálogos: {} | Traducciones ES: {}",
                        st.male_names,
                        st.female_names,
                        st.male_clothing,
                        st.female_clothing,
                        st.hair_textures,
                        st.gift_rules,
                        st.dialogues,
                        st.lang_keys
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

                // Usamos `minecraft:villager` con `VillagerData` real para conservar IA de aldeano,
                // mesas de trabajo, niveles, restock y comercio vanilla nativo en Horizon 26.3.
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
                            Text::literal(
                                "[MCA] No se pudo invocar el aldeano en esta posición.",
                            ),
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
                        Text::literal(
                            "[MCA] Primero haz clic derecho sobre un aldeano o usa /mca spawn.",
                        ),
                    );
                    return Flow::Cancel;
                };
                match VILLAGER_DATA.get_existing(host, Holder::Entity(entity_id)) {
                    Ok(Some(data)) => {
                        let viewer = uuid_hex(player_id);
                        for line in data.format_summary(Some(&viewer)) {
                            host.tell(player_id, Text::literal(line));
                        }
                    }
                    _ => {
                        host.tell(
                            player_id,
                            Text::literal(
                                "[MCA] El último aldeano ya no está cargado o no tiene datos MCA.",
                            ),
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
                        Text::literal(
                            "[MCA] Primero haz clic derecho sobre un aldeano o usa /mca spawn.",
                        ),
                    );
                    return Flow::Cancel;
                };
                let holder = Holder::Entity(entity_id);
                match VILLAGER_DATA.get_existing(host, holder) {
                    Ok(Some(mut data)) => {
                        let viewer = uuid_hex(player_id);
                        let new_val = data.set_hearts(&viewer, amount);
                        let name = data.name.clone();
                        let _ = VILLAGER_DATA.set(host, holder, data);
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] Corazones con {name} actualizados a {new_val} (guardado y sincronizado)."
                            )),
                        );
                    }
                    _ => {
                        host.tell(
                            player_id,
                            Text::literal(
                                "[MCA] El último aldeano ya no está cargado o no tiene datos MCA.",
                            ),
                        );
                    }
                }
            }
            McaCommand::Help => {
                host.tell(
                    player_id,
                    Text::literal(
                        "[MCA] Comandos: /mca version | /mca ping | /mca stats | /mca spawn [male|female] [profesion] | /mca inspect | /mca set-hearts <n>",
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
                can_trade,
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
                        can_trade,
                        held_item,
                        page: ScreenPage::Main,
                        in_gift_mode: false,
                        dialogue: None,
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
                        "[MCA] Pong #{nonce} recibido del cliente (v{client_version}, proto {protocol}). Canal horizon:mod_net OK."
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
