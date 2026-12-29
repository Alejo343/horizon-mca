//! Punto de entrada del Native Trait Mod `mca` para Horizon 26.3.
//!
//! Fase 3 (Renderizado Humanoide en Cliente + Núcleo de Aldeanos en Servidor):
//! - `AttachmentType<VillagerData>` en `Holder::Entity` con persistencia NBT y `sync: true`.
//! - Sincronización inmediata al entrar en rango (`player_start_tracking` / `player_stop_tracking`).
//! - Renderizado humanoide 64x64 (`mob_submit`) con piel, ojos/parpadeo, ropa y capas de pelo.
//! - Recarga de catálogos JSON (`mca_names`, `skins/clothing`, `hair_layers`, `gifts`, `dialogues`).
//! - Comandos `/mca version | ping | stats | spawn [male|female] | inspect | set-hearts <n>`.

mod renderer;

use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use horizon_client::mod_api::{
    AddServerReloadListenersEvent, AttachmentCodec, AttachmentError, AttachmentType, Compound,
    EntityJoinLevelEvent, Flow, Holder, Hooks, Host, InteractEntityEvent, MobSubmitEvent,
    NativeCommand, NativeReloadListener, NetFromClientEvent, NetFromServerEvent,
    PerformCommandEvent, PlayerLoggedInEvent, PlayerStartTrackingEvent, PlayerStopTrackingEvent,
    RegisterCommandsEvent, ServerReloadListenerApplyEvent, Tag, Text,
};
use mca_core::catalog::{McaCatalog, Rng64};
use mca_core::villager::{Gender, VillagerData};
use mca_core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, McaCommand, PROTOCOL_VERSION,
    ServerToClient, decode_message, encode_message, parse_command, uuid_hex,
};

const LISTENER_NAMES: &str = "mca:names";
const LISTENER_CLOTHING: &str = "mca:clothing";
const LISTENER_HAIR: &str = "mca:hair_layers";
const LISTENER_GIFTS: &str = "mca:gifts";
const LISTENER_DIALOGUES: &str = "mca:dialogues";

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

#[derive(Default)]
struct McaMod {
    next_nonce: AtomicU64,
    catalog: RwLock<McaCatalog>,
    last_interacted: RwLock<HashMap<u128, u32>>,
    client_villagers: RwLock<HashMap<u32, VillagerData>>,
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

impl McaMod {
    fn next_seed(&self, mix: u64) -> u64 {
        let seq = self.next_nonce.fetch_add(1, Ordering::Relaxed) + 1;
        let mut rng = Rng64::new(seq ^ mix.rotate_left(17));
        rng.next_u64()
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
        let msg = format!(
            "[MCA] Bienvenido, {}! Horizon MCA v{} (proto {}) activo. Usa /mca help para ver los comandos.",
            event.name, MOD_VERSION, PROTOCOL_VERSION
        );
        host.tell(event.player, Text::literal(msg));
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

        let viewer = uuid_hex(player.uuid);
        for line in data.format_summary(Some(&viewer)) {
            host.tell(player.uuid, Text::literal(line));
        }
        host.tell(
            player.uuid,
            Text::literal("  (Tip: usa /mca set-hearts <n> o sostén esmeralda para comerciar)"),
        );

        // Enviar snapshot al cliente para preparar render/UI de Fases 3 y 4.
        let snapshot = ServerToClient::VillagerSnapshot {
            entity_id,
            villager: data,
        };
        if let Ok(bytes) = encode_message(&snapshot) {
            let _ = host.net_send_to_player(player.uuid, CHANNEL_S2C, &bytes);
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
        }
    }
}
