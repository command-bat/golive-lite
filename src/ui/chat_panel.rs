use crate::ui::theme::SemiBoldExt;
use egui::{Color32, CursorIcon, RichText, Rounding, Sense, Stroke, Vec2};

use crate::net::protocol::{resolve_name_color_rgb, verified_badge_tone, ChatMessage, ChatReplyTo};
#[cfg(feature = "mod_ferramentas")]
use crate::net::room_tools::{
    can_use_tool, cmd_close_tool, cmd_task_add_full, cmd_task_clear_done, cmd_task_remove,
    cmd_task_toggle, task_allows, RoomToolsState, ToolPayload,
};
use crate::ui::icons;
#[cfg(feature = "mod_ferramentas")]
use crate::ui::theme::{BG_TILE, EMERALD_BRIGHT, GOLD};
use crate::ui::theme::{
    BG_ELEVATED, BG_SURFACE, BLUE, BLUE_LIGHT, BORDER_SUBTLE, EMERALD, RED, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};

#[cfg(feature = "mod_ferramentas")]
pub type ChatToolsRef<'a> = &'a mut RoomToolsState;
#[cfg(not(feature = "mod_ferramentas"))]
pub type ChatToolsRef<'a> = &'a mut ();

#[cfg(feature = "mod_chat_avancado")]
pub struct ChatAdvPanelInput<'a> {
    pub state: &'a mut crate::ui::chat_adv_view::ChatAdvState,
    pub image_textures: &'a std::collections::HashMap<String, (egui::TextureId, Vec2)>,
    pub custom_emojis: &'a std::collections::HashMap<String, egui::TextureId>,
    pub can_gif: bool,
    pub can_image: bool,
    pub can_custom_emoji: bool,
}
#[cfg(not(feature = "mod_chat_avancado"))]
pub type ChatAdvPanelInput<'a> = ();

#[cfg(feature = "mod_chat_avancado")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatPickKind {
    Image,
    TakePhoto,
    Video,
    AnyFile,
}

#[derive(Default)]
pub struct ChatPanelAction {
    pub send_text: Option<String>,
    pub reply_to: Option<ChatReplyTo>,
    pub clear_reply: bool,
    pub typing_changed: Option<bool>,
    #[cfg(feature = "mod_ferramentas")]
    pub poll_vote: Option<(String, Vec<String>)>,
    #[cfg(feature = "mod_ferramentas")]
    pub poll_close: Option<String>,
    #[cfg(feature = "mod_ferramentas")]
    pub create_poll: Option<(String, Vec<String>, bool)>,
    #[cfg(feature = "mod_ferramentas")]
    pub tool_cmds: Vec<serde_json::Value>,
    #[cfg(feature = "mod_chat_avancado")]
    pub send_gif: Option<(String, Option<ChatReplyTo>)>,
    #[cfg(feature = "mod_chat_avancado")]
    pub pick_kind: Option<ChatPickKind>,
    #[cfg(feature = "mod_chat_avancado")]
    pub paste_clipboard: bool,
    #[cfg(feature = "mod_chat_avancado")]
    pub send_media: Option<(String, Option<ChatReplyTo>)>,
    #[cfg(feature = "mod_chat_avancado")]
    pub open_view_once: Option<(String, String)>,
    #[cfg(feature = "mod_chat_avancado")]
    pub fetch_view_once: Vec<String>,
    #[cfg(feature = "mod_chat_avancado")]
    pub open_lightbox: Option<String>,
}

