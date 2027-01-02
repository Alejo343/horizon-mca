//! Mod nativo oficial de Minecraft Comes Alive (MCA Reborn 8.2.3+26.3) para **Starling Android**
//! (`Sunrise 26.3 · e8f7d15`).
//!
//! Fase A1 + A2 + A3:
//! - **Multijugador (VPS Horizon 26.3):** puente bidireccional `horizon:mod_net` (`mca:s2c` / `mca:c2s`)
//!   con el servidor dedicado Horizon 26.3 (`9f42064`).
//! - **Un Jugador offline (Starling Android):** servidor integrado completo (`server.rs`) sobre
//!   `sunrise-mod-api` con puente en memoria sin interferir con multijugador, persistencia por
//!   `AttachmentKey`, catálogo JSON, aldeas, cementerio/La Parca, tareas/guardias, inventario de
//!   27 slots y los 28 logros oficiales de MCA.
//! - **Renderizado humanoide 3D 64x64 1:1 (`render_living_pre`):** piel genética, ojos mendelianos
//!   con heterocromía/albinismo/parpadeo, ropa por profesión, pelo completo, pose acostada en cama
//!   y boss La Parca 3D.
//! - **Pantallas nativas táctiles 1:1:** `InteractScreen`, `BlueprintScreen`, `DestinyScreen`,
//!   `FamilyTree`, `Editor` y `Chores` sobre `mod_screen_open("mca")` + `DrawContext`.

pub mod core;
mod renderer;
mod server;
mod ui;
mod wire;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};

use mod_api::{
    self, AddServerReloadListenersEvent, BlockChangedEvent, BlockMetadata, ClientHost,
    ClientPacketEvent, ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent,
    ClientTickPostEvent, EntityInteractEvent, EntityJoinLevelEvent, EntityLeaveLevelEvent, Flow,
    Hooks, HostSide, Identifier, InteractionResult, LevelHost, LivingDeathEvent, NameTagOptions,
    PlayerAdvancementProgressEvent, PlayerContainerCloseEvent, PlayerLoggedInEvent,
    PlayerLoggedOutEvent, PlayerStartTrackingEvent, PlayerStopTrackingEvent, RegisterCommandsEvent,
    Registrar, RegistrationContext, ReloadContext, RenderLivingPreEvent, RightClickBlockEvent,
    RightClickItemEvent, ScreenClosingEvent, ScreenKeyPressedPreEvent,
    ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent, ServerHost, ServerStartedEvent,
    ServerStoppedEvent, ServerTickEvent, ServerTickPhase, ServerboundPlayPacket,
    SubmitCustomGeometryEvent, Text,
};

use crate::core::chores::Chore;
use crate::core::family::MoveState;
use crate::core::villager::{Gender, RelationshipState, VillagerData};
use crate::core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, PROTOCOL_VERSION, ServerToClient,
    decode_message, encode_message,
};
use crate::server::McaServerState;
use crate::ui::{
    BookUiState, DestinyUiState, InteractUiState, KeyResult, MOD_SCREEN_ID, PendingClientAction,
    ScreenPage, SpecialTradeUiState, TrackerUiState,
};

#[derive(Default)]
struct McaStarlingMod {
    /// Estado del servidor integrado (solo activo en Un Jugador / LAN dentro de Starling).
    server: Arc<McaServerState>,
    /// Aldeanos sincronizados por el servidor para renderizado humanoide 3D (`render_living_pre`).
    synced_villagers: RwLock<HashMap<u32, VillagerData>>,
    /// Instancias visibles de `mca:grim_reaper` para dibujar su nametag en `submit_custom_geometry`.
    visible_reapers: RwLock<HashSet<u32>>,
    /// Estado de la pantalla modal activa (`InteractScreen`, `BlueprintScreen`, `DestinyScreen`).
    client_ui: RwLock<Option<InteractUiState>>,
    /// Acciones diferidas al siguiente `client_tick_post` (para hooks de solo lectura como `screen_closing`).
    pending_client_actions: Mutex<Vec<PendingClientAction>>,
}

impl McaStarlingMod {
    fn queue_action(&self, action: PendingClientAction) {
        if let Ok(mut q) = self.pending_client_actions.lock() {
            q.push(action);
        }
    }

