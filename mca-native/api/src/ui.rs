//! Pantalla nativa fiel 1:1 a `InteractScreen.java` + `AbstractDynamicScreen.java`
//! de MCA Reborn 8.2.3+26.3 (Fase 5: Familia, Árbol genealógico y MoveState):
//! - Sin fondo opaco central: el aldeano 3D permanece totalmente visible frente al jugador.
//! - Esquina superior izquierda: popups de información + íconos originales de `mca:gui/mca_icons`
//!   (`icons.json`, escala 1.5x): corazón, estado civil, padres, genes y último análisis.
//! - Columna derecha (`x = width - 90`): botones vanilla (`gui/sprites/widget/button*`):
//!   - `Main`: `Hablar`, `Interactuar`, `Comerciar` (si tiene oficio), `Árbol familiar`, `Cerrar`.
//!   - `Interact`: `<`, `Regalar`, `Seguir`/`Libre`, `Quedarse`/`Libre`, `Procrear` (si casados), `Comerciar`, `Cerrar`.
//!   - `FamilyTree`: vista clara de Padres → Aldeano + Cónyuge → Hijos y Hermanos.

use horizon_client::mod_api::{Host, HudBatch, NativeScreenView, Text};
use mca_core::{ClientToServer, TrackedVillagerEntry};
use mca_core::books::{BookTheme, BookViewData};
use mca_core::catalog::SpecialTradeOffer;
use mca_core::chores::Chore;
use mca_core::family::{FamilyTreeSummary, MoveState};
use mca_core::interaction::{Analysis, DialoguePromptData};
use mca_core::village::{BlueprintSummary, Rank};
use mca_core::villager::{AgeStage, Gender, RelationshipState, VillagerData};

/// Identificador propietario de la pantalla modal en Horizon (`host.mod_screen_open`).
pub const MOD_SCREEN_ID: &str = "mca";
/// Sprite empaquetado automáticamente por Horizon desde `assets/mca/textures/gui/mca_icons.png`.
pub const MCA_ICONS_SPRITE: &str = "mca:gui/mca_icons";
/// Escala de íconos exacta de `AbstractDynamicScreen.iconScale = 1.5f`.
const ICON_SCALE: f32 = 1.5;

