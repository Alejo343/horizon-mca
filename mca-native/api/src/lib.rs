//! Punto de entrada del Native Trait Mod `mca` para Horizon 26.3.
//!
//! Fase 4 (MVP completo — UI InteractScreen + Acciones Sociales + Regalos + Matrimonio + Starling):
//! - `AttachmentType<VillagerData>` en `Holder::Entity` con persistencia NBT y `sync: true`.
//! - Renderizado humanoide 64x64 (`mob_submit`) con piel, ojos/iris genético, parpadeo, ropa y pelo.
//! - Handshake `Hello`/`HelloAck` para distinguir clientes nativos Horizon (PC) vs Starling (Android).
//! - Pantalla nativa `InteractScreen` (`Screen::Mod`, id `"mca"`) en PC con barra de corazones,
//!   perfil, burbuja de diálogo y cuadrícula 3x3 de acciones sociales, regalos y matrimonio.
//! - Respaldo automático con menú cofre de 3 filas (`open_menu` / `menu_clicked`) para Starling.
//! - Partículas (`Heart`, `HappyVillager`, `AngryVillager`), sonidos de reacción y consumo de
//!   ítems en supervivencia.

mod renderer;
mod ui;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use horizon_client::mod_api::{
    AddServerReloadListenersEvent, AttachmentCodec, AttachmentError, AttachmentType, Compound,
    EntityJoinLevelEvent, Flow, FrameEvent, Holder, Hooks, Host, InteractEntityEvent, ItemStack,
    MenuClickedEvent, MenuClosedEvent, MobSubmitEvent, NativeCommand, NativeReloadListener,
    NetFromClientEvent, NetFromServerEvent, ParticleOptions, ParticleType, PerformCommandEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerStartTrackingEvent, PlayerStopTrackingEvent,
    RegisterCommandsEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenRenderPostEvent, ServerReloadListenerApplyEvent, StackData, Tag, Text,
};
use mca_core::catalog::{McaCatalog, Rng64};
use mca_core::interaction::{SocialAction, greeting_for, perform_action};
use mca_core::villager::{Gender, VillagerData};
use mca_core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, McaCommand, PROTOCOL_VERSION,
    ServerToClient, decode_message, encode_message, parse_command, uuid_hex,
};

use crate::ui::{InteractUiState, MOD_SCREEN_ID, PendingClientAction};

const LISTENER_NAMES: &str = "mca:names";
const LISTENER_CLOTHING: &str = "mca:clothing";
const LISTENER_HAIR: &str = "mca:hair_layers";
const LISTENER_GIFTS: &str = "mca:gifts";
const LISTENER_DIALOGUES: &str = "mca:dialogues";

/// Slots de la cuadrícula de acciones en el menú cofre de 3 filas (Starling / clientes sin mod nativo).
const CHEST_ACTION_SLOTS: &[(usize, SocialAction)] = &[
    (10, SocialAction::Chat),
    (11, SocialAction::Joke),
    (12, SocialAction::ShakeHand),
    (13, SocialAction::TellStory),
    (14, SocialAction::Flirt),
    (15, SocialAction::Hug),
    (16, SocialAction::Kiss),
    (21, SocialAction::Gift),
    (23, SocialAction::Propose),
];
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
    /// `(item_id, count)` capturado al abrir la conversación (para Regalar / Proponer).
    held_item: Option<(String, u32)>,
    /// Ventana de menú cofre abierta, si es cliente sin mod nativo (ej. Starling Android).
    chest_window: Option<i32>,
}

