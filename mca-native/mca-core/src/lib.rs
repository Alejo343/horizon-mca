//! Crate puro de dominio para Horizon MCA (sin dependencia de `horizon-client`).
//!
//! Mantiene la lógica de negocio 1:1 de MCA Reborn 8.2.3+26.3: aldeanos, catálogos,
//! diálogos, regalos, árbol genealógico, bebés con herencia genética, MoveState y protocolo.

pub mod books;
pub mod catalog;
pub mod chores;
pub mod crib;
pub mod eye_genetics;
pub mod family;
pub mod graveyard;
pub mod interaction;
pub mod palette;
pub mod village;
pub mod villager;

use serde::{Deserialize, Serialize};

use crate::books::BookViewData;
use crate::catalog::SpecialTradeOffer;
use crate::chores::Chore;
use crate::family::{FamilyTreeSummary, MoveState};
use crate::interaction::{Analysis, DialoguePromptData};
use crate::village::BlueprintSummary;
use crate::villager::{Gender, RelationshipState, VillagerData};

/// Identificador del mod y namespace en Horizon.
pub const MOD_ID: &str = "mca";
/// Versión actual del port.
pub const MOD_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Versión de protocolo de red interna de MCA sobre `horizon:mod_net`.
pub const PROTOCOL_VERSION: u16 = 9;

/// Canal Cliente -> Servidor sobre `horizon:mod_net`.
pub const CHANNEL_C2S: &str = "mca:c2s";
/// Canal Servidor -> Cliente sobre `horizon:mod_net`.
pub const CHANNEL_S2C: &str = "mca:s2c";

/// Límite de seguridad en bytes por mensaje `horizon:mod_net` (Horizon impone 30 000 B).
pub const MAX_NET_PAYLOAD_BYTES: usize = 30_000;

/// Formatea un UUID `u128` como cadena hexadecimal de 32 caracteres para llaves JSON/NBT.
pub fn uuid_hex(uuid: u128) -> String {
    format!("{uuid:032x}")
}

/// Entrada de un aldeano/familiar en la pantalla del Rastreador (`mca:villager_tracker`) o Silbato (`mca:whistle`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedVillagerEntry {
    pub entity_id: u32,
    pub name: String,
    pub profession: String,
    pub pos: [i32; 3],
    pub distance: u32,
    pub direction_es: String,
    pub relation_es: String,
}

/// Calcula la dirección cardinal en español desde `from` hacia `to` (eje X=Este, Z=Sur en Minecraft).
pub fn cardinal_direction_es(from: [f64; 3], to: [f64; 3]) -> &'static str {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    if dx * dx + dz * dz < 1.0 {
        return "Aquí";
    }
    let angle = dz.atan2(dx).to_degrees(); // 0=E, 90=S, -90=N, +-180=O
    match angle {
        a if (-22.5..22.5).contains(&a) => "Este",
        a if (22.5..67.5).contains(&a) => "Sureste",
        a if (67.5..112.5).contains(&a) => "Sur",
        a if (112.5..157.5).contains(&a) => "Suroeste",
        a if (-67.5..-22.5).contains(&a) => "Noreste",
        a if (-112.5..-67.5).contains(&a) => "Norte",
        a if (-157.5..-112.5).contains(&a) => "Noroeste",
        _ => "Oeste",
    }
}

