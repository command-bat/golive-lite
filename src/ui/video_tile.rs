use egui::epaint::Vertex;
use egui::{pos2, Align, Color32, CursorIcon, Layout, Mesh, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};

use crate::ui::icons;
use crate::ui::theme::{
    SemiBoldExt, BG_ELEVATED, BG_TILE, BORDER_SUBTLE, EMERALD, RED, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TileOrientation {
    /// Passos de 90 graus no sentido horario (0, 1, 2, 3).
    pub rotation_steps: u8,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl TileOrientation {
    pub fn rotate_left(&mut self) {
        self.rotation_steps = (self.rotation_steps + 3) % 4;
    }

    pub fn rotate_right(&mut self) {
        self.rotation_steps = (self.rotation_steps + 1) % 4;
    }

    pub fn toggle_flip_x(&mut self) {
        self.flip_x = !self.flip_x;
    }

    pub fn toggle_flip_y(&mut self) {
        self.flip_y = !self.flip_y;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_default(&self) -> bool {
        self.rotation_steps % 4 == 0 && !self.flip_x && !self.flip_y
    }
}

pub struct TileInteraction {
    pub toggle_focus: bool,
    pub toggle_hyperfocus: bool,
    pub toggle_fullscreen: bool,
    pub toggle_pip: bool,
    pub toggle_stop_watching: bool,
    pub toggle_eco_preview: bool,
    pub stop_self_share: bool,
    pub toggle_mute: bool,
    pub toggle_stats: bool,
    pub copy_obs_url: bool,
    pub toggle_orientation_popover: bool,
    pub close_orientation_popover: bool,
    pub new_orientation: Option<TileOrientation>,
    pub new_zoom: Option<f32>,
    pub toggle_tile_record: bool,
    pub save_tile_clip: bool,
    pub toggle_remote_ctrl: bool,
    pub toggle_reaction_picker: bool,
    pub close_reaction_picker: bool,
    pub send_reaction_emoji: Option<String>,
    pub new_volume: Option<f32>,
    pub video_rect: Rect,
    /// Retangulo do video renderizado dentro de `video_rect` (para alinhar anotacoes).
    pub annotate_content: Rect,
    /// Slot reservado abaixo dos botoes onde `render_annotation_layer` pinta os tracos.
    pub annotate_slot: Option<egui::layers::ShapeIdx>,
    /// Resposta de arraste sobre a tela quando o usuario esta com o lapis ligado.
    pub annotate_draw: Option<egui::Response>,
    pub toggle_annotate: bool,
    pub reconnect_stream: bool,
    pub close_embed: bool,
    pub transport_action: Option<MediaTransportAction>,
}

#[derive(Debug, Clone)]
pub struct MediaTransportView {
    pub playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub index: usize,
    pub count: usize,
    pub can_control: bool,
    pub control_mode_anyone: bool,
    pub can_toggle_lock: bool,
    pub show_opt_in_watch: bool,
}

#[derive(Debug, Clone)]
pub enum MediaTransportAction {
    TogglePlay,
    Seek(f64),
    Skip(f64),
    Prev,
    Next,
    ToggleLock,
    StopOrRemove,
    OptInWatch,
}

impl Default for TileInteraction {
    fn default() -> Self {
        Self {
            toggle_focus: false,
            toggle_hyperfocus: false,
            toggle_fullscreen: false,
            toggle_pip: false,
            toggle_stop_watching: false,
            toggle_eco_preview: false,
            stop_self_share: false,
            toggle_mute: false,
            toggle_stats: false,
            copy_obs_url: false,
            toggle_orientation_popover: false,
            close_orientation_popover: false,
            new_orientation: None,
            new_zoom: None,
            toggle_tile_record: false,
            save_tile_clip: false,
            toggle_remote_ctrl: false,
            toggle_reaction_picker: false,
            close_reaction_picker: false,
            send_reaction_emoji: None,
            new_volume: None,
            video_rect: Rect::NOTHING,
            annotate_content: Rect::NOTHING,
            annotate_slot: None,
            annotate_draw: None,
            toggle_annotate: false,
            reconnect_stream: false,
            close_embed: false,
            transport_action: None,
        }
    }
}

pub(crate) fn format_mm_ss(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub struct VideoTileViewModel<'a> {
    pub tile_id: &'a str,
    pub title: &'a str,
    pub badge: &'a str,
    pub texture: Option<&'a egui::TextureHandle>,
    pub fallback_texture: Option<egui::TextureId>,
    pub fallback_tex_size: Option<Vec2>,
    pub is_self: bool,
    pub is_focused: bool,
    pub is_hyperfocused: bool,
    pub is_fullscreen: bool,
    pub is_pip: bool,
    pub is_stopped_by_us: bool,
    pub preview_paused_eco: bool,
    pub is_resuming: bool,
    pub is_ad_paused: bool,
    pub embed_active: bool,
    pub placeholder_note: Option<&'a str>,
    pub muted: bool,
    pub volume: f32,
    pub allow_audio_controls: bool,
    pub show_stats_button: bool,
    pub stats_open: bool,
    pub show_obs_button: bool,
    pub obs_copied_recently: bool,
    pub show_record_button: bool,
    pub is_recording_this_tile: bool,
    pub recording_elapsed_secs: u64,
    pub being_recorded_by: Option<&'a str>,
    pub show_clip_button: bool,
    pub clip_ready: bool,
    pub show_remote_ctrl_button: bool,
    pub remote_ctrl_active: bool,
    pub orientation: TileOrientation,
    pub orientation_popover_open: bool,
    pub zoom: f32,
    pub show_reaction_btn: bool,
    pub reaction_picker_open: bool,
    /// `(emoji, sender_name, age_secs, x_frac)` das reacoes flutuantes desta midia.
    pub floating_reactions: &'a [(&'a str, &'a str, f32, f32)],
    pub resolution_label: Option<String>,
    /// Camada de "Anotar na tela" visivel neste tile.
    pub annotate_layer: bool,
    /// `Some(active)` mostra o botao de lapis na midia; `None` omite.
    pub annotate_button: Option<bool>,
    pub transport: Option<MediaTransportView>,
}

/// Pinta a textura de video aplicando orientacao (0/90/180/270 + espelhamento) e zoom.
/// Retorna o retangulo util do video sem zoom para alinhamento de anotacoes.
pub fn paint_video_texture_transformed(
    painter: &egui::Painter,
    clip_rect: Rect,
    tex_id: egui::TextureId,
    tex_size: Vec2,
    orientation: TileOrientation,
    zoom: f32,
) -> Rect {
    let steps = orientation.rotation_steps % 4;
    let rotated_src = if steps % 2 == 1 {
        Vec2::new(tex_size.y, tex_size.x)
    } else {
        tex_size
    };
    let fit = fit_aspect(rotated_src, clip_rect.size());
    let base_rect = Rect::from_center_size(clip_rect.center(), fit);
    let zoom_clamped = zoom.clamp(1.0, 3.0);
    let draw_rect = Rect::from_center_size(clip_rect.center(), fit * zoom_clamped);

    let corners = [
        draw_rect.left_top(),
        draw_rect.right_top(),
        draw_rect.right_bottom(),
        draw_rect.left_bottom(),
    ];
    let centered = [
        (-0.5_f32, -0.5_f32),
        (0.5_f32, -0.5_f32),
        (0.5_f32, 0.5_f32),
        (-0.5_f32, 0.5_f32),
    ];
    let mut mesh = Mesh::with_texture(tex_id);
    for (idx, &pos) in corners.iter().enumerate() {
        let (mut sx, mut sy) = centered[idx];
        if orientation.flip_x {
            sx = -sx;
        }
        if orientation.flip_y {
            sy = -sy;
        }
        let (rx, ry) = match steps {
            1 => (sy, -sx),
            2 => (-sx, -sy),
            3 => (-sy, sx),
            _ => (sx, sy),
        };
        let uv = Pos2::new((rx + 0.5).clamp(0.0, 1.0), (ry + 0.5).clamp(0.0, 1.0));
        mesh.vertices.push(Vertex {
            pos,
            uv,
            color: Color32::WHITE,
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter
        .with_clip_rect(clip_rect)
        .add(egui::Shape::mesh(mesh));

    base_rect
}

/// O cabecalho fica em cima da midia mesmo quando a grade e uma linha horizontal
/// (o `Frame` herda o layout de quem o chama).
pub fn render_video_tile(
    ui: &mut egui::Ui,
    vm: VideoTileViewModel<'_>,
    available_size: Vec2,
) -> TileInteraction {
    ui.vertical(|ui| render_video_tile_inner(ui, vm, available_size)).inner
}

fn render_video_tile_inner(
    ui: &mut egui::Ui,
    vm: VideoTileViewModel<'_>,
    available_size: Vec2,
) -> TileInteraction {
    let mut action = TileInteraction::default();
    let border_stroke = if vm.is_recording_this_tile {
        Stroke::new(2.0_f32, RED)
    } else if vm.being_recorded_by.is_some() {
        let pulse = (ui.input(|i| i.time) * 4.0).sin().abs() as f32;
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        Stroke::new(2.0_f32, RED.gamma_multiply(0.55 + 0.45 * pulse))
    } else if vm.is_hyperfocused || vm.is_focused {
        Stroke::new(1.5_f32, EMERALD)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };
    let card_frame = egui::Frame::none()
        .fill(BG_TILE)
        .stroke(border_stroke)
        .rounding(Rounding::same(14.0))
        .inner_margin(egui::Margin::same(7.0));

    card_frame.show(ui, |ui| {
        ui.set_min_size(available_size);
        ui.set_max_size(available_size);

        // Cabecalho limpo do Tile (badge + titulo + resolucao; botoes sobre a midia igual ao site)
        ui.horizontal(|ui| {
            egui::Frame::none()
                .fill(EMERALD.linear_multiply(0.25))
                .rounding(Rounding::same(4.0))
                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(vm.badge)
                            .size(10.5)
                            .semibold()
                            .color(Color32::from_rgb(110, 231, 183)),
                    );
                });

            ui.add(
                egui::Label::new(
                    RichText::new(vm.title)
                        .size(12.5)
                        .semibold()
                        .color(TEXT_PRIMARY),
                )
                .truncate(),
            );

            if let Some(ref res_txt) = vm.resolution_label {
                ui.label(RichText::new(res_txt).size(10.5).color(TEXT_MUTED));
            }
        });

        ui.add_space(4.0);

        let img_area = Vec2::new(
            (available_size.x - 14.0).max(64.0),
            (available_size.y - 36.0).max(48.0),
        );

        let (rect, resp) = ui.allocate_exact_size(img_area, Sense::click());
        action.video_rect = rect;
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), Color32::from_rgb(7, 7, 9));

        if vm.is_stopped_by_us {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((rect.height() - 56.0).max(0.0) / 2.0);
                    ui.label(
                        RichText::new("Transmissao pausada para voce")
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Assistir").color(Color32::WHITE))
                                .fill(EMERALD),
                        )
                        .clicked()
                    {
                        action.toggle_stop_watching = true;
                    }
                });
            });
        } else if vm.embed_active {
            ui.painter()
                .rect_filled(rect, Rounding::same(8.0), Color32::from_rgb(9, 11, 16));
            if let Some(note) = vm.placeholder_note {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    note,
                    egui::FontId::proportional(12.5),
                    TEXT_SECONDARY,
                );
            }
        } else if vm.preview_paused_eco {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.vertical_centered(|ui| {
                ui.add_space(((rect.height() - 88.0).max(0.0) / 2.0).max(38.0));
                ui.label(
                    RichText::new(if vm.is_self {
                        "Transmitindo ao vivo (previa pausada)"
                    } else {
                        "Visualizacao pausada na grade (Modo Eco)"
                    })
                    .size(12.5)
                    .semibold()
                    .color(TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new("Ative no olho no topo ou clique em Focar para expandir.")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - 210.0).max(0.0)) * 0.5);
                    let act_lbl = if vm.is_self {
                        "Ver minha previa"
                    } else {
                        "Ativar visualizacao"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(act_lbl)
                                    .size(11.5)
                                    .semibold()
                                    .color(Color32::WHITE),
                            )
                            .fill(EMERALD)
                            .rounding(Rounding::same(7.0)),
                        )
                        .clicked()
                    {
                        action.toggle_eco_preview = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Focar").size(11.5).color(TEXT_PRIMARY),
                            )
                            .fill(BG_ELEVATED)
                            .rounding(Rounding::same(7.0)),
                        )
                        .clicked()
                    {
                        action.toggle_focus = true;
                    }
                });
            });
        } else if vm.is_resuming {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Retomando transmissao...",
                egui::FontId::proportional(13.0),
                TEXT_SECONDARY,
            );
        } else if vm.is_ad_paused {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Transmissao pausada temporariamente pelo transmissor",
                egui::FontId::proportional(12.5),
                TEXT_SECONDARY,
            );
        } else if let Some(tex) = vm.texture {
            let img_rect = paint_video_texture_transformed(
                ui.painter(),
                rect,
                tex.id(),
                tex.size_vec2(),
                vm.orientation,
                vm.zoom,
            );
            if vm.annotate_layer {
                action.annotate_content = img_rect;
                action.annotate_slot = Some(ui.painter().add(egui::Shape::Noop));
                if vm.annotate_button == Some(true) {
                    action.annotate_draw = Some(ui.interact(
                        rect,
                        ui.id().with(("annotate_draw", vm.tile_id)),
                        Sense::click_and_drag(),
                    ));
                }
            }
        } else if let Some(tid) = vm.fallback_texture {
            let tsz = vm.fallback_tex_size.unwrap_or(Vec2::new(16.0, 9.0));
            paint_video_texture_transformed(
                ui.painter(),
                rect,
                tid,
                tsz,
                vm.orientation,
                vm.zoom,
            );
            ui.painter().rect_filled(
                rect,
                Rounding::same(8.0),
                Color32::from_rgba_unmultiplied(7, 9, 13, 130),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.vertical_centered(|ui| {
                ui.add_space(((rect.height() - 88.0).max(0.0) * 0.45).max(34.0));
                if let Some(note) = vm.placeholder_note {
                    ui.label(RichText::new(note).size(12.5).semibold().color(Color32::WHITE));
                    ui.add_space(6.0);
                }
                if vm.transport.as_ref().is_some_and(|t| t.show_opt_in_watch) {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Abrir embed (aviso RAM/CPU)")
                                    .size(12.0)
                                    .semibold()
                                    .color(Color32::WHITE),
                            )
                            .fill(EMERALD)
                            .rounding(Rounding::same(8.0)),
                        )
                        .clicked()
                    {
                        action.transport_action = Some(MediaTransportAction::OptInWatch);
                    }
                }
            });
        } else if let Some(note) = vm.placeholder_note {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            child.vertical_centered(|ui| {
                ui.add_space(((rect.height() - 62.0).max(0.0) * 0.5).max(36.0));
                ui.label(RichText::new(note).size(12.5).color(TEXT_SECONDARY));
                if vm.transport.as_ref().is_some_and(|t| t.show_opt_in_watch) {
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Abrir embed (aviso RAM/CPU)")
                                    .size(12.0)
                                    .semibold()
                                    .color(Color32::WHITE),
                            )
                            .fill(EMERALD)
                            .rounding(Rounding::same(8.0)),
                        )
                        .clicked()
                    {
                        action.transport_action = Some(MediaTransportAction::OptInWatch);
                    }
                } else if !vm.is_self && vm.transport.is_none() {
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Reconectar stream")
                                    .size(11.5)
                                    .color(Color32::WHITE),
                            )
                            .fill(BG_ELEVATED)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(7.0)),
                        )
                        .clicked()
                    {
                        action.reconnect_stream = true;
                    }
                }
            });
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Conectando midia...",
                egui::FontId::proportional(12.5),
                TEXT_MUTED,
            );
        }

        // Tamanhos responsivos dos botoes sobre a midia (mesmo conjunto do Go Live Web)
        let compact = rect.width() < 340.0;
        let btn_d = if compact { 23.0 } else { 29.0 };
        let icon_sz = if compact { 12.0 } else { 14.5 };
        let gap = if compact { 3.5 } else { 5.0 };
        let dark_circle = Color32::from_rgba_unmultiplied(12, 14, 19, 195);
        let mut overlay_interacted = false;

        // 1. Canto superior esquerdo: Stats + Fonte OBS + Badge REC ativo
        let left_ov_rect = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.top() + 8.0),
            pos2((rect.left() + rect.width() * 0.45).max(rect.left() + 90.0), rect.top() + 8.0 + btn_d),
        );
        let mut left_used_w = 0.0_f32;
        let mut tl_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_ov_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        tl_ui.spacing_mut().item_spacing.x = gap;

        if vm.show_stats_button {
            let sr = icons::media_overlay_circle_button(
                &mut tl_ui,
                btn_d,
                if vm.stats_open { EMERALD } else { dark_circle },
                if vm.is_self {
                    "Sua transmissao (estatisticas)"
                } else {
                    "Estatisticas da conexao"
                },
                |p, c, col| icons::paint_stats_bars(p, c, icon_sz, col),
                Color32::WHITE,
            );
            overlay_interacted |= sr.hovered() || sr.clicked();
            left_used_w += btn_d + gap;
            if sr.clicked() {
                action.toggle_stats = true;
            }
        }

        if vm.show_obs_button {
            let obs_r = icons::media_overlay_circle_button(
                &mut tl_ui,
                btn_d,
                if vm.obs_copied_recently { EMERALD } else { dark_circle },
                if vm.obs_copied_recently {
                    "Link Fonte OBS copiado!"
                } else {
                    "Copiar link Fonte OBS / Stream"
                },
                |p, c, col| icons::paint_obs_source(p, c, icon_sz, col),
                Color32::WHITE,
            );
            overlay_interacted |= obs_r.hovered() || obs_r.clicked();
            left_used_w += btn_d + gap;
            if obs_r.clicked() {
                action.copy_obs_url = true;
            }
        }

        if vm.embed_active {
            let lbl = if compact { "Fechar" } else { "Fechar embed" };
            let cr = tl_ui.add(
                egui::Button::new(
                    RichText::new(lbl)
                        .size(if compact { 10.5 } else { 11.0 })
                        .semibold()
                        .color(Color32::WHITE),
                )
                .fill(Color32::from_rgba_unmultiplied(220, 38, 38, 228))
                .rounding(Rounding::same(6.0))
                .min_size(Vec2::new(if compact { 52.0 } else { 90.0 }, btn_d)),
            );
            overlay_interacted |= cr.hovered() || cr.clicked();
            left_used_w += cr.rect.width() + gap;
            if cr.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                action.close_embed = true;
            }
        }

        if vm.is_recording_this_tile {
            let mins = vm.recording_elapsed_secs / 60;
            let secs = vm.recording_elapsed_secs % 60;
            let pill_resp = egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(185, 28, 28, 232))
                .rounding(Rounding::same(btn_d * 0.5))
                .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                .show(&mut tl_ui, |ui| {
                    ui.label(
                        RichText::new(format!("REC {:02}:{:02}", mins, secs))
                            .size(if compact { 10.0 } else { 11.0 })
                            .semibold()
                            .color(Color32::WHITE),
                    );
                });
            overlay_interacted |= pill_resp.response.hovered();
            left_used_w += pill_resp.response.rect.width() + gap;
        } else if let Some(who) = vm.being_recorded_by {
            let pill_resp = egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(185, 28, 28, 225))
                .rounding(Rounding::same(btn_d * 0.5))
                .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                .show(&mut tl_ui, |ui| {
                    ui.label(
                        RichText::new("● REC")
                            .size(if compact { 10.0 } else { 11.0 })
                            .semibold()
                            .color(Color32::WHITE),
                    );
                });
            let resp_h = pill_resp.response.on_hover_text(format!("{who} está gravando esta transmissão"));
            overlay_interacted |= resp_h.hovered();
            left_used_w += resp_h.rect.width() + gap;
        }

        // 2. Canto superior direito: Stop, FS, Hiperfoco, Foco, PiP, Orientacao, Zoom, Eco, Clipe, Gravar, Audio+Volume, Controle Remoto
        let right_min_x = (rect.left() + 10.0 + left_used_w).min(rect.right() - btn_d);
        let overlay_rect = Rect::from_min_max(
            pos2(right_min_x, rect.top() + 8.0),
            pos2(rect.right() - 8.0, rect.top() + 8.0 + btn_d),
        );
        let mut ov_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(overlay_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        ov_ui.spacing_mut().item_spacing.x = gap;

        // 2.1 Parar compartilhamento (propria tela) ou Parar de assistir (remoto)
        if vm.is_self {
            let sr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                Color32::from_rgba_unmultiplied(220, 38, 38, 225),
                if vm.transport.is_some() {
                    "Remover esta mídia da sala"
                } else {
                    "Parar de compartilhar esta tela/janela"
                },
                |p, c, col| icons::paint_stop_square(p, c, icon_sz, col),
                Color32::WHITE,
            );
            overlay_interacted |= sr.hovered() || sr.clicked();
            if sr.clicked() {
                action.stop_self_share = true;
            }
        } else if vm.transport.as_ref().is_none_or(|t| !t.show_opt_in_watch) {
            let lr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if vm.is_stopped_by_us { EMERALD } else { dark_circle },
                if vm.is_stopped_by_us {
                    "Voltar a assistir esta transmissao"
                } else {
                    "Parar de assistir (economiza banda e CPU)"
                },
                |p, c, col| {
                    if vm.is_stopped_by_us {
                        icons::paint_eye(p, c, icon_sz, col, true)
                    } else {
                        icons::paint_close_x(p, c, icon_sz, col)
                    }
                },
                Color32::WHITE,
            );
            overlay_interacted |= lr.hovered() || lr.clicked();
            if lr.clicked() {
                action.toggle_stop_watching = true;
            }
        }

        // 2.2 Fullscreen
        let fsr = icons::media_overlay_circle_button(
            &mut ov_ui,
            btn_d,
            if vm.is_fullscreen { EMERALD } else { dark_circle },
            if vm.is_fullscreen {
                "Sair da tela cheia (Esc)"
            } else {
                "Tela cheia"
            },
            |p, c, col| icons::paint_fullscreen(p, c, icon_sz, col, vm.is_fullscreen),
            Color32::WHITE,
        );
        overlay_interacted |= fsr.hovered() || fsr.clicked();
        if fsr.clicked() {
            action.toggle_fullscreen = true;
        }

        // 2.3 Hiperfoco
        let hfr = icons::media_overlay_circle_button(
            &mut ov_ui,
            btn_d,
            if vm.is_hyperfocused { EMERALD } else { dark_circle },
            if vm.is_hyperfocused {
                "Sair do Hiperfoco"
            } else {
                "Hiperfoco (tela cheia no palco sem miniaturas)"
            },
            |p, c, col| icons::paint_hyperfocus(p, c, icon_sz, col),
            Color32::WHITE,
        );
        overlay_interacted |= hfr.hovered() || hfr.clicked();
        if hfr.clicked() {
            action.toggle_hyperfocus = true;
        }

        // 2.4 Foco
        let fr = icons::media_overlay_circle_button(
            &mut ov_ui,
            btn_d,
            if vm.is_focused && !vm.is_hyperfocused {
                EMERALD
            } else {
                dark_circle
            },
            if vm.is_focused && !vm.is_hyperfocused {
                "Voltar para a grade"
            } else {
                "Focar esta midia"
            },
            |p, c, col| icons::paint_focus(p, c, icon_sz, col),
            Color32::WHITE,
        );
        overlay_interacted |= fr.hovered() || fr.clicked();
        if fr.clicked() {
            action.toggle_focus = true;
        }

        // 2.5 PiP
        let pr = icons::media_overlay_circle_button(
            &mut ov_ui,
            btn_d,
            if vm.is_pip { EMERALD } else { dark_circle },
            if vm.is_pip {
                "Fechar Picture-in-Picture (PiP)"
            } else {
                "Abrir em janela flutuante (PiP)"
            },
            |p, c, col| icons::paint_pip(p, c, icon_sz, col),
            Color32::WHITE,
        );
        overlay_interacted |= pr.hovered() || pr.clicked();
        if pr.clicked() {
            action.toggle_pip = true;
        }

        // 2.6 Orientacao (girar / espelhar)
        let or_active = !vm.orientation.is_default() || vm.orientation_popover_open;
        let or_r = icons::media_overlay_circle_button(
            &mut ov_ui,
            btn_d,
            if or_active { EMERALD } else { dark_circle },
            "Girar ou espelhar midia",
            |p, c, col| icons::paint_orientation(p, c, icon_sz, col),
            Color32::WHITE,
        );
        overlay_interacted |= or_r.hovered() || or_r.clicked();
        let orient_btn_rect = Some(or_r.rect);
        if or_r.clicked() {
            action.toggle_orientation_popover = true;
        }

        // 2.7 Zoom (em foco / hiperfoco)
        if vm.is_focused || vm.is_hyperfocused || vm.is_fullscreen {
            let zoomed = vm.zoom > 1.01;
            let zr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if zoomed { EMERALD } else { dark_circle },
                &format!("Zoom {:.1}x (clique para alternar, clique direito reseta)", vm.zoom),
                |p, c, col| icons::paint_zoom(p, c, icon_sz, col),
                Color32::WHITE,
            );
            overlay_interacted |= zr.hovered() || zr.clicked();
            if zr.secondary_clicked() {
                action.new_zoom = Some(1.0);
            } else if zr.clicked() {
                let next_z = if vm.zoom < 1.4 {
                    1.5
                } else if vm.zoom < 1.9 {
                    2.0
                } else if vm.zoom < 2.4 {
                    2.5
                } else {
                    1.0
                };
                action.new_zoom = Some(next_z);
            }
            if rect.width() >= 520.0 {
                let sl_pill = egui::Frame::none()
                    .fill(dark_circle)
                    .rounding(Rounding::same(btn_d * 0.5))
                    .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                    .show(&mut ov_ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().slider_width = 56.0;
                            let mut z = vm.zoom.clamp(1.0, 3.0);
                            let sl = ui.add(
                                egui::Slider::new(&mut z, 1.0..=3.0)
                                    .show_value(false)
                                    .step_by(0.1),
                            );
                            if sl.double_clicked() {
                                action.new_zoom = Some(1.0);
                            } else if sl.changed() {
                                action.new_zoom = Some(z);
                            }
                            ui.label(
                                RichText::new(format!("{:.1}x", z))
                                    .size(10.0)
                                    .color(Color32::WHITE),
                            );
                        });
                    });
                overlay_interacted |= sl_pill.response.hovered();
            }
        }

        // 2.8 Olho do Modo Eco (na grade)
        if !vm.is_focused && !vm.is_hyperfocused && !vm.is_fullscreen && !vm.is_stopped_by_us {
            let preview_on = !vm.preview_paused_eco;
            let er = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if preview_on { EMERALD } else { dark_circle },
                if preview_on {
                    "Pausar previa na grade (economiza CPU/RAM)"
                } else {
                    "Ativar previa de video na grade"
                },
                |p, c, col| icons::paint_eye(p, c, icon_sz, col, preview_on),
                Color32::WHITE,
            );
            overlay_interacted |= er.hovered() || er.clicked();
            if er.clicked() {
                action.toggle_eco_preview = true;
            }
        }

        // 2.9 Clipe instantaneo de video (mod_gravacao)
        if vm.show_clip_button && !vm.is_stopped_by_us {
            let clip_tip = if vm.clip_ready {
                "Salvar clipe de video (ultimos 30s)"
            } else {
                "Clipe rapido (ativa buffer 30s se desligado)"
            };
            let cr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if vm.clip_ready {
                    Color32::from_rgba_unmultiplied(37, 99, 235, 220)
                } else {
                    dark_circle
                },
                clip_tip,
                |p, c, col| icons::paint_scissors(p, c, icon_sz, col),
                Color32::WHITE,
            );
            overlay_interacted |= cr.hovered() || cr.clicked();
            if cr.clicked() {
                action.save_tile_clip = true;
            }
        }

        // 2.10 Gravar midia MP4 (mod_gravacao)
        if vm.show_record_button && !vm.is_stopped_by_us {
            let rr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if vm.is_recording_this_tile { RED } else { dark_circle },
                if vm.is_recording_this_tile {
                    "Parar gravacao de video (MP4)"
                } else {
                    "Gravar transmissao em video (MP4)"
                },
                |p, c, col| {
                    if vm.is_recording_this_tile {
                        icons::paint_stop_square(p, c, icon_sz, col)
                    } else {
                        icons::paint_record_dot(p, c, icon_sz, col)
                    }
                },
                Color32::WHITE,
            );
            overlay_interacted |= rr.hovered() || rr.clicked();
            if rr.clicked() {
                action.toggle_tile_record = true;
            }
        }

        // 2.11 Controle Remoto (mod_controle_remoto, apenas em midias remotas que aceitam controle)
        if vm.show_remote_ctrl_button && !vm.is_self && !vm.is_stopped_by_us {
            let rcr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if vm.remote_ctrl_active {
                    EMERALD
                } else {
                    Color32::from_rgb(37, 99, 235)
                },
                if vm.remote_ctrl_active {
                    "Encerrar / cancelar controle remoto"
                } else {
                    "Pedir controle remoto desta tela"
                },
                |p, c, col| icons::paint_remote_mouse(p, c, icon_sz, col),
                Color32::WHITE,
            );
            overlay_interacted |= rcr.hovered() || rcr.clicked();
            if rcr.clicked() {
                action.toggle_remote_ctrl = true;
            }
        }

        // 2.12 Audio (Mutar + slider inline quando houver largura)
        if vm.allow_audio_controls && !vm.is_stopped_by_us {
            if rect.width() >= 380.0 {
                let vol_pill = egui::Frame::none()
                    .fill(dark_circle)
                    .rounding(Rounding::same(btn_d * 0.5))
                    .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                    .show(&mut ov_ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.spacing_mut().slider_width = if vm.is_focused || vm.is_hyperfocused {
                                68.0
                            } else {
                                46.0
                            };
                            let mut pct = vm.volume * 100.0;
                            let sl = ui.add(
                                egui::Slider::new(&mut pct, 0.0..=200.0)
                                    .show_value(false)
                                    .step_by(1.0),
                            );
                            if sl.double_clicked() {
                                action.new_volume = Some(1.0);
                            } else if sl.changed() {
                                action.new_volume = Some(pct / 100.0);
                            }
                            ui.label(
                                RichText::new(format!("{}%", pct.round() as i32))
                                    .size(9.5)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    });
                overlay_interacted |= vol_pill.response.hovered();
            }
            let mr = icons::media_overlay_circle_button(
                &mut ov_ui,
                btn_d,
                if vm.muted { RED } else { dark_circle },
                if vm.muted {
                    "Reativar audio desta transmissao"
                } else {
                    "Silenciar esta transmissao"
                },
                |p, c, col| icons::paint_speaker(p, c, icon_sz, col, vm.muted),
                Color32::WHITE,
            );
            overlay_interacted |= mr.hovered() || mr.clicked();
            if mr.clicked() {
                action.toggle_mute = true;
            }
        }

        // 3. Canto inferior direito sobre a midia: Anotar na tela + Reagir
        let bottom_pad = if vm.transport.is_some() { 48.0 } else { 8.0 };
        if (vm.annotate_button.is_some() || vm.show_reaction_btn) && !vm.is_stopped_by_us {
            let br_rect = Rect::from_min_max(
                pos2(rect.left() + 8.0, rect.bottom() - btn_d - bottom_pad),
                pos2(rect.right() - 8.0, rect.bottom() - bottom_pad),
            );
            let mut br_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(br_rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            br_ui.spacing_mut().item_spacing.x = gap;

            if vm.show_reaction_btn {
                let rx_r = icons::media_overlay_circle_button(
                    &mut br_ui,
                    btn_d,
                    if vm.reaction_picker_open {
                        EMERALD
                    } else {
                        Color32::from_black_alpha(132)
                    },
                    "Reagir a esta midia",
                    |p, c, col| icons::paint_reaction_smile(p, c, icon_sz, col),
                    Color32::WHITE,
                );
                overlay_interacted |= rx_r.hovered() || rx_r.clicked();
                if rx_r.clicked() {
                    action.toggle_reaction_picker = true;
                }
                if vm.reaction_picker_open {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(ui.id().with(("rx_btn_rect", vm.tile_id)), rx_r.rect);
                    });
                }
            }

            if let Some(on) = vm.annotate_button {
                let an_r = icons::media_overlay_circle_button(
                    &mut br_ui,
                    btn_d,
                    if on {
                        EMERALD
                    } else {
                        Color32::from_black_alpha(132)
                    },
                    if on {
                        "Parar de desenhar nesta tela"
                    } else {
                        "Desenhar nesta tela"
                    },
                    |p, c, col| {
                        crate::ui::svg_icon::paint(
                            p,
                            "md_gesture",
                            crate::ui::svg_icon::MD_GESTURE,
                            c,
                            icon_sz + 1.0,
                            col,
                        )
                    },
                    Color32::WHITE,
                );
                overlay_interacted |= an_r.hovered() || an_r.clicked();
                if an_r.clicked() {
                    action.toggle_annotate = true;
                }
            }
        }

        // Popover flutuante de orientacao (girar / espelhar)
        if vm.orientation_popover_open {
            if let Some(btn_r) = orient_btn_rect {
                let pop_pos = pos2((btn_r.right() - 210.0).max(8.0), btn_r.bottom() + 6.0);
                let pop_id = ui.id().with(("orient_popover", vm.tile_id));
                let pop_resp = egui::Area::new(pop_id)
                    .fixed_pos(pop_pos)
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(15, 18, 25, 240))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::same(6.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let mut next = vm.orientation;
                                    let mut changed = false;
                                    if ui.small_button("-90°").clicked() {
                                        next.rotate_left();
                                        changed = true;
                                    }
                                    if ui.small_button("+90°").clicked() {
                                        next.rotate_right();
                                        changed = true;
                                    }
                                    let fx = egui::Button::new(
                                        RichText::new("Esp. H")
                                            .size(11.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(if next.flip_x { EMERALD } else { BG_ELEVATED });
                                    if ui.add(fx).clicked() {
                                        next.toggle_flip_x();
                                        changed = true;
                                    }
                                    let fy = egui::Button::new(
                                        RichText::new("Esp. V")
                                            .size(11.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(if next.flip_y { EMERALD } else { BG_ELEVATED });
                                    if ui.add(fy).clicked() {
                                        next.toggle_flip_y();
                                        changed = true;
                                    }
                                    if !next.is_default() && ui.small_button("Reset").clicked() {
                                        next.reset();
                                        changed = true;
                                    }
                                    if changed {
                                        action.new_orientation = Some(next);
                                    }
                                });
                            });
                    });
                overlay_interacted |= pop_resp.response.hovered();
                if ui.ctx().input(|i| {
                    i.pointer.any_pressed()
                        && i.pointer.interact_pos().is_some_and(|p| {
                            !pop_resp.response.rect.contains(p) && !btn_r.contains(p)
                        })
                }) {
                    action.close_orientation_popover = true;
                }
            }
        }

        // Picker de reacao flutuante (emoji nativo do Windows)
        #[cfg(feature = "mod_ferramentas")]
        if vm.reaction_picker_open && vm.show_reaction_btn {
            let picker_w = (rect.width() - 16.0).clamp(150.0, 320.0);
            let picker_pos = pos2((rect.right() - picker_w - 8.0).max(rect.left() + 8.0), rect.bottom() - btn_d - 46.0);
            let picker_rect = Rect::from_min_size(picker_pos, Vec2::new(picker_w, 34.0));
            let mut p_ui = ui.new_child(egui::UiBuilder::new().max_rect(picker_rect));
            let pop_resp = egui::Frame::none()
                .fill(dark_circle)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(16.0))
                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                .show(&mut p_ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                        for &em in crate::net::room_tools::REACTION_EMOJIS {
                            let (er, b) = ui.allocate_exact_size(Vec2::splat(23.0), Sense::click());
                            if b.hovered() {
                                ui.painter().rect_filled(
                                    er,
                                    Rounding::same(6.0),
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                                );
                            }
                            crate::ui::native_emoji::paint_native_emoji(
                                ui,
                                er.shrink(2.0),
                                em,
                                Color32::WHITE,
                                15.0,
                            );
                            overlay_interacted |= b.hovered() || b.clicked();
                            if b.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                action.send_reaction_emoji = Some(em.to_string());
                            }
                        }
                    });
                });
            let btn_rect_opt: Option<Rect> = ui
                .ctx()
                .data(|d| d.get_temp(ui.id().with(("rx_btn_rect", vm.tile_id))));
            if ui.ctx().input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !pop_resp.response.rect.contains(p)
                            && !btn_rect_opt.is_some_and(|br| br.contains(p))
                    })
            }) {
                action.close_reaction_picker = true;
            }
        }

        // 4. Barra inferior de transporte sobre midia local / fonte de video (Fase B)
        if let Some(ref tr) = vm.transport.as_ref().filter(|_| !vm.embed_active) {
            let bar_h = 34.0;
            let bar_rect = Rect::from_min_max(
                pos2(rect.left() + 8.0, (rect.bottom() - bar_h - 6.0).max(rect.top() + 36.0)),
                pos2(rect.right() - 8.0, rect.bottom() - 6.0),
            );
            let mut tr_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let bar_resp = egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(15, 18, 25, 228))
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(&mut tr_ui, |ui| {
                    ui.set_width((bar_rect.width() - 16.0).max(60.0));
                    ui.spacing_mut().item_spacing.x = 4.0;

                    if tr.can_control {
                        if tr.count > 1 && ui.small_button("◀").on_hover_text("Faixa anterior").clicked() {
                            action.transport_action = Some(MediaTransportAction::Prev);
                        }
                        if ui.small_button("-10s").on_hover_text("Voltar 10 segundos").clicked() {
                            action.transport_action = Some(MediaTransportAction::Skip(-10.0));
                        }
                        let play_lbl = if tr.playing { "⏸" } else { "▶" };
                        let play_btn = egui::Button::new(
                            RichText::new(play_lbl).size(11.5).semibold().color(Color32::WHITE),
                        )
                        .fill(if tr.playing { EMERALD } else { BG_ELEVATED })
                        .min_size(Vec2::new(26.0, 22.0));
                        if ui.add(play_btn).on_hover_text(if tr.playing { "Pausar" } else { "Reproduzir" }).clicked() {
                            action.transport_action = Some(MediaTransportAction::TogglePlay);
                        }
                        if ui.small_button("+10s").on_hover_text("Avançar 10 segundos").clicked() {
                            action.transport_action = Some(MediaTransportAction::Skip(10.0));
                        }
                        if tr.count > 1 && ui.small_button("▶|").on_hover_text("Próxima faixa").clicked() {
                            action.transport_action = Some(MediaTransportAction::Next);
                        }
                    }

                    let drag_id = egui::Id::new(("tile_seek_drag", vm.tile_id));
                    let mut bar_interacting = false;
                    let mut seek_pos = ui
                        .ctx()
                        .data(|d| d.get_temp::<f64>(drag_id))
                        .unwrap_or_else(|| tr.position_secs)
                        .clamp(0.0, tr.duration_secs.max(0.0));

                    let dur_label = if tr.duration_secs > 0.5 {
                        format!("{}/{}", format_mm_ss(seek_pos), format_mm_ss(tr.duration_secs))
                    } else {
                        format_mm_ss(tr.position_secs)
                    };
                    ui.label(RichText::new(dur_label).size(10.5).color(TEXT_SECONDARY));

                    if tr.can_control && tr.duration_secs > 0.5 && ui.available_width() > 96.0 {
                        let sl_w = (ui.available_width() - if tr.can_toggle_lock { 66.0 } else { 36.0 }).max(40.0);
                        ui.spacing_mut().slider_width = sl_w;
                        let sl = ui.add(
                            egui::Slider::new(&mut seek_pos, 0.0..=tr.duration_secs)
                                .show_value(false),
                        );
                        bar_interacting |= sl.hovered() || sl.dragged() || sl.changed();
                        if sl.dragged() {
                            ui.ctx().data_mut(|d| d.insert_temp(drag_id, seek_pos));
                        } else if sl.drag_stopped() || sl.changed() {
                            ui.ctx().data_mut(|d| d.remove::<f64>(drag_id));
                            action.transport_action = Some(MediaTransportAction::Seek(seek_pos));
                        }
                    } else {
                        ui.ctx().data_mut(|d| d.remove::<f64>(drag_id));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if tr.can_control {
                            let rm = egui::Button::new(
                                RichText::new("✕").size(11.0).color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgba_unmultiplied(185, 28, 28, 220))
                            .min_size(Vec2::new(22.0, 22.0));
                            if ui.add(rm).on_hover_text("Remover mídia").clicked() {
                                action.transport_action = Some(MediaTransportAction::StopOrRemove);
                            }
                        }
                        if tr.can_toggle_lock {
                            let lock_txt = if tr.control_mode_anyone { "Livre" } else { "Só eu" };
                            let lock_tip = if tr.control_mode_anyone {
                                "Qualquer pessoa pode controlar (clique para restringir)"
                            } else {
                                "Só quem adicionou pode controlar (clique para liberar)"
                            };
                            if ui.small_button(lock_txt).on_hover_text(lock_tip).clicked() {
                                action.transport_action = Some(MediaTransportAction::ToggleLock);
                            }
                        }
                        if tr.show_opt_in_watch {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Assistir").size(10.5).color(Color32::WHITE))
                                        .fill(EMERALD)
                                        .min_size(Vec2::new(56.0, 22.0)),
                                )
                                .on_hover_text("Abrir player com aviso de uso de RAM/CPU")
                                .clicked()
                            {
                                action.transport_action = Some(MediaTransportAction::OptInWatch);
                            }
                        }
                    });
                    bar_interacting
                });
            overlay_interacted |= bar_resp.response.hovered()
                || bar_resp.response.clicked()
                || bar_resp.response.contains_pointer()
                || bar_resp.inner;
        }

        if !vm.floating_reactions.is_empty() {
            paint_floating_reactions(ui.ctx(), ui.painter(), rect, vm.floating_reactions);
        }

        if resp.double_clicked() && !overlay_interacted {
            action.toggle_focus = true;
        }
    });

    action
}

