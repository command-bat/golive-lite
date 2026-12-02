//! Atalhos globais de teclado (`mod_atalhos`) alinhados a `lib/keyboardShortcuts.ts`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{vec2, Align, Layout, RichText, Rounding, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::config::HotkeyBinding;
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD,
    EMERALD_BRIGHT, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    ToggleDeafen,
    ToggleMute,
    PushToTalk,
    ToggleScreenShare,
    ToggleCamera,
    ToggleMusicPlay,
    NextMusic,
    PreviousMusic,
    ClipTile,
    ToggleRecordTile,
    ScreenPenDraw,
    ScreenPenShow,
    ScreenPenViewers,
}

impl ShortcutAction {
    pub fn key(self) -> &'static str {
        match self {
            Self::ToggleDeafen => "toggleDeafen",
            Self::ToggleMute => "toggleMute",
            Self::PushToTalk => "pushToTalk",
            Self::ToggleScreenShare => "toggleScreenShare",
            Self::ToggleCamera => "toggleCamera",
            Self::ToggleMusicPlay => "toggleMusicPlay",
            Self::NextMusic => "nextMusic",
            Self::PreviousMusic => "previousMusic",
            Self::ClipTile => "clipTile",
            Self::ToggleRecordTile => "toggleRecordTile",
            Self::ScreenPenDraw => "screenPenDraw",
            Self::ScreenPenShow => "screenPenShow",
            Self::ScreenPenViewers => "screenPenViewers",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleDeafen => "Ouvir / Parar de ouvir (Deafen)",
            Self::ToggleMute => "Falar / Mutar microfone",
            Self::PushToTalk => "Apertar para falar (Push-to-Talk)",
            Self::ToggleScreenShare => "Iniciar / Encerrar transmissão de tela",
            Self::ToggleCamera => "Ligar / Desligar câmera",
            Self::ToggleMusicPlay => "Pausar / Tocar música",
            Self::NextMusic => "Próxima música",
            Self::PreviousMusic => "Música anterior",
            Self::ClipTile => "Salvar clipe (30s)",
            Self::ToggleRecordTile => "Iniciar / Parar gravação",
            Self::ScreenPenDraw => "Caneta na tela: desenhar",
            Self::ScreenPenShow => "Caneta na tela: mostrar/ocultar",
            Self::ScreenPenViewers => "Caneta na tela: mostrar para espectadores",
        }
    }

    pub const ALL: &'static [ShortcutAction] = &[
        Self::ToggleMute,
        Self::ToggleDeafen,
        Self::PushToTalk,
        Self::ToggleScreenShare,
        Self::ToggleCamera,
        Self::ClipTile,
        Self::ToggleRecordTile,
        Self::ToggleMusicPlay,
        Self::NextMusic,
        Self::PreviousMusic,
        Self::ScreenPenDraw,
        Self::ScreenPenShow,
        Self::ScreenPenViewers,
    ];
}

pub struct ShortcutsModState {
    pub open: bool,
    pub capturing_key: Option<&'static str>,
    pub quick_bind_action: Option<(ShortcutAction, egui::Pos2)>,
    prev_down: HashMap<&'static str, bool>,
    last_poll: Instant,
}

impl ShortcutsModState {
    pub fn new() -> Self {
        Self {
            open: false,
            capturing_key: None,
            quick_bind_action: None,
            prev_down: HashMap::new(),
            last_poll: Instant::now() - Duration::from_secs(1),
        }
    }

