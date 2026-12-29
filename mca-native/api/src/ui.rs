//! Pantalla nativa fiel 1:1 a `InteractScreen.java` + `AbstractDynamicScreen.java`
//! de MCA Reborn 8.2.3+26.3:
//! - Sin fondo opaco central: el aldeano 3D permanece totalmente visible frente al jugador.
//! - Esquina superior izquierda: popups de información (nombre, profesión, ánimo, personalidad,
//!   rasgos) + íconos originales de `assets/mca/textures/gui.png` (`icons.json`, escala 1.5x)
//!   con tooltips vanilla (`gui_tooltip`) para corazones, estado civil, genes y último análisis.
//! - Columna derecha (`x = width - 90`): botones vanilla (`gui/sprites/widget/button*`) según
//!   `main.json` (`Hablar`, `Interactuar`, `Comerciar`) e `interact.json` (`<`, `Regalar`, `Comerciar`).
//! - Modo Regalo fiel: al pulsar `Regalar`, deshabilita los demás botones y permite dar el objeto
//!   en mano con **clic derecho** o **Enter** (`Escape` o `<` sale del modo regalo).
//! - Cuadro de diálogo interactivo centrado (`InteractScreen.java:311-338`) con pregunta y lista
//!   clicable de opciones oficiales de `data/mca/dialogues/*.json` resaltadas en dorado al pasar el cursor.

use horizon_client::mod_api::{Host, HudBatch, NativeScreenView, Text};
use mca_core::ClientToServer;
use mca_core::interaction::{Analysis, DialoguePromptData};
use mca_core::villager::{RelationshipState, VillagerData};

/// Identificador propietario de la pantalla modal en Horizon (`host.mod_screen_open`).
pub const MOD_SCREEN_ID: &str = "mca";
/// Sprite empaquetado automáticamente por Horizon desde `assets/mca/textures/gui/mca_icons.png`.
pub const MCA_ICONS_SPRITE: &str = "mca:gui/mca_icons";
/// Escala de íconos exacta de `AbstractDynamicScreen.iconScale = 1.5f`.
const ICON_SCALE: f32 = 1.5;