pub(crate) fn fit_aspect(src: Vec2, max_box: Vec2) -> Vec2 {
    if src.x <= 0.0 || src.y <= 0.0 {
        return max_box;
    }
    let scale = (max_box.x / src.x).min(max_box.y / src.y);
    Vec2::new(src.x * scale, src.y * scale)
}

#[allow(dead_code)]
pub fn paint_floating_reactions(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    reactions: &[(&str, &str, f32, f32)],
) {
    let travel = (rect.height() * 0.72).clamp(90.0, 260.0);
    for &(emoji, name, age_secs, x_frac) in reactions {
        if age_secs > 3.45 {
            continue;
        }
        let t = (age_secs / 3.4).clamp(0.0, 1.0);
        let alpha_f = if t < 0.12 {
            t / 0.12
        } else if t > 0.72 {
            1.0 - (t - 0.72) / 0.28
        } else {
            1.0
        };
        let alpha = (alpha_f.clamp(0.0, 1.0) * 255.0).round() as u8;
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
        let sway = (t * std::f32::consts::TAU * 1.4).sin() * 10.0;
        let x = rect.left() + rect.width() * x_frac.clamp(0.10, 0.88) + sway;
        let y = rect.bottom() - 28.0 - travel * t;
        let pos = pos2(x, y);
        let tex_id = crate::ui::native_emoji::get_or_load_emoji_texture(ctx, emoji);

        if name.trim().is_empty() {
            if let Some(tid) = tex_id {
                painter.image(
                    tid,
                    Rect::from_center_size(pos, Vec2::splat(26.0)),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    tint,
                );
            } else {
                painter.text(
                    pos,
                    egui::Align2::CENTER_CENTER,
                    emoji,
                    egui::FontId::proportional(24.0),
                    tint,
                );
            }
        } else {
            let name_w = painter
                .layout_no_wrap(
                    name.to_string(),
                    egui::FontId::proportional(12.0),
                    Color32::WHITE,
                )
                .size()
                .x
                .min(115.0);
            let approx_w = (name_w + 34.0).max(56.0);
            let pill = Rect::from_center_size(pos, Vec2::new(approx_w, 26.0));
            painter.rect_filled(
                pill,
                Rounding::same(13.0),
                Color32::from_rgba_unmultiplied(15, 18, 25, ((alpha as f32) * 0.78) as u8),
            );
            let em_rect = Rect::from_center_size(
                pos2(pill.left() + 14.0, pill.center().y),
                Vec2::splat(17.0),
            );
            if let Some(tid) = tex_id {
                painter.image(
                    tid,
                    em_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    tint,
                );
            } else {
                painter.text(
                    em_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    emoji,
                    egui::FontId::proportional(14.0),
                    tint,
                );
            }
            painter.text(
                pos2(pill.left() + 26.0, pill.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(12.0),
                Color32::from_rgba_unmultiplied(245, 248, 255, alpha),
            );
        }
    }
}