    #[cfg(target_os = "windows")]
    fn is_combo_down(b: &HotkeyBinding) -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        if b.vk <= 0 {
            return false;
        }
        unsafe {
            let main_down = (GetAsyncKeyState(b.vk) as u16 & 0x8000) != 0;
            if !main_down {
                return false;
            }
            if b.ctrl && b.vk != 0x11 && (GetAsyncKeyState(0x11) as u16 & 0x8000) == 0 {
                return false;
            }
            if b.alt && b.vk != 0x12 && (GetAsyncKeyState(0x12) as u16 & 0x8000) == 0 {
                return false;
            }
            if b.shift && b.vk != 0x10 && (GetAsyncKeyState(0x10) as u16 & 0x8000) == 0 {
                return false;
            }
            true
        }
    }

    #[cfg(not(target_os = "windows"))]
    fn is_combo_down(_b: &HotkeyBinding) -> bool {
        false
    }

    #[cfg(target_os = "windows")]
    fn capture_pressed_vk() -> Option<HotkeyBinding> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        unsafe {
            let ctrl = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0;
            let alt = (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0;
            let shift = (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0;
            if (GetAsyncKeyState(0x1B) as u16 & 0x8000) != 0 {
                return Some(HotkeyBinding::default()); // Esc limpa
            }
            // Mouse X1, X2, Meio e teclas comuns
            let candidates: &[i32] = &[
                0x04, 0x05, 0x06, 0x08, 0x09, 0x14, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26,
                0x27, 0x28, 0x2D, 0x2E, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
                0x39, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C,
                0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
                0x5A, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B,
                0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE,
            ];
            for &vk in candidates {
                if (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 {
                    return Some(HotkeyBinding { ctrl, alt, shift, vk });
                }
            }
        }
        None
    }

    #[cfg(not(target_os = "windows"))]
    fn capture_pressed_vk() -> Option<HotkeyBinding> {
        None
    }
}

pub fn poll_hotkeys(app: &mut GoLiveLiteApp, ctx: &egui::Context) -> Vec<ShortcutAction> {
    if !app.has_modification(crate::config::MOD_ATALHOS) {
        return Vec::new();
    }
    let has_any_binding = app
        .config
        .shortcuts
        .values()
        .any(|b| !b.is_empty());
    let modal_capturing = app
        .shortcuts_mod
        .as_ref()
        .is_some_and(|s| (s.open || s.quick_bind_action.is_some()) && s.capturing_key.is_some());

    if app.current_room.is_none() && !modal_capturing {
        return Vec::new();
    }
    if !has_any_binding && !modal_capturing {
        return Vec::new();
    }

    // Só repinta periódicamente se houver atalhos ativos na sala ou captura aberta (0 FPS quando inativo).
    ctx.request_repaint_after(Duration::from_millis(33));

    let Some(ref mut st) = app.shortcuts_mod else {
        return Vec::new();
    };
    if st.capturing_key.is_some() {
        return Vec::new();
    }
    if st.last_poll.elapsed() < Duration::from_millis(28) {
        return Vec::new();
    }
    st.last_poll = Instant::now();

    let mut fired = Vec::new();
    for &action in ShortcutAction::ALL {
        if action == ShortcutAction::PushToTalk {
            continue; // PTT é lido continuamente pelo loop de áudio em MicCapture
        }
        let key = action.key();
        let down = app
            .config
            .shortcuts
            .get(key)
            .is_some_and(ShortcutsModState::is_combo_down);
        let was_down = st.prev_down.insert(key, down).unwrap_or(false);
        if down && !was_down {
            fired.push(action);
        }
    }
    fired
}

pub fn render_shortcuts_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_ATALHOS) {
        app.shortcuts_mod = None;
        return;
    }
    let is_open = app.shortcuts_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    if let Some(ref mut st) = app.shortcuts_mod {
        if let Some(target_key) = st.capturing_key {
            ctx.request_repaint_after(Duration::from_millis(33));
            if let Some(binding) = ShortcutsModState::capture_pressed_vk() {
                if binding.is_empty() {
                    app.config.shortcuts.remove(target_key);
                } else {
                    if target_key == ShortcutAction::PushToTalk.key() {
                        app.config.push_to_talk_vk = binding.vk;
                        app.mic.state.ptt_vk.store(binding.vk as u32, std::sync::atomic::Ordering::Relaxed);
                    }
                    app.config.shortcuts.insert(target_key.to_string(), binding);
                }
                app.config.save();
                st.capturing_key = None;
            }
        }
    }

    let mut open = true;
    centered_movable_window(
        "Atalhos globais de teclado",
        "golive_shortcuts_modal",
        ctx,
        Vec2::new(540.0, 480.0),
    )
    .open(&mut open)
    .resizable(true)
    .default_size(Vec2::new(540.0, 480.0))
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(16.0)),
    )
    .show(ctx, |ui| {
        let Some(ref mut st) = app.shortcuts_mod else {
            return;
        };
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(
            RichText::new("Funcionam mesmo com outro jogo ou janela em tela cheia (sem bloquear a tecla no jogo). Pressione Esc para limpar.")
                .size(12.0)
                .color(TEXT_SECONDARY),
        );
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("shortcuts_scroll")
            .max_height(350.0)
            .show(ui, |ui| {
                for &action in ShortcutAction::ALL {
                    let k = action.key();
                    let is_cap = st.capturing_key == Some(k);
                    let cur_label = if action == ShortcutAction::PushToTalk
                        && !app.config.shortcuts.contains_key(k)
                    {
                        crate::config::vk_name(app.config.push_to_talk_vk).to_string()
                    } else {
                        app.config
                            .shortcuts
                            .get(k)
                            .map(|b| b.display_label())
                            .unwrap_or_else(|| "Nenhum".to_string())
                    };
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, if is_cap { EMERALD } else { BORDER_SUBTLE }))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(action.label()).size(12.5).semibold().color(TEXT_PRIMARY));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if app.config.shortcuts.contains_key(k) && ui.small_button("Limpar").clicked() {
                                        app.config.shortcuts.remove(k);
                                        app.config.save();
                                    }
                                    let btn_txt = if is_cap {
                                        "Pressione uma tecla...".to_string()
                                    } else {
                                        cur_label
                                    };
                                    let btn = egui::Button::new(
                                        RichText::new(btn_txt)
                                            .size(11.5)
                                            .color(if is_cap { EMERALD_BRIGHT } else { TEXT_PRIMARY }),
                                    )
                                    .min_size(vec2(130.0, 24.0));
                                    if ui.add(btn).clicked() {
                                        st.capturing_key = if is_cap { None } else { Some(k) };
                                    }
                                });
                            });
                        });
                }
            });

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Limpar todos").clicked() {
                app.config.shortcuts.clear();
                app.config.save();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Fechar").clicked() {
                    st.open = false;
                }
            });
            let _ = (RED, TEXT_MUTED);
        });
    });

    if let Some(ref mut st) = app.shortcuts_mod {
        if !open {
            st.open = false;
            st.capturing_key = None;
        }
    }
}

