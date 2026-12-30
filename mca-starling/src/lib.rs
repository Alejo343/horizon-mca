//! Mod nativo oficial de Minecraft Comes Alive (MCA Reborn 8.2.3+26.3) para **Starling Android**
//! (`Sunrise 26.3 · e8f7d15`).
//!
//! Fase A1 + A2:
//! - Puente bidireccional exacto `horizon:mod_net` (`mca:s2c` / `mca:c2s`) con el servidor dedicado
//!   Horizon 26.3 (`9f42064`) usando `client_packet` + `ServerboundPlayPacket("minecraft:custom_payload")`.
//! - Renderizado humanoide 3D 64x64 1:1 (`render_living_pre`): piel genética, ojos mendelianos con
//!   heterocromía/albinismo/parpadeo, ropa por profesión, pelo completo y boss La Parca 3D.
//! - Pantallas nativas táctiles 1:1 (`InteractScreen`, `BlueprintScreen`, `DestinyScreen`,
//!   `FamilyTree`, `Editor`, `Chores`) sobre `mod_screen_open("mca")` + `DrawContext`.

pub mod core;
mod renderer;
mod ui;
mod wire;

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{
    self, ClientHost, ClientPacketEvent, ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent,
    ClientTickPostEvent, Flow, Hooks, Identifier, RenderLivingPreEvent, ScreenClosingEvent,
    ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent,
    ServerboundPlayPacket,
};

use crate::core::chores::Chore;
use crate::core::family::MoveState;
use crate::core::villager::{Gender, RelationshipState, VillagerData};
use crate::core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, PROTOCOL_VERSION, ServerToClient,
    decode_message, encode_message,
};
use crate::ui::{DestinyUiState, InteractUiState, KeyResult, MOD_SCREEN_ID, PendingClientAction, ScreenPage};

#[derive(Default)]
struct McaStarlingMod {
    /// Aldeanos sincronizados por el servidor para renderizado humanoide 3D (`render_living_pre`).
    synced_villagers: RwLock<HashMap<u32, VillagerData>>,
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
                ..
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
    fn client_player_logging_in(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingInEvent,
    ) {
        if let Ok(mut map) = self.synced_villagers.write() {
            map.clear();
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
        if let Ok(mut map) = self.synced_villagers.write() {
            map.clear();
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
            if renderer::submit_grim_reaper(event.draw, event.entity) {
                return Flow::Cancel;
            }
            return Flow::Continue;
        }
        let data = self
            .synced_villagers
            .read()
            .ok()
            .and_then(|map| map.get(&event.entity.id).cloned());
        if let Some(data) = data
            && renderer::render_villager(event.entity, event.draw, &data)
        {
            return Flow::Cancel;
        }
        Flow::Continue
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
