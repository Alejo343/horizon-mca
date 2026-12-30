//! Códec exacto byte-a-byte para el túnel `horizon:mod_net` sobre paquetes
//! `minecraft:custom_payload` de Minecraft 26.3 entre Starling Android (`Sunrise e8f7d15`)
//! y el servidor dedicado Horizon 26.3 (`9f42064`).
//!
//! - Formato `CustomPayload` vanilla 26.3: `VarInt(len) + UTF-8(channel) + body_bytes`
//! - Formato `horizon:mod_net` (`crates/horizon-protocol/src/mod_net.rs`):
//!   `VarInt(len) + UTF-8(mod_channel) + VarInt(len) + payload_bytes`

pub const HORIZON_MOD_NET_CHANNEL: &str = "horizon:mod_net";
const MAX_MOD_NET_DATA: usize = 30_000;

fn write_varint(out: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn read_varint(input: &[u8], cursor: &mut usize) -> Option<u32> {
    let mut num = 0u32;
    let mut shift = 0u32;
    while *cursor < input.len() {
        let b = input[*cursor];
        *cursor += 1;
        num |= ((b & 0x7F) as u32) << shift;
        if (b & 0x80) == 0 {
            return Some(num);
        }
        shift += 7;
        if shift >= 35 {
            return None;
        }
    }
    None
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    write_varint(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn read_string<'a>(input: &'a [u8], cursor: &mut usize, max_len: usize) -> Option<&'a str> {
    let len = read_varint(input, cursor)? as usize;
    if len > max_len || *cursor + len > input.len() {
        return None;
    }
    let slice = &input[*cursor..*cursor + len];
    *cursor += len;
    std::str::from_utf8(slice).ok()
}

/// Decodifica el cuerpo de un `ClientboundCustomPayload` en canal `horizon:mod_net`.
/// Devuelve `(mod_channel, payload_bytes)`, por ejemplo `("mca:s2c", json_bytes)`.
pub fn decode_horizon_mod_net(data: &[u8]) -> Option<(&str, &[u8])> {
    let mut cursor = 0usize;
    let channel = read_string(data, &mut cursor, 129)?;
    let len = read_varint(data, &mut cursor)? as usize;
    if len > MAX_MOD_NET_DATA || cursor + len > data.len() {
        return None;
    }
    let payload = &data[cursor..cursor + len];
    cursor += len;
    if cursor != data.len() {
        return None;
    }
    Some((channel, payload))
}

/// Codifica un paquete completo `ServerboundCustomPayload` (`minecraft:custom_payload`)
/// llevando un mensaje `horizon:mod_net` (`mod_channel`, `payload_bytes`).
pub fn encode_serverbound_custom_payload(mod_channel: &str, payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() > MAX_MOD_NET_DATA {
        return None;
    }
    let mut out = Vec::with_capacity(32 + mod_channel.len() + payload.len());
    // 1. Canal vanilla del CustomPayload: "horizon:mod_net"
    write_string(&mut out, HORIZON_MOD_NET_CHANNEL);
    // 2. Cuerpo `horizon_protocol::mod_net::encode`: canal del mod + byte_array
    write_string(&mut out, mod_channel);
    write_varint(&mut out, payload.len() as u32);
    out.extend_from_slice(payload);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_horizon_mod_net_wire() {
        let payload = br#"{"HelloAck":{"client_version":"1.0.0","protocol":10}}"#;
        let body = encode_serverbound_custom_payload("mca:c2s", payload).unwrap();
        // Saltar el prefijo Ident("horizon:mod_net") del CustomPayload vanilla
        let mut c = 0;
        let outer = read_string(&body, &mut c, 64).unwrap();
        assert_eq!(outer, "horizon:mod_net");
        let (inner_ch, inner_data) = decode_horizon_mod_net(&body[c..]).unwrap();
        assert_eq!(inner_ch, "mca:c2s");
        assert_eq!(inner_data, payload);
    }
}
