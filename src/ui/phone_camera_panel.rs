//! Painel da modificacao "Câmera pelo Celular (QR)" (`mod_camera_celular`).

use std::sync::atomic::Ordering;

use egui::{pos2, vec2, Color32, Rect, RichText, Rounding, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::net::phone_camera::{ensure_valid_host_id, PhoneCamModState};
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD,
    EMERALD_BRIGHT, GOLD, INDIGO, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub fn render_phone_camera_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_CAMERA_CELULAR) {
        return;
    }
    let is_open = app.phone_cam_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let mut host_id = app.config.phone_cam_host_id.clone();
    let norm = ensure_valid_host_id(&mut host_id);
    if norm != app.config.phone_cam_host_id {
        app.config.phone_cam_host_id = norm.clone();
        app.config.save();
    }

    let ice = app.ice_servers_snapshot();
    let vbus = app.video_bus.clone();
    let abus = app.audio_bus.clone();
    let pmb = app.local_preview_mailbox.clone();
    let rt = app.rt.clone();
    let in_room = app.current_room.is_some();
    let mut start_cam_channel = false;
    let mut stop_cam_channel = false;
    let mut announce_now = false;

    #[cfg(feature = "mod_efeitos_camera")]
    let cam_fx_shared = if app.has_modification(crate::config::MOD_EFEITOS_CAMERA) {
        Some(
            app.camera_effects_mod
                .get_or_insert_with(|| {
                    Box::new(crate::ui::camera_effects_panel::CameraEffectsModState::new())
                })
                .shared
                .clone(),
        )
    } else {
        None
    };
    #[cfg(feature = "mod_efeitos_camera")]
    let fx_active_now = cam_fx_shared
        .as_ref()
        .and_then(|s| s.lock().ok().map(|fx| fx.is_effect_active()))
        .unwrap_or(false);
    #[cfg(feature = "mod_efeitos_camera")]
    let cam_fx_shared_present = cam_fx_shared.is_some();
    #[cfg(feature = "mod_efeitos_camera")]
    let mut open_cam_fx_panel = false;

    if let Some(ref mut pc) = app.phone_cam_mod {
        pc.ensure_connected(
            norm,
            ice,
            vbus,
            abus,
            pmb,
            app.phone_cam_video_active.clone(),
            app.phone_cam_mic_active.clone(),
            #[cfg(feature = "mod_efeitos_camera")]
            cam_fx_shared,
            &rt,
            ctx.clone(),
        );
        if pc.poll_events() {
            if pc.stream_active {
                start_cam_channel = true;
            } else {
                stop_cam_channel = true;
            }
            announce_now = true;
        }
    }

    if start_cam_channel {
        app.activate_phone_camera_source();
    } else if stop_cam_channel {
        app.deactivate_phone_camera_source();
    }
    if announce_now {
        app.announce_sharing();
    }

    let mut open = true;
    let mut use_changed: Option<(bool, bool)> = None;

    centered_movable_window(
        "Câmera pelo Celular (QR Code)",
        "golive_phone_cam_modal",
        ctx,
        Vec2::new(520.0, 560.0),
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
        let Some(ref mut st) = app.phone_cam_mod else {
            return;
        };
        ui.spacing_mut().item_spacing.y = 8.0;

        if !in_room {
            ui.label(
                RichText::new("Dica: você pode parear agora e usar a câmera ao entrar em uma sala.")
                    .size(11.5)
                    .color(GOLD),
            );
        }

        if st.replaced {
            egui::Frame::none()
                .fill(BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, GOLD))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::same(8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Outro dispositivo assumiu o pareamento de celular.")
                                .size(12.0)
                                .color(GOLD),
                        );
                        if ui.button("Assumir aqui").clicked() {
                            st.take_host_back();
                        }
                    });
                });
        }

        if let Some(ref msg) = st.status_msg {
            ui.label(RichText::new(msg).size(11.5).color(EMERALD_BRIGHT));
        }
        if let Some(ref err) = st.error_msg {
            ui.label(RichText::new(err).size(11.5).color(RED));
        }

        // Bloco 1: QR Code para pareamento
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Parear novo celular")
                            .size(13.0)
                            .semibold()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let status_col = if st.ws_connected {
                            EMERALD_BRIGHT
                        } else if st.error_msg.is_some() {
                            RED
                        } else {
                            GOLD
                        };
                        let status_txt = if st.ws_connected {
                            "Online"
                        } else if st.error_msg.is_some() {
                            "Desconectado"
                        } else {
                            "Conectando..."
                        };
                        ui.label(RichText::new(status_txt).size(11.0).color(status_col));
                        if !st.ws_connected && ui.small_button("Reconectar").clicked() {
                            st.error_msg = None;
                            st.status_msg = Some("Reconectando...".into());
                            st.disconnect();
                        }
                    });
                });

                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(st.link_mode == "save", "Salvar dispositivo")
                        .clicked()
                    {
                        st.request_new_link("save");
                    }
                    if ui
                        .selectable_label(st.link_mode == "once", "Uso único")
                        .clicked()
                    {
                        st.request_new_link("once");
                    }
                    if ui.small_button("Novo QR").clicked() {
                        let mode = st.link_mode.clone();
                        st.request_new_link(&mode);
                    }
                });

                if st.qr_matrix.is_none() {
                    ui.add_space(6.0);
                    let placeholder = if st.ws_connected {
                        "Aguardando geração do QR Code pelo servidor..."
                    } else if st.error_msg.is_some() {
                        "Sem conexão com o servidor de QR Code. Clique em \"Reconectar\"."
                    } else {
                        "Conectando ao servidor para gerar o QR Code..."
                    };
                    ui.label(RichText::new(placeholder).size(11.5).color(TEXT_MUTED));
                }

                if let Some(ref mat) = st.qr_matrix {
                    ui.horizontal(|ui| {
                        let cell_px = 5.0_f32;
                        let pad = cell_px * 4.0;
                        let side = mat.size as f32 * cell_px + pad * 2.0;
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
                        ui.painter().rect_filled(r, Rounding::same(8.0), Color32::WHITE);
                        for row in 0..mat.size {
                            for col in 0..mat.size {
                                if mat.get(row, col) {
                                    let mr = Rect::from_min_size(
                                        pos2(
                                            r.left() + pad + col as f32 * cell_px,
                                            r.top() + pad + row as f32 * cell_px,
                                        ),
                                        vec2(cell_px, cell_px),
                                    );
                                    ui.painter().rect_filled(mr, Rounding::ZERO, Color32::BLACK);
                                }
                            }
                        }

                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("1. Aponte a câmera do celular para o QR Code.\n2. Confirme aqui o código de 6 dígitos que aparecerá no celular.")
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            );
                            if let Some(ref url) = st.qr_url {
                                ui.add_space(4.0);
                                ui.label(RichText::new(url).size(10.5).color(TEXT_MUTED));
                                if ui.small_button("Copiar link").clicked() {
                                    ctx.copy_text(url.clone());
                                    st.status_msg = Some("Link do celular copiado!".into());
                                }
                            }
                        });
                    });
                }

                if let Some(cl) = st.pending_claim.clone() {
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{} pediu pareamento — digite o código do celular:", cl.name))
                            .size(12.5)
                            .semibold()
                            .color(GOLD),
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut st.claim_code_input)
                                .desired_width(120.0)
                                .hint_text("000000"),
                        );
                        if ui.add(egui::Button::new("Confirmar").fill(EMERALD)).clicked() {
                            st.submit_claim_code();
                        }
                        if ui.button("Recusar").clicked() {
                            st.reject_claim();
                        }
                    });
                }
            });

        // Bloco 2: Celulares conectados & controles da câmera/mic
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Celulares conectados e transmissão")
                        .size(12.5)
                        .semibold()
                        .color(TEXT_PRIMARY),
                );
                let mut wc = st.want_camera;
                let mut wm = st.want_mic;
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut wc, "Usar vídeo do celular como câmera").changed()
                        | ui.checkbox(&mut wm, "Usar microfone do celular").changed()
                    {
                        use_changed = Some((wc, wm));
                    }
                });

                if st.stream_active {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Virar câmera (Frontal/Traseira)").clicked() {
                            st.send_phone_cmd("flip");
                        }
                        #[cfg(feature = "mod_efeitos_camera")]
                        if fx_active_now || cam_fx_shared_present {
                            let fx_lbl = if fx_active_now {
                                "Efeitos de Câmera (Ativos)"
                            } else {
                                "Efeitos de Câmera"
                            };
                            if ui
                                .add(
                                    egui::Button::new(fx_lbl).fill(if fx_active_now {
                                        EMERALD
                                    } else {
                                        BG_SURFACE
                                    }),
                                )
                                .clicked()
                            {
                                open_cam_fx_panel = true;
                            }
                        }
                        if ui.add(egui::Button::new("Parar celular").fill(RED)).clicked() {
                            st.stop_phone_stream();
                            stop_cam_channel = true;
                        }
                    });
                    let facing_lbl = match st.telemetry.facing.as_str() {
                        "environment" | "back" => "Traseira",
                        "user" | "front" => "Frontal",
                        "" => "Padrão",
                        other => other,
                    };
                    let video_lbl = if st.telemetry.sending_camera { "Ativo" } else { "Pausado" };
                    let mic_lbl = if st.telemetry.sending_mic && !st.telemetry.mic_muted {
                        "Ativo"
                    } else if st.telemetry.mic_muted {
                        "Mutado"
                    } else {
                        "Inativo"
                    };
                    let mut status_line = format!(
                        "Câmera: {facing_lbl} • Vídeo: {video_lbl} • Mic: {mic_lbl}"
                    );
                    if let Some(bat) = st.telemetry.battery {
                        status_line = format!("Bateria: {bat}% • {status_line}");
                    }
                    ui.label(RichText::new(status_line).size(11.0).color(TEXT_MUTED));
                } else {
                    let online = st.online_cams.clone();
                    if online.is_empty() {
                        ui.label(
                            RichText::new("Nenhum celular online no momento.")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    } else {
                        for cam in online {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&cam.name).size(12.0).color(EMERALD_BRIGHT));
                                if ui.add(egui::Button::new("Usar câmera agora").fill(INDIGO)).clicked() {
                                    st.start_phone_stream(&cam.conn, wc, wm);
                                }
                            });
                        }
                    }
                }

                if !st.saved_devices.is_empty() {
                    ui.separator();
                    ui.label(RichText::new("Dispositivos salvos").size(11.5).color(TEXT_SECONDARY));
                    let devs = st.saved_devices.clone();
                    for d in devs {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&d.name).size(11.5).color(TEXT_PRIMARY));
                            if ui.small_button("Remover").clicked() {
                                st.remove_saved_device(&d.device_id);
                            }
                        });
                    }
                }
            });
    });

    if let Some((wc, wm)) = use_changed {
        if let Some(ref mut st) = app.phone_cam_mod {
            st.send_use_flags(wc, wm);
        }
        app.phone_cam_video_active.store(wc && app.phone_cam_mod.as_ref().is_some_and(|s| s.stream_active), Ordering::Release);
        app.phone_cam_mic_active.store(wm && app.phone_cam_mod.as_ref().is_some_and(|s| s.stream_active), Ordering::Release);
        app.config.phone_cam_source = wc.then(|| "phone".to_string());
        app.config.phone_mic_source = wm.then(|| "phone".to_string());
        app.config.save();
        app.announce_sharing();
    }
    if stop_cam_channel {
        app.deactivate_phone_camera_source();
    }

    #[cfg(feature = "mod_efeitos_camera")]
    if open_cam_fx_panel {
        if let Some(ref mut fx) = app.camera_effects_mod {
            fx.open = true;
        }
    }

    if let Some(ref mut st) = app.phone_cam_mod {
        if !open {
            st.open = false;
        }
    }
    let _ = PhoneCamModState::is_streaming_camera;
}