/// Mensajes enviados del servidor al cliente sobre `mca:s2c`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerToClient {
    /// Handshake silencioso al conectar para detectar clientes con mod nativo (PC vs Starling).
    Hello { protocol: u16 },
    /// Solicitud de verificación de conectividad cliente-servidor.
    Ping { nonce: u64, server_version: String },
    /// Instantánea de un aldeano al entrar en rango o cambiar su apariencia/profesión/edad.
    VillagerSnapshot {
        entity_id: u32,
        villager: VillagerData,
    },
    /// Notificación de que el cliente dejó de rastrear a un aldeano.
    VillagerUntrack { entity_id: u32 },
    /// Abre la pantalla nativa fiel `InteractScreen` en el cliente (`GetInteractDataResponse`).
    OpenInteract {
        entity_id: u32,
        villager: VillagerData,
        player_hearts: i32,
        relationship: RelationshipState,
        spouse_name: Option<String>,
        father_name: Option<String>,
        mother_name: Option<String>,
        can_trade: bool,
        move_state: MoveState,
        chore: Chore,
        is_guard: bool,
        held_item: Option<String>,
    },
    /// Muestra una pregunta/opciones del árbol de diálogos (`InteractionDialogueResponse`).
    DialoguePrompt {
        entity_id: u32,
        villager: VillagerData,
        player_hearts: i32,
        relationship: RelationshipState,
        prompt: DialoguePromptData,
        analysis: Option<Analysis>,
        hearts_delta: i32,
    },
    /// Respuesta final de interacción, regalo o comando (`AnalysisResults` + actualización UI).
    InteractFeedback {
        entity_id: u32,
        villager: VillagerData,
        player_hearts: i32,
        relationship: RelationshipState,
        spouse_name: Option<String>,
        can_trade: bool,
        move_state: MoveState,
        chore: Chore,
        is_guard: bool,
        held_item: Option<String>,
        speech: Option<String>,
        hearts_delta: i32,
        success: bool,
        analysis: Option<Analysis>,
        close_screen: bool,
    },
    /// Respuesta del árbol genealógico (`GetFamilyTreeResponse`) para mostrar en `InteractScreen`.
    FamilyTreeView {
        entity_id: u32,
        summary: FamilyTreeSummary,
    },
    /// Abre directamente el editor de cabello (`mca:comb`) o ropa (`mca:needle_and_thread`).
    OpenEditor {
        entity_id: u32,
        villager: VillagerData,
        mode: String,
    },
    /// Abre o actualiza la pantalla nativa `BlueprintScreen` (`mca:blueprint`) con datos de aldea.
    BlueprintView {
        summary: BlueprintSummary,
        notice: Option<String>,
    },
    /// Abre la pantalla inicial `DestinyScreen` (`OpenDestinyGuiRequest`).
    OpenDestiny {
        player_name: String,
        gender: Gender,
        village_name: Option<String>,
    },
    /// Abre la pantalla nativa de libro (`ExtendedBookScreen`) con título, autor y páginas 1:1.
    OpenBook { book: BookViewData },
    /// Abre el Rastreador de aldeanos (`mode = "tracker"`) o el Silbato familiar (`mode = "whistle"`).
    OpenTracker {
        mode: String,
        entries: Vec<TrackedVillagerEntry>,
    },
    /// Abre la tienda oficial de un Cultista o Aventurero (`data/mca/villager_trade/`).
    OpenSpecialTrades {
        entity_id: u32,
        villager_name: String,
        profession_label: String,
        offers: Vec<SpecialTradeOffer>,
    },
}

/// Mensajes enviados del cliente al servidor sobre `mca:c2s`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientToServer {
    /// Confirmación del cliente nativo al recibir `Hello`.
    HelloAck { protocol: u16 },
    /// Respuesta del cliente al `Ping` del servidor.
    Pong {
        nonce: u64,
        client_version: String,
        protocol: u16,
    },
    /// Inicia el árbol de diálogos oficial (`InteractionDialogueInitMessage` -> `"root"`).
    DialogueInit { entity_id: u32 },
    /// Selecciona una opción del árbol de diálogos (`InteractionDialogueMessage`).
    DialogueAnswer {
        entity_id: u32,
        question_id: String,
        answer_id: String,
    },
    /// Ejecuta un botón/comando sobre el aldeano (`InteractionVillagerMessage`: `"gift"`, `"trade"`,
    /// `"follow"`, `"stay"`, `"move"`, `"procreate"`, `"divorceConfirm"`, `"inventory"`, `"guard"`,
    /// `"chore.none"`, `"chore.harvest"`, `"chore.chop"`, `"chore.hunt"`, `"chore.fish"`, `"chore.prospect"`,
    /// `"edit.hair_next"`, `"edit.hair_color"`, `"edit.clothing_next"`, `"edit.eye_next"`).
    VillagerCommand {
        entity_id: u32,
        command: String,
    },
    /// Solicita el árbol genealógico del aldeano (`GetFamilyTreeRequest`).
    RequestFamilyTree { entity_id: u32 },
    /// Acción desde `BlueprintScreen` (`"scan"`, `"tax_down"`, `"tax_up"`, `"collect"`).
    BlueprintAction { action: String },
    /// Elección confirmada en `DestinyScreen` (`DestinyMessage`).
    SelectDestiny {
        gender: Gender,
        destination: String,
    },
    /// Ejecuta una oferta de Cultista o Aventurero (`OpenSpecialTrades`).
    ExecuteSpecialTrade {
        entity_id: u32,
        offer_id: String,
    },
    /// Selecciona un aldeano en la pantalla de Rastreador o Silbato (`OpenTracker`).
    TrackerSelect {
        entity_id: u32,
        mode: String,
    },
    /// Notificación de cierre de `InteractScreen` (`InteractionCloseRequest`).
    CloseInteract { entity_id: u32 },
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