pub fn render_chat_panel(
    ui: &mut egui::Ui,
    messages: &[ChatMessage],
    typing_names: &[String],
    blocked_notice: Option<&str>,
    draft: &mut String,
    reply_target: &mut Option<ChatReplyTo>,
    was_typing: &mut bool,
    self_id: Option<&str>,
    mut tools: Option<ChatToolsRef<'_>>,
    self_user_id: Option<&str>,
    is_manager: bool,
    can_create_tools: bool,
    can_chat: bool,
    mut chat_adv: Option<ChatAdvPanelInput<'_>>,
) -> ChatPanelAction {
    let mut act = ChatPanelAction::default();
    #[cfg(not(feature = "mod_ferramentas"))]
    let _ = (&mut tools, self_user_id, is_manager, can_create_tools);
    #[cfg(not(feature = "mod_chat_avancado"))]
    let _ = &mut chat_adv;

    egui::Frame::none()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(20.0)) // data-rr-card rounded-xl
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());

            if let Some(err) = blocked_notice {
                egui::Frame::none()
                    .fill(RED.linear_multiply(0.18))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(err)
                                .size(11.5)
                                .color(Color32::from_rgb(252, 165, 165)),
                        );
                    });
                ui.add_space(4.0);
            }

            #[cfg(feature = "mod_chat_avancado")]
            let mut search_bar_h = 0.0_f32;
            #[cfg(not(feature = "mod_chat_avancado"))]
            let search_bar_h = 0.0_f32;

            #[cfg(feature = "mod_chat_avancado")]
            if let Some(ref mut ca) = chat_adv {
                ui.horizontal(|ui| {
                    if !ca.state.search_open {
                        ui.label(
                            RichText::new(format!("Mensagens ({})", messages.len()))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let sr = icons::icon_button(
                                ui,
                                Vec2::splat(24.0),
                                Color32::TRANSPARENT,
                                Stroke::NONE,
                                Rounding::same(6.0),
                                "Buscar no historico do chat",
                                |p, c, col| icons::paint_zoom(p, c, 12.5, col),
                                TEXT_MUTED,
                            );
                            if sr.clicked() {
                                ca.state.search_open = true;
                            }
                        });
                        search_bar_h = 26.0;
                    } else {
                        let w = (ui.available_width() - 30.0).max(80.0);
                        ui.add_sized(
                            Vec2::new(w, 24.0),
                            egui::TextEdit::singleline(&mut ca.state.search_query)
                                .hint_text("Buscar no historico..."),
                        );
                        if ui.small_button("×").on_hover_text("Fechar busca").clicked() {
                            ca.state.search_open = false;
                            ca.state.search_query.clear();
                        }
                        search_bar_h = 28.0;
                    }
                });
                ui.add_space(4.0);
            }

            #[cfg(feature = "mod_ferramentas")]
            let mut inline_tasks_h = 0.0_f32;
            #[cfg(not(feature = "mod_ferramentas"))]
            let inline_tasks_h = 0.0_f32;

            #[cfg(feature = "mod_ferramentas")]
            if let Some(ref mut st) = tools {
                let task_snap = st.tools.iter().find_map(|t| {
                    if let ToolPayload::Tasks { ref items, ref rules } = t.payload {
                        Some((
                            t.id.clone(),
                            t.title.clone(),
                            t.created_by_id.clone(),
                            items.clone(),
                            rules.clone(),
                        ))
                    } else {
                        None
                    }
                });
                if let Some((tid, title, created_by_id, items, rules)) = task_snap {
                    let done = items.iter().filter(|i| i.done).count();
                    let total = items.len();
                    let frac = if total == 0 {
                        0.0
                    } else {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    };
                    let bar_w = ui.available_width();
                    let (bar_rect, bar_resp) =
                        ui.allocate_exact_size(Vec2::new(bar_w, 28.0), egui::Sense::click());
                    let bar_bg = if bar_resp.hovered() {
                        Color32::from_rgb(17, 56, 42)
                    } else {
                        Color32::from_rgb(13, 44, 34)
                    };
                    ui.painter().rect(
                        bar_rect,
                        Rounding::same(8.0),
                        bar_bg,
                        Stroke::new(1.0_f32, Color32::from_rgb(20, 83, 56)),
                    );
                    icons::paint_tool_kind_icon(
                        ui.painter(),
                        egui::pos2(bar_rect.left() + 13.0, bar_rect.center().y - 1.0),
                        12.5,
                        "tasks",
                        EMERALD_BRIGHT,
                    );
                    let hdr_lbl = if total == 0 {
                        title.clone()
                    } else {
                        format!("{} • {}/{} ({:.0}%)", title, done, total, frac * 100.0)
                    };
                    ui.painter().text(
                        egui::pos2(bar_rect.left() + 26.0, bar_rect.center().y - 1.5),
                        egui::Align2::LEFT_CENTER,
                        hdr_lbl,
                        egui::FontId::proportional(11.5),
                        EMERALD_BRIGHT,
                    );
                    icons::paint_chevron_down(
                        ui.painter(),
                        egui::pos2(bar_rect.right() - 12.0, bar_rect.center().y - 1.0),
                        9.0,
                        TEXT_SECONDARY,
                    );
                    let prog_track = egui::Rect::from_min_max(
                        egui::pos2(bar_rect.left() + 6.0, bar_rect.bottom() - 4.0),
                        egui::pos2(bar_rect.right() - 6.0, bar_rect.bottom() - 1.5),
                    );
                    ui.painter().rect_filled(
                        prog_track,
                        Rounding::same(1.5),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                    );
                    if frac > 0.0 {
                        let prog_fill = egui::Rect::from_min_max(
                            prog_track.min,
                            egui::pos2(
                                prog_track.left() + prog_track.width() * frac,
                                prog_track.max.y,
                            ),
                        );
                        ui.painter()
                            .rect_filled(prog_fill, Rounding::same(1.5), EMERALD_BRIGHT);
                    }
                    if bar_resp
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Clique para ver ou editar tarefas aqui no chat")
                        .clicked()
                    {
                        st.chat_tasks_open = !st.chat_tasks_open;
                    }
                    ui.add_space(4.0);

                    if st.chat_tasks_open {
                        let can_add = task_allows(&rules, "add", self_user_id, is_manager, None);
                        let can_edit_any =
                            task_allows(&rules, "edit", self_user_id, is_manager, None);
                        let can_close = is_manager
                            || (!created_by_id.is_empty()
                                && self_user_id == Some(created_by_id.as_str()));

                        let card_resp = egui::Frame::none()
                            .fill(BG_TILE)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(9.0))
                            .inner_margin(egui::Margin::same(8.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}/{} concluidas", done, total))
                                            .size(10.5)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if can_close
                                                && ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("Fechar")
                                                                .size(10.0)
                                                                .color(Color32::from_rgb(
                                                                    252, 165, 165,
                                                                )),
                                                        )
                                                        .fill(Color32::TRANSPARENT),
                                                    )
                                                    .on_hover_text("Encerrar tarefas da sala")
                                                    .clicked()
                                            {
                                                act.tool_cmds.push(cmd_close_tool(&tid));
                                                st.chat_tasks_open = false;
                                            }
                                            if can_edit_any
                                                && done > 0
                                                && ui
                                                    .small_button("Limpar feitas")
                                                    .clicked()
                                            {
                                                act.tool_cmds.push(cmd_task_clear_done(&tid));
                                            }
                                            if ui
                                                .small_button("Abrir painel")
                                                .on_hover_text("Abrir painel completo de Tarefas")
                                                .clicked()
                                            {
                                                st.panel_open = true;
                                                st.active_tool_id = Some(tid.clone());
                                                st.chat_tasks_open = false;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(3.0);

                                if items.is_empty() {
                                    ui.label(
                                        RichText::new("Nenhuma tarefa ainda.")
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                } else {
                                    egui::ScrollArea::vertical()
                                        .id_salt(("chat_inline_tasks", &tid))
                                        .max_height(132.0)
                                        .show(ui, |ui| {
                                            for item in &items {
                                                let can_toggle = task_allows(
                                                    &rules,
                                                    "complete",
                                                    self_user_id,
                                                    is_manager,
                                                    Some(item),
                                                );
                                                let can_remove = task_allows(
                                                    &rules,
                                                    "edit",
                                                    self_user_id,
                                                    is_manager,
                                                    Some(item),
                                                );
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 5.0;
                                                    let (cb_r, cb_resp) = ui.allocate_exact_size(
                                                        Vec2::splat(15.0),
                                                        if can_toggle {
                                                            egui::Sense::click()
                                                        } else {
                                                            egui::Sense::hover()
                                                        },
                                                    );
                                                    ui.painter().rect(
                                                        cb_r,
                                                        Rounding::same(3.5),
                                                        if item.done {
                                                            EMERALD
                                                        } else {
                                                            BG_ELEVATED
                                                        },
                                                        Stroke::new(
                                                            1.0_f32,
                                                            if item.done {
                                                                EMERALD_BRIGHT
                                                            } else {
                                                                BORDER_SUBTLE
                                                            },
                                                        ),
                                                    );
                                                    if item.done {
                                                        icons::paint_checkmark(
                                                            ui.painter(),
                                                            cb_r.center(),
                                                            9.0,
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                    if can_toggle
                                                        && cb_resp
                                                            .on_hover_cursor(
                                                                CursorIcon::PointingHand,
                                                            )
                                                            .clicked()
                                                    {
                                                        act.tool_cmds.push(cmd_task_toggle(
                                                            &tid, &item.id,
                                                        ));
                                                    }

                                                    let mut rt = RichText::new(&item.text)
                                                        .size(11.5)
                                                        .color(if item.done {
                                                            TEXT_MUTED
                                                        } else {
                                                            TEXT_PRIMARY
                                                        });
                                                    if item.done {
                                                        rt = rt.strikethrough();
                                                    }
                                                    let avail_lbl_w = (ui.available_width()
                                                        - if can_remove { 24.0 } else { 4.0 })
                                                    .max(40.0);
                                                    ui.add_sized(
                                                        Vec2::new(avail_lbl_w, 16.0),
                                                        egui::Label::new(rt).truncate(),
                                                    );
                                                    if item.priority == "high"
                                                        || item.priority == "urgent"
                                                    {
                                                        ui.painter().circle_filled(
                                                            egui::pos2(
                                                                cb_r.left() - 2.0,
                                                                cb_r.center().y,
                                                            ),
                                                            2.0,
                                                            GOLD,
                                                        );
                                                    }
                                                    if can_remove && ui.small_button("×").clicked()
                                                    {
                                                        act.tool_cmds.push(cmd_task_remove(
                                                            &tid, &item.id,
                                                        ));
                                                    }
                                                });
                                                ui.add_space(2.0);
                                            }
                                        });
                                }

                                if can_add {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        let ew = (ui.available_width() - 32.0).max(70.0);
                                        let ed = ui.add_sized(
                                            Vec2::new(ew, 22.0),
                                            egui::TextEdit::singleline(&mut st.task_input_draft)
                                                .hint_text("+ Nova tarefa..."),
                                        );
                                        let enter = ed.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let clicked = ui
                                            .add_enabled(
                                                !st.task_input_draft.trim().is_empty(),
                                                egui::Button::new(
                                                    RichText::new("+")
                                                        .size(12.0)
                                                        .semibold()
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(EMERALD)
                                                .rounding(Rounding::same(5.0))
                                                .min_size(Vec2::new(24.0, 22.0)),
                                            )
                                            .clicked();
                                        if (enter || clicked)
                                            && !st.task_input_draft.trim().is_empty()
                                        {
                                            let txt = st.task_input_draft.trim().to_string();
                                            act.tool_cmds.push(cmd_task_add_full(
                                                &tid,
                                                &txt,
                                                None,
                                                "normal",
                                                None,
                                            ));
                                            st.task_input_draft.clear();
                                        }
                                    });
                                }
                            });
                        inline_tasks_h = card_resp.response.rect.height() + 6.0;
                        ui.add_space(4.0);
                    }
                }
            }

            #[cfg(feature = "mod_ferramentas")]
            let poll_creator_open = tools.as_ref().is_some_and(|st| st.chat_poll_open);
            #[cfg(not(feature = "mod_ferramentas"))]
            let poll_creator_open = false;
            #[cfg(feature = "mod_chat_avancado")]
            let adv_extra_h = chat_adv.as_ref().map_or(0.0, |ca| {
                let mut h = 0.0;
                if ca.state.gif_picker_open {
                    h += 210.0;
                }
                if ca.state.emoji_picker_open {
                    h += 195.0;
                }
                if !ca.state.pending_files.is_empty()
                    || ca.state.upload_error.is_some()
                    || ca.state.upload_status.is_some()
                {
                    h += (ca.state.pending_files.len() as f32 * 24.0 + 30.0).min(156.0);
                }
                h
            });
            #[cfg(not(feature = "mod_chat_avancado"))]
            let adv_extra_h = 0.0_f32;
            let input_reserve = 56.0
                + if !typing_names.is_empty() { 18.0 } else { 0.0 }
                + if blocked_notice.is_some() { 20.0 } else { 0.0 }
                + if reply_target.is_some() { 28.0 } else { 0.0 }
                + if poll_creator_open { 188.0 } else { 0.0 }
                + adv_extra_h;
            let _ = (inline_tasks_h, search_bar_h);
            let scroll_h = (ui.available_height() - input_reserve).max(90.0);

            #[cfg(feature = "mod_chat_avancado")]
            let active_query = chat_adv
                .as_ref()
                .filter(|ca| ca.state.search_open)
                .map(|ca| ca.state.search_query.trim().to_ascii_lowercase())
                .filter(|q| !q.is_empty());
            #[cfg(not(feature = "mod_chat_avancado"))]
            let active_query: Option<String> = None;

            let visible_messages: Vec<&ChatMessage> = if let Some(ref q) = active_query {
                messages
                    .iter()
                    .filter(|m| {
                        m.text.to_ascii_lowercase().contains(q)
                            || m.name.to_ascii_lowercase().contains(q)
                            || m.attachments.as_ref().is_some_and(|atts| {
                                atts.iter().any(|a| a.name.to_ascii_lowercase().contains(q))
                            })
                    })
                    .collect()
            } else {
                messages.iter().collect()
            };

            #[cfg(feature = "mod_chat_avancado")]
            if let Some(ref q) = active_query {
                ui.label(
                    RichText::new(format!("{} resultado(s) para \"{}\"", visible_messages.len(), q))
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(2.0);
            }

            egui::ScrollArea::vertical()
                .id_salt("golive_room_chat_scroll")
                .max_height(scroll_h)
                .stick_to_bottom(active_query.is_none())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    #[cfg(feature = "mod_ferramentas")]
                    let has_polls = tools
                        .as_ref()
                        .is_some_and(|st| st.tools.iter().any(|t| matches!(t.payload, ToolPayload::Poll { .. })));
                    #[cfg(not(feature = "mod_ferramentas"))]
                    let has_polls = false;
                    if visible_messages.is_empty() && !has_polls {
                        let center_pad = ((scroll_h - 24.0) * 0.45).max(16.0);
                        ui.add_space(center_pad);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(if active_query.is_some() {
                                    "Nenhuma mensagem encontrada."
                                } else {
                                    "Nenhuma mensagem ainda."
                                })
                                .size(12.0)
                                .color(TEXT_MUTED),
                            );
                        });
                    }

                    for m in visible_messages {
                        let is_mine = self_id.is_some() && self_id == Some(m.from.as_str());
                        ui.add_space(4.0);
                        egui::Frame::none()
                            .fill(if is_mine {
                                BLUE.linear_multiply(0.10)
                            } else {
                                BG_ELEVATED.linear_multiply(0.42)
                            })
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                            .show(ui, |ui| {
                                if let Some(ref rt) = m.reply_to {
                                    ui.label(
                                        RichText::new(format!(
                                            "↳ {}: {}",
                                            rt.name,
                                            rt.text.as_deref().unwrap_or("[midia]")
                                        ))
                                        .size(10.5)
                                        .color(TEXT_MUTED),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let author = if m.is_guest == Some(true) {
                                        format!("{} (guest)", m.name)
                                    } else {
                                        m.name.clone()
                                    };
                                    let author_col = if let Some([r, g, b]) =
                                        resolve_name_color_rgb(m.name_color.as_deref())
                                    {
                                        Color32::from_rgb(r, g, b)
                                    } else if is_mine {
                                        BLUE_LIGHT
                                    } else {
                                        EMERALD
                                    };
                                    ui.label(
                                        RichText::new(author)
                                            .size(12.0)
                                            .semibold()
                                            .color(author_col),
                                    );
                                    if let Some(tone) =
                                        m.flags.as_deref().and_then(verified_badge_tone)
                                    {
                                        let (r, _) = ui.allocate_exact_size(
                                            Vec2::new(11.0, 12.0),
                                            egui::Sense::hover(),
                                        );
                                        icons::paint_verified_seal(
                                            ui.painter(),
                                            r.center(),
                                            4.8,
                                            tone,
                                        );
                                    }
                                    if m.ts > 0 {
                                        ui.label(
                                            RichText::new(format_hhmm(m.ts))
                                                .size(10.0)
                                                .color(TEXT_MUTED),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Responder").clicked() {
                                                *reply_target = Some(ChatReplyTo {
                                                    id: m.id.clone(),
                                                    name: m.name.clone(),
                                                    text: Some(m.text.chars().take(80).collect()),
                                                    kind: m.kind.clone(),
                                                });
                                            }
                                        },
                                    );
                                });

                                if !m.text.is_empty() {
                                    // O markdown do site (`Markdown compact`)
                                    let mut md_style = crate::ui::chat_markdown::MdStyle::chat(12.5, TEXT_PRIMARY);
                                    md_style.compact = true;
                                    let w = ui.available_width().max(40.0);
                                    #[cfg(feature = "mod_chat_avancado")]
                                    let emojis_map = chat_adv.as_ref().map(|ca| ca.custom_emojis);
                                    #[cfg(not(feature = "mod_chat_avancado"))]
                                    let emojis_map = None;
                                    if let Some(url) = crate::ui::chat_markdown::show(ui, &m.text, &md_style, w, emojis_map, None) {
                                        crate::ui::external_link::request(&url);
                                    }
                                }
                                if m.kind.as_deref() == Some("gif") {
                                    if let Some(ref url) = m.url {
                                        #[cfg(feature = "mod_chat_avancado")]
                                        let handled = if let Some(ref mut ca) = chat_adv {
                                            ca.state.request_gif_anim(url, ui.ctx());
                                            if let Some((tid, tsz)) = ca
                                                .state
                                                .current_gif_frame(url, ui.ctx())
                                                .or_else(|| ca.image_textures.get(url).copied())
                                            {
                                                let max_w = (ui.available_width() - 6.0).clamp(80.0, 230.0);
                                                let tsz = tsz.max(Vec2::splat(1.0));
                                                let scale = (max_w / tsz.x).min(155.0 / tsz.y).min(1.0);
                                                let draw_sz = tsz * scale;
                                                let (r, resp) = ui.allocate_exact_size(draw_sz, Sense::click());
                                                ui.painter().image(
                                                    tid,
                                                    r,
                                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                    Color32::WHITE,
                                                );
                                                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                                    act.open_lightbox = Some(url.clone());
                                                }
                                            } else {
                                                ui.label(RichText::new("[GIF carregando...]").size(11.0).color(TEXT_MUTED));
                                            }
                                            true
                                        } else {
                                            false
                                        };
                                        #[cfg(not(feature = "mod_chat_avancado"))]
                                        let handled = false;
                                        if !handled {
                                            ui.label(
                                                RichText::new(format!("[GIF] {}", url))
                                                    .size(11.0)
                                                    .color(TEXT_SECONDARY),
                                            );
                                        }
                                    }
                                }
                                if let Some(ref imgs) = m.images {
                                    if !imgs.is_empty() {
                                        #[cfg(feature = "mod_chat_avancado")]
                                        let handled = if let Some(ref ca) = chat_adv {
                                            let max_w = if imgs.len() == 1 {
                                                (ui.available_width() - 6.0).clamp(80.0, 230.0)
                                            } else {
                                                112.0
                                            };
                                            ui.horizontal_wrapped(|ui| {
                                                for url in imgs {
                                                    if let Some(&(tid, tsz)) = ca.image_textures.get(url) {
                                                        let tsz = tsz.max(Vec2::splat(1.0));
                                                        let scale = (max_w / tsz.x).min(150.0 / tsz.y).min(1.0);
                                                        let draw_sz = tsz * scale;
                                                        let (r, resp) = ui.allocate_exact_size(draw_sz, Sense::click());
                                                        ui.painter().image(
                                                            tid,
                                                            r,
                                                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                            Color32::WHITE,
                                                        );
                                                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                                            act.open_lightbox = Some(url.clone());
                                                        }
                                                    } else {
                                                        let lbl = ui.add(
                                                            egui::Button::new(RichText::new("🖼 Carregando...").size(11.0).color(TEXT_SECONDARY))
                                                                .fill(BG_SURFACE),
                                                        );
                                                        if lbl.clicked() {
                                                            act.open_lightbox = Some(url.clone());
                                                        }
                                                    }
                                                }
                                            });
                                            true
                                        } else {
                                            false
                                        };
                                        #[cfg(not(feature = "mod_chat_avancado"))]
                                        let handled = false;
                                        if !handled {
                                            ui.label(
                                                RichText::new(format!(
                                                    "[{} imagem(ns) anexada(s)]",
                                                    imgs.len()
                                                ))
                                                .size(11.0)
                                                .color(TEXT_SECONDARY),
                                            );
                                        }
                                    }
                                }
                                if let Some(ref atts) = m.attachments {
                                    if !atts.is_empty() {
                                        #[cfg(feature = "mod_chat_avancado")]
                                        let handled = if let Some(ref ca) = chat_adv {
                                            for att in atts {
                                                ui.add_space(2.0);
                                                if let Some(ref vo_id) = att.view_once {
                                                    if !ca.state.vo_statuses.contains_key(vo_id)
                                                        && !ca.state.vo_fetching.contains(vo_id)
                                                    {
                                                        act.fetch_view_once.push(vo_id.clone());
                                                    }
                                                    let st_opt = ca.state.vo_statuses.get(vo_id);
                                                    let what = if att.mime_type == "image/gif" {
                                                        "GIF unico (1x)"
                                                    } else if att.mime_type.starts_with("image/") {
                                                        "Foto unica (1x)"
                                                    } else if att.kind == "video" {
                                                        "Video unico (1x)"
                                                    } else {
                                                        "Audio unico (1x)"
                                                    };
                                                    let (detail, clickable, tint) = match st_opt {
                                                        None => ("Verificando...".to_string(), false, TEXT_MUTED),
                                                        Some(s) if s.mine => (format!("Enviado por voce • {} visualizacao(oes)", s.views), false, TEXT_MUTED),
                                                        Some(s) if s.viewed_by_me => ("Ja visualizado".to_string(), false, TEXT_MUTED),
                                                        Some(s) if !s.available => ("Expirado".to_string(), false, TEXT_MUTED),
                                                        Some(_) => ("Clique para abrir (1x)".to_string(), true, Color32::WHITE),
                                                    };
                                                    let btn = egui::Frame::none()
                                                        .fill(if clickable { BLUE.linear_multiply(0.28) } else { BG_SURFACE })
                                                        .stroke(Stroke::new(1.0_f32, if clickable { BLUE } else { BORDER_SUBTLE }))
                                                        .rounding(Rounding::same(8.0))
                                                        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.label(RichText::new(what).size(11.5).semibold().color(tint));
                                                                ui.label(RichText::new(format!("• {}", detail)).size(10.5).color(TEXT_SECONDARY));
                                                            });
                                                        });
                                                    if clickable {
                                                        let r = ui.interact(btn.response.rect, ui.id().with(("vo_card", vo_id)), Sense::click())
                                                            .on_hover_cursor(CursorIcon::PointingHand);
                                                        if r.clicked() {
                                                            act.open_view_once = Some((vo_id.clone(), what.to_string()));
                                                        }
                                                    }
                                                } else {
                                                    let ext = crate::net::chat_adv::file_extension_upper(&att.name);
                                                    let size_s = crate::net::chat_adv::format_bytes_pt(att.size);
                                                    egui::Frame::none()
                                                        .fill(BG_SURFACE)
                                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                        .rounding(Rounding::same(8.0))
                                                        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                if !ext.is_empty() {
                                                                    ui.label(RichText::new(ext).size(10.0).semibold().color(BLUE_LIGHT));
                                                                }
                                                                ui.add(egui::Label::new(RichText::new(&att.name).size(11.5).color(TEXT_PRIMARY)).truncate());
                                                                if att.size > 0 {
                                                                    ui.label(RichText::new(size_s).size(10.0).color(TEXT_MUTED));
                                                                }
                                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                    if ui.small_button("Abrir").clicked() {
                                                                        crate::ui::external_link::request(&att.url);
                                                                    }
                                                                });
                                                            });
                                                        });
                                                }
                                            }
                                            true
                                        } else {
                                            false
                                        };
                                        #[cfg(not(feature = "mod_chat_avancado"))]
                                        let handled = false;
                                        if !handled {
                                            ui.label(
                                                RichText::new(format!("[{} arquivo(s) anexado(s)]", atts.len()))
                                                    .size(11.0)
                                                    .color(TEXT_SECONDARY),
                                            );
                                        }
                                    }
                                }
                            });
                    }

                    // Enquetes ativas da sala renderizadas dentro do chat
                    #[cfg(feature = "mod_ferramentas")]
                    if let Some(ref st) = tools {
                        for tool in &st.tools {
                            let ToolPayload::Poll {
                                ref question,
                                ref options,
                                multi,
                                closed,
                                ref counts,
                                total_voters,
                                ref mine,
                                anonymous,
                                ends_at,
                            } = tool.payload
                            else {
                                continue;
                            };
                            let can_vote = !closed && can_use_tool(tool, self_user_id, is_manager);
                            let can_close = !closed
                                && (is_manager
                                    || (!tool.created_by_id.is_empty()
                                        && self_user_id == Some(tool.created_by_id.as_str())));
                            let total_votes: u64 = counts.iter().sum::<u64>().max(1);

                            ui.add_space(6.0);
                            egui::Frame::none()
                                .fill(BG_TILE)
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(20, 83, 56)))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(egui::Margin::same(9.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(if closed {
                                                "ENQUETE ENCERRADA"
                                            } else {
                                                "ENQUETE"
                                            })
                                            .size(9.5)
                                            .semibold()
                                            .color(if closed { TEXT_MUTED } else { EMERALD_BRIGHT }),
                                        );
                                        if multi && !closed {
                                            ui.label(
                                                RichText::new("• Múltipla escolha")
                                                    .size(9.5)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        if anonymous {
                                            ui.label(
                                                RichText::new("• Anônima")
                                                    .size(9.5)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        if let Some(end_ms) = ends_at.filter(|_| !closed) {
                                            let now_ms = std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .map(|d| d.as_millis() as u64)
                                                .unwrap_or(0);
                                            if end_ms > now_ms {
                                                let rem = (end_ms - now_ms) / 1000;
                                                ui.label(
                                                    RichText::new(format!("• {}s", rem))
                                                        .size(9.5)
                                                        .color(GOLD),
                                                );
                                                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                                            }
                                        }
                                        if can_close {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("Encerrar").clicked() {
                                                        act.poll_close = Some(tool.id.clone());
                                                    }
                                                },
                                            );
                                        }
                                    });
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(question)
                                            .size(12.5)
                                            .semibold()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.add_space(4.0);

                                    for (idx, opt) in options.iter().enumerate() {
                                        let count = counts.get(idx).copied().unwrap_or(0);
                                        let pct = ((count as f32 / total_votes as f32) * 100.0).round() as u32;
                                        let selected = mine.contains(&opt.id);
                                        let row_w = ui.available_width();
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(row_w, 26.0),
                                            if can_vote {
                                                egui::Sense::click()
                                            } else {
                                                egui::Sense::hover()
                                            },
                                        );
                                        ui.painter().rect(
                                            rect,
                                            Rounding::same(6.0),
                                            BG_ELEVATED,
                                            Stroke::new(
                                                1.0_f32,
                                                if selected { EMERALD } else { BORDER_SUBTLE },
                                            ),
                                        );
                                        if pct > 0 {
                                            let fill_w = (rect.width() * (pct as f32 / 100.0)).max(6.0);
                                            let fill_rect = egui::Rect::from_min_size(
                                                rect.min,
                                                Vec2::new(fill_w, rect.height()),
                                            );
                                            ui.painter().rect_filled(
                                                fill_rect,
                                                Rounding::same(6.0),
                                                if selected {
                                                    Color32::from_rgba_unmultiplied(16, 185, 129, 72)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(255, 255, 255, 20)
                                                },
                                            );
                                        }
                                        let ind_center = egui::pos2(rect.left() + 14.0, rect.center().y);
                                        if multi {
                                            let ind_rect = egui::Rect::from_center_size(ind_center, Vec2::splat(13.0));
                                            if selected {
                                                ui.painter().rect_filled(ind_rect, Rounding::same(3.0), Color32::from_rgb(5, 150, 105));
                                                crate::ui::icons::paint_checkmark(ui.painter(), ind_center, 8.5, Color32::WHITE);
                                            } else {
                                                ui.painter().rect_stroke(ind_rect, Rounding::same(3.0), Stroke::new(1.4_f32, Color32::from_rgb(110, 113, 124)));
                                            }
                                        } else if selected {
                                            ui.painter().circle_filled(ind_center, 6.5, Color32::from_rgb(5, 150, 105));
                                            crate::ui::icons::paint_checkmark(ui.painter(), ind_center, 8.5, Color32::WHITE);
                                        } else {
                                            ui.painter().circle_stroke(ind_center, 6.5, Stroke::new(1.4_f32, Color32::from_rgb(110, 113, 124)));
                                        }
                                        ui.painter().text(
                                            egui::pos2(rect.left() + 26.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &opt.text,
                                            egui::FontId::proportional(11.5),
                                            TEXT_PRIMARY,
                                        );
                                        ui.painter().text(
                                            egui::pos2(rect.right() - 8.0, rect.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            format!("{}% ({})", pct, count),
                                            egui::FontId::proportional(10.5),
                                            TEXT_SECONDARY,
                                        );
                                        if can_vote
                                            && resp
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .clicked()
                                        {
                                            let next_ids = if multi {
                                                let mut next = mine.clone();
                                                if let Some(p) = next.iter().position(|x| x == &opt.id) {
                                                    next.remove(p);
                                                } else {
                                                    next.push(opt.id.clone());
                                                }
                                                next
                                            } else if selected {
                                                Vec::new()
                                            } else {
                                                vec![opt.id.clone()]
                                            };
                                            act.poll_vote = Some((tool.id.clone(), next_ids));
                                        }
                                        ui.add_space(2.0);
                                    }

                                    ui.label(
                                        RichText::new(format!("{} voto(s)", total_voters))
                                            .size(10.5)
                                            .color(TEXT_MUTED),
                                    );
                                });
                        }
                    }
                });

            #[cfg(feature = "mod_ferramentas")]
            if let Some(ref mut st) = tools {
                if st.chat_poll_open {
                    ui.add_space(4.0);
                    egui::Frame::none()
                        .fill(BG_TILE)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Nova enquete no chat")
                                        .size(11.5)
                                        .semibold()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("×").clicked() {
                                        st.chat_poll_open = false;
                                    }
                                });
                            });
                            ui.add(
                                egui::TextEdit::singleline(&mut st.chat_poll_question)
                                    .desired_width(ui.available_width())
                                    .hint_text("Pergunta da enquete..."),
                            );
                            ui.add_space(3.0);
                            let opt_count = st.chat_poll_options.len();
                            let mut remove_idx: Option<usize> = None;
                            for idx in 0..opt_count {
                                ui.horizontal(|ui| {
                                    let w = (ui.available_width() - if opt_count > 2 { 26.0 } else { 0.0 }).max(80.0);
                                    ui.add_sized(
                                        Vec2::new(w, 22.0),
                                        egui::TextEdit::singleline(&mut st.chat_poll_options[idx])
                                            .hint_text(format!("Opcao {}", idx + 1)),
                                    );
                                    if opt_count > 2 && ui.small_button("×").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                            }
                            if let Some(rm) = remove_idx {
                                st.chat_poll_options.remove(rm);
                            }
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut st.chat_poll_multi, "Multipla");
                                if st.chat_poll_options.len() < 10 && ui.small_button("+ Opcao").clicked() {
                                    st.chat_poll_options.push(String::new());
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let valid_opts: Vec<String> = st
                                        .chat_poll_options
                                        .iter()
                                        .map(|s| s.trim().to_string())
                                        .filter(|s| !s.is_empty())
                                        .collect();
                                    let can_submit = !st.chat_poll_question.trim().is_empty() && valid_opts.len() >= 2;
                                    if ui
                                        .add_enabled(
                                            can_submit,
                                            egui::Button::new(RichText::new("Criar").size(11.0).color(Color32::WHITE))
                                                .fill(EMERALD)
                                                .rounding(Rounding::same(6.0)),
                                        )
                                        .clicked()
                                    {
                                        act.create_poll = Some((
                                            st.chat_poll_question.trim().to_string(),
                                            valid_opts,
                                            st.chat_poll_multi,
                                        ));
                                        st.chat_poll_question.clear();
                                        st.chat_poll_options = vec![String::new(), String::new()];
                                        st.chat_poll_multi = false;
                                        st.chat_poll_open = false;
                                    }
                                });
                            });
                        });
                }
            }

            if !typing_names.is_empty() {
                let lbl = if typing_names.len() == 1 {
                    format!("{} esta digitando...", typing_names[0])
                } else {
                    format!("{} pessoas digitando...", typing_names.len())
                };
                ui.label(RichText::new(lbl).size(10.5).italics().color(TEXT_MUTED));
            }

            if let Some(ref rt) = reply_target.clone() {
                egui::Frame::none()
                    .fill(BG_ELEVATED)
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Respondendo a {}", rt.name))
                                    .size(11.0)
                                    .color(BLUE_LIGHT),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("x").clicked() {
                                        act.clear_reply = true;
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(3.0);
            }

            #[cfg(feature = "mod_chat_avancado")]
            if let Some(ref mut ca) = chat_adv {
                if ca.state.gif_picker_open {
                    ui.add_space(4.0);
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 28.0).max(80.0);
                                let q_resp = ui.add_sized(
                                    Vec2::new(w, 24.0),
                                    egui::TextEdit::singleline(&mut ca.state.gif_query)
                                        .hint_text("Buscar GIFs (Giphy)..."),
                                );
                                if q_resp.changed() {
                                    ca.state.gif_query_changed_at = Some(std::time::Instant::now());
                                }
                                if ui.small_button("×").clicked() {
                                    ca.state.gif_picker_open = false;
                                }
                            });
                            ui.add_space(4.0);
                            if let Some(ref err) = ca.state.gif_error {
                                ui.label(RichText::new(err).size(11.0).color(RED));
                            } else if ca.state.gif_loading && ca.state.gif_results.is_empty() {
                                ui.label(RichText::new("Buscando GIFs...").size(11.5).color(TEXT_MUTED));
                            } else {
                                let cell_w = ((ui.available_width() - 16.0) / 3.0).clamp(58.0, 96.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("gif_picker_grid")
                                    .max_height(155.0)
                                    .show(ui, |ui| {
                                        let mut picked_url: Option<String> = None;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                            for gif in &ca.state.gif_results {
                                                let (r, resp) = ui.allocate_exact_size(Vec2::splat(cell_w), Sense::click());
                                                ui.painter().rect_filled(r, Rounding::same(6.0), BG_SURFACE);
                                                if let Some(&(tid, _)) = ca.image_textures.get(&gif.preview_url) {
                                                    ui.painter().image(
                                                        tid,
                                                        r,
                                                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                        Color32::WHITE,
                                                    );
                                                } else {
                                                    ui.painter().text(
                                                        r.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        "GIF",
                                                        egui::FontId::proportional(10.5),
                                                        TEXT_MUTED,
                                                    );
                                                }
                                                if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(&gif.title).clicked() {
                                                    picked_url = Some(gif.url.clone());
                                                }
                                            }
                                        });
                                        if let Some(url) = picked_url {
                                            act.send_gif = Some((url, reply_target.clone()));
                                            ca.state.gif_picker_open = false;
                                        }
                                    });
                            }
                        });
                } else if ca.state.emoji_picker_open {
                    ui.add_space(4.0);
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if ui.selectable_label(!ca.state.emoji_tab_unicode, RichText::new("Customizados").size(11.0).semibold()).clicked() {
                                    ca.state.emoji_tab_unicode = false;
                                }
                                if ui.selectable_label(ca.state.emoji_tab_unicode, RichText::new("Padrão").size(11.0).semibold()).clicked() {
                                    ca.state.emoji_tab_unicode = true;
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("×").clicked() {
                                        ca.state.emoji_picker_open = false;
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            ui.add_sized(
                                Vec2::new(ui.available_width(), 24.0),
                                egui::TextEdit::singleline(&mut ca.state.emoji_query)
                                    .hint_text("Filtrar emojis..."),
                            );
                            ui.add_space(4.0);
                            let q = ca.state.emoji_query.trim().to_ascii_lowercase();
                            let mut insert_tok: Option<String> = None;
                            if ca.state.emoji_tab_unicode {
                                egui::ScrollArea::vertical()
                                    .id_salt("unicode_emoji_picker")
                                    .max_height(145.0)
                                    .show(ui, |ui| {
                                        for (grp, items) in crate::ui::chat_adv_view::UNICODE_EMOJI_GROUPS {
                                            let matching: Vec<_> = items
                                                .iter()
                                                .filter(|(code, _)| q.is_empty() || code.contains(&q))
                                                .collect();
                                            if matching.is_empty() {
                                                continue;
                                            }
                                            ui.label(RichText::new(*grp).size(10.5).semibold().color(TEXT_MUTED));
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                                for (code, ch) in matching {
                                                    if ui.add_sized(Vec2::splat(26.0), egui::Button::new(RichText::new(*ch).size(16.0)).fill(Color32::TRANSPARENT))
                                                        .on_hover_text(format!(":{code}:"))
                                                        .clicked()
                                                    {
                                                        insert_tok = Some((*ch).to_string());
                                                    }
                                                }
                                            });
                                            ui.add_space(3.0);
                                        }
                                    });
                            } else if ca.state.emoji_loading && ca.state.emoji_set.is_none() {
                                ui.label(RichText::new("Carregando emojis...").size(11.5).color(TEXT_MUTED));
                            } else if let Some(ref set) = ca.state.emoji_set {
                                if !set.can_custom {
                                    ui.label(RichText::new("Emojis personalizados desativados nesta sala. Veja a aba Padrão.").size(11.0).color(TEXT_MUTED));
                                } else if set.sources.is_empty() {
                                    ui.label(RichText::new("Nenhum emoji personalizado disponivel.").size(11.0).color(TEXT_MUTED));
                                } else {
                                    egui::ScrollArea::vertical()
                                        .id_salt("custom_emoji_picker")
                                        .max_height(145.0)
                                        .show(ui, |ui| {
                                            for src in &set.sources {
                                                let matching: Vec<_> = src
                                                    .emojis
                                                    .iter()
                                                    .filter(|e| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
                                                    .collect();
                                                if matching.is_empty() {
                                                    continue;
                                                }
                                                ui.label(RichText::new(&src.name).size(10.5).semibold().color(TEXT_MUTED));
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                                    for em in matching {
                                                        let sense = if em.usable { Sense::click() } else { Sense::hover() };
                                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), sense);
                                                        if resp.hovered() && em.usable {
                                                            ui.painter().rect_filled(r, Rounding::same(6.0), BORDER_SUBTLE);
                                                        }
                                                        if let Some(&tid) = ca.custom_emojis.get(&em.id) {
                                                            ui.painter().image(
                                                                tid,
                                                                r.shrink(2.0),
                                                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                                if em.usable { Color32::WHITE } else { Color32::from_white_alpha(90) },
                                                            );
                                                        } else {
                                                            ui.painter().text(
                                                                r.center(),
                                                                egui::Align2::CENTER_CENTER,
                                                                format!(":{}:", em.name.chars().take(3).collect::<String>()),
                                                                egui::FontId::proportional(9.5),
                                                                TEXT_MUTED,
                                                            );
                                                        }
                                                        let tip = if em.usable {
                                                            format!(":{}:", em.name)
                                                        } else {
                                                            format!(":{}: (indisponivel aqui)", em.name)
                                                        };
                                                        if resp.on_hover_text(tip).clicked() && em.usable {
                                                            let prefix = if em.animated { "<a:" } else { "<:" };
                                                            insert_tok = Some(format!("{}{}:{}>", prefix, em.name, em.id));
                                                        }
                                                    }
                                                });
                                                ui.add_space(3.0);
                                            }
                                        });
                                }
                            } else {
                                ui.label(RichText::new("Entre em uma conta para emojis customizados (ou use a aba Padrão).").size(11.0).color(TEXT_MUTED));
                            }
                            if let Some(tok) = insert_tok {
                                if !draft.is_empty() && !draft.ends_with(' ') {
                                    draft.push(' ');
                                }
                                draft.push_str(&tok);
                                draft.push(' ');
                                ca.state.emoji_picker_open = false;
                            }
                        });
                }

                if !ca.state.pending_files.is_empty()
                    || ca.state.upload_error.is_some()
                    || ca.state.upload_status.is_some()
                {
                    ui.add_space(4.0);
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            if let Some(ref err) = ca.state.upload_error {
                                ui.label(RichText::new(err).size(11.0).color(RED));
                            } else if let Some(ref st_msg) = ca.state.upload_status {
                                ui.label(RichText::new(st_msg).size(11.0).color(BLUE_LIGHT));
                            }
                            let mut rm_idx: Option<usize> = None;
                            for (idx, f) in ca.state.pending_files.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&f.name).size(11.0).color(TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    );
                                    ui.label(
                                        RichText::new(crate::net::chat_adv::format_bytes_pt(f.size))
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("×").clicked() {
                                            rm_idx = Some(idx);
                                        }
                                        if crate::net::chat_adv::is_view_once_mime(&f.mime) {
                                            if f.view_once {
                                                let wm_btn = egui::Button::new(
                                                    RichText::new("Marca").size(10.0).color(Color32::WHITE),
                                                )
                                                .fill(if f.watermark { EMERALD } else { BG_SURFACE });
                                                if ui.add(wm_btn).on_hover_text("Desenhar nome do visualizador na midia 1x").clicked() {
                                                    f.watermark = !f.watermark;
                                                }
                                            }
                                            let vo_btn = egui::Button::new(
                                                RichText::new("1x").size(10.0).color(Color32::WHITE),
                                            )
                                            .fill(if f.view_once { BLUE } else { BG_SURFACE });
                                            if ui.add(vo_btn).on_hover_text("Alternar visualizacao unica (1x)").clicked() {
                                                f.view_once = !f.view_once;
                                            }
                                        }
                                    });
                                });
                            }
                            if let Some(i) = rm_idx {
                                ca.state.pending_files.remove(i);
                            }
                        });
                }
            }

            #[cfg(feature = "mod_chat_avancado")]
            if let Some(ref ca) = chat_adv {
                if let Some(colon_pos) = draft.rfind(':') {
                    let prefix_ok = colon_pos == 0 || draft[..colon_pos].chars().last().is_some_and(|c| c.is_whitespace());
                    let query = &draft[colon_pos + 1..];
                    if prefix_ok && query.len() >= 2 && query.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                        let q_low = query.to_ascii_lowercase();
                        let mut matches: Vec<(String, String, Option<egui::TextureId>)> = Vec::new();
                        if let Some(ref set) = ca.state.emoji_set {
                            if set.can_custom {
                                for src in &set.sources {
                                    for em in &src.emojis {
                                        if em.usable && em.name.to_ascii_lowercase().contains(&q_low) {
                                            let pfx = if em.animated { "<a:" } else { "<:" };
                                            matches.push((
                                                format!(":{}:", em.name),
                                                format!("{pfx}{}:{}> ", em.name, em.id),
                                                ca.custom_emojis.get(&em.id).copied(),
                                            ));
                                            if matches.len() >= 8 {
                                                break;
                                            }
                                        }
                                    }
                                    if matches.len() >= 8 {
                                        break;
                                    }
                                }
                            }
                        }
                        if matches.len() < 8 {
                            for (_, items) in crate::ui::chat_adv_view::UNICODE_EMOJI_GROUPS {
                                for &(code, ch) in *items {
                                    if code.contains(&q_low) {
                                        matches.push((format!("{ch} :{code}:"), format!("{ch} "), None));
                                        if matches.len() >= 8 {
                                            break;
                                        }
                                    }
                                }
                                if matches.len() >= 8 {
                                    break;
                                }
                            }
                        }
                        if !matches.is_empty() {
                            ui.add_space(4.0);
                            egui::Frame::none()
                                .fill(BG_ELEVATED)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                        let mut chosen_rep: Option<String> = None;
                                        for (label, tok, tid_opt) in matches {
                                            let btn = ui.horizontal(|ui| {
                                                if let Some(tid) = tid_opt {
                                                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                                    ui.painter().image(
                                                        tid,
                                                        ir,
                                                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                        Color32::WHITE,
                                                    );
                                                }
                                                ui.small_button(RichText::new(&label).size(11.0).color(TEXT_PRIMARY)).clicked()
                                            }).inner;
                                            if btn {
                                                chosen_rep = Some(tok);
                                            }
                                        }
                                        if let Some(tok) = chosen_rep {
                                            draft.replace_range(colon_pos.., &tok);
                                        }
                                    });
                                });
                        }
                    }
                }
            }

            // Composer do site (desk): rounded-[1rem] border-zinc-700 bg-zinc-900 p-1, botoes h-9.
            egui::Frame::none()
                .fill(BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, crate::ui::theme::BORDER_STRONG))
                .rounding(Rounding::same(16.0))
                .inner_margin(egui::Margin::same(4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        let _ = (can_create_tools, &tools);

                        #[cfg(feature = "mod_chat_avancado")]
                        let (show_adv_btns, has_pending, can_gif_here, can_emoji_here, can_attach_here) =
                            if let Some(ref mut ca) = chat_adv {
                                let has_p = !ca.state.pending_files.is_empty();
                                let plus_menu_id = egui::Id::new("chat_plus_menu_open");
                                let mut plus_open: bool = ui
                                    .ctx()
                                    .data(|d| d.get_temp(plus_menu_id))
                                    .unwrap_or(false);
                                let mut plus_slot_rect = egui::Rect::NOTHING;
                                let mut plus_clicked_this_frame = false;

                                if ca.can_image && can_chat {
                                    let (slot, plus_btn) =
                                        ui.allocate_exact_size(Vec2::new(32.0, 36.0), Sense::click());
                                    plus_slot_rect = slot;
                                    let (fill, stroke, col) = if plus_open || has_p {
                                        (
                                            Color32::from_rgb(56, 63, 76),
                                            Stroke::new(1.5_f32, Color32::WHITE),
                                            Color32::WHITE,
                                        )
                                    } else if plus_btn.hovered() {
                                        (
                                            Color32::from_rgb(58, 66, 78),
                                            Stroke::new(1.0_f32, crate::ui::theme::BORDER_STRONG),
                                            TEXT_PRIMARY,
                                        )
                                    } else {
                                        (
                                            Color32::from_rgb(42, 49, 60),
                                            Stroke::new(1.0_f32, BORDER_SUBTLE),
                                            TEXT_SECONDARY,
                                        )
                                    };
                                    ui.painter().circle(slot.center(), 13.0, fill, stroke);
                                    icons::paint_plus(ui.painter(), slot.center(), 11.0, col);
                                    let plus_btn = plus_btn
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text("Anexar imagem, foto, vídeo ou arquivo");
                                    if plus_btn.clicked() {
                                        plus_open = !plus_open;
                                        plus_clicked_this_frame = true;
                                        ui.ctx().data_mut(|d| d.insert_temp(plus_menu_id, plus_open));
                                    }
                                } else if plus_open {
                                    plus_open = false;
                                    ui.ctx().data_mut(|d| d.insert_temp(plus_menu_id, false));
                                }

                                if plus_open && plus_slot_rect != egui::Rect::NOTHING {
                                    let menu_w = 212.0_f32;
                                    let menu_pos = egui::pos2(
                                        (plus_slot_rect.left() - 4.0).max(8.0),
                                        plus_slot_rect.top() - 8.0,
                                    );
                                    let area_resp = egui::Area::new(egui::Id::new("chat_plus_attach_menu"))
                                        .order(egui::Order::Foreground)
                                        .pivot(egui::Align2::LEFT_BOTTOM)
                                        .fixed_pos(menu_pos)
                                        .show(ui.ctx(), |ui| {
                                            egui::Frame::none()
                                                .fill(Color32::from_rgb(31, 34, 42))
                                                .stroke(Stroke::new(1.0_f32, crate::ui::theme::BORDER_STRONG))
                                                .rounding(Rounding::same(10.0))
                                                .inner_margin(egui::Margin::symmetric(6.0, 6.0))
                                                .show(ui, |ui| {
                                                    ui.set_width(menu_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    let items: [(ChatPickKind, &str, Option<&str>); 4] = [
                                                        (ChatPickKind::Image, "Imagem", None),
                                                        (ChatPickKind::TakePhoto, "Tirar foto", None),
                                                        (ChatPickKind::Video, "Vídeo", Some("até 200 MB")),
                                                        (ChatPickKind::AnyFile, "Arquivo", Some("até 200 MB")),
                                                    ];
                                                    for (kind, label, sub) in items {
                                                        let row_h = if sub.is_some() { 42.0 } else { 32.0 };
                                                        let (row_r, row_resp) = ui.allocate_exact_size(
                                                            Vec2::new(menu_w, row_h),
                                                            Sense::click(),
                                                        );
                                                        if row_resp.hovered() {
                                                            ui.painter().rect_filled(
                                                                row_r,
                                                                Rounding::same(7.0),
                                                                Color32::from_rgb(44, 48, 59),
                                                            );
                                                        }
                                                        let icon_c = egui::pos2(row_r.left() + 18.0, row_r.center().y);
                                                        let col = if row_resp.hovered() {
                                                            Color32::WHITE
                                                        } else {
                                                            TEXT_PRIMARY
                                                        };
                                                        match kind {
                                                            ChatPickKind::Image => {
                                                                crate::ui::svg_icon::paint(
                                                                    ui.painter(),
                                                                    "md_outline_image",
                                                                    crate::ui::svg_icon::MD_OUTLINE_IMAGE,
                                                                    icon_c,
                                                                    17.0,
                                                                    col,
                                                                );
                                                            }
                                                            ChatPickKind::TakePhoto => {
                                                                icons::paint_camera(ui.painter(), icon_c, 16.0, col);
                                                            }
                                                            ChatPickKind::Video => {
                                                                crate::ui::svg_icon::paint(
                                                                    ui.painter(),
                                                                    "md_outline_ondemand_video",
                                                                    crate::ui::svg_icon::MD_OUTLINE_ONDEMAND_VIDEO,
                                                                    icon_c,
                                                                    17.0,
                                                                    col,
                                                                );
                                                            }
                                                            ChatPickKind::AnyFile => {
                                                                icons::paint_paperclip(ui.painter(), icon_c, 15.0, col);
                                                            }
                                                        }
                                                        let text_x = row_r.left() + 36.0;
                                                        if let Some(sub_txt) = sub {
                                                            ui.painter().text(
                                                                egui::pos2(text_x, row_r.top() + 8.0),
                                                                egui::Align2::LEFT_TOP,
                                                                label,
                                                                egui::FontId::proportional(13.0),
                                                                col,
                                                            );
                                                            ui.painter().text(
                                                                egui::pos2(text_x, row_r.top() + 24.0),
                                                                egui::Align2::LEFT_TOP,
                                                                sub_txt,
                                                                egui::FontId::proportional(11.0),
                                                                TEXT_MUTED,
                                                            );
                                                        } else {
                                                            ui.painter().text(
                                                                egui::pos2(text_x, row_r.center().y),
                                                                egui::Align2::LEFT_CENTER,
                                                                label,
                                                                egui::FontId::proportional(13.0),
                                                                col,
                                                            );
                                                        }
                                                        if row_resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                                            act.pick_kind = Some(kind);
                                                            ui.ctx().data_mut(|d| d.insert_temp(plus_menu_id, false));
                                                        }
                                                    }
                                                });
                                        });
                                    // Seta triangular apontando para o "+"
                                    let tip_x = plus_slot_rect.center().x.clamp(
                                        area_resp.response.rect.left() + 12.0,
                                        area_resp.response.rect.right() - 12.0,
                                    );
                                    let tip_y = area_resp.response.rect.bottom();
                                    ui.painter().add(egui::Shape::convex_polygon(
                                        vec![
                                            egui::pos2(tip_x - 6.0, tip_y - 1.0),
                                            egui::pos2(tip_x + 6.0, tip_y - 1.0),
                                            egui::pos2(tip_x, tip_y + 5.0),
                                        ],
                                        Color32::from_rgb(31, 34, 42),
                                        Stroke::NONE,
                                    ));
                                    let clicked_outside = !plus_clicked_this_frame
                                        && ui.input(|i| {
                                            i.key_pressed(egui::Key::Escape)
                                                || (i.pointer.any_pressed()
                                                    && i.pointer.interact_pos().is_some_and(|p| {
                                                        !area_resp.response.rect.contains(p)
                                                            && !plus_slot_rect.contains(p)
                                                    }))
                                        });
                                    if clicked_outside {
                                        ui.ctx().data_mut(|d| d.insert_temp(plus_menu_id, false));
                                    }
                                }

                                (true, has_p, ca.can_gif, ca.can_custom_emoji, ca.can_image)
                            } else {
                                (false, false, false, false, false)
                            };
                        #[cfg(not(feature = "mod_chat_avancado"))]
                        let (show_adv_btns, has_pending, can_gif_here, can_emoji_here, can_attach_here) =
                            (false, false, false, false, false);
                        let _ = (can_gif_here, can_emoji_here, can_attach_here);

                        #[cfg(feature = "mod_chat_avancado")]
                        let ctrl_v_pressed = can_chat
                            && can_attach_here
                            && {
                                let egui_paste = ui.input(|i| {
                                    (i.modifiers.ctrl && i.key_pressed(egui::Key::V))
                                        || i.events.iter().any(|e| match e {
                                            egui::Event::Paste(s) => s.is_empty(),
                                            egui::Event::Key {
                                                key: egui::Key::V,
                                                pressed: true,
                                                modifiers,
                                                ..
                                            } => modifiers.ctrl,
                                            _ => false,
                                        })
                                });
                                #[cfg(target_os = "windows")]
                                let win32_paste = {
                                    let win_focused = ui.input(|i| i.focused);
                                    let combo_now = if win_focused {
                                        unsafe {
                                            use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                                            let ctrl_down = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0;
                                            let v_down = (GetAsyncKeyState(0x56) as u16 & 0x8000) != 0;
                                            ctrl_down && v_down
                                        }
                                    } else {
                                        false
                                    };
                                    let edge_id = egui::Id::new("chat_win32_ctrl_v_prev");
                                    let prev: bool = ui.ctx().data(|d| d.get_temp(edge_id)).unwrap_or(false);
                                    ui.ctx().data_mut(|d| d.insert_temp(edge_id, combo_now));
                                    combo_now && !prev
                                };
                                #[cfg(not(target_os = "windows"))]
                                let win32_paste = false;
                                egui_paste || win32_paste
                            };

                        let right_reserve = if show_adv_btns { 112.0 } else { 84.0 };
                        let edit_w = (ui.available_width() - right_reserve).max(52.0);
                        let resp = ui.add_enabled(
                            can_chat,
                            egui::TextEdit::singleline(draft)
                                .id(egui::Id::new("golive_room_chat_draft"))
                                .frame(false)
                                .desired_width(edit_w)
                                .font(egui::FontId::proportional(14.0))
                                .vertical_align(egui::Align::Center)
                                .hint_text(if can_chat {
                                    "Digite uma mensagem..."
                                } else {
                                    "Chat desativado nesta sala"
                                }),
                        );
                        #[cfg(feature = "mod_chat_avancado")]
                        if ctrl_v_pressed && (resp.has_focus() || !ui.ctx().wants_keyboard_input()) {
                            act.paste_clipboard = true;
                        }

                        let now_typing = !draft.trim().is_empty();
                        if now_typing != *was_typing {
                            *was_typing = now_typing;
                            act.typing_changed = Some(now_typing);
                        }

                        #[cfg(feature = "mod_chat_avancado")]
                        if let Some(ref mut ca) = chat_adv {
                            let em_r = icons::icon_button(
                                ui,
                                Vec2::new(28.0, 36.0),
                                if ca.state.emoji_picker_open {
                                    BORDER_SUBTLE
                                } else {
                                    Color32::TRANSPARENT
                                },
                                Stroke::NONE,
                                Rounding::same(10.0),
                                "Emojis",
                                |p, c, col| icons::paint_reaction_smile(p, c, 15.0, col),
                                if ca.state.emoji_picker_open {
                                    Color32::WHITE
                                } else {
                                    TEXT_SECONDARY
                                },
                            );
                            if em_r.clicked() {
                                ca.state.emoji_picker_open = !ca.state.emoji_picker_open;
                                if ca.state.emoji_picker_open {
                                    ca.state.gif_picker_open = false;
                                    if !can_emoji_here {
                                        ca.state.emoji_tab_unicode = true;
                                    }
                                }
                            }

                            let (gif_rect, gif_resp) =
                                ui.allocate_exact_size(Vec2::new(34.0, 36.0), Sense::click());
                            if ca.state.gif_picker_open || gif_resp.hovered() {
                                ui.painter().rect_filled(gif_rect, Rounding::same(10.0), BORDER_SUBTLE);
                            }
                            ui.painter().text(
                                gif_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "GIF",
                                egui::FontId::proportional(11.5),
                                if ca.state.gif_picker_open {
                                    Color32::WHITE
                                } else {
                                    TEXT_SECONDARY
                                },
                            );
                            if gif_resp
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(if can_gif_here {
                                    "Enviar GIF"
                                } else {
                                    "GIFs desativados nesta sala"
                                })
                                .clicked()
                                && can_gif_here
                            {
                                ca.state.gif_picker_open = !ca.state.gif_picker_open;
                                if ca.state.gif_picker_open {
                                    ca.state.emoji_picker_open = false;
                                }
                            }
                        } else {
                            let (gif_rect, gif_resp) =
                                ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::hover());
                            if gif_resp.hovered() {
                                ui.painter().rect_filled(gif_rect, Rounding::same(12.0), BORDER_SUBTLE);
                            }
                            ui.painter().text(
                                gif_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "GIF",
                                egui::FontId::proportional(12.0),
                                TEXT_SECONDARY,
                            );
                            gif_resp.on_hover_text("Adicionar GIF (requer modificacao Chat avancado)");
                        }
                        #[cfg(not(feature = "mod_chat_avancado"))]
                        {
                            let (gif_rect, gif_resp) =
                                ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::hover());
                            if gif_resp.hovered() {
                                ui.painter().rect_filled(gif_rect, Rounding::same(12.0), BORDER_SUBTLE);
                            }
                            ui.painter().text(
                                gif_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "GIF",
                                egui::FontId::proportional(12.0),
                                TEXT_SECONDARY,
                            );
                            gif_resp.on_hover_text("Adicionar GIF (requer modificacao Chat avancado)");
                        }

                        let enter = can_chat
                            && (resp.lost_focus() || resp.has_focus())
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let has_text = !draft.trim().is_empty();
                        let can_send = can_chat && (has_text || has_pending);
                        // Enviar: h-9 w-9 rounded-[0.75rem]; claro (zinc-50) quando da para enviar.
                        let send_resp = icons::icon_button(
                            ui,
                            Vec2::splat(36.0),
                            if can_send { Color32::from_rgb(250, 250, 251) } else { Color32::TRANSPARENT },
                            Stroke::NONE,
                            Rounding::same(12.0),
                            "Enviar",
                            |p, c, col| icons::paint_send(p, c, 16.0, col),
                            if can_send { BG_SURFACE } else { Color32::from_rgb(80, 83, 95) },
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);

                        if (send_resp.clicked() || enter) && can_send {
                            #[cfg(feature = "mod_chat_avancado")]
                            if has_pending {
                                act.send_media =
                                    Some((draft.trim().to_string(), reply_target.clone()));
                                draft.clear();
                            } else if has_text {
                                act.send_text = Some(draft.trim().to_string());
                                act.reply_to = reply_target.clone();
                                draft.clear();
                            }
                            #[cfg(not(feature = "mod_chat_avancado"))]
                            if has_text {
                                act.send_text = Some(draft.trim().to_string());
                                act.reply_to = reply_target.clone();
                                draft.clear();
                            }
                            if *was_typing {
                                *was_typing = false;
                                act.typing_changed = Some(false);
                            }
                            resp.request_focus();
                        }
                    });
                });
        });

    act
}

fn format_hhmm(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) % 86_400;
    let local_secs = (secs + 86_400 - 3 * 3600) % 86_400;
    let h = local_secs / 3600;
    let m = (local_secs % 3600) / 60;
    format!("{:02}:{:02}", h, m)
}
