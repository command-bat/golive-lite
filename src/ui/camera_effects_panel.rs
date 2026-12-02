//! Painel da modificacao "Efeitos de Camera e Fundo Virtual" (`mod_efeitos_camera`).

use std::sync::{Arc, Mutex};

use egui::{Color32, RichText, Rounding, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::media::camera_capture::{list_cameras, CameraDevice};
use crate::media::camera_effects::{
    BgEffectMode, CameraColorFilter, CameraEffectsProcessor, VirtualBgPreset,
};
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD,
    EMERALD_BRIGHT, GOLD, INDIGO, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub struct CameraEffectsModState {
    pub open: bool,
    pub shared: Arc<Mutex<CameraEffectsProcessor>>,
    pub cameras: Vec<CameraDevice>,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
}

impl CameraEffectsModState {
    pub fn new() -> Self {
        Self {
            open: false,
            shared: Arc::new(Mutex::new(CameraEffectsProcessor::new())),
            cameras: Vec::new(),
            status_msg: None,
            error_msg: None,
        }
    }

    pub fn refresh_cameras(&mut self) {
        self.cameras = list_cameras();
    }
}

pub fn render_camera_effects_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_EFEITOS_CAMERA) {
        return;
    }
    let is_open = app.camera_effects_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let cam_active = app.camera_active;
    let cam_preview_tex = app.texture_pool.get("self:camera").map(|t| (t.id(), t.size_vec2()));
    #[cfg(feature = "mod_camera_celular")]
    let has_phone_mod = app.has_modification(crate::config::MOD_CAMERA_CELULAR);
    #[cfg(feature = "mod_camera_celular")]
    let phone_stream_active = app
        .phone_cam_mod
        .as_ref()
        .is_some_and(|p| p.is_streaming_camera());
    #[cfg(not(feature = "mod_camera_celular"))]
    let (has_phone_mod, phone_stream_active) = (false, false);

    let mut open = true;
    let mut pick_custom_bg = false;
    let mut restart_cam = false;
    let mut open_phone_qr = false;
    let mut selected_cam_idx = app.config.selected_camera_index;

    centered_movable_window(
        "Fundo Virtual e Efeitos de Câmera",
        "golive_camera_effects_modal",
        ctx,
        Vec2::new(490.0, 620.0),
    )
    .open(&mut open)
    .resizable(true)
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(14.0)),
    )
    .show(ctx, |ui| {
        let Some(ref mut st) = app.camera_effects_mod else {
            return;
        };
        if st.cameras.is_empty() {
            st.refresh_cameras();
        }
        ui.spacing_mut().item_spacing.y = 8.0;

        if let Some(ref msg) = st.status_msg {
            ui.label(RichText::new(msg).size(11.5).color(EMERALD_BRIGHT));
        }
        if let Some(ref err) = st.error_msg {
            ui.label(RichText::new(err).size(11.5).color(GOLD));
        }

        // Pre-visualizacao ao vivo da camera (webcam ou celular QR)
        if let Some((tid, tsz)) = cam_preview_tex {
            let preview_w = ui.available_width().min(440.0);
            let aspect = (tsz.x / tsz.y.max(1.0)).clamp(0.5, 2.2);
            let preview_h = (preview_w / aspect).clamp(110.0, 190.0);
            let draw_w = preview_h * aspect;
            let (pr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), preview_h), egui::Sense::hover());
            ui.painter().rect_filled(pr, Rounding::same(10.0), Color32::from_rgb(10, 12, 16));
            let img_rect = egui::Rect::from_center_size(pr.center(), Vec2::new(draw_w.min(pr.width()), preview_h));
            ui.painter().image(
                tid,
                img_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }

        // Selecao de camera fisica e Celular QR
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Dispositivo:").size(12.0).semibold().color(TEXT_PRIMARY));
                    let cur_name = if phone_stream_active {
                        "Celular via QR Code (Ativo)"
                    } else {
                        st.cameras
                            .get(selected_cam_idx)
                            .map(|c| c.name.as_str())
                            .unwrap_or("Padrão")
                    };
                    egui::ComboBox::from_id_salt("cam_fx_dev_cb")
                        .width(230.0)
                        .selected_text(cur_name)
                        .show_ui(ui, |ui| {
                            if has_phone_mod
                                && ui
                                    .selectable_label(
                                        phone_stream_active,
                                        if phone_stream_active {
                                            "📱 Celular via QR Code (Ativo)"
                                        } else {
                                            "📱 Celular via QR Code..."
                                        },
                                    )
                                    .clicked()
                            {
                                open_phone_qr = true;
                            }
                            for dev in &st.cameras {
                                if ui
                                    .selectable_value(&mut selected_cam_idx, dev.index, &dev.name)
                                    .clicked()
                                    && cam_active
                                {
                                    restart_cam = true;
                                }
                            }
                        });
                    if ui.small_button("Atualizar").clicked() {
                        st.refresh_cameras();
                    }
                    if has_phone_mod {
                        if ui.small_button("QR do Celular...").clicked() {
                            open_phone_qr = true;
                        }
                    }
                });
            });

        // Modos de fundo virtual
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                let Ok(mut fx) = st.shared.lock() else {
                    return;
                };
                ui.label(
                    RichText::new("Fundo Virtual")
                        .size(12.5)
                        .semibold()
                        .color(TEXT_PRIMARY),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(fx.mode == BgEffectMode::None, "Sem efeito")
                        .clicked()
                    {
                        fx.mode = BgEffectMode::None;
                    }
                    if ui
                        .selectable_label(fx.mode == BgEffectMode::Blur, "Desfoque")
                        .clicked()
                    {
                        fx.mode = BgEffectMode::Blur;
                    }
                    for preset in VirtualBgPreset::ALL {
                        let sel = fx.mode == BgEffectMode::Preset(preset);
                        if ui.selectable_label(sel, preset.label()).clicked() {
                            fx.mode = BgEffectMode::Preset(preset);
                        }
                    }
                });

                ui.horizontal(|ui| {
                    if ui.button("Escolher imagem...").clicked() {
                        pick_custom_bg = true;
                    }
                    if let Some(ref lbl) = fx.custom_bg_label {
                        let sel = fx.mode == BgEffectMode::CustomImage;
                        if ui.selectable_label(sel, lbl).clicked() {
                            fx.mode = BgEffectMode::CustomImage;
                        }
                    }
                });

                if fx.mode == BgEffectMode::Blur {
                    let mut b = fx.blur_strength as f32;
                    ui.add(
                        egui::Slider::new(&mut b, 1.0..=4.0)
                            .step_by(1.0)
                            .text("Força do desfoque"),
                    );
                    fx.blur_strength = b as u8;
                }

                if fx.mode != BgEffectMode::None {
                    ui.separator();
                    ui.horizontal(|ui| {
                        let cal_btn = ui.add(
                            egui::Button::new(
                                RichText::new(if fx.has_calibration() {
                                    "Recalibrar fundo vazio"
                                } else {
                                    "Calibrar fundo vazio"
                                })
                                .color(Color32::WHITE),
                            )
                            .fill(INDIGO),
                        );
                        if cal_btn.clicked() {
                            fx.calibrate_next = true;
                            st.status_msg = Some(if cam_active {
                                "Saia brevemente do enquadramento por 1 instante — calibrando próximo frame!".into()
                            } else {
                                "Calibração pronta para quando a câmera ligar.".into()
                            });
                        }
                        if fx.has_calibration() && ui.small_button("Limpar calibração").clicked() {
                            fx.clear_calibration();
                            st.status_msg = Some("Calibração removida (modo retrato automático).".into());
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut fx.sensitivity, 0.08..=0.45)
                            .text("Sensibilidade do recorte"),
                    );
                }

                ui.separator();
                ui.label(RichText::new("Filtro de cor").size(12.0).semibold().color(TEXT_PRIMARY));
                ui.horizontal_wrapped(|ui| {
                    for cf in CameraColorFilter::ALL {
                        let sel = fx.color_filter == cf;
                        if ui.selectable_label(sel, cf.label()).clicked() {
                            fx.color_filter = cf;
                        }
                    }
                });

                ui.separator();
                ui.label(RichText::new("Ajustes de imagem").size(12.0).semibold().color(TEXT_PRIMARY));
                ui.checkbox(&mut fx.mirror, "Espelhar vídeo horizontalmente");
                let mut br = fx.brightness as f32;
                if ui.add(egui::Slider::new(&mut br, -60.0..=60.0).text("Brilho")).changed() {
                    fx.brightness = br.round() as i16;
                }
                let mut ct = fx.contrast_pct as f32;
                if ui.add(egui::Slider::new(&mut ct, 60.0..=160.0).text("Contraste %")).changed() {
                    fx.contrast_pct = ct.round() as u16;
                }
            });

        ui.label(
            RichText::new("Dica: ligue a câmera na barra da chamada para visualizar os efeitos ao vivo.")
                .size(11.0)
                .color(TEXT_MUTED),
        );
        let _ = cam_active;
    });

    #[cfg(feature = "mod_camera_celular")]
    if open_phone_qr {
        let p = app
            .phone_cam_mod
            .get_or_insert_with(|| Box::new(crate::net::phone_camera::PhoneCamModState::new()));
        p.open = true;
    }
    #[cfg(not(feature = "mod_camera_celular"))]
    let _ = open_phone_qr;

    if selected_cam_idx != app.config.selected_camera_index {
        app.config.selected_camera_index = selected_cam_idx;
        app.config.save();
    }

    if pick_custom_bg {
        let picks = crate::ui::file_pick::pick_files_blocking("Escolher imagem de fundo virtual");
        if let Some(path) = picks.into_iter().next() {
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| {
                crate::media::image_decode::decode_image_to_rgba(&bytes, 1280, 720)
            }) {
                Ok((w, h, rgba)) => {
                    let label = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Imagem personalizada")
                        .to_string();
                    if let Some(ref mut st) = app.camera_effects_mod {
                        if let Ok(mut fx) = st.shared.lock() {
                            fx.set_custom_image(w as usize, h as usize, rgba, label);
                        }
                        st.status_msg = Some("Imagem aplicada como fundo virtual!".into());
                        st.error_msg = None;
                    }
                }
                Err(e) => {
                    if let Some(ref mut st) = app.camera_effects_mod {
                        st.error_msg = Some(format!("Erro ao carregar imagem: {e}"));
                    }
                }
            }
        }
    }

    if let Some(ref mut st) = app.camera_effects_mod {
        if !open {
            st.open = false;
        }
    }

    if restart_cam && app.camera_active {
        app.stop_camera();
        app.toggle_camera();
    }
    let _ = TEXT_SECONDARY;
    let _ = EMERALD;
}