/// Resultado del manejo de teclado en `InteractScreen`.
pub enum KeyResult {
    /// Dejar pasar la tecla a Horizon (p. ej. `Escape` cierra `Screen::Mod` nativamente).
    PassThrough,
    /// Consumir la tecla y opcionalmente encolar una acción cliente.
    Consume(Option<PendingClientAction>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenPage {
    Main,
    Interact,
    Dialogue,
}

/// Estado en cliente de `InteractScreen`.
#[derive(Clone, Debug)]
pub struct InteractUiState {
    pub entity_id: u32,
    pub villager: VillagerData,
    pub player_hearts: i32,
    pub relationship: RelationshipState,
    pub spouse_name: Option<String>,
    pub can_trade: bool,
    pub held_item: Option<String>,
    pub page: ScreenPage,
    pub in_gift_mode: bool,
    pub dialogue: Option<DialoguePromptData>,
    pub last_speech: Option<String>,
    pub last_delta: Option<(i32, bool)>,
    pub last_analysis: Option<Analysis>,
}

/// Acciones encoladas desde hooks de solo lectura (`screen_*`) para ejecutar en `frame`.
#[derive(Clone, Debug)]
pub enum PendingClientAction {
    OpenScreen,
    CloseScreen,
    Send(ClientToServer),
}

#[derive(Clone, Copy)]
struct GuiIcon {
    u: f32,
    v: f32,
    x: f32,
    y: f32,
}

/// Coordenadas exactas de `assets/mca/api/gui/icons.json` sobre `textures/gui.png` (256x256).
fn icon_spec(key: &str) -> GuiIcon {
    match key {
        "redHeart" => GuiIcon { u: 80.0, v: 0.0, x: 20.0, y: 120.0 },
        "blackHeart" => GuiIcon { u: 96.0, v: 0.0, x: 20.0, y: 120.0 },
        "goldHeart" => GuiIcon { u: 112.0, v: 0.0, x: 20.0, y: 120.0 },
        "genes" => GuiIcon { u: 176.0, v: 0.0, x: 45.0, y: 145.0 },
        "analysis" => GuiIcon { u: 32.0, v: 16.0, x: 45.0, y: 120.0 },
        "married" => GuiIcon { u: 16.0, v: 0.0, x: 20.0, y: 145.0 },
        "engaged" => GuiIcon { u: 64.0, v: 0.0, x: 20.0, y: 145.0 },
        "marriedToPlayer" => GuiIcon { u: 0.0, v: 0.0, x: 20.0, y: 145.0 },
        "notMarried" => GuiIcon { u: 0.0, v: 16.0, x: 20.0, y: 145.0 },
        "widow" => GuiIcon { u: 48.0, v: 16.0, x: 20.0, y: 145.0 },
        "promised" => GuiIcon { u: 64.0, v: 16.0, x: 20.0, y: 145.0 },
        _ => GuiIcon { u: 80.0, v: 0.0, x: 20.0, y: 120.0 },
    }
}

#[derive(Clone, Debug)]
struct McaButtonRect {
    id: &'static str,
    label: &'static str,
    rect: [f32; 4],
    active: bool,
}

fn build_buttons(screen_rect: [f32; 4], state: &InteractUiState) -> Vec<McaButtonRect> {
    let [rx, ry, rw, _rh] = screen_rect;
    let right_x = rx + rw - 90.0;
    let top_y = ry + 10.0;
    let mut out = Vec::new();

    match state.page {
        ScreenPage::Main => {
            // Exactamente `assets/mca/api/gui/main.json`
            out.push(McaButtonRect {
                id: "talk",
                label: "Hablar",
                rect: [right_x, top_y, 80.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "interact",
                label: "Interactuar",
                rect: [right_x, top_y + 22.0, 80.0, 20.0],
                active: true,
            });
            let mut next_row = 2.0;
            if state.can_trade {
                out.push(McaButtonRect {
                    id: "trade",
                    label: "Comerciar",
                    rect: [right_x, top_y + 44.0, 80.0, 20.0],
                    active: true,
                });
                next_row = 3.0;
            }
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y + next_row * 22.0 + 6.0, 80.0, 20.0],
                active: true,
            });
        }
        ScreenPage::Interact => {
            // Exactamente `assets/mca/api/gui/interact.json`
            out.push(McaButtonRect {
                id: "back",
                label: "<",
                rect: [rx + rw - 113.0, top_y, 20.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "gift",
                label: "Regalar",
                rect: [right_x, top_y, 80.0, 20.0],
                active: !state.in_gift_mode,
            });
            let mut next_row = 1.0;
            if state.can_trade {
                out.push(McaButtonRect {
                    id: "trade",
                    label: "Comerciar",
                    rect: [right_x, top_y + 22.0, 80.0, 20.0],
                    active: !state.in_gift_mode,
                });
                next_row = 2.0;
            }
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y + next_row * 22.0 + 6.0, 80.0, 20.0],
                active: true,
            });
        }
        ScreenPage::Dialogue => {
            // Botón volver al menú principal arriba a la derecha + Cerrar
            out.push(McaButtonRect {
                id: "back",
                label: "<",
                rect: [rx + rw - 113.0, top_y, 20.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y, 80.0, 20.0],
                active: true,
            });
        }
    }
    out
}

fn point_in_rect(pt: [f32; 2], rect: [f32; 4]) -> bool {
    pt[0] >= rect[0]
        && pt[0] <= rect[0] + rect[2]
        && pt[1] >= rect[1]
        && pt[1] <= rect[1] + rect[3]
}