#[derive(Default)]
struct McaMod {
    next_nonce: AtomicU64,
    catalog: RwLock<McaCatalog>,
    last_interacted: RwLock<HashMap<u128, u32>>,
    /// Jugadores que respondieron `HelloAck` (tienen cliente Horizon nativo con `InteractScreen`).
    native_clients: RwLock<HashSet<u128>>,
    /// Sesiones de conversación activas en el servidor (nativas y menú cofre Starling).
    active_interactions: RwLock<HashMap<u128, ActiveInteraction>>,
    /// Caché cliente de aldeanos visibles para el renderizado humanoide 64x64.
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
    engaged: bool,
    married: bool,
    held_item: Option<&str>,
) -> Vec<Option<ItemStack>> {
    let mut slots: Vec<Option<ItemStack>> = vec![None; 27];

    let status = if married {
        "Casados"
    } else if engaged {
        "Comprometidos"
    } else {
        "Soltero/a"
    };
    let info_label = format!(
        "{} | {} corazones | {} | {}",
        villager.name,
        hearts,
        villager.personality.label_es(),
        status
    );
    slots[CHEST_INFO_SLOT] = Some(named_stack("minecraft:paper", &info_label));

    for &(slot_idx, action) in CHEST_ACTION_SLOTS {
        let (icon, label) = match action {
            SocialAction::Gift => {
                if let Some(item_id) = held_item {
                    let short = item_id
                        .split(':')
                        .nth(1)
                        .unwrap_or(item_id)
                        .replace('_', " ");
                    (item_id, format!("Regalar: {short}"))
                } else {
                    (action.icon_item(), "Regalar (mano vacia)".to_owned())
                }
            }
            SocialAction::Propose => {
                if married {
                    (action.icon_item(), "Ya estan casados".to_owned())
                } else {
                    (
                        action.icon_item(),
                        "Proponer (sosten anillo de compromiso/bodas)".to_owned(),
                    )
                }
            }
            _ => {
                let min_h = action.min_hearts_hint();
                if !married && hearts < min_h {
                    (
                        action.icon_item(),
                        format!("{} (rec. {} corazones)", action.label_es(), min_h),
                    )
                } else {
                    (action.icon_item(), action.label_es().to_owned())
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

    /// Garantiza que la entidad tiene `VillagerData` inicializado, guardado y sincronizado.
    fn ensure_villager_data(
        &self,
        host: &mut dyn Host,
        entity_id: u32,
        kind: &str,
        pos_mix: u64,
    ) -> Option<VillagerData> {
        let holder = Holder::Entity(entity_id);
        if let Ok(Some(existing)) = VILLAGER_DATA.get_existing(host, holder) {
            return Some(existing);
        }

        let seed = self.next_seed(pos_mix ^ (entity_id as u64));
        let gender = infer_gender(kind, seed);
        let data = {
            let cat = self.catalog.read().ok()?;
            VillagerData::generate(seed, gender, "minecraft:none", &cat)
        };

        if VILLAGER_DATA.set(host, holder, data.clone()).is_ok() {
            apply_visible_name(host, entity_id, &data.name);
            Some(data)
        } else {
            None
        }
    }

    /// Ejecuta una acción social/regalo/propuesta en el servidor (compartido entre UI nativa y Starling).
    fn execute_social_action(
        &self,
        host: &mut dyn Host,
        player_uuid: u128,
        entity_id: u32,
        action: SocialAction,
        via_chest_menu: bool,
    ) {
        let players = host.server_players();
        let session_snapshot = self
            .active_interactions
            .read()
            .ok()
            .and_then(|map| map.get(&player_uuid).cloned());

        let (player_name, player_pos, is_creative) =
            if let Some(p) = players.iter().find(|p| p.uuid == player_uuid) {
                (p.name.clone(), Some(p.position), p.game_mode == 1)
            } else if let Some(s) = session_snapshot.as_ref() {
                (s.player_name.clone(), None, s.is_creative)
            } else {
                return;
            };

        // Verificar que el aldeano existe y está dentro de alcance (8 bloques)
        let Some(ent_ref) = host.entity(entity_id) else {
            host.tell(
                player_uuid,
                Text::literal("[MCA] Ese aldeano ya no está cerca."),
            );
            if via_chest_menu {
                host.close_menu(player_uuid);
            }
            return;
        };
        let villager_pos = host
            .entity_position(ent_ref)
            .or(player_pos)
            .unwrap_or([0.0, 64.0, 0.0]);
        if let Some(ppos) = player_pos
            && dist_sq(ppos, villager_pos) > 64.0
        {
            host.tell(
                player_uuid,
                Text::literal("[MCA] Estás demasiado lejos del aldeano para hablar."),
            );
            if via_chest_menu {
                host.close_menu(player_uuid);
            }
            return;
        }

        let holder = Holder::Entity(entity_id);
        let Ok(Some(mut data)) = VILLAGER_DATA.get_existing(host, holder) else {
            return;
        };

        let held_item_id = session_snapshot
            .filter(|s| s.entity_id == entity_id)
            .and_then(|s| s.held_item.map(|(id, _)| id));

        let viewer = uuid_hex(player_uuid);
        let seed = self.next_seed(player_uuid as u64 ^ (entity_id as u64));
        let outcome = {
            let Ok(cat) = self.catalog.read() else {
                return;
            };
            perform_action(
                &mut data,
                &viewer,
                &player_name,
                action,
                held_item_id.as_deref(),
                &cat,
                seed,
            )
        };

        // Consumir el ítem (regalo / anillo) en supervivencia usando comando silencioso del servidor
        let mut remaining_held = held_item_id.clone();
        if let Some(ref item_to_consume) = outcome.consume_item {
            if !is_creative {
                let clear_cmd = format!("clear {player_name} {item_to_consume} 1");
                let _ = host.run_command(&clear_cmd);
                if let Ok(mut map) = self.active_interactions.write()
                    && let Some(session) = map.get_mut(&player_uuid)
                {
                    if let Some((ref id, ref mut count)) = session.held_item
                        && id == item_to_consume
                    {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            session.held_item = None;
                            remaining_held = None;
                        }
                    }
                }
            }
        }

        // Guardar y sincronizar el estado actualizado del aldeano
        let _ = VILLAGER_DATA.set(host, holder, data.clone());

        let mem = data.memories.get(&viewer).cloned().unwrap_or_default();
        let fx_pos = [villager_pos[0], villager_pos[1] + 1.85, villager_pos[2]];

        // Partículas y sonidos visibles tanto en Horizon PC como en Starling Android
        if outcome.married_now {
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
            let announcement = format!(
                "[MCA] ♥ ¡{} y {} se han casado! ¡Felicidades!",
                player_name, data.name
            );
            for p in &players {
                host.tell(p.uuid, Text::literal(announcement.clone()));
            }
        } else if outcome.engaged_now {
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
        } else if outcome.success {
            let particle = if outcome.hearts_delta >= 8 {
                ParticleType::Heart
            } else {
                ParticleType::HappyVillager
            };
            let _ = host.send_particles_to(
                player_uuid,
                &ParticleOptions::simple(particle),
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
        } else if outcome.hearts_delta < 0 {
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

        // Enviar respuesta según el tipo de cliente
        if via_chest_menu {
            let delta_str = if outcome.hearts_delta > 0 {
                format!(" (+{}♥)", outcome.hearts_delta)
            } else if outcome.hearts_delta < 0 {
                format!(" ({}♥)", outcome.hearts_delta)
            } else {
                String::new()
            };
            host.tell(
                player_uuid,
                Text::literal(format!(
                    "[{}] {}{} [Total: {}♥]",
                    data.name, outcome.speech, delta_str, mem.hearts
                )),
            );
            let updated_items = build_starling_chest_items(
                &data,
                mem.hearts,
                mem.engaged,
                mem.married,
                remaining_held.as_deref(),
            );
            host.set_menu_items(player_uuid, updated_items);
        } else {
            let reply = ServerToClient::InteractResult {
                entity_id,
                villager: data,
                player_hearts: mem.hearts,
                engaged: mem.engaged,
                married: mem.married,
                held_item: remaining_held,
                speech: outcome.speech,
                hearts_delta: outcome.hearts_delta,
                success: outcome.success,
            };
            if let Ok(bytes) = encode_message(&reply) {
                let _ = host.net_send_to_player(player_uuid, CHANNEL_S2C, &bytes);
            }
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
            _ => {}
        }
    }

    fn player_logged_in(&self, host: &mut dyn Host, event: &mut PlayerLoggedInEvent<'_>) {
        // Handshake silencioso para detectar si el cliente corre el mod nativo PC.
        let hello = ServerToClient::Hello {
            protocol: PROTOCOL_VERSION,
        };
        if let Ok(bytes) = encode_message(&hello) {
            let _ = host.net_send_to_player(event.player, CHANNEL_S2C, &bytes);
        }

        let msg = format!(
            "[MCA] Bienvenido, {}! Horizon MCA v{} (proto {}) activo. Haz clic derecho en cualquier aldeano para interactuar.",
            event.name, MOD_VERSION, PROTOCOL_VERSION
        );
        host.tell(event.player, Text::literal(msg));
    }

    fn player_logged_out(&self, _host: &mut dyn Host, event: &mut PlayerLoggedOutEvent<'_>) {
        if let Ok(mut set) = self.native_clients.write() {
            set.remove(&event.player);
        }
        if let Ok(mut map) = self.active_interactions.write() {
            map.remove(&event.player);
        }
        if let Ok(mut map) = self.last_interacted.write() {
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
        // Sostener una esmeralda permite acceder al comercio vanilla sin bloqueo.
        if event
            .stack
            .is_some_and(|s| s.item.as_ref() == "minecraft:emerald")
        {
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
        let mem = data.memories.get(&viewer).cloned().unwrap_or_default();
        let greeting = greeting_for(&data, &player.name, &viewer);

        let is_native = self
            .native_clients
            .read()
            .ok()
            .is_some_and(|set| set.contains(&player.uuid));

        if is_native {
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
                villager: data,
                player_hearts: mem.hearts,
                engaged: mem.engaged,
                married: mem.married,
                held_item: held_id,
                greeting,
            };
            if let Ok(bytes) = encode_message(&open) {
                let _ = host.net_send_to_player(player.uuid, CHANNEL_S2C, &bytes);
            }
        } else {
            // Respaldo universal para Starling (Android) y clientes sin mod nativo: menú cofre 3 filas
            let title = format!("MCA: {} ({} corazones)", data.name, mem.hearts);
            let items = build_starling_chest_items(
                &data,
                mem.hearts,
                mem.engaged,
                mem.married,
                held_id.as_deref(),
            );
            let window_id = host.open_menu(player.uuid, 3, Text::literal(title), items);
            if let Ok(mut map) = self.active_interactions.write() {
                map.insert(
                    player.uuid,
                    ActiveInteraction {
                        entity_id,
                        player_name: player.name.clone(),
                        is_creative: player.game_mode == 1,
                        held_item,
                        chest_window: window_id,
                    },
                );
            }
            host.tell(
                player.uuid,
                Text::literal(format!("[{}] {}", data.name, greeting)),
            );
        }

        Flow::Cancel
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
        if let Some(&(_, action)) = CHEST_ACTION_SLOTS.iter().find(|&&(s, _)| s == slot) {
            self.execute_social_action(host, event.uuid, session.entity_id, action, true);
        }
    }

    fn menu_closed(&self, _host: &mut dyn Host, event: &mut MenuClosedEvent) {
        if let Ok(mut map) = self.active_interactions.write()
            && map
                .get(&event.uuid)
                .is_some_and(|s| s.chest_window == Some(event.window))
        {
            map.remove(&event.uuid);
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
                        if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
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

        // Si el usuario cerró la pantalla con Escape, limpiar estado cliente y avisar al servidor.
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
        if event.key.eq_ignore_ascii_case("E") || event.key.eq_ignore_ascii_case("Escape") {
            self.queue_client_action(PendingClientAction::CloseScreen);
            return Flow::Cancel;
        }
        Flow::Cancel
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
                        "[MCA] Horizon MCA v{} (protocolo {}, Minecraft 26.3).",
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
                        "[MCA] Catálogo cargado — Nombres: {}H/{}M | Ropa: {}H/{}M | Pelo: {} | Regalos: {} | Diálogos: {}",
                        st.male_names,
                        st.female_names,
                        st.male_clothing,
                        st.female_clothing,
                        st.hair_textures,
                        st.gift_rules,
                        st.dialogues
                    )),
                );
            }
            McaCommand::Spawn(opt_gender) => {
                let seed = self.next_seed(player_id as u64);
                let gender = opt_gender.unwrap_or_else(|| {
                    if (seed & 1) == 0 {
                        Gender::Male
                    } else {
                        Gender::Female
                    }
                });
                let data = {
                    let Ok(cat) = self.catalog.read() else {
                        return Flow::Cancel;
                    };
                    VillagerData::generate(seed, gender, "minecraft:none", &cat)
                };
                let nbt: Compound = [
                    ("CustomName".into(), Tag::String(data.name.as_str().into())),
                    ("CustomNameVisible".into(), Tag::Byte(1)),
                ]
                .into();

                let pos = [
                    event.player.position[0] + 1.5,
                    event.player.position[1],
                    event.player.position[2],
                ];
                match host.summon(&event.player.dimension, gender.entity_kind(), pos, nbt) {
                    Some(entity_id) => {
                        let _ = VILLAGER_DATA.set(host, Holder::Entity(entity_id), data.clone());
                        if let Ok(mut map) = self.last_interacted.write() {
                            map.insert(player_id, entity_id);
                        }
                        host.tell(
                            player_id,
                            Text::literal(format!(
                                "[MCA] Aldeano generado (id #{entity_id}): {} ({}, {}, ánimo {}).",
                                data.name,
                                data.gender.label_es(),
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
                        "[MCA] Comandos: /mca version | /mca ping | /mca stats | /mca spawn [male|female] | /mca inspect | /mca set-hearts <n>",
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
                engaged,
                married,
                held_item,
                greeting,
            } => {
                if let Ok(mut cache) = self.client_villagers.write() {
                    cache.insert(entity_id, villager.clone());
                }
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id,
                        villager,
                        player_hearts,
                        engaged,
                        married,
                        held_item,
                        speech: greeting,
                        last_delta: None,
                        awaiting_reply: false,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_client_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::InteractResult {
                entity_id,
                villager,
                player_hearts,
                engaged,
                married,
                held_item,
                speech,
                hearts_delta,
                success,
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
                    state.engaged = engaged;
                    state.married = married;
                    state.held_item = held_item;
                    state.speech = speech;
                    state.last_delta = Some((hearts_delta, success));
                    state.awaiting_reply = false;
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
            ClientToServer::PerformSocial { entity_id, action } => {
                self.execute_social_action(host, event.player, entity_id, action, false);
            }
            ClientToServer::CloseInteract { entity_id } => {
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