    fn send_c2s(&self, host: &mut dyn ClientHost, msg: &ClientToServer) {
        if self.server.local_server_active.load(Ordering::Relaxed) {
            self.server.push_c2s(msg.clone());
            return;
        }
        let Ok(payload) = encode_message(msg) else {
            return;
        };
        let Some(body) = wire::encode_serverbound_custom_payload(CHANNEL_C2S, &payload) else {
            return;
        };
        let Ok(packet_id) = Identifier::parse("minecraft:custom_payload") else {
            return;
        };
        let _ = host.send_packet(ServerboundPlayPacket::new(packet_id, body));
    }

    fn execute_action(&self, host: &mut dyn ClientHost, action: PendingClientAction) {
        match action {
            PendingClientAction::OpenScreen => {
                let _ = host.mod_screen_open(MOD_SCREEN_ID);
            }
            PendingClientAction::CloseScreen => {
                let closed_entity = self
                    .client_ui
                    .write()
                    .ok()
                    .and_then(|mut g| g.take())
                    .map(|u| u.entity_id)
                    .unwrap_or(0);
                host.mod_screen_close(MOD_SCREEN_ID);
                if closed_entity != 0 {
                    self.send_c2s(
                        host,
                        &ClientToServer::CloseInteract {
                            entity_id: closed_entity,
                        },
                    );
                }
            }
            PendingClientAction::Send(msg) => {
                self.send_c2s(host, &msg);
            }
        }
    }

    fn handle_s2c(&self, host: &mut dyn ClientHost, msg: ServerToClient) {
        match msg {
            ServerToClient::Hello { .. } => {
                self.send_c2s(
                    host,
                    &ClientToServer::HelloAck {
                        protocol: PROTOCOL_VERSION,
                    },
                );
            }
            ServerToClient::Ping { nonce, .. } => {
                self.send_c2s(
                    host,
                    &ClientToServer::Pong {
                        nonce,
                        client_version: MOD_VERSION.to_owned(),
                        protocol: PROTOCOL_VERSION,
                    },
                );
            }
            ServerToClient::VillagerSnapshot {
                entity_id,
                villager,
            } => {
                if let Ok(mut map) = self.synced_villagers.write() {
                    map.insert(entity_id, villager);
                }
            }
            ServerToClient::VillagerUntrack { entity_id } => {
                if let Ok(mut map) = self.synced_villagers.write() {
                    map.remove(&entity_id);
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
                if let Ok(mut map) = self.synced_villagers.write() {
                    map.insert(entity_id, villager.clone());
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
                    self.queue_action(PendingClientAction::OpenScreen);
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
                if let Ok(mut map) = self.synced_villagers.write() {
                    map.insert(entity_id, villager.clone());
                }
                if let Ok(mut ui_guard) = self.client_ui.write()
                    && let Some(ui) = ui_guard.as_mut()
                    && ui.entity_id == entity_id
                {
                    ui.villager = villager;
                    ui.player_hearts = player_hearts;
                    ui.relationship = relationship;
                    ui.page = ScreenPage::Dialogue;
                    ui.dialogue = Some(prompt);
                    if analysis.is_some() {
                        ui.last_analysis = analysis;
                    }
                    if hearts_delta != 0 {
                        ui.last_delta = Some((hearts_delta, hearts_delta > 0));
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
                if entity_id != 0
                    && let Ok(mut map) = self.synced_villagers.write()
                {
                    map.insert(entity_id, villager.clone());
                }
                if close_screen {
                    if let Ok(mut ui_guard) = self.client_ui.write() {
                        *ui_guard = None;
                    }
                    host.mod_screen_close(MOD_SCREEN_ID);
                    return;
                }
                if let Ok(mut ui_guard) = self.client_ui.write()
                    && let Some(ui) = ui_guard.as_mut()
                    && ui.entity_id == entity_id
                {
                    ui.villager = villager;
                    ui.player_hearts = player_hearts;
                    ui.relationship = relationship;
                    ui.spouse_name = spouse_name;
                    ui.can_trade = can_trade;
                    ui.move_state = move_state;
                    ui.chore = chore;
                    ui.is_guard = is_guard;
                    ui.held_item = held_item;
                    ui.dialogue = None;
                    if ui.page == ScreenPage::Dialogue {
                        ui.page = ScreenPage::Main;
                    }
                    ui.last_speech = speech;
                    ui.last_delta = if hearts_delta != 0 {
                        Some((hearts_delta, success))
                    } else {
                        None
                    };
                    if analysis.is_some() {
                        ui.last_analysis = analysis;
                    }
                }
            }
            ServerToClient::FamilyTreeView { entity_id, summary } => {
                if let Ok(mut ui_guard) = self.client_ui.write()
                    && let Some(ui) = ui_guard.as_mut()
                    && ui.entity_id == entity_id
                {
                    ui.page = ScreenPage::FamilyTree;
                    ui.family_tree = Some(summary);
                }
            }
            ServerToClient::OpenEditor {
                entity_id,
                villager,
                mode,
            } => {
                if let Ok(mut map) = self.synced_villagers.write() {
                    map.insert(entity_id, villager.clone());
                }
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    *ui_guard = Some(InteractUiState {
                        entity_id,
                        villager,
                        player_hearts: 0,
                        relationship: RelationshipState::Single,
                        spouse_name: None,
                        father_name: None,
                        mother_name: None,
                        can_trade: false,
                        move_state: MoveState::Move,
                        chore: Chore::None,
                        is_guard: false,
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
                        editor_full: mode == "full",
                        last_speech: None,
                        last_delta: None,
                        last_analysis: None,
                    });
                }
                if !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_action(PendingClientAction::OpenScreen);
                }
            }
            ServerToClient::BlueprintView { summary, notice } => {
                let mut need_open = false;
                if let Ok(mut ui_guard) = self.client_ui.write() {
                    if let Some(ui) = ui_guard.as_mut()
                        && ui.page == ScreenPage::Blueprint
                    {
                        ui.blueprint = Some(summary);
                        if notice.is_some() {
                            ui.last_speech = notice;
                        }
                    } else {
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
                            chore: Chore::None,
                            is_guard: false,
                            held_item: None,
                            page: ScreenPage::Blueprint,
                            in_gift_mode: false,
                            dialogue: None,
                            family_tree: None,
                            blueprint: Some(summary),
                            blueprint_tab: 0,
                            destiny: None,
                            book: None,
                            tracker: None,
                            special_trade: None,
                            editor_full: false,
                            last_speech: notice,
                            last_delta: None,
                            last_analysis: None,
                        });
                        need_open = true;
                    }
                }
                if need_open && !host.mod_screen_open(MOD_SCREEN_ID) {
                    self.queue_action(PendingClientAction::OpenScreen);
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
                        chore: Chore::None,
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
                    self.queue_action(PendingClientAction::OpenScreen);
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
                        chore: Chore::None,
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
                    self.queue_action(PendingClientAction::OpenScreen);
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
                        chore: Chore::None,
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
                    self.queue_action(PendingClientAction::OpenScreen);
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
                        chore: Chore::None,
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
                    self.queue_action(PendingClientAction::OpenScreen);
                }
            }
        }
    }
}

