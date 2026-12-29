//! Pantalla nativa `InteractScreen` de Horizon MCA (Fase 4).
//!
//! Se dibuja sobre `Screen::Mod` (`host.mod_screen() == Some("mca")`) usando las
//! primitivas GUI del `Host` (`fill`, `text`, `text_width`, `item`). Las acciones
//! de ratón/teclado se encolan como `PendingClientAction` y se drenan en `frame`
//! (donde `&mut dyn Host` permite abrir/cerrar la pantalla y enviar paquetes C2S).

use horizon_client::mod_api::{Host, HudBatch, NativeScreenView};
use mca_core::ClientToServer;
use mca_core::interaction::SocialAction;
use mca_core::villager::{Gender, VillagerData};

/// Identificador propietario de la pantalla modal en Horizon (`host.mod_screen_open(MOD_SCREEN_ID)`).
pub const MOD_SCREEN_ID: &str = "mca";

/// Estado en cliente de la conversación abierta en `InteractScreen`.
#[derive(Clone, Debug)]
pub struct InteractUiState {
    pub entity_id: u32,
    pub villager: VillagerData,
    pub player_hearts: i32,
    pub engaged: bool,
    pub married: bool,
    pub held_item: Option<String>,
    pub speech: String,
    pub last_delta: Option<(i32, bool)>,
    pub awaiting_reply: bool,
}

/// Acciones encoladas desde hooks de solo lectura (`screen_*`) para ejecutar en `frame`.
#[derive(Clone, Debug)]
pub enum PendingClientAction {
    OpenScreen,
    CloseScreen,
    Send(ClientToServer),
}

struct PanelLayout {
    panel: [f32; 4],
    close_btn: [f32; 4],
    buttons: [(SocialAction, [f32; 4]); 9],
}

fn compute_layout(screen_rect: [f32; 4]) -> PanelLayout {
    let [rx, ry, rw, rh] = screen_rect;
    let pw = (rw - 24.0).clamp(248.0, 356.0);
    let ph = (rh - 24.0).clamp(204.0, 244.0);
    let px = (rx + (rw - pw) * 0.5).floor();
    let py = (ry + (rh - ph) * 0.5).floor();

    let close_btn = [px + pw - 26.0, py + 4.0, 20.0, 18.0];

    let pad = 12.0;
    let gap = 6.0;
    let grid_top = py + 122.0;
    let grid_w = pw - pad * 2.0;
    let btn_w = ((grid_w - gap * 2.0) / 3.0).floor();
    let btn_h = 28.0;

    let mut buttons = [(SocialAction::Chat, [0.0; 4]); 9];
    for (idx, &action) in SocialAction::ALL.iter().enumerate() {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let bx = px + pad + col * (btn_w + gap);
        let by = grid_top + row * (btn_h + gap);
        buttons[idx] = (action, [bx, by, btn_w, btn_h]);
    }

    PanelLayout {
        panel: [px, py, pw, ph],
        close_btn,
        buttons,
    }
}

fn point_in_rect(pt: [f32; 2], rect: [f32; 4]) -> bool {
    pt[0] >= rect[0]
        && pt[0] <= rect[0] + rect[2]
        && pt[1] >= rect[1]
        && pt[1] <= rect[1] + rect[3]
}

fn draw_border(host: &dyn Host, batch: &mut HudBatch, rect: [f32; 4], color: u32) {
    let [x, y, w, h] = rect;
    host.fill(batch, [x, y, w, 1.0], color);
    host.fill(batch, [x, y + h - 1.0, w, 1.0], color);
    host.fill(batch, [x, y, 1.0, h], color);
    host.fill(batch, [x + w - 1.0, y, 1.0, h], color);
}

fn wrap_lines(host: &dyn Host, text: &str, max_width: f32, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_owned()
        } else {
            format!("{current} {word}")
        };
        let on_last_line = lines.len() + 1 >= max_lines;
        if on_last_line || host.text_width(&candidate) <= max_width || current.is_empty() {
            current = candidate;
        } else {
            lines.push(current);
            current = word.to_owned();
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }

    if let Some(last) = lines.last_mut()
        && host.text_width(last) > max_width
    {
        while !last.is_empty() && host.text_width(&format!("{last}...")) > max_width {
            last.pop();
        }
        last.push_str("...");
    }
    lines
}

fn short_item_name(item_id: &str) -> String {
    item_id
        .split(':')
        .nth(1)
        .unwrap_or(item_id)
        .replace('_', " ")
}

fn is_ring_item(item_id: &str) -> bool {
    matches!(
        item_id,
        "mca:engagement_ring"
            | "mca:engagement_ring_rg"
            | "mca:wedding_ring"
            | "mca:wedding_ring_rg"
    )
}