pub fn render_quick_bind_popover(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_ATALHOS) {
        return;
    }
    let Some((action, anchor_pos)) = app.shortcuts_mod.as_ref().and_then(|s| s.quick_bind_action) else {
        return;
    };
    let k = action.key();

    if let Some(ref mut st) = app.shortcuts_mod {
        if st.capturing_key == Some(k) {
            ctx.request_repaint_after(Duration::from_millis(33));
            if let Some(binding) = ShortcutsModState::capture_pressed_vk() {
                if binding.is_empty() {
                    app.config.shortcuts.remove(k);
                } else {
                    if k == ShortcutAction::PushToTalk.key() {
                        app.config.push_to_talk_vk = binding.vk;
                        app.mic
                            .state
                            .ptt_vk
                            .store(binding.vk as u32, std::sync::atomic::Ordering::Relaxed);
                    }
                    app.config.shortcuts.insert(k.to_string(), binding);
                }
                app.config.save();
                st.capturing_key = None;
            }
        }
    }

    let screen = ctx.screen_rect();
    let pop_w = 246.0_f32;
    let pos = egui::pos2(
        anchor_pos.x.clamp(screen.left() + 8.0, (screen.right() - pop_w - 8.0).max(8.0)),
        (anchor_pos.y - 14.0).clamp(screen.top() + 8.0, (screen.bottom() - 160.0).max(8.0)),
    );

    let mut close_now = false;
    let mut open_all = false;
    let area_resp = egui::Area::new(egui::Id::new("dock_shortcut_quick_bind_popover"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.set_width(pop_w);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let is_cap = app
                        .shortcuts_mod
                        .as_ref()
                        .is_some_and(|s| s.capturing_key == Some(k));
                    let cur_label = app
                        .config
                        .shortcuts
                        .get(k)
                        .map(|b| b.display_label())
                        .unwrap_or_else(|| "Nenhum".to_string());

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Atalho rápido")
                                .size(11.0)
                                .semibold()
                                .color(EMERALD_BRIGHT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close_now = true;
                            }
                        });
                    });
                    ui.label(RichText::new(action.label()).size(12.0).color(TEXT_PRIMARY));
                    ui.label(
                        RichText::new(format!("Tecla atual: {cur_label}"))
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                    );

                    let cap_txt = if is_cap {
                        "Pressione uma tecla (Esc limpa)..."
                    } else if cur_label == "Nenhum" {
                        "Definir atalho"
                    } else {
                        "Alterar atalho"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(cap_txt)
                                    .size(11.5)
                                    .semibold()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(if is_cap { EMERALD } else { BG_ELEVATED })
                            .min_size(vec2(pop_w - 4.0, 28.0)),
                        )
                        .clicked()
                    {
                        if let Some(ref mut st) = app.shortcuts_mod {
                            st.capturing_key = if is_cap { None } else { Some(k) };
                        }
                    }

                    ui.horizontal(|ui| {
                        if app.config.shortcuts.contains_key(k) && ui.small_button("Limpar").clicked() {
                            app.config.shortcuts.remove(k);
                            app.config.save();
                        }
                        if ui.small_button("Todos os atalhos...").clicked() {
                            open_all = true;
                            close_now = true;
                        }
                    });
                });
        });

    let clicked_out = ctx.input(|i| {
        (i.key_pressed(egui::Key::Escape)
            && app.shortcuts_mod.as_ref().is_none_or(|s| s.capturing_key.is_none()))
            || (i.pointer.primary_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area_resp.response.rect.contains(p)))
    });
    if clicked_out {
        close_now = true;
    }
    if close_now || open_all {
        if let Some(ref mut st) = app.shortcuts_mod {
            st.quick_bind_action = None;
            st.capturing_key = None;
            if open_all {
                st.open = true;
            }
        }
    }
}