fn draw_vanilla_button(
    host: &dyn Host,
    batch: &mut HudBatch,
    btn: &McaButtonRect,
    mouse: [f32; 2],
) {
    let hovered = btn.active && point_in_rect(mouse, btn.rect);
    let sprite = if !btn.active {
        "gui/sprites/widget/button_disabled"
    } else if hovered {
        "gui/sprites/widget/button_highlighted"
    } else {
        "gui/sprites/widget/button"
    };

    host.gui_nine_slice(batch, sprite, btn.rect, 0xFFFF_FFFF);

    let text_rgb = if !btn.active {
        0xA0A0A0
    } else if hovered {
        0xFFFFA0
    } else {
        0xFFFFFF
    };
    let tw = host.text_width(btn.label);
    let tx = btn.rect[0] + (btn.rect[2] - tw) * 0.5;
    let ty = btn.rect[1] + (btn.rect[3] - 8.0) * 0.5;
    host.text(batch, btn.label, [tx, ty], text_rgb, true);
}

/// Dibuja una etiqueta flotante estilo tooltip MCA (borde violeta-índigo translúcido, sin tapar el centro).
fn draw_info_pill(
    host: &dyn Host,
    batch: &mut HudBatch,
    text: &str,
    x: f32,
    y: f32,
    rgb: u32,
) -> [f32; 4] {
    let tw = host.text_width(text);
    let rect = [x, y, tw + 10.0, 15.0];
    host.fill(batch, rect, 0xD810_0010);
    // Borde sutil estilo tooltip vanilla de Minecraft
    let [rx, ry, rw, rh] = rect;
    host.fill(batch, [rx, ry, rw, 1.0], 0xCC50_00FF);
    host.fill(batch, [rx, ry + rh - 1.0, rw, 1.0], 0xCC28_007F);
    host.fill(batch, [rx, ry, 1.0, rh], 0xCC3C_00BF);
    host.fill(batch, [rx + rw - 1.0, ry, 1.0, rh], 0xCC3C_00BF);
    host.text(batch, text, [x + 5.0, y + 3.5], rgb, true);
    rect
}