/// Resultado del manejo de teclado en `InteractScreen`.
pub enum KeyResult {
    PassThrough,
    Consume(Option<PendingClientAction>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenPage {
    Main,
    Interact,
    Chores,
    Editor,
    Dialogue,
    FamilyTree,
    Blueprint,
    Destiny,
    Book,
    Tracker,
    SpecialTrade,
}

/// Estado para `ExtendedBookScreen` (`OpenBook`).
#[derive(Clone, Debug)]
pub struct BookUiState {
    pub data: BookViewData,
    pub page_index: usize,
}

/// Estado para `VillagerTracker` (`mode = "tracker"`) y `WhistleScreen` (`mode = "whistle"`).
#[derive(Clone, Debug)]
pub struct TrackerUiState {
    pub mode: String,
    pub entries: Vec<TrackedVillagerEntry>,
    pub page_index: usize,
}

/// Estado para la tienda oficial de Cultistas y Aventureros (`OpenSpecialTrades`).
#[derive(Clone, Debug)]
pub struct SpecialTradeUiState {
    pub entity_id: u32,
    pub villager_name: String,
    pub profession_label: String,
    pub offers: Vec<SpecialTradeOffer>,
    pub page_index: usize,
}

/// Estado para `DestinyScreen` (`OpenDestiny`).
#[derive(Clone, Debug)]
pub struct DestinyUiState {
    pub player_name: String,
    pub gender: Gender,
    pub village_name: Option<String>,
}

/// Estado en cliente de `InteractScreen` y `BlueprintScreen`.
#[derive(Clone, Debug)]
pub struct InteractUiState {
    pub entity_id: u32,
    pub villager: VillagerData,
    pub player_hearts: i32,
    pub relationship: RelationshipState,
    pub spouse_name: Option<String>,
    pub father_name: Option<String>,
    pub mother_name: Option<String>,
    pub can_trade: bool,
    pub move_state: MoveState,
    pub chore: Chore,
    pub is_guard: bool,
    pub held_item: Option<String>,
    pub page: ScreenPage,
    pub in_gift_mode: bool,
    pub dialogue: Option<DialoguePromptData>,
    pub family_tree: Option<FamilyTreeSummary>,
    pub blueprint: Option<BlueprintSummary>,
    pub blueprint_tab: u8,
    pub destiny: Option<DestinyUiState>,
    pub book: Option<BookUiState>,
    pub tracker: Option<TrackerUiState>,
    pub special_trade: Option<SpecialTradeUiState>,
    pub editor_full: bool,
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
        "parents" => GuiIcon { u: 32.0, v: 0.0, x: 20.0, y: 170.0 },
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
    let [rx, ry, rw, rh] = screen_rect;
    let bw = 88.0;
    let right_x = rx + rw - (bw + 6.0);
    // Dejar margen superior para no solaparse con el botón táctil "Back" de Starling Android.
    let top_y = ry + if rh >= 220.0 { 28.0 } else { 18.0 };
    let mut out = Vec::new();

    match state.page {
        ScreenPage::Main => {
            let mut row = 0.0;
            out.push(McaButtonRect {
                id: "talk",
                label: "Hablar",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: true,
            });
            row += 1.0;
            out.push(McaButtonRect {
                id: "interact",
                label: "Interactuar",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: true,
            });
            row += 1.0;
            out.push(McaButtonRect {
                id: "chores",
                label: "Tareas",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: true,
            });
            row += 1.0;
            out.push(McaButtonRect {
                id: "inventory",
                label: "Inventario",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: true,
            });
            row += 1.0;
            if state.can_trade {
                out.push(McaButtonRect {
                    id: "trade",
                    label: "Comerciar",
                    rect: [right_x, top_y + row * 22.0, bw, 20.0],
                    active: true,
                });
                row += 1.0;
            }
            out.push(McaButtonRect {
                id: "familyTree",
                label: "Arbol familiar",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: true,
            });
            row += 1.0;
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y + row * 22.0 + 6.0, bw, 20.0],
                active: true,
            });
        }
        ScreenPage::Interact => {
            out.push(McaButtonRect {
                id: "back",
                label: "<",
                rect: [right_x - 23.0, top_y, 20.0, 20.0],
                active: true,
            });
            let mut row = 0.0;
            out.push(McaButtonRect {
                id: "gift",
                label: "Regalar",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: !state.in_gift_mode,
            });
            row += 1.0;
            if state.move_state == MoveState::Follow {
                out.push(McaButtonRect {
                    id: "move",
                    label: "Moverse libre",
                    rect: [right_x, top_y + row * 22.0, bw, 20.0],
                    active: !state.in_gift_mode,
                });
            } else {
                out.push(McaButtonRect {
                    id: "follow",
                    label: "Seguir",
                    rect: [right_x, top_y + row * 22.0, bw, 20.0],
                    active: !state.in_gift_mode,
                });
            }
            row += 1.0;
            if state.move_state == MoveState::Stay {
                out.push(McaButtonRect {
                    id: "move",
                    label: "Moverse libre",
                    rect: [right_x, top_y + row * 22.0, bw, 20.0],
                    active: !state.in_gift_mode,
                });
            } else {
                out.push(McaButtonRect {
                    id: "stay",
                    label: "Quedarse",
                    rect: [right_x, top_y + row * 22.0, bw, 20.0],
                    active: !state.in_gift_mode,
                });
            }
            row += 1.0;
            out.push(McaButtonRect {
                id: "guard",
                label: if state.is_guard { "Guardia: SI" } else { "Guardia: NO" },
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: !state.in_gift_mode,
            });
            row += 1.0;
            out.push(McaButtonRect {
                id: "editor",
                label: "Peinar / Ropa",
                rect: [right_x, top_y + row * 22.0, bw, 20.0],
                active: !state.in_gift_mode,
            });
            row += 1.0;
            if state.relationship == RelationshipState::MarriedToPlayer {
                out.push(McaButtonRect {
                    id: "procreate",
                    label: "Procrear",
                    rect: [right_x, top_y + row * 22.0, bw, 20.0],
                    active: !state.in_gift_mode,
                });
                row += 1.0;
            }
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y + row * 22.0 + 6.0, bw, 20.0],
                active: true,
            });
        }
        ScreenPage::Chores => {
            out.push(McaButtonRect {
                id: "back",
                label: "<",
                rect: [right_x - 23.0, top_y, 20.0, 20.0],
                active: true,
            });
            let chore_btns = [
                ("chore.harvest", "Cosechar"),
                ("chore.chop", "Talar madera"),
                ("chore.hunt", "Cazar"),
                ("chore.fish", "Pescar"),
                ("chore.prospect", "Prospectar"),
                ("chore.none", "Detener tarea"),
                ("inventory", "Inventario"),
            ];
            for (idx, &(id, label)) in chore_btns.iter().enumerate() {
                out.push(McaButtonRect {
                    id,
                    label,
                    rect: [right_x, top_y + (idx as f32) * 22.0, bw, 20.0],
                    active: true,
                });
            }
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y + (chore_btns.len() as f32) * 22.0 + 6.0, bw, 20.0],
                active: true,
            });
        }
        ScreenPage::Editor => {
            out.push(McaButtonRect {
                id: "back",
                label: "<",
                rect: [right_x - 23.0, top_y, 20.0, 20.0],
                active: true,
            });
            let basic_btns: &[(&str, &str)] = &[
                ("edit.hair_next", "Cambiar pelo"),
                ("edit.hair_color", "Tinte de pelo"),
                ("edit.clothing_next", "Cambiar ropa"),
                ("edit.eye_next", "Estilo de ojos"),
            ];
            for (idx, &(id, label)) in basic_btns.iter().enumerate() {
                out.push(McaButtonRect {
                    id,
                    label,
                    rect: [right_x, top_y + (idx as f32) * 22.0, bw, 20.0],
                    active: true,
                });
            }
            if state.editor_full {
                let left_col_x = right_x - bw - 6.0;
                let extra_btns: &[(&str, &str)] = &[
                    ("edit.gender", "Cambiar genero"),
                    ("edit.personality", "Personalidad"),
                    ("edit.age", "Cambiar edad"),
                    ("edit.profession", "Profesion"),
                    ("edit.randomize", "Aleatorizar"),
                    ("inventory", "Inventario"),
                ];
                for (idx, &(id, label)) in extra_btns.iter().enumerate() {
                    out.push(McaButtonRect {
                        id,
                        label,
                        rect: [left_col_x, top_y + 24.0 + (idx as f32) * 22.0, bw, 20.0],
                        active: true,
                    });
                }
            }
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [
                    right_x,
                    top_y + (basic_btns.len() as f32) * 22.0 + 6.0,
                    bw,
                    20.0,
                ],
                active: true,
            });
        }
        ScreenPage::Dialogue | ScreenPage::FamilyTree => {
            out.push(McaButtonRect {
                id: "back",
                label: "<",
                rect: [right_x - 23.0, top_y, 20.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [right_x, top_y, bw, 20.0],
                active: true,
            });
        }
        ScreenPage::Blueprint => {
            let cx = rx + rw * 0.5;
            let cy = ry + rh * 0.5;
            let panel_w = 276.0;
            let panel_h = 184.0;
            let bx = (cx - panel_w * 0.5).floor();
            let by = (cy - panel_h * 0.5).floor();

            let tabs = [
                ("bp.tab.0", "Resumen"),
                ("bp.tab.1", "Edificios"),
                ("bp.tab.2", "Rangos"),
                ("bp.tab.3", "Residentes"),
            ];
            let tab_w = 66.0;
            for (i, &(id, label)) in tabs.iter().enumerate() {
                out.push(McaButtonRect {
                    id,
                    label,
                    rect: [bx + 6.0 + (i as f32) * (tab_w + 2.0), by + 22.0, tab_w, 18.0],
                    active: state.blueprint_tab != i as u8,
                });
            }

            let can_tax = state
                .blueprint
                .as_ref()
                .is_some_and(|b| b.rank.is_at_least(Rank::Merchant));
            let actions = [
                ("bp.scan", "Escanear aqui", true),
                ("bp.tax_down", "Impuesto -10%", can_tax),
                ("bp.tax_up", "Impuesto +10%", can_tax),
                ("bp.collect", "Cobrar", true),
                ("close", "Cerrar", true),
            ];
            for (i, &(id, label, active)) in actions.iter().enumerate() {
                out.push(McaButtonRect {
                    id,
                    label,
                    rect: [right_x, top_y + (i as f32) * 22.0, bw, 20.0],
                    active,
                });
            }
        }
        ScreenPage::Destiny => {
            let cx = rx + rw * 0.5;
            let cy = ry + rh * 0.5;
            let bw_d = 180.0;
            let bx = (cx - bw_d * 0.5).floor();
            let gender_lbl = match state.destiny.as_ref().map(|d| d.gender) {
                Some(Gender::Female) => "Genero: Mujer (clic para cambiar)",
                _ => "Genero: Hombre (clic para cambiar)",
            };
            let has_village = state
                .destiny
                .as_ref()
                .and_then(|d| d.village_name.as_ref())
                .is_some();
            let btns = [
                ("destiny.gender", gender_lbl, cy - 34.0, true),
                ("destiny.village", "Empezar en la aldea", cy - 6.0, has_village),
                ("destiny.somewhere", "Quedarse aqui (En algun lugar)", cy + 18.0, true),
                ("destiny.cabin", "Explorador (+equipo inicial)", cy + 42.0, true),
                ("close", "Decidir mas tarde", cy + 70.0, true),
            ];
            for (id, label, y, active) in btns {
                out.push(McaButtonRect {
                    id,
                    label,
                    rect: [bx, y, bw_d, 20.0],
                    active,
                });
            }
        }
        ScreenPage::Book => {
            let cx = rx + rw * 0.5;
            let cy = ry + rh * 0.5;
            let panel_w = 236.0;
            let panel_h = 186.0;
            let bx = (cx - panel_w * 0.5).floor();
            let by = (cy - panel_h * 0.5).floor();
            let btn_y = by + panel_h + 6.0;
            let (cur, total) = state
                .book
                .as_ref()
                .map(|b| (b.page_index, b.data.pages.len()))
                .unwrap_or((0, 1));
            out.push(McaButtonRect {
                id: "book.prev",
                label: "< Anterior",
                rect: [bx, btn_y, 74.0, 20.0],
                active: cur > 0,
            });
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [cx - 38.0, btn_y, 76.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "book.next",
                label: "Siguiente >",
                rect: [bx + panel_w - 74.0, btn_y, 74.0, 20.0],
                active: cur + 1 < total,
            });
        }
        ScreenPage::Tracker => {
            let cx = rx + rw * 0.5;
            let cy = ry + rh * 0.5;
            let panel_w = 276.0;
            let panel_h = 186.0;
            let bx = (cx - panel_w * 0.5).floor();
            let by = (cy - panel_h * 0.5).floor();
            let btn_y = by + panel_h + 6.0;
            let (cur, total_pages) = state
                .tracker
                .as_ref()
                .map(|t| (t.page_index, t.entries.len().div_ceil(6).max(1)))
                .unwrap_or((0, 1));
            out.push(McaButtonRect {
                id: "tracker.prev",
                label: "< Ant",
                rect: [bx, btn_y, 68.0, 20.0],
                active: cur > 0,
            });
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [cx - 38.0, btn_y, 76.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "tracker.next",
                label: "Sig >",
                rect: [bx + panel_w - 68.0, btn_y, 68.0, 20.0],
                active: cur + 1 < total_pages,
            });
        }
        ScreenPage::SpecialTrade => {
            let cx = rx + rw * 0.5;
            let cy = ry + rh * 0.5;
            let panel_w = 276.0;
            let panel_h = 186.0;
            let bx = (cx - panel_w * 0.5).floor();
            let by = (cy - panel_h * 0.5).floor();
            let btn_y = by + panel_h + 6.0;
            let (cur, total_pages) = state
                .special_trade
                .as_ref()
                .map(|t| (t.page_index, t.offers.len().div_ceil(6).max(1)))
                .unwrap_or((0, 1));
            out.push(McaButtonRect {
                id: "trade.prev",
                label: "< Ant",
                rect: [bx, btn_y, 68.0, 20.0],
                active: cur > 0,
            });
            out.push(McaButtonRect {
                id: "close",
                label: "Cerrar",
                rect: [cx - 38.0, btn_y, 76.0, 20.0],
                active: true,
            });
            out.push(McaButtonRect {
                id: "trade.next",
                label: "Sig >",
                rect: [bx + panel_w - 68.0, btn_y, 68.0, 20.0],
                active: cur + 1 < total_pages,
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

fn age_or_profession_label(villager: &VillagerData) -> String {
    match villager.age_stage {
        AgeStage::Baby => "Bebe".to_owned(),
        AgeStage::Toddler => "Infante".to_owned(),
        AgeStage::Child => "Nino/a".to_owned(),
        AgeStage::Teen => "Adolescente".to_owned(),
        AgeStage::Adult => villager.profession_label_es().to_owned(),
    }
}

fn wrap_paragraphs(host: &dyn Host, text: &str, max_width: f32, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_para in text.split('\n') {
        if lines.len() >= max_lines {
            break;
        }
        let para = raw_para.trim();
        if para.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in para.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            if host.text_width(&candidate) <= max_width || current.is_empty() {
                current = candidate;
            } else {
                lines.push(current);
                if lines.len() >= max_lines {
                    current = String::new();
                    break;
                }
                current = word.to_owned();
            }
        }
        if !current.is_empty() && lines.len() < max_lines {
            lines.push(current);
        }
    }
    lines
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

    // Modo independiente `ExtendedBookScreen` (`mca:book_*`)
    if state.page == ScreenPage::Book {
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 236.0;
        let panel_h = 186.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();

        let (bg, border, title_col, body_col, sub_col, shadow) = match state
            .book
            .as_ref()
            .map(|b| b.data.theme)
            .unwrap_or_default()
        {
            BookTheme::Parchment => (0xF2F3_E7C8, 0xFF8C_6D46, 0x3B2314, 0x22170F, 0x6B5038, false),
            BookTheme::Death => (0xF016_141E, 0xFF7B_6699, 0xE6D8FF, 0xF0F0F5, 0xA89EC0, true),
            BookTheme::Blueprint => (0xF012_2B52, 0xFF7E_B2FF, 0xFFFFFF, 0xE6F2FF, 0xA0C4EE, true),
            BookTheme::Cult => (0xF2E8_D9BE, 0xFF7A_1818, 0x7A0E0E, 0x5E0B0B, 0x8A2E2E, false),
        };

        host.fill(batch, [bx, by, panel_w, panel_h], bg);
        host.fill(batch, [bx, by, panel_w, 2.0], border);
        host.fill(batch, [bx, by + panel_h - 2.0, panel_w, 2.0], border);
        host.fill(batch, [bx, by, 2.0, panel_h], border);
        host.fill(batch, [bx + panel_w - 2.0, by, 2.0, panel_h], border);

        if let Some(ref bstate) = state.book {
            let total = bstate.data.pages.len().max(1);
            let idx = bstate.page_index.min(total - 1);
            let page_lbl = format!("Pagina {} / {}", idx + 1, total);
            let plw = host.text_width(&page_lbl);
            host.text(
                batch,
                &page_lbl,
                [bx + panel_w - plw - 10.0, by + 8.0],
                sub_col,
                shadow,
            );

            if idx == 0 {
                // Portada centrada (`TitlePage`)
                let title_lines = wrap_paragraphs(host, &bstate.data.title, panel_w - 28.0, 3);
                let mut ty = by + 56.0;
                for line in &title_lines {
                    let lw = host.text_width(line);
                    host.text(batch, line, [cx - lw * 0.5, ty], title_col, shadow);
                    ty += 13.0;
                }
                host.fill(batch, [cx - 64.0, ty + 6.0, 128.0, 1.0], border);
                let author_lbl = format!("por {}", bstate.data.author);
                let aw = host.text_width(&author_lbl);
                host.text(batch, &author_lbl, [cx - aw * 0.5, ty + 16.0], sub_col, shadow);

                if total > 1 {
                    let hint = "Pulsa 'Siguiente >' para leer";
                    let hw = host.text_width(hint);
                    host.text(batch, hint, [cx - hw * 0.5, by + panel_h - 20.0], sub_col, shadow);
                }
            } else if let Some(body) = bstate.data.pages.get(idx) {
                let header = wrap_lines(host, &bstate.data.title, panel_w - plw - 24.0, 1);
                if let Some(h) = header.first() {
                    host.text(batch, h, [bx + 10.0, by + 8.0], sub_col, shadow);
                }
                host.fill(batch, [bx + 10.0, by + 20.0, panel_w - 20.0, 1.0], border);

                let lines = wrap_paragraphs(host, body, panel_w - 22.0, 14);
                let mut ly = by + 26.0;
                for line in &lines {
                    if !line.is_empty() {
                        host.text(batch, line, [bx + 11.0, ly], body_col, shadow);
                    }
                    ly += 10.5;
                }
            }
        }

        let buttons = build_buttons(screen.rect, state);
        for btn in &buttons {
            draw_vanilla_button(host, batch, btn, mouse);
        }
        return;
    }

    // Modo independiente `VillagerTracker` / `WhistleScreen`
    if state.page == ScreenPage::Tracker {
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 276.0;
        let panel_h = 186.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();

        host.fill(batch, [bx, by, panel_w, panel_h], 0xE60E_131C);
        host.fill(batch, [bx, by, panel_w, 1.0], 0xCC78_A8D8);
        host.fill(batch, [bx, by + panel_h - 1.0, panel_w, 1.0], 0xCC78_A8D8);
        host.fill(batch, [bx, by, 1.0, panel_h], 0xCC78_A8D8);
        host.fill(batch, [bx + panel_w - 1.0, by, 1.0, panel_h], 0xCC78_A8D8);

        if let Some(ref tr) = state.tracker {
            let is_whistle = tr.mode == "whistle";
            let title = if is_whistle {
                "Silbato Familiar — Toca para llamar"
            } else {
                "Rastreador de Aldeanos — Toca para localizar"
            };
            let tw = host.text_width(title);
            host.text(batch, title, [cx - tw * 0.5, by + 8.0], 0xFFD966, true);

            if tr.entries.is_empty() {
                let empty = if is_whistle {
                    "No hay familiares o seguidores cargados cerca."
                } else {
                    "No hay aldeanos cargados en el area."
                };
                let ew = host.text_width(empty);
                host.text(batch, empty, [cx - ew * 0.5, cy - 4.0], 0xB8C2D8, true);
            } else {
                let start = tr.page_index * 6;
                for (i, entry) in tr.entries.iter().skip(start).take(6).enumerate() {
                    let row_rect = [bx + 8.0, by + 26.0 + (i as f32) * 24.0, panel_w - 16.0, 21.0];
                    let hover = point_in_rect(mouse, row_rect);
                    host.fill(
                        batch,
                        row_rect,
                        if hover { 0xCC2A_3C58 } else { 0xAA17_1E2B },
                    );
                    let left = format!("{} ({})", entry.name, entry.relation_es);
                    let right = format!("{}m {}", entry.distance, entry.direction_es);
                    host.text(
                        batch,
                        &left,
                        [row_rect[0] + 5.0, row_rect[1] + 3.0],
                        if hover { 0xFFFFA0 } else { 0xFFFFFF },
                        true,
                    );
                    let rw_txt = host.text_width(&right);
                    host.text(
                        batch,
                        &right,
                        [row_rect[0] + row_rect[2] - rw_txt - 5.0, row_rect[1] + 3.0],
                        0x9EE8A8,
                        true,
                    );
                    let sub = format!(
                        "{} | ({}, {}, {})",
                        entry.profession, entry.pos[0], entry.pos[1], entry.pos[2]
                    );
                    host.text(
                        batch,
                        &sub,
                        [row_rect[0] + 5.0, row_rect[1] + 12.0],
                        0x9AA6BE,
                        false,
                    );
                }
            }
        }

        let buttons = build_buttons(screen.rect, state);
        for btn in &buttons {
            draw_vanilla_button(host, batch, btn, mouse);
        }
        return;
    }

    // Modo independiente `SpecialTrade` (Cultistas y Aventureros)
    if state.page == ScreenPage::SpecialTrade {
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 276.0;
        let panel_h = 186.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();

        host.fill(batch, [bx, by, panel_w, panel_h], 0xE614_0F18);
        host.fill(batch, [bx, by, panel_w, 1.0], 0xCCB6_78D8);
        host.fill(batch, [bx, by + panel_h - 1.0, panel_w, 1.0], 0xCCB6_78D8);
        host.fill(batch, [bx, by, 1.0, panel_h], 0xCCB6_78D8);
        host.fill(batch, [bx + panel_w - 1.0, by, 1.0, panel_h], 0xCCB6_78D8);

        if let Some(ref st) = state.special_trade {
            let title = format!("Comercio: {} ({})", st.villager_name, st.profession_label);
            let tw = host.text_width(&title);
            host.text(batch, &title, [cx - tw * 0.5, by + 8.0], 0xFFD966, true);

            let start = st.page_index * 6;
            for (i, offer) in st.offers.iter().skip(start).take(6).enumerate() {
                let row_rect = [bx + 8.0, by + 26.0 + (i as f32) * 23.0, panel_w - 16.0, 20.0];
                let hover = point_in_rect(mouse, row_rect);
                host.fill(
                    batch,
                    row_rect,
                    if hover { 0xCC3B_244E } else { 0xAA1F_1628 },
                );
                let wants_lbl = format!("{}x {}", offer.wants_count, short_item_name(&offer.wants_item));
                let gives_lbl = format!("{}x {}", offer.gives_count, short_item_name(&offer.gives_item));
                let line = format!("{wants_lbl}  ->  {gives_lbl}");
                host.text(
                    batch,
                    &line,
                    [row_rect[0] + 6.0, row_rect[1] + 6.0],
                    if hover { 0xFFFFA0 } else { 0xF0E8FF },
                    true,
                );
            }
            if let Some(ref notice) = state.last_speech {
                let nw = host.text_width(notice);
                host.text(
                    batch,
                    notice,
                    [cx - nw * 0.5, by + panel_h - 14.0],
                    0x9EE8A8,
                    true,
                );
            }
        }

        let buttons = build_buttons(screen.rect, state);
        for btn in &buttons {
            draw_vanilla_button(host, batch, btn, mouse);
        }
        return;
    }

    // Modo independiente `BlueprintScreen` (`mca:blueprint`)
    if state.page == ScreenPage::Blueprint {
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 276.0;
        let panel_h = 184.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();

        host.fill(batch, [bx, by, panel_w, panel_h], 0xDD0E_121A);
        host.fill(batch, [bx, by, panel_w, 1.0], 0xCC78_92C4);
        host.fill(batch, [bx, by + panel_h - 1.0, panel_w, 1.0], 0xCC78_92C4);
        host.fill(batch, [bx, by, 1.0, panel_h], 0xCC78_92C4);
        host.fill(batch, [bx + panel_w - 1.0, by, 1.0, panel_h], 0xCC78_92C4);

        let buttons = build_buttons(screen.rect, state);
        for btn in &buttons {
            draw_vanilla_button(host, batch, btn, mouse);
        }

        if let Some(ref bp) = state.blueprint {
            let title = format!("Plano de Aldea: {}", bp.village_name);
            let tw = host.text_width(&title);
            host.text(batch, &title, [cx - tw * 0.5, by + 7.0], 0xFFD966, true);
            let body_y = by + 48.0;

            match state.blueprint_tab {
                0 => {
                    let rows = [
                        (
                            format!("Tu rango: {}  |  Reputacion: {}", bp.rank.label_es(), bp.reputation),
                            0x9EE8A8,
                        ),
                        (
                            format!(
                                "Poblacion: {} / {} camas  |  Edificios: {}",
                                bp.population,
                                bp.max_population,
                                bp.buildings.len()
                            ),
                            0xFFFFFF,
                        ),
                        (
                            format!(
                                "Centro: ({}, {}, {})",
                                bp.center[0], bp.center[1], bp.center[2]
                            ),
                            0xC8D4F0,
                        ),
                        (
                            format!(
                                "Impuestos: {}%  |  Pendientes: {} esmeraldas",
                                bp.tax_percent, bp.pending_tax_emeralds
                            ),
                            0xFFE082,
                        ),
                        (
                            format!(
                                "Almacen: {}  |  Biblioteca (x1.5): {}",
                                if bp.has_storage { "SI" } else { "NO" },
                                if bp.has_library { "SI" } else { "NO" }
                            ),
                            0xB8C4DC,
                        ),
                    ];
                    for (idx, (line, col)) in rows.iter().enumerate() {
                        host.text(batch, line, [bx + 12.0, body_y + (idx as f32) * 16.0], *col, true);
                    }
                    let tip = "Construye casas/talleres y pulsa 'Escanear aqui' para registrarlos";
                    let tip_lines = wrap_lines(host, tip, panel_w - 20.0, 2);
                    let tip_base_y = by + panel_h - 16.0 - (tip_lines.len() as f32) * 10.0;
                    for (idx, tline) in tip_lines.iter().enumerate() {
                        let tw_line = host.text_width(tline);
                        host.text(
                            batch,
                            tline,
                            [cx - tw_line * 0.5, tip_base_y + (idx as f32) * 10.0],
                            0x90A0B8,
                            false,
                        );
                    }
                }
                1 => {
                    if bp.buildings.is_empty() {
                        let empty_lines = wrap_lines(
                            host,
                            "Ningun edificio escaneado aun. Pulsa 'Escanear aqui'.",
                            panel_w - 24.0,
                            2,
                        );
                        for (idx, line) in empty_lines.iter().enumerate() {
                            host.text(
                                batch,
                                line,
                                [bx + 12.0, body_y + 8.0 + (idx as f32) * 11.0],
                                0xC8D4F0,
                                true,
                            );
                        }
                    } else {
                        for (idx, (label, pos, beds, color)) in bp.buildings.iter().take(9).enumerate() {
                            let y = body_y + (idx as f32) * 13.0;
                            host.fill(batch, [bx + 12.0, y + 1.0, 7.0, 7.0], 0xFF00_0000 | *color);
                            let line = if *beds > 0 {
                                format!("{label} ({}, {}, {}) - {beds} camas", pos[0], pos[1], pos[2])
                            } else {
                                format!("{label} ({}, {}, {})", pos[0], pos[1], pos[2])
                            };
                            host.text(batch, &line, [bx + 23.0, y], 0xFFFFFF, true);
                        }
                    }
                }
                2 => {
                    for (idx, (r_lbl, t_lbl, done)) in bp.tasks.iter().take(9).enumerate() {
                        let y = body_y + (idx as f32) * 13.0;
                        let mark = if *done { "[OK]" } else { "[ ]" };
                        let col = if *done { 0x7FE889 } else { 0xD8DCE6 };
                        let line = format!("{mark} {r_lbl}: {t_lbl}");
                        host.text(batch, &line, [bx + 12.0, y], col, true);
                    }
                }
                _ => {
                    if bp.residents.is_empty() {
                        host.text(
                            batch,
                            "Aun no hay residentes registrados en esta aldea.",
                            [bx + 12.0, body_y + 8.0],
                            0xC8D4F0,
                            true,
                        );
                    } else {
                        for (idx, (name, prof)) in bp.residents.iter().take(9).enumerate() {
                            let y = body_y + (idx as f32) * 13.0;
                            let line = format!("- {name} ({prof})");
                            host.text(batch, &line, [bx + 12.0, y], 0xFFFFFF, true);
                        }
                    }
                }
            }
        }

        if let Some(ref notice) = state.last_speech {
            let nw = host.text_width(notice);
            host.text(batch, notice, [cx - nw * 0.5, by + panel_h - 14.0], 0x9EE8A8, true);
        }
        return;
    }

    // Modo independiente `DestinyScreen` (`OpenDestiny`)
    if state.page == ScreenPage::Destiny {
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 296.0;
        let panel_h = 212.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();

        host.fill(batch, [bx, by, panel_w, panel_h], 0xE60B_0E18);
        host.fill(batch, [bx, by, panel_w, 1.0], 0xCCAA_88E8);
        host.fill(batch, [bx, by + panel_h - 1.0, panel_w, 1.0], 0xCCAA_88E8);
        host.fill(batch, [bx, by, 1.0, panel_h], 0xCCAA_88E8);
        host.fill(batch, [bx + panel_w - 1.0, by, 1.0, panel_h], 0xCCAA_88E8);

        let title = "Minecraft Comes Alive - Tu Destino";
        let tw = host.text_width(title);
        host.text(batch, title, [cx - tw * 0.5, by + 10.0], 0xFFD966, true);

        let subtitle = if let Some(ref d) = state.destiny {
            if let Some(ref vn) = d.village_name {
                format!("¿Quien eres, {}? (Aldea: {})", d.player_name, vn)
            } else {
                format!("¿Quien eres, {}? Elige tu comienzo:", d.player_name)
            }
        } else {
            "¿Quien eres? Elige tu comienzo:".to_owned()
        };
        let sw = host.text_width(&subtitle);
        host.text(batch, &subtitle, [cx - sw * 0.5, by + 26.0], 0xD8E0F8, true);

        let buttons = build_buttons(screen.rect, state);
        for btn in &buttons {
            draw_vanilla_button(host, batch, btn, mouse);
        }

        let tip = "Puedes volver a abrir esta pantalla con /mca destiny";
        let tip_w = host.text_width(tip);
        host.text(batch, tip, [cx - tip_w * 0.5, by + panel_h - 11.0], 0x90A0B8, false);
        return;
    }

    // 1. Esquina superior izquierda: popups de información del aldeano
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

    let mut status_parts = Vec::new();
    if state.is_guard {
        status_parts.push("Guardia".to_owned());
    }
    if state.chore != Chore::None {
        status_parts.push(state.chore.label_es().to_owned());
    }
    if state.move_state != MoveState::Move {
        status_parts.push(state.move_state.label_es().to_owned());
    }
    let role_line = if status_parts.is_empty() {
        age_or_profession_label(&state.villager)
    } else {
        format!(
            "{} ({})",
            age_or_profession_label(&state.villager),
            status_parts.join(", ")
        )
    };
    draw_info_pill(host, batch, &role_line, rx + 10.0, ry + 29.0, 0xE0E0E0);

    let mood_line = format!("Animo: {}", state.villager.mood.label_es());
    draw_info_pill(
        host,
        batch,
        &mood_line,
        rx + 10.0,
        ry + 46.0,
        state.villager.mood.color_rgb(),
    );

    let pers_rect = [rx + 10.0, ry + 63.0, 140.0, 15.0];
    let pers_line = if point_in_rect(mouse, pers_rect) {
        state.villager.personality.description_es().to_owned()
    } else {
        format!("Personalidad: {}", state.villager.personality.label_es())
    };
    draw_info_pill(host, batch, &pers_line, rx + 10.0, ry + 63.0, 0xFFFFFF);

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

    // 2. Íconos pixel-art originales de `mca:gui/mca_icons` (`icons.json`)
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

    let parents_rect = if state.father_name.is_some() || state.mother_name.is_some() {
        Some(draw_mca_icon(host, batch, "parents", 0xB894F2))
    } else {
        None
    };

    let analysis_rect = if state.last_analysis.is_some() {
        Some(draw_mca_icon(host, batch, "analysis", 0x7FD67F))
    } else {
        None
    };

    if state.in_gift_mode
        && let Some(ref item_id) = state.held_item
    {
        let _ = host.item(batch, item_id, [rx + 80.0, ry + 124.0], 20.0);
    }

    // 3. Botones dinámicos a la derecha
    let buttons = build_buttons(screen.rect, state);
    for btn in &buttons {
        draw_vanilla_button(host, batch, btn, mouse);
    }

    // 4. Panel central condicional (Diálogo interactivo o Árbol familiar)
    if state.page == ScreenPage::FamilyTree {
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let bw = 248.0;
        let bh = 148.0;
        let bx = (cx - bw * 0.5).floor();
        let by = (cy - bh * 0.5).floor();
        host.fill(batch, [bx, by, bw, bh], 0xCC0E_1018);
        host.fill(batch, [bx, by, bw, 1.0], 0xCC70_80B0);
        host.fill(batch, [bx, by + bh - 1.0, bw, 1.0], 0xCC70_80B0);
        host.fill(batch, [bx, by, 1.0, bh], 0xCC70_80B0);
        host.fill(batch, [bx + bw - 1.0, by, 1.0, bh], 0xCC70_80B0);

        let title = "Arbol familiar";
        let tw = host.text_width(title);
        host.text(batch, title, [cx - tw * 0.5, by + 8.0], 0xFFD966, true);
        host.fill(batch, [bx + 12.0, by + 20.0, bw - 24.0, 1.0], 0x88FF_FFFF);

        if let Some(ref tree) = state.family_tree {
            let parents_str = format!(
                "Padres: {} y {}",
                tree.father_name.as_deref().unwrap_or("Desconocido"),
                tree.mother_name.as_deref().unwrap_or("Desconocido")
            );
            let focus_str = match &tree.spouse_name {
                Some(sp) => format!("{}  ♥  {}", tree.focus_name, sp),
                None => format!("{} (Soltero/a)", tree.focus_name),
            };
            let children_str = if tree.children.is_empty() {
                "Hijos: Ninguno todavia".to_owned()
            } else {
                format!("Hijos: {}", tree.children.join(", "))
            };
            let siblings_str = if tree.siblings.is_empty() {
                "Hermanos: Ninguno".to_owned()
            } else {
                format!("Hermanos: {}", tree.siblings.join(", "))
            };

            let rows = [
                (parents_str, 0xC8D4F0),
                (focus_str, 0xFFFFFF),
                (children_str, 0x9EE8A8),
                (siblings_str, 0xB8C4DC),
            ];
            for (idx, (line, col)) in rows.iter().enumerate() {
                let lw = host.text_width(line);
                host.text(
                    batch,
                    line,
                    [cx - lw * 0.5, by + 30.0 + (idx as f32) * 20.0],
                    *col,
                    true,
                );
            }
            let tip = "Usa /mca family o el libro Arbol familiar para ver el tuyo";
            let tip_lines = wrap_lines(host, tip, bw - 20.0, 2);
            let tip_base_y = by + bh - 6.0 - (tip_lines.len() as f32) * 10.0;
            for (idx, tline) in tip_lines.iter().enumerate() {
                let tip_w = host.text_width(tline);
                host.text(
                    batch,
                    tline,
                    [cx - tip_w * 0.5, tip_base_y + (idx as f32) * 10.0],
                    0x8C96AE,
                    false,
                );
            }
        } else {
            let loading = "Cargando arbol familiar...";
            let lw = host.text_width(loading);
            host.text(batch, loading, [cx - lw * 0.5, cy - 4.0], 0xD0D8E8, true);
        }
    } else if state.page == ScreenPage::Dialogue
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
        host.fill(
            batch,
            [box_x, box_top, box_w, (box_bottom - box_top).max(40.0)],
            0x8800_0000,
        );

        for (idx, line) in q_lines.iter().enumerate() {
            let lw = host.text_width(line);
            let ly = box_top + 6.0 + (idx as f32) * 11.0;
            host.text(batch, line, [cx - lw * 0.5, ly], 0xFFFFFF, true);
        }

        let sep_y = cy - 42.0;
        host.fill(batch, [cx - 82.0, sep_y, 164.0, 1.0], 0xAAFF_FFFF);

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

    // 5. Tooltips vanilla al pasar el cursor sobre cada ícono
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
    } else if let Some(p_rect) = parents_rect
        && point_in_rect(mouse, p_rect)
    {
        let label = format!(
            "Padres: {} y {}",
            state.father_name.as_deref().unwrap_or("Desconocido"),
            state.mother_name.as_deref().unwrap_or("Desconocido")
        );
        host.gui_tooltip(batch, &[Text::literal(label)], mouse);
    } else if point_in_rect(mouse, genes_rect) {
        let g = &state.villager.genetics;
        let eg = g.eye_genotype;
        let lines = vec![
            Text::literal("Genes (1:1 MCA Reborn)"),
            Text::literal(format!("Tamano: {:.0}%", g.size * 100.0)),
            Text::literal(format!("Complexion: {:.0}%", g.width * 100.0)),
            Text::literal(format!("Melanina (piel): {:.0}%", g.melanin * 100.0)),
            Text::literal(format!("Hemoglobina: {:.0}%", g.hemoglobin * 100.0)),
            Text::literal(format!("Eumelanina (pelo): {:.0}%", g.eumelanin * 100.0)),
            Text::literal(format!("Feomelanina: {:.0}%", g.pheomelanin * 100.0)),
            Text::literal(format!(
                "Alelos ojos: P({},{}) M({},{})",
                eg.pigmentation.first, eg.pigmentation.second, eg.modifier.first, eg.modifier.second
            )),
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

pub fn handle_click(
    screen: &NativeScreenView<'_>,
    state: &mut InteractUiState,
    button: i32,
) -> Option<PendingClientAction> {
    let mouse = screen.mouse;

    if state.in_gift_mode && button == 1 {
        return Some(PendingClientAction::Send(ClientToServer::VillagerCommand {
            entity_id: state.entity_id,
            command: "gift".to_owned(),
        }));
    }

    if button != 0 {
        return None;
    }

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
                "chores" => {
                    state.in_gift_mode = false;
                    state.dialogue = None;
                    state.page = ScreenPage::Chores;
                    return None;
                }
                "editor" => {
                    state.in_gift_mode = false;
                    state.dialogue = None;
                    state.page = ScreenPage::Editor;
                    return None;
                }
                "familyTree" => {
                    state.in_gift_mode = false;
                    state.dialogue = None;
                    state.page = ScreenPage::FamilyTree;
                    return Some(PendingClientAction::Send(
                        ClientToServer::RequestFamilyTree {
                            entity_id: state.entity_id,
                        },
                    ));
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
                "follow"
                | "stay"
                | "move"
                | "procreate"
                | "trade"
                | "inventory"
                | "guard"
                | "chore.harvest"
                | "chore.chop"
                | "chore.hunt"
                | "chore.fish"
                | "chore.prospect"
                | "chore.none"
                | "edit.hair_next"
                | "edit.hair_color"
                | "edit.clothing_next"
                | "edit.eye_next"
                | "edit.gender"
                | "edit.personality"
                | "edit.age"
                | "edit.profession"
                | "edit.randomize" => {
                    return Some(PendingClientAction::Send(ClientToServer::VillagerCommand {
                        entity_id: state.entity_id,
                        command: btn.id.to_owned(),
                    }));
                }
                "bp.tab.0" => {
                    state.blueprint_tab = 0;
                    return None;
                }
                "bp.tab.1" => {
                    state.blueprint_tab = 1;
                    return None;
                }
                "bp.tab.2" => {
                    state.blueprint_tab = 2;
                    return None;
                }
                "bp.tab.3" => {
                    state.blueprint_tab = 3;
                    return None;
                }
                "bp.scan" | "bp.tax_down" | "bp.tax_up" | "bp.collect" => {
                    let act = btn.id.strip_prefix("bp.").unwrap_or("scan");
                    return Some(PendingClientAction::Send(ClientToServer::BlueprintAction {
                        action: act.to_owned(),
                    }));
                }
                "destiny.gender" => {
                    if let Some(ref mut d) = state.destiny {
                        d.gender = match d.gender {
                            Gender::Male => Gender::Female,
                            Gender::Female => Gender::Male,
                        };
                    }
                    return None;
                }
                "destiny.village" | "destiny.somewhere" | "destiny.cabin" => {
                    let dest = btn.id.strip_prefix("destiny.").unwrap_or("somewhere").to_owned();
                    let gender = state.destiny.as_ref().map(|d| d.gender).unwrap_or(Gender::Male);
                    return Some(PendingClientAction::Send(ClientToServer::SelectDestiny {
                        gender,
                        destination: dest,
                    }));
                }
                "book.prev" => {
                    if let Some(ref mut b) = state.book {
                        b.page_index = b.page_index.saturating_sub(1);
                    }
                    return None;
                }
                "book.next" => {
                    if let Some(ref mut b) = state.book
                        && b.page_index + 1 < b.data.pages.len()
                    {
                        b.page_index += 1;
                    }
                    return None;
                }
                "tracker.prev" => {
                    if let Some(ref mut t) = state.tracker {
                        t.page_index = t.page_index.saturating_sub(1);
                    }
                    return None;
                }
                "tracker.next" => {
                    if let Some(ref mut t) = state.tracker {
                        let pages = t.entries.len().div_ceil(6).max(1);
                        if t.page_index + 1 < pages {
                            t.page_index += 1;
                        }
                    }
                    return None;
                }
                "trade.prev" => {
                    if let Some(ref mut st) = state.special_trade {
                        st.page_index = st.page_index.saturating_sub(1);
                    }
                    return None;
                }
                "trade.next" => {
                    if let Some(ref mut st) = state.special_trade {
                        let pages = st.offers.len().div_ceil(6).max(1);
                        if st.page_index + 1 < pages {
                            st.page_index += 1;
                        }
                    }
                    return None;
                }
                "close" => {
                    return Some(PendingClientAction::CloseScreen);
                }
                _ => {}
            }
        }
    }

    if state.page == ScreenPage::Tracker
        && let Some(ref tr) = state.tracker
    {
        let [rx, ry, rw, rh] = screen.rect;
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 276.0;
        let panel_h = 186.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();
        let start = tr.page_index * 6;
        for (i, entry) in tr.entries.iter().skip(start).take(6).enumerate() {
            let row_rect = [bx + 8.0, by + 26.0 + (i as f32) * 24.0, panel_w - 16.0, 21.0];
            if point_in_rect(mouse, row_rect) {
                return Some(PendingClientAction::Send(ClientToServer::TrackerSelect {
                    entity_id: entry.entity_id,
                    mode: tr.mode.clone(),
                }));
            }
        }
    }

    if state.page == ScreenPage::SpecialTrade
        && let Some(ref st) = state.special_trade
    {
        let [rx, ry, rw, rh] = screen.rect;
        let cx = rx + rw * 0.5;
        let cy = ry + rh * 0.5;
        let panel_w = 276.0;
        let panel_h = 186.0;
        let bx = (cx - panel_w * 0.5).floor();
        let by = (cy - panel_h * 0.5).floor();
        let start = st.page_index * 6;
        for (i, offer) in st.offers.iter().skip(start).take(6).enumerate() {
            let row_rect = [bx + 8.0, by + 26.0 + (i as f32) * 23.0, panel_w - 16.0, 20.0];
            if point_in_rect(mouse, row_rect) {
                return Some(PendingClientAction::Send(
                    ClientToServer::ExecuteSpecialTrade {
                        entity_id: st.entity_id,
                        offer_id: offer.id.clone(),
                    },
                ));
            }
        }
    }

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
        return KeyResult::PassThrough;
    }
    if state.page == ScreenPage::Book {
        if !repeat && (k == "key.keyboard.left" || k == "left") {
            if let Some(ref mut b) = state.book {
                b.page_index = b.page_index.saturating_sub(1);
            }
            return KeyResult::Consume(None);
        }
        if !repeat && (k == "key.keyboard.right" || k == "right") {
            if let Some(ref mut b) = state.book
                && b.page_index + 1 < b.data.pages.len()
            {
                b.page_index += 1;
            }
            return KeyResult::Consume(None);
        }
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