#[mod_api::sunrise_mod]
impl Hooks for McaStarlingMod {
    // ---- Registro y Catálogo (Servidor integrado Un Jugador) ----

    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        self.server.register(registrar);
    }

    fn add_server_reload_listeners(
        &self,
        _cx: &dyn ReloadContext,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        self.server.add_server_reload_listeners(event.listeners);
    }

    fn register_commands(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut RegisterCommandsEvent<'_>,
    ) {
        McaServerState::register_commands(&self.server, event.commands);
    }

    // ---- Ciclo de vida del Servidor Integrado ----

    fn server_started(&self, _host: &mut dyn ServerHost, _event: &mut ServerStartedEvent) {
        self.server.on_server_started();
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        self.server.on_server_stopped();
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
            self.server.on_server_tick_end(host);
        }
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        self.server.on_player_logged_in(host, event.player, event.name);
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        self.server.on_player_logged_out(host, event.player);
    }

    fn entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut EntityJoinLevelEvent<'_>,
    ) -> Flow {
        let eid = event.subject.id();
        self.server
            .on_entity_join_level(host, eid, event.kind, event.pos);
        Flow::Continue
    }

    fn entity_leave_level(&self, host: HostSide<'_>, event: &mut EntityLeaveLevelEvent<'_>) {
        if let HostSide::Server(sh) = host {
            self.server.on_entity_leave_level(sh, event.entity);
        }
    }

    fn player_start_tracking(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerStartTrackingEvent<'_>,
    ) {
        self.server
            .on_player_start_tracking(host, event.entity, event.uuid, event.kind);
    }

    fn player_stop_tracking(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut PlayerStopTrackingEvent<'_>,
    ) {
        self.server.on_player_stop_tracking(event.entity, event.kind);
    }

    fn player_advancement_progress(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerAdvancementProgressEvent<'_>,
    ) {
        self.server.on_player_advancement_progress(
            host,
            event.player,
            event.advancement,
            event.progress_type,
        );
    }

    fn block_changed(&self, host: &dyn LevelHost, event: &mut BlockChangedEvent) {
        if let Ok(name) = host.block_states().name(event.new.block()) {
            self.server
                .queue_tombstone([event.pos.x, event.pos.y, event.pos.z], name.to_owned());
        }
    }

    fn player_container_close(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerCloseEvent<'_>,
    ) {
        self.server
            .on_player_container_close(host, event.player, event.menu);
    }

    fn entity_interact(
        &self,
        host: HostSide<'_>,
        event: &mut EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(sh) = host else {
            return None;
        };
        self.server
            .on_entity_interact(sh, event.entity, event.kind, event.stack)
    }

    fn right_click_block(
        &self,
        host: HostSide<'_>,
        event: &mut RightClickBlockEvent<'_>,
    ) -> Flow {
        let HostSide::Server(sh) = host else {
            return Flow::Continue;
        };
        if self.server.on_right_click_block(
            sh,
            event.click.player,
            event.click.pos,
            event.click.stack,
        ) {
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn right_click_item(
        &self,
        host: HostSide<'_>,
        event: &mut RightClickItemEvent<'_>,
    ) -> Flow {
        let HostSide::Server(sh) = host else {
            return Flow::Continue;
        };
        if self
            .server
            .on_right_click_item(sh, event.click.player, event.click.stack)
        {
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn living_death(
        &self,
        host: &mut dyn ServerHost,
        event: &mut LivingDeathEvent<'_>,
    ) -> Flow {
        if self
            .server
            .on_living_death(host, event.entity, event.kind, event.source.causing)
        {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    // ---- Cliente (Render 3D + UI táctil + Puente Multijugador/Un Jugador) ----

    fn client_player_logging_in(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingInEvent,
    ) {
        if let Ok(mut map) = self.synced_villagers.write() {
            map.clear();
        }
        if let Ok(mut set) = self.visible_reapers.write() {
            set.clear();
        }
        if let Ok(mut ui_guard) = self.client_ui.write() {
            *ui_guard = None;
        }
    }

    fn client_player_logging_out(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingOutEvent,
    ) {
        self.server.local_server_active.store(false, Ordering::Relaxed);
        if let Ok(mut map) = self.synced_villagers.write() {
            map.clear();
        }
        if let Ok(mut set) = self.visible_reapers.write() {
            set.clear();
        }
        if let Ok(mut ui_guard) = self.client_ui.write() {
            *ui_guard = None;
        }
    }

    fn client_packet(&self, host: &mut dyn ClientHost, event: &mut ClientPacketEvent<'_>) {
        let Some(cp) = event.packet.custom_payload else {
            return;
        };
        if cp.channel != wire::HORIZON_MOD_NET_CHANNEL {
            return;
        }
        let Some((mod_channel, payload)) = wire::decode_horizon_mod_net(cp.data) else {
            return;
        };
        if mod_channel != CHANNEL_S2C {
            return;
        }
        let Ok(msg) = decode_message::<ServerToClient>(payload) else {
            return;
        };
        self.handle_s2c(host, msg);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        // 1. Drenar mensajes del servidor integrado local (Un Jugador Android)
        for msg in self.server.drain_s2c() {
            self.handle_s2c(host, msg);
        }

        // 2. Drenar acciones diferidas de la UI táctil
        let actions: Vec<PendingClientAction> = self
            .pending_client_actions
            .lock()
            .ok()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for action in actions {
            self.execute_action(host, action);
        }
    }

    fn render_living_pre(
        &self,
        _host: &dyn ClientHost,
        event: &mut RenderLivingPreEvent<'_>,
    ) -> Flow {
        if event.entity.kind == "mca:grim_reaper" {
            if let Ok(mut set) = self.visible_reapers.write() {
                set.insert(event.entity.id);
            }
            if renderer::submit_grim_reaper(event.draw, event.entity) {
                return Flow::Cancel;
            }
            return Flow::Continue;
        }
        let data = self
            .synced_villagers
            .read()
            .ok()
            .and_then(|map| map.get(&event.entity.id).cloned())
            .or_else(|| {
                if server::is_mca_zombie_villager_kind(event.entity.kind) {
                    Some(VillagerData::fallback_for_entity(
                        event.entity.id,
                        event.entity.kind,
                    ))
                } else {
                    None
                }
            });
        if let Some(data) = data
            && renderer::render_villager(event.entity, event.draw, &data)
        {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn submit_custom_geometry(
        &self,
        host: &dyn ClientHost,
        event: &mut SubmitCustomGeometryEvent<'_>,
    ) {
        // Como `render_living_pre` cancela el render vanilla para sustituir el modelo por el
        // humanoide 3D 64x64, Sunrise también omite el nametag vanilla; lo dibujamos aquí
        // de forma idéntica a vanilla (`WorldDrawContext::name_tag`) tanto online como offline.
        let cam = event.view.camera.position;
        let alpha = event.view.partial_tick;
        let max_dist_sq = 32.0 * 32.0;
        let opts = NameTagOptions::new(true, true, 0xFF);

        let villagers: Vec<(u32, String, f64)> = self
            .synced_villagers
            .read()
            .ok()
            .map(|map| {
                map.iter()
                    .map(|(&id, d)| {
                        let h = if d.sleeping_facing.is_some() {
                            0.65
                        } else {
                            1.95 * (d.age_stage.height_factor() as f64)
                        };
                        (id, d.name.clone(), h)
                    })
                    .collect()
            })
            .unwrap_or_default();

        for (eid, fallback_name, height) in villagers {
            let Some(ent) = host.entity(eid) else {
                continue;
            };
            let Some(pos) = ent.position_at(host, alpha).or_else(|| ent.position(host)) else {
                continue;
            };
            let dx = pos[0] - cam[0];
            let dy = pos[1] - cam[1];
            let dz = pos[2] - cam[2];
            if dx * dx + dy * dy + dz * dz > max_dist_sq {
                continue;
            }
            let label = ent
                .name(host)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback_name);
            let _ = event
                .draw
                .name_tag([pos[0], pos[1] + height, pos[2]], &Text::literal(label), opts);
        }

        let reapers: Vec<u32> = self
            .visible_reapers
            .read()
            .ok()
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        let mut stale_reapers = Vec::new();
        for rid in reapers {
            let Some(ent) = host.entity(rid) else {
                stale_reapers.push(rid);
                continue;
            };
            let Some(pos) = ent.position_at(host, alpha).or_else(|| ent.position(host)) else {
                continue;
            };
            let dx = pos[0] - cam[0];
            let dy = pos[1] - cam[1];
            let dz = pos[2] - cam[2];
            if dx * dx + dy * dy + dz * dz <= 48.0 * 48.0 {
                let _ = event.draw.name_tag(
                    [pos[0], pos[1] + 2.35, pos[2]],
                    &Text::literal("La Parca"),
                    opts,
                );
            }
        }
        if !stale_reapers.is_empty()
            && let Ok(mut set) = self.visible_reapers.write()
        {
            for rid in stale_reapers {
                set.remove(&rid);
            }
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if event.screen.mod_screen != Some(MOD_SCREEN_ID) {
            return;
        }
        let snapshot = self.client_ui.read().ok().and_then(|g| g.clone());
        if let Some(state) = snapshot {
            ui::render_interact_screen(host, event.draw, event.screen, &state);
        }
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        if event.screen.mod_screen != Some(MOD_SCREEN_ID) {
            return Flow::Continue;
        }
        let action = self.client_ui.write().ok().and_then(|mut g| {
            g.as_mut()
                .and_then(|st| ui::handle_click(event.screen, st, event.button))
        });
        if let Some(act) = action {
            self.execute_action(host, act);
        }
        Flow::Cancel
    }

    fn screen_key_pressed_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        if event.screen.mod_screen != Some(MOD_SCREEN_ID) {
            return Flow::Continue;
        }
        let res = self
            .client_ui
            .write()
            .ok()
            .and_then(|mut g| g.as_mut().map(|st| ui::handle_key(st, event.key, event.repeat)));
        match res {
            Some(KeyResult::Consume(act)) => {
                if let Some(a) = act {
                    self.execute_action(host, a);
                }
                Flow::Cancel
            }
            _ => Flow::Continue,
        }
    }

    fn screen_closing(&self, _host: &dyn ClientHost, event: &mut ScreenClosingEvent<'_>) {
        if event.screen.mod_screen != Some(MOD_SCREEN_ID) {
            return;
        }
        let closed_entity = self
            .client_ui
            .write()
            .ok()
            .and_then(|mut g| g.take())
            .map(|u| u.entity_id)
            .unwrap_or(0);
        if closed_entity != 0 {
            self.queue_action(PendingClientAction::Send(ClientToServer::CloseInteract {
                entity_id: closed_entity,
            }));
        }
    }
}

#[allow(dead_code)]
fn _default_gender_ref() -> Gender {
    Gender::Male
}
