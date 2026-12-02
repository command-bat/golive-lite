//! Resumo pós-transmissão (`StreamEndSummaryModal.tsx`) dentro de `mod_efeitos_sonoros`.

use std::collections::HashSet;
use std::time::Instant;

use egui::{pos2, vec2, Align, Align2, Color32, Layout, RichText, Rounding, Stroke};

use crate::app::GoLiveLiteApp;
use crate::net::protocol::format_duration_pt;
use crate::ui::theme::{
    SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD, EMERALD_BRIGHT, INDIGO,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Clone, Debug)]
pub struct StreamEndSummary {
    pub duration_secs: u64,
    pub unique_people: usize,
    pub total_watch_secs: u64,
}

pub struct StreamSummaryTracker {
    active_since: Option<Instant>,
    viewers: HashSet<String>,
    watch_seconds_acc: f64,
    last_tick: Instant,
    pub last_summary: Option<StreamEndSummary>,
    pub modal_open: bool,
}

impl StreamSummaryTracker {
    pub fn new() -> Self {
        Self {
            active_since: None,
            viewers: HashSet::new(),
            watch_seconds_acc: 0.0,
            last_tick: Instant::now(),
            last_summary: None,
            modal_open: false,
        }
    }

    pub fn update(&mut self, sharing_screen: bool, peer_ids: &[String]) {
        let now = Instant::now();
        if sharing_screen {
            if self.active_since.is_none() {
                self.active_since = Some(now);
                self.viewers.clear();
                self.watch_seconds_acc = 0.0;
                self.last_tick = now;
            }
            let dt = now.saturating_duration_since(self.last_tick).as_secs_f64().min(2.0);
            self.last_tick = now;
            if !peer_ids.is_empty() {
                for id in peer_ids {
                    self.viewers.insert(id.clone());
                }
                self.watch_seconds_acc += dt * (peer_ids.len() as f64);
            }
        } else if let Some(started) = self.active_since.take() {
            let dur = now.saturating_duration_since(started).as_secs();
            if dur >= 15 {
                let summary = StreamEndSummary {
                    duration_secs: dur,
                    unique_people: self.viewers.len(),
                    total_watch_secs: self.watch_seconds_acc.round() as u64,
                };
                self.last_summary = Some(summary);
                self.modal_open = true;
            }
            self.viewers.clear();
        }
    }

    pub fn open_preview(&mut self) {
        if self.last_summary.is_none() {
            let dur = self
                .active_since
                .map(|s| Instant::now().saturating_duration_since(s).as_secs())
                .unwrap_or(0);
            self.last_summary = Some(StreamEndSummary {
                duration_secs: dur,
                unique_people: self.viewers.len(),
                total_watch_secs: self.watch_seconds_acc.round() as u64,
            });
        }
        self.modal_open = true;
    }
}

pub fn render_stream_summary_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_EFEITOS_SONOROS) || app.config.hide_stream_summary {
        return;
    }
    let Some(ref tr) = app.stream_summary else {
        return;
    };
    if !tr.modal_open {
        return;
    }
    let Some(summary) = tr.last_summary.clone() else {
        return;
    };
    let is_pro = app.current_plan_tier().is_pro();
    let mut dont_show_again = app.config.hide_stream_summary;

    let mut close_clicked = false;
    let mut open_pro = false;
    let screen = ctx.screen_rect();

    egui::Area::new(egui::Id::new("golive_stream_summary_card"))
        .order(egui::Order::Foreground)
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(pos2(screen.right() - 18.0, screen.bottom() - 18.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(16, 185, 129)))
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: vec2(0.0, 12.0),
                    blur: 28.0,
                    spread: -4.0,
                    color: Color32::from_black_alpha(120),
                })
                .show(ui, |ui| {
                    ui.set_width(370.0);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // Cabeçalho com fundo esmeralda (sem barra de título de janela)
                    egui::Frame::none()
                        .fill(Color32::from_rgb(10, 42, 32))
                        .rounding(Rounding {
                            nw: 13.0,
                            ne: 13.0,
                            sw: 0.0,
                            se: 0.0,
                        })
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("RESUMO DA TRANSMISSÃO")
                                            .size(10.0)
                                            .semibold()
                                            .color(EMERALD_BRIGHT),
                                    );
                                    ui.label(
                                        RichText::new("Sua transmissão foi encerrada")
                                            .size(14.5)
                                            .semibold()
                                            .color(TEXT_PRIMARY),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("✕").size(12.5).color(TEXT_SECONDARY))
                                                .fill(Color32::TRANSPARENT)
                                                .min_size(vec2(26.0, 26.0)),
                                        )
                                        .clicked()
                                    {
                                        close_clicked = true;
                                    }
                                });
                            });
                        });

                    egui::Frame::none()
                        .inner_margin(egui::Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 10.0;

                            // 3 cartões KPI lado a lado
                            let card_w = (ui.available_width() - 16.0) / 3.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let dur_str = format_duration_pt(summary.duration_secs);
                                let people_str = summary.unique_people.to_string();
                                let watch_str = format_duration_pt(summary.total_watch_secs);
                                for (lbl, val, col) in [
                                    ("Duração", dur_str.as_str(), TEXT_PRIMARY),
                                    ("Participantes", people_str.as_str(), TEXT_PRIMARY),
                                    ("Assistido", watch_str.as_str(), EMERALD_BRIGHT),
                                ] {
                                    egui::Frame::none()
                                        .fill(BG_ELEVATED)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(egui::Margin::symmetric(8.0, 9.0))
                                        .show(ui, |ui| {
                                            ui.set_width(card_w - 18.0);
                                            ui.vertical_centered(|ui| {
                                                ui.label(RichText::new(val).size(15.0).semibold().color(col));
                                                ui.label(RichText::new(lbl).size(10.5).color(TEXT_MUTED));
                                            });
                                        });
                                }
                            });

                            if !is_pro {
                                ui.label(
                                    RichText::new("Com o Go Live Pro você transmite até 4K 240 FPS e várias telas simultâneas.")
                                        .size(11.0)
                                        .color(TEXT_SECONDARY),
                                );
                            }

                            ui.horizontal(|ui| {
                                ui.checkbox(
                                    &mut dont_show_again,
                                    RichText::new("Não mostrar novamente").size(11.0).color(TEXT_MUTED),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("Fechar").size(11.5).color(TEXT_PRIMARY))
                                                .fill(BG_ELEVATED)
                                                .rounding(Rounding::same(8.0))
                                                .min_size(vec2(68.0, 28.0)),
                                        )
                                        .clicked()
                                    {
                                        close_clicked = true;
                                    }
                                    if !is_pro
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Ver planos Pro")
                                                        .size(11.5)
                                                        .semibold()
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(INDIGO)
                                                .rounding(Rounding::same(8.0))
                                                .min_size(vec2(102.0, 28.0)),
                                            )
                                            .clicked()
                                    {
                                        open_pro = true;
                                        close_clicked = true;
                                    }
                                    let _ = EMERALD;
                                });
                            });
                        });
                });
        });

    if dont_show_again != app.config.hide_stream_summary {
        app.config.hide_stream_summary = dont_show_again;
        app.config.save();
    }
    if let Some(ref mut tr) = app.stream_summary {
        if close_clicked || dont_show_again {
            tr.modal_open = false;
        }
    }
    if open_pro {
        app.open_pro_page(ctx);
    }
}
