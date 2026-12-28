//! Punto de entrada del Native Trait Mod `mca` para Horizon 26.3.
//!
//! Fase 0 ("Vertical Slice"):
//! - Saludo de confirmación al conectar (`player_logged_in`).
//! - Registro y manejo de `/mca version`, `/mca ping` y `/mca help`.
//! - Prueba bidireccional sobre `horizon:mod_net` (`mca:s2c` <-> `mca:c2s`).

use std::sync::atomic::{AtomicU64, Ordering};

use horizon_client::mod_api::{
    Flow, Hooks, Host, NativeCommand, NetFromClientEvent, NetFromServerEvent,
    PerformCommandEvent, PlayerLoggedInEvent, RegisterCommandsEvent, Text,
};
use mca_core::{
    CHANNEL_C2S, CHANNEL_S2C, ClientToServer, MOD_VERSION, McaCommand, PROTOCOL_VERSION,
    ServerToClient, decode_message, encode_message, parse_command,
};

pub fn hooks() -> Box<dyn Hooks> {
    Box::new(McaMod::default())
}

#[derive(Default)]
struct McaMod {
    next_nonce: AtomicU64,
}

impl Hooks for McaMod {
    fn player_logged_in(&self, host: &mut dyn Host, event: &mut PlayerLoggedInEvent<'_>) {
        let msg = format!(
            "[MCA] Bienvenido, {}! Horizon MCA v{} (proto {}) activo. Usa /mca ping para probar la red.",
            event.name, MOD_VERSION, PROTOCOL_VERSION
        );
        host.tell(event.player, Text::literal(msg));
    }

    fn register_commands(&self, _host: &mut dyn Host, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(NativeCommand::new("mca"));
        event.commands.push(NativeCommand::new("mca version"));
        event.commands.push(NativeCommand::new("mca ping"));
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
                match encode_message(&packet)
                    .and_then(|bytes| host.net_send_to_player(player_id, CHANNEL_S2C, &bytes).map_err(|e| mca_core::WireError::Encode(e)))
                {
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
            McaCommand::Help => {
                host.tell(
                    player_id,
                    Text::literal("[MCA] Comandos Fase 0: /mca version | /mca ping | /mca help"),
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
