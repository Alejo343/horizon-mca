//! Crate puro de dominio para Horizon MCA (sin dependencia de `horizon-client`).
//!
//! Mantiene la lógica de negocio, modelos de datos y protocolo cliente-servidor
//! completamente desacoplados del motor para permitir pruebas unitarias rápidas
//! con `cargo test` y facilitar portabilidad futura entre versiones de Horizon.

use serde::{Deserialize, Serialize};

/// Identificador del mod y namespace en Horizon.
pub const MOD_ID: &str = "mca";
/// Versión actual del port (Fase 0: vertical slice).
pub const MOD_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Versión de protocolo de red interna de MCA sobre `horizon:mod_net`.
pub const PROTOCOL_VERSION: u16 = 1;

/// Canal Cliente -> Servidor sobre `horizon:mod_net`.
pub const CHANNEL_C2S: &str = "mca:c2s";
/// Canal Servidor -> Cliente sobre `horizon:mod_net`.
pub const CHANNEL_S2C: &str = "mca:s2c";

/// Límite de seguridad en bytes por mensaje `horizon:mod_net` (Horizon impone 30 000 B).
pub const MAX_NET_PAYLOAD_BYTES: usize = 30_000;

/// Mensajes enviados del servidor al cliente sobre `mca:s2c`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerToClient {
    /// Solicitud de verificación de conectividad cliente-servidor (Fase 0).
    Ping { nonce: u64, server_version: String },
}

/// Mensajes enviados del cliente al servidor sobre `mca:c2s`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientToServer {
    /// Respuesta del cliente al `Ping` del servidor (Fase 0).
    Pong {
        nonce: u64,
        client_version: String,
        protocol: u16,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum WireError {
    PayloadTooLarge(usize),
    Encode(String),
    Decode(String),
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PayloadTooLarge(len) => {
                write!(f, "payload de {len} bytes excede el máximo de {MAX_NET_PAYLOAD_BYTES}")
            }
            Self::Encode(err) => write!(f, "error serializando mensaje MCA: {err}"),
            Self::Decode(err) => write!(f, "error deserializando mensaje MCA: {err}"),
        }
    }
}

impl std::error::Error for WireError {}

/// Serializa un mensaje tipado a JSON compacto UTF-8 validando el límite de `horizon:mod_net`.
pub fn encode_message<T: Serialize>(msg: &T) -> Result<Vec<u8>, WireError> {
    let bytes = serde_json::to_vec(msg).map_err(|e| WireError::Encode(e.to_string()))?;
    if bytes.len() > MAX_NET_PAYLOAD_BYTES {
        return Err(WireError::PayloadTooLarge(bytes.len()));
    }
    Ok(bytes)
}

/// Deserializa un mensaje tipado desde bytes recibidos en `horizon:mod_net`.
pub fn decode_message<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, WireError> {
    if bytes.len() > MAX_NET_PAYLOAD_BYTES {
        return Err(WireError::PayloadTooLarge(bytes.len()));
    }
    serde_json::from_slice(bytes).map_err(|e| WireError::Decode(e.to_string()))
}

/// Subcomandos soportados por `/mca` en Fase 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McaCommand {
    Version,
    Ping,
    Help,
}

/// Parsea una línea de comando recibida en `perform_command` (con o sin `/` inicial).
pub fn parse_command(raw: &str) -> Option<McaCommand> {
    let trimmed = raw.trim().trim_start_matches('/');
    let mut parts = trimmed.split_whitespace();
    if parts.next()? != "mca" {
        return None;
    }
    match parts.next() {
        Some("version") => Some(McaCommand::Version),
        Some("ping") => Some(McaCommand::Ping),
        Some("help") | None => Some(McaCommand::Help),
        Some(_) => Some(McaCommand::Help),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ping_and_pong() {
        let ping = ServerToClient::Ping {
            nonce: 42,
            server_version: MOD_VERSION.to_owned(),
        };
        let raw = encode_message(&ping).expect("encode ping");
        let decoded: ServerToClient = decode_message(&raw).expect("decode ping");
        assert_eq!(decoded, ping);

        let pong = ClientToServer::Pong {
            nonce: 42,
            client_version: MOD_VERSION.to_owned(),
            protocol: PROTOCOL_VERSION,
        };
        let raw_pong = encode_message(&pong).expect("encode pong");
        let decoded_pong: ClientToServer = decode_message(&raw_pong).expect("decode pong");
        assert_eq!(decoded_pong, pong);
    }

    #[test]
    fn rejects_oversized_payload() {
        let huge = vec![b' '; MAX_NET_PAYLOAD_BYTES + 1];
        let res: Result<ClientToServer, _> = decode_message(&huge);
        assert_eq!(res, Err(WireError::PayloadTooLarge(MAX_NET_PAYLOAD_BYTES + 1)));
    }

    #[test]
    fn parses_mca_commands() {
        assert_eq!(parse_command("/mca ping"), Some(McaCommand::Ping));
        assert_eq!(parse_command("mca version"), Some(McaCommand::Version));
        assert_eq!(parse_command("/mca"), Some(McaCommand::Help));
        assert_eq!(parse_command("/say hello"), None);
    }
}