/// Dibuja la pantalla `InteractScreen` completa.
pub fn render_interact_screen(
    host: &dyn Host,
    batch: &mut HudBatch,
    screen: &NativeScreenView<'_>,
    state: &InteractUiState,
) {
    let layout = compute_layout(screen.rect);
    let [px, py, pw, ph] = layout.panel;
    let mouse = screen.mouse;

    // 1. Fondo atenuado sobre el mundo
    host.fill(batch, screen.rect, 0x88080A12);

    // 2. Cuerpo del panel + sombra exterior
    host.fill(batch, [px - 2.0, py - 2.0, pw + 4.0, ph + 4.0], 0xAA04050A);
    host.fill(batch, layout.panel, 0xF0171B26);
    draw_border(host, batch, layout.panel, 0xFF3E4660);

    // 3. Cabecera con nombre, género y estado civil
    let accent = if state.married {
        0xFFE85D82
    } else if state.engaged {
        0xFFF2C14E
    } else {
        0xFF5694D6
    };
    host.fill(batch, [px + 1.0, py + 1.0, pw - 2.0, 26.0], 0xFF22283A);
    host.fill(batch, [px + 1.0, py + 26.0, pw - 2.0, 2.0], accent);

    let gender_tag = match state.villager.gender {
        Gender::Male => "Hombre",
        Gender::Female => "Mujer",
    };
    let status_tag = if state.married {
        "  ♥ Casados"
    } else if state.engaged {
        "  * Comprometidos"
    } else {
        ""
    };
    let title = format!("{} ({gender_tag}){status_tag}", state.villager.name);
    host.text(batch, &title, [px + 10.0, py + 9.0], 0xFFFFFF, true);

    // Botón cerrar [X]
    let close_hover = point_in_rect(mouse, layout.close_btn);
    let close_bg = if close_hover { 0xFFC73E4D } else { 0xFF31394F };
    host.fill(batch, layout.close_btn, close_bg);
    draw_border(host, batch, layout.close_btn, 0xFF535E7D);
    let x_w = host.text_width("X");
    host.text(
        batch,
        "X",
        [
            layout.close_btn[0] + (layout.close_btn[2] - x_w) * 0.5,
            layout.close_btn[1] + 5.0,
        ],
        0xFFFFFF,
        true,
    );

    // 4. Barra de corazones y perfil del aldeano
    let strip_y = py + 34.0;
    let bar_x = px + 12.0;
    let bar_w = 132.0;
    let bar_h = 10.0;

    // Etiqueta corazones + delta de la última acción
    let hearts_color = if state.player_hearts >= 100 {
        0xFFF7C948
    } else if state.player_hearts >= 0 {
        0xFFFF7A9B
    } else {
        0xFFB0B7C8
    };
    let hearts_label = match state.last_delta {
        Some((delta, _)) if delta > 0 => format!("Corazones: {} (+{delta})", state.player_hearts),
        Some((delta, _)) if delta < 0 => format!("Corazones: {} ({delta})", state.player_hearts),
        _ => format!("Corazones: {}", state.player_hearts),
    };
    host.text(batch, &hearts_label, [bar_x, strip_y], hearts_color, true);

    // Barra de progreso 0..100 corazones
    let bar_y = strip_y + 12.0;
    host.fill(batch, [bar_x, bar_y, bar_w, bar_h], 0xFF0E111A);
    draw_border(host, batch, [bar_x, bar_y, bar_w, bar_h], 0xFF3A435C);
    let ratio = (state.player_hearts.clamp(0, 100) as f32) / 100.0;
    if ratio > 0.0 {
        let fill_color = if state.player_hearts >= 100 {
            0xFFEBB63E
        } else {
            0xFFE24E78
        };
        host.fill(
            batch,
            [bar_x + 1.0, bar_y + 1.0, (bar_w - 2.0) * ratio, bar_h - 2.0],
            fill_color,
        );
    }

    // Perfil derecho: personalidad, ánimo y rasgos
    let info_x = bar_x + bar_w + 14.0;
    let line1 = format!(
        "{} | Animo: {}",
        state.villager.personality.label_es(),
        state.villager.mood.label_es()
    );
    host.text(batch, &line1, [info_x, strip_y], 0xD8E2F2, false);

    let traits_str = if state.villager.traits.is_empty() {
        "Sin rasgos especiales".to_owned()
    } else {
        state
            .villager
            .traits
            .iter()
            .map(|t| t.label_es())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let line2 = format!("Rasgos: {traits_str}");
    host.text(batch, &line2, [info_x, strip_y + 12.0], 0x99A6C2, false);

    // 5. Burbuja de diálogo del aldeano
    let bubble_rect = [px + 12.0, py + 64.0, pw - 24.0, 50.0];
    let bubble_border = match state.last_delta {
        Some((d, true)) if d > 0 => 0xFF3E8E63,
        Some((_, false)) => 0xFF9C414C,
        _ => 0xFF39425B,
    };
    host.fill(batch, bubble_rect, 0xD80E121B);
    draw_border(host, batch, bubble_rect, bubble_border);

    let speech_lines = wrap_lines(host, &state.speech, bubble_rect[2] - 16.0, 3);
    for (idx, line) in speech_lines.iter().enumerate() {
        host.text(
            batch,
            line,
            [bubble_rect[0] + 8.0, bubble_rect[1] + 8.0 + (idx as f32) * 12.0],
            0xF2F5FA,
            true,
        );
    }

    // 6. Cuadrícula 3x3 de acciones sociales
    let held_is_ring = state.held_item.as_deref().is_some_and(is_ring_item);
    for &(action, rect) in &layout.buttons {
        let hovered = point_in_rect(mouse, rect);
        let locked_hint = !state.married && state.player_hearts < action.min_hearts_hint();
        let is_empty_gift = action == SocialAction::Gift && state.held_item.is_none();
        let highlight_ring = action == SocialAction::Propose && held_is_ring && !state.married;

        let (bg, border, text_rgb) = if highlight_ring {
            (
                if hovered { 0xFF70581E } else { 0xFF524016 },
                0xFFF2C14E,
                0xFFFDF3D0,
            )
        } else if is_empty_gift {
            (
                if hovered { 0xFF242936 } else { 0xFF1C202B },
                0xFF343B4F,
                0x8892A8,
            )
        } else if hovered {
            (0xFF33415E, 0xFF7FA8E6, 0xFFFFFF)
        } else if locked_hint {
            (0xFF202533, 0xFF3B4258, 0xB0B8CC)
        } else {
            (0xFF262D40, 0xFF475370, 0xEAF0FA)
        };

        host.fill(batch, rect, bg);
        draw_border(host, batch, rect, border);

        let icon_id = if action == SocialAction::Gift {
            state.held_item.as_deref().unwrap_or(action.icon_item())
        } else if action == SocialAction::Propose && held_is_ring {
            state.held_item.as_deref().unwrap_or(action.icon_item())
        } else {
            action.icon_item()
        };
        let _ = host.item(batch, icon_id, [rect[0] + 5.0, rect[1] + 6.0], 16.0);

        let label = if action == SocialAction::Gift && is_empty_gift {
            "Regalar (-)".to_owned()
        } else if action == SocialAction::Propose && state.married {
            "Casados ♥".to_owned()
        } else if locked_hint && action != SocialAction::Propose {
            format!("{} ({}♥)", action.label_es(), action.min_hearts_hint())
        } else {
            action.label_es().to_owned()
        };

        // Ajuste de ancho para que no salga del botón
        let max_label_w = rect[2] - 28.0;
        let mut shown = label;
        if host.text_width(&shown) > max_label_w {
            while !shown.is_empty() && host.text_width(&format!("{shown}.")) > max_label_w {
                shown.pop();
            }
            shown.push('.');
        }
        host.text(batch, &shown, [rect[0] + 24.0, rect[1] + 10.0], text_rgb, true);
    }

    // 7. Pie de página con pista contextual
    let footer = if state.awaiting_reply {
        "Esperando respuesta del aldeano...".to_owned()
    } else if let Some(item_id) = &state.held_item {
        format!(
            "En mano: {} | Clic en Regalar/Proponer | Esc: cerrar",
            short_item_name(item_id)
        )
    } else {
        "Sosten un objeto para regalar o una esmeralda para comerciar | Esc".to_owned()
    };
    host.text(batch, &footer, [px + 12.0, py + ph - 15.0], 0x8F9BB5, false);
}

/// Procesa un clic izquierdo sobre `InteractScreen`.
pub fn handle_click(
    screen: &NativeScreenView<'_>,
    state: &mut InteractUiState,
    button: i32,
) -> Option<PendingClientAction> {
    if button != 0 {
        return None;
    }
    let layout = compute_layout(screen.rect);
    let mouse = screen.mouse;

    if point_in_rect(mouse, layout.close_btn) || !point_in_rect(mouse, layout.panel) {
        return Some(PendingClientAction::CloseScreen);
    }

    for &(action, rect) in &layout.buttons {
        if point_in_rect(mouse, rect) {
            state.awaiting_reply = true;
            return Some(PendingClientAction::Send(ClientToServer::PerformSocial {
                entity_id: state.entity_id,
                action,
            }));
        }
    }

    None
}