/// Subcomandos soportados por `/mca`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McaCommand {
    Version,
    Ping,
    Stats,
    Spawn {
        gender: Option<Gender>,
        profession: Option<String>,
    },
    Inspect,
    SetHearts(i32),
    Family,
    NameBaby(String),
    Grow,
    Propose(String),
    Accept,
    Divorce,
    Chore(Chore),
    Guard,
    Inventory,
    VillageInfo,
    VillageScan,
    VillageRename(String),
    VillageTax(u8),
    VillageCollect,
    VillageClear,
    Destiny,
    Graves,
    SummonReaper,
    Infect,
    Cure,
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
        Some("stats") => Some(McaCommand::Stats),
        Some("spawn") => {
            let mut gender = None;
            let mut profession = None;
            for tok in parts {
                match tok.to_ascii_lowercase().as_str() {
                    "male" | "m" | "hombre" if gender.is_none() => gender = Some(Gender::Male),
                    "female" | "f" | "mujer" if gender.is_none() => gender = Some(Gender::Female),
                    other if profession.is_none() => {
                        profession = Some(crate::villager::normalize_profession(other));
                    }
                    _ => {}
                }
            }
            Some(McaCommand::Spawn { gender, profession })
        }
        Some("inspect") => Some(McaCommand::Inspect),
        Some("set-hearts") | Some("hearts") => {
            let val = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            Some(McaCommand::SetHearts(val))
        }
        Some("family") | Some("familia") => Some(McaCommand::Family),
        Some("name-baby") | Some("nombre-bebe") => {
            let name = parts.collect::<Vec<_>>().join(" ");
            if name.trim().is_empty() {
                Some(McaCommand::Help)
            } else {
                Some(McaCommand::NameBaby(name))
            }
        }
        Some("grow") | Some("crecer") => Some(McaCommand::Grow),
        Some("propose") | Some("proponer") => {
            let target = parts.next().unwrap_or("").to_owned();
            if target.is_empty() {
                Some(McaCommand::Help)
            } else {
                Some(McaCommand::Propose(target))
            }
        }
        Some("accept") | Some("aceptar") => Some(McaCommand::Accept),
        Some("divorce") | Some("divorcio") => Some(McaCommand::Divorce),
        Some("chore") | Some("tarea") => {
            let arg = parts.next().unwrap_or("none");
            Some(McaCommand::Chore(Chore::by_command(arg).unwrap_or(Chore::None)))
        }
        Some("guard") | Some("guardia") => Some(McaCommand::Guard),
        Some("inv") | Some("inventory") | Some("inventario") => Some(McaCommand::Inventory),
        Some("village") | Some("aldea") => match parts.next() {
            Some("scan") | Some("escanear") => Some(McaCommand::VillageScan),
            Some("rename") | Some("renombrar") => {
                let name = parts.collect::<Vec<_>>().join(" ");
                if name.trim().is_empty() {
                    Some(McaCommand::VillageInfo)
                } else {
                    Some(McaCommand::VillageRename(name))
                }
            }
            Some("tax") | Some("impuestos") => {
                let pct = parts
                    .next()
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(0)
                    .min(100);
                Some(McaCommand::VillageTax(pct))
            }
            Some("collect") | Some("cobrar") => Some(McaCommand::VillageCollect),
            Some("clear") | Some("limpiar") | Some("reset") => Some(McaCommand::VillageClear),
            _ => Some(McaCommand::VillageInfo),
        },
        Some("destiny") | Some("destino") => Some(McaCommand::Destiny),
        Some("graves") | Some("graveyard") | Some("cementerio") | Some("lapidas") => {
            Some(McaCommand::Graves)
        }
        Some("reaper") | Some("summon-reaper") | Some("parca") => Some(McaCommand::SummonReaper),
        Some("infect") | Some("infectar") => Some(McaCommand::Infect),
        Some("cure") | Some("curar") => Some(McaCommand::Cure),
        Some("help") | None => Some(McaCommand::Help),
        Some(_) => Some(McaCommand::Help),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_protocol_messages() {
        let ping = ServerToClient::Ping {
            nonce: 42,
            server_version: MOD_VERSION.to_owned(),
        };
        let raw = encode_message(&ping).expect("encode ping");
        let decoded: ServerToClient = decode_message(&raw).expect("decode ping");
        assert_eq!(decoded, ping);

        let tree = ClientToServer::RequestFamilyTree { entity_id: 12 };
        let raw_tree = encode_message(&tree).expect("encode family tree");
        let decoded_tree: ClientToServer = decode_message(&raw_tree).expect("decode family tree");
        assert_eq!(decoded_tree, tree);
    }

    #[test]
    fn rejects_oversized_payload() {
        let huge = vec![b' '; MAX_NET_PAYLOAD_BYTES + 1];
        let res: Result<ClientToServer, _> = decode_message(&huge);
        assert_eq!(res, Err(WireError::PayloadTooLarge(MAX_NET_PAYLOAD_BYTES + 1)));
    }

    #[test]
    fn parses_phase5_commands() {
        assert_eq!(parse_command("/mca family"), Some(McaCommand::Family));
        assert_eq!(
            parse_command("/mca name-baby Sofia"),
            Some(McaCommand::NameBaby("Sofia".into()))
        );
        assert_eq!(parse_command("/mca grow"), Some(McaCommand::Grow));
        assert_eq!(
            parse_command("/mca propose MrKlein"),
            Some(McaCommand::Propose("MrKlein".into()))
        );
        assert_eq!(parse_command("/mca accept"), Some(McaCommand::Accept));
        assert_eq!(parse_command("/mca divorce"), Some(McaCommand::Divorce));
    }
}