fn draw_mca_icon(
    host: &dyn Host,
    batch: &mut HudBatch,
    key: &str,
    fallback_rgb: u32,
) -> [f32; 4] {
    let spec = icon_spec(key);
    let size = 16.0 * ICON_SCALE;
    let dst = [spec.x, spec.y, size, size];
    if !host.sprite(
        batch,
        MCA_ICONS_SPRITE,
        [spec.u, spec.v, 16.0, 16.0],
        dst,
    ) {
        host.fill(batch, dst, 0xCC18_1C28);
        host.fill(
            batch,
            [dst[0] + 4.0, dst[1] + 4.0, size - 8.0, size - 8.0],
            0xFF00_0000 | fallback_rgb,
        );
    }
    dst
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
        let on_last = lines.len() + 1 >= max_lines;
        if on_last || host.text_width(&candidate) <= max_width || current.is_empty() {
            current = candidate;
        } else {
            lines.push(current);
            current = word.to_owned();
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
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

/// Dibuja `InteractScreen` fiel a MCA Reborn 8.2.3+26.3.
pub fn render_interact_screen(
    host: &dyn Host,
    batch: &mut HudBatch,
    screen: &NativeScreenView<'_>,
    state: &InteractUiState,
) {
    let [rx, ry, rw, rh] = screen.rect;
    let mouse = screen.mouse;

    // 1. Esquina superior izquierda: popups de información del aldeano (`InteractScreen.drawTextPopups`)
    let top_label = if state.in_gift_mode {
        if let Some(ref item) = state.held_item {
            format!(
                "Modo Regalo: clic derecho o Enter para dar {}",
                short_item_name(item)
            )
        } else {
            "Modo Regalo: mano vacia (Esc para salir)".to_owned()
        }
    } else {
        state.villager.name.clone()
    };
    draw_info_pill(
        host,
        batch,
        &top_label,
        rx + 10.0,
        ry + 12.0,
        if state.in_gift_mode { 0xFFFF55 } else { 0xFFFFFF },
    );

    // Profesión
    draw_info_pill(
        host,
        batch,
        state.villager.profession_label_es(),
        rx + 10.0,
        ry + 29.0,
        0xE0E0E0,
    );

    // Estado de ánimo (con el color exacto de `MoodGroup.java`)
    let mood_line = format!("Animo: {}", state.villager.mood.label_es());
    draw_info_pill(
        host,
        batch,
        &mood_line,
        rx + 10.0,
        ry + 46.0,
        state.villager.mood.color_rgb(),
    );

    // Personalidad (al pasar el cursor muestra su descripción, igual que `InteractScreen.java:225`)
    let pers_rect = [rx + 10.0, ry + 63.0, 140.0, 15.0];
    let pers_line = if point_in_rect(mouse, pers_rect) {
        state.villager.personality.description_es().to_owned()
    } else {
        format!("Personalidad: {}", state.villager.personality.label_es())
    };
    draw_info_pill(host, batch, &pers_line, rx + 10.0, ry + 63.0, 0xFFFFFF);

    // Rasgos (si tiene)
    if !state.villager.traits.is_empty() {
        let traits_str = state
            .villager
            .traits
            .iter()
            .map(|t| t.label_es())
            .collect::<Vec<_>>()
            .join(", ");
        draw_info_pill(
            host,
            batch,
            &format!("Rasgos: {traits_str}"),
            rx + 10.0,
            ry + 80.0,
            0xD0D8F0,
        );
    }

    // 2. Íconos pixel-art originales de `textures/gui/mca_icons.png` (`InteractScreen.drawIcons`)
    let heart_key = if state.player_hearts < 0 {
        "blackHeart"
    } else if state.player_hearts >= 100 {
        "goldHeart"
    } else {
        "redHeart"
    };
    let heart_rect = draw_mca_icon(host, batch, heart_key, 0xE24E78);

    let marriage_key = state.relationship.icon_key();
    let marriage_rect = draw_mca_icon(host, batch, marriage_key, 0xF2C14E);

    let genes_rect = draw_mca_icon(host, batch, "genes", 0x56B8D6);

    let analysis_rect = if state.last_analysis.is_some() {
        Some(draw_mca_icon(host, batch, "analysis", 0x7FD67F))
    } else {
        None
    };

    // En modo regalo mostramos también el ítem sostenido junto a los íconos
    if state.in_gift_mode
        && let Some(ref item_id) = state.held_item
    {
        let _ = host.item(batch, item_id, [rx + 80.0, ry + 124.0], 20.0);
    }

    // 3. Botones dinámicos a la derecha (`main.json` / `interact.json`)
    let buttons = build_buttons(screen.rect, state);
    for btn in &buttons {
        draw_vanilla_button(host, batch, btn, mouse);
    }

    // 4. Cuadro de diálogo interactivo centrado (`InteractScreen.java:311-338`)
    if state.page == ScreenPage::Dialogue
        && let Some(ref prompt) = state.dialogue
    {
        let q_lines = if prompt.silent && prompt.question_text.is_empty() {
            Vec::new()
        } else {
            wrap_lines(host, &prompt.question_text, 176.0, 4)
        };
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let box_top = cy - 52.0 - 11.0 * (q_lines.len() as f32);
        let box_bottom = cy - 26.0 + 12.0 * (prompt.answers.len() as f32);
        let box_w = 196.0;
        let box_x = cx - box_w * 0.5;
        host.fill(batch, [box_x, box_top, box_w, (box_bottom - box_top).max(40.0)], 0x8800_0000);

        for (idx, line) in q_lines.iter().enumerate() {
            let lw = host.text_width(line);
            let ly = box_top + 6.0 + (idx as f32) * 11.0;
            host.text(batch, line, [cx - lw * 0.5, ly], 0xFFFFFF, true);
        }

        // Separador horizontal (`InteractScreen.java:326`)
        let sep_y = cy - 42.0;
        host.fill(batch, [cx - 82.0, sep_y, 164.0, 1.0], 0xAAFF_FFFF);

        // Respuestas clicables (`hover ? 0xD7D784 : 0xFFFFFF`)
        let mut ay = cy - 35.0;
        for (_ans_id, label) in &prompt.answers {
            let ans_rect = [cx - 94.0, ay - 2.0, 188.0, 12.0];
            let hover = point_in_rect(mouse, ans_rect);
            let lw = host.text_width(label);
            let color = if hover { 0xD7D784 } else { 0xDCDCDC };
            host.text(batch, label, [cx - lw * 0.5, ay], color, true);
            ay += 12.0;
        }
    } else if let Some(ref speech) = state.last_speech {
        // Subtítulo en la parte inferior con la última respuesta del aldeano (sin tapar al aldeano)
        let lines = wrap_lines(host, speech, (rw - 80.0).clamp(180.0, 340.0), 3);
        let box_w = lines
            .iter()
            .map(|l| host.text_width(l))
            .fold(140.0_f32, f32::max)
            + 20.0;
        let box_h = 12.0 + (lines.len() as f32) * 11.0;
        let bx = rx + (rw - box_w) * 0.5;
        let by = ry + rh - box_h - 14.0;
        host.fill(batch, [bx, by, box_w, box_h], 0x9900_0000);
        for (i, line) in lines.iter().enumerate() {
            let lw = host.text_width(line);
            host.text(
                batch,
                line,
                [rx + (rw - lw) * 0.5, by + 6.0 + (i as f32) * 11.0],
                0xFFFFFF,
                true,
            );
        }
    }

    // 5. Tooltips vanilla al pasar el cursor sobre cada ícono (`InteractScreen.java:253-309`)
    if point_in_rect(mouse, heart_rect) {
        let delta_txt = match state.last_delta {
            Some((d, _)) if d > 0 => format!("{} corazones (+{d})", state.player_hearts),
            Some((d, _)) if d < 0 => format!("{} corazones ({d})", state.player_hearts),
            _ => format!("{} corazones", state.player_hearts),
        };
        host.gui_tooltip(batch, &[Text::literal(delta_txt)], mouse);
    } else if point_in_rect(mouse, marriage_rect) {
        let label = state.relationship.label_es(state.spouse_name.as_deref());
        host.gui_tooltip(batch, &[Text::literal(label)], mouse);
    } else if point_in_rect(mouse, genes_rect) {
        let g = &state.villager.genetics;
        let lines = vec![
            Text::literal("Genes"),
            Text::literal(format!("Tamano: {:.0}%", g.size * 100.0)),
            Text::literal(format!("Complexion: {:.0}%", g.width * 100.0)),
            Text::literal(format!("Melanina (piel): {:.0}%", g.melanin * 100.0)),
            Text::literal(format!("Hemoglobina: {:.0}%", g.hemoglobin * 100.0)),
            Text::literal(format!("Eumelanina (pelo): {:.0}%", g.eumelanin * 100.0)),
            Text::literal(format!("Feomelanina: {:.0}%", g.pheomelanin * 100.0)),
        ];
        host.gui_tooltip(batch, &lines, mouse);
    } else if let Some(a_rect) = analysis_rect
        && point_in_rect(mouse, a_rect)
        && let Some(ref analysis) = state.last_analysis
    {
        let mut lines = vec![Text::literal("Ultimo analisis de interaccion:")];
        for (k, v) in &analysis.summands {
            let sign = if *v > 0 { "+" } else { "" };
            lines.push(Text::literal(format!(
                "{}: {sign}{v}",
                Analysis::label_es(k)
            )));
        }
        lines.push(Text::literal(format!("Total: {:+}", analysis.total())));
        host.gui_tooltip(batch, &lines, mouse);
    }
}

/// Procesa clics del ratón en `InteractScreen` (izquierdo para botones/respuestas, derecho para modo regalo).
pub fn handle_click(
    screen: &NativeScreenView<'_>,
    state: &mut InteractUiState,
    button: i32,
) -> Option<PendingClientAction> {
    let mouse = screen.mouse;

    // Clic derecho en Modo Regalo (`InteractScreen.java:127`)
    if state.in_gift_mode && button == 1 {
        return Some(PendingClientAction::Send(ClientToServer::VillagerCommand {
            entity_id: state.entity_id,
            command: "gift".to_owned(),
        }));
    }

    if button != 0 {
        return None;
    }

    // 1. Comprobar botones de la columna derecha
    let buttons = build_buttons(screen.rect, state);
    for btn in buttons {
        if btn.active && point_in_rect(mouse, btn.rect) {
            match btn.id {
                "talk" => {
                    state.in_gift_mode = false;
                    state.page = ScreenPage::Dialogue;
                    return Some(PendingClientAction::Send(ClientToServer::DialogueInit {
                        entity_id: state.entity_id,
                    }));
                }
                "interact" => {
                    state.in_gift_mode = false;
                    state.dialogue = None;
                    state.page = ScreenPage::Interact;
                    return None;
                }
                "back" => {
                    if state.in_gift_mode {
                        state.in_gift_mode = false;
                    } else {
                        state.dialogue = None;
                        state.page = ScreenPage::Main;
                    }
                    return None;
                }
                "gift" => {
                    state.in_gift_mode = true;
                    return None;
                }
                "trade" => {
                    return Some(PendingClientAction::Send(ClientToServer::VillagerCommand {
                        entity_id: state.entity_id,
                        command: "trade".to_owned(),
                    }));
                }
                "close" => {
                    return Some(PendingClientAction::CloseScreen);
                }
                _ => {}
            }
        }
    }

    // 2. Comprobar respuestas del diálogo centrado (`InteractScreen.java:120-124`)
    if state.page == ScreenPage::Dialogue
        && let Some(ref prompt) = state.dialogue
    {
        let [rx, ry, rw, rh] = screen.rect;
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let mut ay = cy - 35.0;
        for (ans_id, _) in &prompt.answers {
            let ans_rect = [cx - 94.0, ay - 2.0, 188.0, 12.0];
            if point_in_rect(mouse, ans_rect) {
                return Some(PendingClientAction::Send(ClientToServer::DialogueAnswer {
                    entity_id: state.entity_id,
                    question_id: prompt.question_id.clone(),
                    answer_id: ans_id.clone(),
                }));
            }
            ay += 12.0;
        }
    }

    None
}

/// Procesa teclas en `InteractScreen` usando los nombres reales de `keybinds::key_name`
/// (`key.keyboard.escape`, `key.keyboard.e`, `key.keyboard.enter`, `key.keyboard.keypad.enter`).
pub fn handle_key(state: &mut InteractUiState, key: &str, repeat: bool) -> KeyResult {
    let k = key.to_ascii_lowercase();
    let is_escape = k == "key.keyboard.escape" || k == "escape";
    let is_e = k == "key.keyboard.e" || k == "e";
    let is_enter = k == "key.keyboard.enter"
        || k == "key.keyboard.keypad.enter"
        || k == "enter"
        || k == "numpadenter";

    if is_escape {
        if state.in_gift_mode {
            state.in_gift_mode = false;
            return KeyResult::Consume(None);
        }
        // Dejar pasar Escape a Horizon para que `close_mod_screen()` cierre la pantalla al instante.
        return KeyResult::PassThrough;
    }
    if is_e && !state.in_gift_mode {
        return KeyResult::Consume(Some(PendingClientAction::CloseScreen));
    }
    if state.in_gift_mode && !repeat && is_enter {
        return KeyResult::Consume(Some(PendingClientAction::Send(
            ClientToServer::VillagerCommand {
                entity_id: state.entity_id,
                command: "gift".to_owned(),
            },
        )));
    }
    KeyResult::Consume(None)
}
