use crate::ui::theme::SemiBoldExt;
use egui::{pos2, Align, Color32, CursorIcon, Layout, Rect, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::{GoLiveLiteApp, UserSettingsTab};
#[cfg(feature = "mod_perfil")]
use crate::config::MOD_PERFIL;
use crate::ui::app_options_modal::{render_app_system_modal, render_user_settings_modal};
use crate::ui::icons;
#[cfg(feature = "mod_perfil")]
use crate::ui::profile_modal::render_profile_modal;
use crate::ui::theme::{
    BG_ELEVATED, BG_MAIN, BG_SURFACE, BG_TILE, BORDER_SUBTLE,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub fn render_home_view(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    crate::ui::top_banners::render_top_warns(app, ctx);
    crate::ui::top_banners::render_alerts_center(app, ctx);
    render_app_system_modal(app, ctx);
    render_user_settings_modal(app, ctx);
    crate::ui::quality_modal::render_stream_quality_modal(app, ctx);
    #[cfg(feature = "mod_perfil")]
    render_profile_modal(app, ctx);

    if let Some(blocked_room) = app.protected_room_blocked.clone() {
        render_protected_room_blocker(app, ctx, &blocked_room);
        return;
    }

    if app.logged_account.is_none() {
        app.home_user_menu_open = false;
    } else if app.show_login_box {
        app.show_login_box = false;
    }

    render_home_login_modal(app, ctx);

    // Cabecalho, cartao, paineis e rodape: copia da home do site (ui/home_site.rs).
    crate::ui::home_site::render(app, ctx);
}

/// O menu da conta (usado pelo cabecalho da home).
pub(crate) fn render_home_user_dropdown_pub(
    app: &mut GoLiveLiteApp,
    ctx: &egui::Context,
    anchor: Rect,
    toggled_this_frame: bool,
) {
    render_home_user_dropdown(app, ctx, anchor, toggled_this_frame);
}

fn render_home_user_dropdown(
    app: &mut GoLiveLiteApp,
    ctx: &egui::Context,
    anchor: Rect,
    toggled_this_frame: bool,
) {
    // Painel do `AccountMenu` do site (variante "Configuracoes"): `w-72 rounded-xl border
    // border-white/10 bg-zinc-950 p-2 shadow-xl`; itens `px-3 py-2 text-sm font-medium
    // text-zinc-300 rounded-lg hover:bg-zinc-800`, sem icone (so "Configuracoes" tem).
    let Some(name) = app.logged_account.as_ref().map(|a| a.display_name.clone()) else {
        app.home_user_menu_open = false;
        return;
    };
    const W: f32 = 288.0;
    let area_pos = pos2((anchor.right() - W).max(8.0), anchor.bottom() + 6.0);
    let area_resp = egui::Area::new(egui::Id::new("golive_home_user_dropdown"))
        .order(egui::Order::Foreground)
        .fixed_pos(area_pos)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(Color32::from_rgb(22, 27, 34))
                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(8.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 20.0),
                    blur: 25.0,
                    spread: -5.0,
                    color: Color32::from_black_alpha(60),
                })
                .show(ui, |ui| {
                    ui.set_width(W - 16.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        // `px-3 pt-2 pb-3`: "Conectado como" (`text-xs text-zinc-500`) + nome.
                        egui::Frame::none()
                            .inner_margin(egui::Margin { left: 12.0, right: 12.0, top: 8.0, bottom: 12.0 })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("Conectado como").size(12.0).color(Color32::from_rgb(113, 113, 122)));
                                ui.add(
                                    egui::Label::new(RichText::new(&name).size(16.0).semibold().color(Color32::from_rgb(250, 250, 250)))
                                        .truncate(),
                                );
                            });
                        // `border-t border-white/5 pt-1`
                        let y = ui.cursor().top();
                        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, Color32::from_white_alpha(13)));
                        ui.add_space(4.0);

                        #[cfg(feature = "mod_perfil")]
                        if app.has_modification(MOD_PERFIL) && render_dropdown_item(ui, "Meu perfil", None) {
                            app.home_user_menu_open = false;
                            app.open_self_profile();
                        }

                        #[cfg(feature = "mod_mensagens")]
                        if app.has_modification(crate::config::MOD_MENSAGENS) {
                            let unread = app.dm_mod.as_ref().map(|d| d.total_unread).unwrap_or(0);
                            let lbl = if unread > 0 {
                                format!("Mensagens ({unread})")
                            } else {
                                "Mensagens".to_string()
                            };
                            if render_dropdown_item(ui, &lbl, None) {
                                app.home_user_menu_open = false;
                                app.open_dm_inbox_route(ctx);
                            }
                        }

                        #[cfg(feature = "mod_amigos")]
                        if app.has_modification(crate::config::MOD_AMIGOS) && render_dropdown_item(ui, "Amigos", None) {
                            app.home_user_menu_open = false;
                            if app.amigos.is_none() {
                                app.start_amigos();
                            }
                            if let Some(st) = app.amigos.as_mut() {
                                st.page_open = true;
                            }
                        }

                        if render_dropdown_item(ui, "Configurações", Some(("md_outline_settings", crate::ui::svg_icon::MD_OUTLINE_SETTINGS))) {
                            app.home_user_menu_open = false;
                            app.user_settings_tab = UserSettingsTab::Account;
                            app.show_user_settings_modal = true;
                        }

                        if render_dropdown_item(ui, "Sair da conta", None) {
                            app.home_user_menu_open = false;
                            app.logout_account();
                        }
                    });
                });
        });

    if !toggled_this_frame {
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let outside_click = ctx.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !area_resp.response.rect.contains(p) && !anchor.contains(p)
                })
        });
        if esc || outside_click {
            app.home_user_menu_open = false;
        }
    }
}

/// `itemClass` do site: `flex w-full items-center gap-2 rounded-lg px-3 py-2 text-sm
/// font-medium text-zinc-300 hover:bg-zinc-800`; o icone (so em "Configuracoes") e 16 px zinc-400.
fn render_dropdown_item(ui: &mut egui::Ui, label: &str, icon: Option<(&'static str, &[&str])>) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(8.0), Color32::from_rgb(42, 49, 60));
    }
    let mut x = rect.left() + 12.0;
    if let Some((key, paths)) = icon {
        crate::ui::svg_icon::paint(ui.painter(), key, paths, pos2(x + 8.0, rect.center().y), 16.0, Color32::from_rgb(161, 161, 170));
        x += 16.0 + 8.0;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(14.0, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into())),
        Color32::from_rgb(212, 212, 216),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// "Entrar na conta": copia do `AccountModal` + `LoginForm` do site (fundo `bg-black/50`,
/// cartao `max-w-md rounded-2xl p-8 bg-zinc-950`, campos `h-11 rounded-lg`, botao claro).
/// Criar conta e "Esqueci minha senha" abrem o site (com o aviso de link externo).
pub(crate) fn render_home_login_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.show_login_box || app.logged_account.is_some() {
        return;
    }
    const ZINC_50: Color32 = Color32::from_rgb(250, 250, 250);
    const ZINC_300: Color32 = Color32::from_rgb(212, 212, 216);
    const ZINC_900_FIELD: Color32 = Color32::from_rgb(28, 34, 43);
    const ZINC_700: Color32 = Color32::from_rgb(58, 66, 78);
    let screen = ctx.screen_rect();
    let mut close = false;

    // Fundo: clique fora fecha.
    let backdrop = egui::Area::new(egui::Id::new("golive_login_backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(128));
            resp.clicked()
        })
        .inner;
    if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }

    let w = (screen.width() - 32.0).min(448.0);
    let show_pw_id = egui::Id::new("golive_login_show_password");
    let mut show_pw = ctx.data(|d| d.get_temp::<bool>(show_pw_id)).unwrap_or(false);
    let mut submit = false;
    let mut submit_signup = false;
    let mut switch_to_login = false;
    let mut switch_to_signup = false;
    let mut open_url: Option<&'static str> = None;
    // Na hora certa (400 ms sem digitar) pergunta se o usuario do cadastro esta livre.
    app.poll_username_check();

    let area = egui::Area::new(egui::Id::new("golive_login_modal"))
        .order(egui::Order::Tooltip)
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(screen.center())
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
                .rounding(Rounding::same(16.0))
                .inner_margin(egui::Margin::same(32.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 12.0),
                    blur: 32.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(w - 64.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Voltou do provedor como cadastro novo: o passo "Quase lá" toma o lugar do formulario.
                    if app.oauth.as_ref().is_some_and(|o| o.ticket.is_some()) {
                        crate::ui::oauth_login::render_ticket_step(app, ui);
                        return;
                    }
                    if app.signup.is_some() {
                        let (sub, back, to_login) = render_signup_body(app, ui);
                        submit_signup |= sub;
                        close |= back;
                        switch_to_login |= to_login;
                        return;
                    }
                    ui.label(RichText::new("Entrar na conta").size(20.0).semibold().color(ZINC_50));
                    ui.add_space(24.0);
                    // Google/Discord/Apple em cima, separados do formulario por "ou" (`LoginForm`).
                    crate::ui::oauth_login::render_buttons(app, ui);

                    // Campo: rotulo `text-sm font-medium text-zinc-300` + `h-11 rounded-lg`
                    let field = |ui: &mut egui::Ui, text: &mut String, password: bool, id: &str, invalid: bool| {
                        let rect = ui.allocate_space(Vec2::new(ui.available_width(), 44.0)).1;
                        let has_focus = ui.memory(|m| m.has_focus(egui::Id::new(id)));
                        let border = if invalid {
                            Color32::from_rgb(153, 27, 27)
                        } else if has_focus {
                            Color32::from_rgb(113, 113, 122)
                        } else {
                            ZINC_700
                        };
                        ui.painter().rect(rect, Rounding::same(8.0), ZINC_900_FIELD, Stroke::new(1.0_f32, border));
                        let right_pad = if password { 44.0 } else { 14.0 };
                        let edit_rect = Rect::from_min_max(
                            pos2(rect.left() + 14.0, rect.top() + 4.0),
                            pos2(rect.right() - right_pad, rect.bottom() - 4.0),
                        );
                        let resp = ui.put(
                            edit_rect,
                            egui::TextEdit::singleline(text)
                                .id(egui::Id::new(id))
                                .frame(false)
                                .password(password)
                                .font(egui::FontId::proportional(16.0))
                                .text_color(ZINC_50)
                                .vertical_align(Align::Center),
                        );
                        (rect, resp)
                    };

                    ui.label(RichText::new("Usuário ou e-mail").size(14.0).semibold().color(ZINC_300));
                    ui.add_space(6.0);
                    let invalid = app.login_error.is_some();
                    let (_, user_resp) = field(ui, &mut app.login_username, false, "golive_login_user", invalid);
                    if user_resp.changed() {
                        app.login_error = None;
                    }
                    if !user_resp.has_focus()
                        && app.login_username.is_empty()
                        && !ui.memory(|m| m.has_focus(egui::Id::new("golive_login_pass")))
                    {
                        user_resp.request_focus();
                    }
                    ui.add_space(16.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Senha").size(14.0).semibold().color(ZINC_300));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let link = ui.add(
                                egui::Label::new(RichText::new("Esqueci minha senha").size(14.0).semibold().color(TEXT_PRIMARY))
                                    .sense(Sense::click()),
                            );
                            if link.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                open_url = Some(if crate::ui::external_link::is_native_only_mode() {
                                    "https://golive.nemtudo.me/forgot-password"
                                } else {
                                    "https://golive.nemtudo.me/login"
                                });
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let (pw_rect, pass_resp) = field(ui, &mut app.login_password, !show_pw, "golive_login_pass", invalid);
                    if pass_resp.changed() {
                        app.login_error = None;
                    }
                    // Olho de mostrar/esconder (PasswordInput do site)
                    let eye = Rect::from_center_size(pos2(pw_rect.right() - 22.0, pw_rect.center().y), Vec2::splat(28.0));
                    let eye_resp = ui.interact(eye, egui::Id::new("golive_login_eye"), Sense::click());
                    icons::paint_eye(ui.painter(), eye.center(), 16.0, TEXT_MUTED, show_pw);
                    if eye_resp
                        .on_hover_text(if show_pw { "Esconder senha" } else { "Mostrar senha" })
                        .clicked()
                    {
                        show_pw = !show_pw;
                    }
                    if let Some(ref err) = app.login_error {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).size(14.0).color(Color32::from_rgb(248, 113, 113)));
                    }
                    let enter = (pass_resp.lost_focus() || user_resp.lost_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(20.0);

                    // Botao `h-11 rounded-lg bg-zinc-50 text-zinc-950`
                    let can = !app.login_in_flight && !app.login_username.trim().is_empty() && !app.login_password.is_empty();
                    let (br, bresp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 44.0),
                        if can { Sense::click() } else { Sense::hover() },
                    );
                    let fill = if !can {
                        ZINC_50.gamma_multiply(0.5)
                    } else if bresp.hovered() {
                        Color32::from_rgb(228, 228, 231)
                    } else {
                        ZINC_50
                    };
                    ui.painter().rect_filled(br, Rounding::same(8.0), fill);
                    ui.painter().text(
                        br.center(),
                        egui::Align2::CENTER_CENTER,
                        if app.login_in_flight { "Entrando..." } else { "Entrar" },
                        egui::FontId::new(16.0, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into())),
                        Color32::from_rgb(9, 9, 11),
                    );
                    if can && (bresp.on_hover_cursor(CursorIcon::PointingHand).clicked() || enter) {
                        submit = true;
                    }
                    ui.add_space(16.0);

                    // "Não tem uma conta? Criar conta"
                    ui.vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            let prompt = "Não tem uma conta?";
                            let action = "Criar conta";
                            let pw = ui.fonts(|f| {
                                f.layout_no_wrap(prompt.into(), egui::FontId::proportional(14.0), TEXT_MUTED).size().x
                                    + f.layout_no_wrap(action.into(), egui::FontId::proportional(14.0), TEXT_MUTED).size().x
                            }) + 4.0;
                            ui.add_space(((ui.available_width() - pw) / 2.0).max(0.0));
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(RichText::new(prompt).size(14.0).color(TEXT_MUTED));
                            let link = ui.add(
                                egui::Label::new(RichText::new(action).size(14.0).semibold().color(TEXT_PRIMARY))
                                    .sense(Sense::click()),
                            );
                            if link.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                switch_to_signup = true;
                            }
                        });
                        ui.add_space(12.0);
                        let back = ui.add(
                            egui::Label::new(RichText::new("Voltar").size(14.0).color(TEXT_MUTED)).sense(Sense::click()),
                        );
                        if back.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            close = true;
                        }
                    });
                });
        });
    // O cartao "engole" o clique (o fundo atras nao fecha quando se clica nele).
    if backdrop && area.response.rect.contains(ctx.input(|i| i.pointer.interact_pos().unwrap_or_default())) {
        close = false;
    }

    ctx.data_mut(|d| d.insert_temp(show_pw_id, show_pw));
    if let Some(url) = open_url {
        crate::ui::external_link::request(url);
    }
    if submit {
        app.start_account_login();
    }
    if submit_signup {
        app.start_account_register();
    }
    if switch_to_signup {
        app.open_signup();
    }
    if switch_to_login {
        app.signup = None;
        app.login_error = None;
    }
    if close {
        app.show_login_box = false;
        app.login_error = None;
        app.signup = None;
        // Fechar desiste do cadastro pelo provedor; um login ainda no navegador continua valendo.
        if let Some(o) = app.oauth.as_mut() {
            o.ticket = None;
        }
        crate::ui::oauth_login::on_modal_closed(app);
    }
}

/// Borda do campo do cadastro: normal, erro (`border-red-*`) ou livre (`border-emerald-*`).
#[derive(Clone, Copy, PartialEq)]
enum FieldTone {
    Normal,
    Invalid,
    Valid,
}

/// Campo `h-11 rounded-lg` do authUi do site; `prefix` desenha o "@" do usuario.
fn signup_field(
    ui: &mut egui::Ui,
    text: &mut String,
    id: &str,
    password: bool,
    tone: FieldTone,
    prefix: Option<&str>,
    placeholder: &str,
    max_chars: usize,
) -> (Rect, egui::Response) {
    let rect = ui.allocate_space(Vec2::new(ui.available_width(), 44.0)).1;
    let focus = ui.memory(|m| m.has_focus(egui::Id::new(id)));
    let border = match tone {
        FieldTone::Invalid => Color32::from_rgb(153, 27, 27),
        FieldTone::Valid => Color32::from_rgb(4, 120, 87),
        FieldTone::Normal if focus => Color32::from_rgb(113, 113, 122),
        FieldTone::Normal => Color32::from_rgb(58, 66, 78),
    };
    ui.painter().rect(rect, Rounding::same(8.0), Color32::from_rgb(28, 34, 43), Stroke::new(1.0_f32, border));
    let mut left = rect.left() + 14.0;
    if let Some(p) = prefix {
        ui.painter().text(
            pos2(rect.left() + 14.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            p,
            egui::FontId::proportional(16.0),
            Color32::from_rgb(113, 113, 122),
        );
        left = rect.left() + 32.0;
    }
    let right_pad = if password { 44.0 } else { 14.0 };
    let edit_rect = Rect::from_min_max(pos2(left, rect.top() + 4.0), pos2(rect.right() - right_pad, rect.bottom() - 4.0));
    let resp = ui.put(
        edit_rect,
        egui::TextEdit::singleline(text)
            .id(egui::Id::new(id))
            .frame(false)
            .password(password)
            .char_limit(max_chars)
            .hint_text(RichText::new(placeholder).color(Color32::from_rgb(113, 113, 122)))
            .font(egui::FontId::proportional(16.0))
            .text_color(Color32::from_rgb(250, 250, 250))
            .vertical_align(Align::Center),
    );
    (rect, resp)
}

/// Rotulo `text-sm font-medium text-zinc-300` + campo + dica/erro `text-xs` (AuthField).
fn signup_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(14.0).semibold().color(Color32::from_rgb(212, 212, 216)));
    ui.add_space(6.0);
}

fn signup_note(ui: &mut egui::Ui, error: Option<&str>, hint: Option<(String, Color32)>) {
    if let Some(e) = error {
        ui.add_space(6.0);
        ui.label(RichText::new(e).size(12.0).color(Color32::from_rgb(239, 68, 68)));
    } else if let Some((h, col)) = hint {
        ui.add_space(6.0);
        ui.label(RichText::new(h).size(12.0).color(col));
    }
}

/// "Criar conta" (CreateAccountForm do site, sem os botoes de login social).
/// Retorna (enviar, voltar, ir para "Entrar").
fn render_signup_body(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) -> (bool, bool, bool) {
    const HINT: Color32 = Color32::from_rgb(161, 161, 170);
    let (mut submit, mut back, mut to_login) = (false, false, false);
    if app.signup.is_none() {
        return (false, false, false);
    }
    ui.label(RichText::new("Criar conta").size(20.0).semibold().color(Color32::from_rgb(250, 250, 250)));
    ui.add_space(24.0);
    // Google/Discord/Apple em cima, separados do formulario por "ou" (como o `CreateAccountForm`).
    crate::ui::oauth_login::render_buttons(app, ui);
    let Some(form) = app.signup.as_mut() else {
        return (false, false, false);
    };

    // Nome de exibicao
    signup_label(ui, "Nome de exibição");
    let tone = if form.errors.display_name.is_some() { FieldTone::Invalid } else { FieldTone::Normal };
    let (_, name_resp) = signup_field(ui, &mut form.display_name, "golive_signup_name", false, tone, None, "Ex: Maria", 24);
    if name_resp.changed() {
        form.errors.display_name = None;
        form.form_error = None;
        if form.typed_username.is_none() {
            form.errors.username = None;
            form.edited_at = Some(std::time::Instant::now());
        }
    }
    if !name_resp.has_focus() && form.display_name.is_empty() && !ui.memory(|m| m.focused().is_some()) {
        name_resp.request_focus();
    }
    signup_note(
        ui,
        form.errors.display_name.as_deref(),
        Some(("É como seu nome aparece na sala. Pode ser igual ao de outra pessoa.".into(), HINT)),
    );
    ui.add_space(16.0);

    // Usuario (segue o nome de exibicao ate a pessoa digitar nele)
    signup_label(ui, "Usuário");
    let username = form.username();
    let key = username.to_lowercase();
    let well_formed = crate::app::is_valid_username(&username);
    let check = form.check.as_ref().filter(|(u, _, _)| *u == key).cloned();
    let taken = check.as_ref().is_some_and(|(_, valid, free)| *valid && !*free);
    let tone = if form.errors.username.is_some() || taken {
        FieldTone::Invalid
    } else if check.as_ref().is_some_and(|(_, _, free)| *free) {
        FieldTone::Valid
    } else {
        FieldTone::Normal
    };
    let mut user_text = username.clone();
    let (_, user_resp) = signup_field(ui, &mut user_text, "golive_signup_user", false, tone, Some("@"), "maria123", 20);
    if user_resp.changed() {
        form.typed_username = Some(user_text.trim_start_matches('@').to_string());
        form.errors.username = None;
        form.form_error = None;
        form.edited_at = Some(std::time::Instant::now());
    }
    let rule = "Use 3 a 20 letras, números ou _.".to_string();
    let hint = if !well_formed || (check.is_none() && form.check_failed.as_deref() == Some(key.as_str())) {
        (rule, HINT)
    } else {
        match &check {
            None => ("Verificando...".to_string(), HINT),
            Some((u, _, true)) => (format!("@{} está livre.", u), Color32::from_rgb(16, 185, 129)),
            Some((u, _, false)) => (format!("@{} já está em uso.", u), Color32::from_rgb(239, 68, 68)),
        }
    };
    signup_note(ui, form.errors.username.as_deref(), Some(hint));
    ui.add_space(16.0);

    // E-mail (o erro de formato aparece ao sair do campo, como no site)
    signup_label(ui, "E-mail");
    let tone = if form.errors.email.is_some() { FieldTone::Invalid } else { FieldTone::Normal };
    let (_, mail_resp) = signup_field(ui, &mut form.email, "golive_signup_email", false, tone, None, "voce@exemplo.com", 254);
    if mail_resp.changed() {
        form.errors.email = None;
        form.form_error = None;
    }
    if mail_resp.lost_focus() && !form.email.trim().is_empty() && !crate::app::is_valid_signup_email(&form.email) {
        form.errors.email = Some("Informe um e-mail válido.".into());
    }
    signup_note(ui, form.errors.email.as_deref(), None);
    ui.add_space(16.0);

    // Senha + olho
    signup_label(ui, "Senha");
    let tone = if form.errors.password.is_some() { FieldTone::Invalid } else { FieldTone::Normal };
    let show = form.show_password;
    let (pw_rect, pass_resp) = signup_field(ui, &mut form.password, "golive_signup_pass", !show, tone, None, "", 200);
    if pass_resp.changed() {
        form.errors.password = None;
        form.form_error = None;
    }
    let eye = Rect::from_center_size(pos2(pw_rect.right() - 22.0, pw_rect.center().y), Vec2::splat(28.0));
    let eye_resp = ui.interact(eye, egui::Id::new("golive_signup_eye"), Sense::click());
    icons::paint_eye(ui.painter(), eye.center(), 16.0, TEXT_MUTED, show);
    if eye_resp.on_hover_text(if show { "Esconder senha" } else { "Mostrar senha" }).clicked() {
        form.show_password = !show;
    }
    signup_note(ui, form.errors.password.as_deref(), Some(("Pelo menos 6 caracteres.".into(), HINT)));

    if let Some(err) = &form.form_error {
        ui.add_space(16.0);
        ui.label(RichText::new(err).size(14.0).color(Color32::from_rgb(239, 68, 68)));
    }
    let enter = (name_resp.lost_focus() || user_resp.lost_focus() || mail_resp.lost_focus() || pass_resp.lost_focus())
        && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(20.0);

    // Botao `mt-1 h-11 rounded-lg bg-zinc-50 text-zinc-950`
    let can = !form.in_flight;
    let (br, bresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), if can { Sense::click() } else { Sense::hover() });
    let fill = if !can {
        Color32::from_rgb(250, 250, 250).gamma_multiply(0.5)
    } else if bresp.hovered() {
        Color32::from_rgb(228, 228, 231)
    } else {
        Color32::from_rgb(250, 250, 250)
    };
    ui.painter().rect_filled(br, Rounding::same(8.0), fill);
    ui.painter().text(
        br.center(),
        egui::Align2::CENTER_CENTER,
        if form.in_flight { "Criando..." } else { "Criar conta" },
        egui::FontId::new(16.0, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into())),
        Color32::from_rgb(9, 9, 11),
    );
    if can && (bresp.on_hover_cursor(CursorIcon::PointingHand).clicked() || enter) {
        submit = true;
    }
    ui.add_space(16.0);

    // "Já tem uma conta? Entrar" + "Voltar"
    ui.vertical_centered(|ui| {
        ui.horizontal(|ui| {
            let prompt = "Já tem uma conta?";
            let action = "Entrar";
            let pw = ui.fonts(|f| {
                f.layout_no_wrap(prompt.into(), egui::FontId::proportional(14.0), TEXT_MUTED).size().x
                    + f.layout_no_wrap(action.into(), egui::FontId::proportional(14.0), TEXT_MUTED).size().x
            }) + 4.0;
            ui.add_space(((ui.available_width() - pw) / 2.0).max(0.0));
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(prompt).size(14.0).color(TEXT_MUTED));
            let link = ui.add(egui::Label::new(RichText::new(action).size(14.0).semibold().color(TEXT_PRIMARY)).sense(Sense::click()));
            if link.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                to_login = true;
            }
        });
        ui.add_space(12.0);
        let b = ui.add(egui::Label::new(RichText::new("Voltar").size(14.0).color(TEXT_MUTED)).sense(Sense::click()));
        if b.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            back = true;
        }
    });
    (submit, back, to_login)
}

fn render_protected_room_blocker(
    app: &mut GoLiveLiteApp,
    ctx: &egui::Context,
    blocked_room: &str,
) {
    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(BG_MAIN))
        .show(ctx, |ui| {
            let avail = ui.available_size();
            let card_w = 410.0_f32.min((avail.x - 32.0).max(280.0));
            let top_pad = ((avail.y - 340.0) * 0.44).max(24.0);
            ui.add_space(top_pad);
            ui.horizontal(|ui| {
                ui.add_space(((avail.x - card_w) * 0.5).max(8.0));
                egui::Frame::none()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(16.0))
                    .inner_margin(egui::Margin::symmetric(24.0, 26.0))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 48.0);
                        ui.vertical_centered(|ui| {
                            let (lr, _) =
                                ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                            ui.painter().circle_filled(
                                lr.center(),
                                26.0,
                                Color32::from_rgb(28, 34, 43),
                            );
                            ui.painter().circle_stroke(
                                lr.center(),
                                26.0,
                                Stroke::new(1.0_f32, Color32::from_rgb(67, 74, 128)),
                            );
                            icons::paint_lock(
                                ui.painter(),
                                lr.center(),
                                22.0,
                                Color32::from_rgb(165, 180, 252),
                            );

                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("Sala protegida")
                                    .size(21.0)
                                    .semibold()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(
                                    "Esta sala exige o aplicativo oficial do Go Live com protecao contra captura.\nO Go Live - Lite nao entra em salas protegidas.",
                                )
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                            );

                            ui.add_space(16.0);
                            let open_w = ui.available_width();
                            let (open_rect, open_resp) = ui.allocate_exact_size(
                                Vec2::new(open_w, 40.0),
                                Sense::click(),
                            );
                            let open_bg = if open_resp.hovered() {
                                Color32::from_rgb(232, 236, 244)
                            } else {
                                Color32::WHITE
                            };
                            ui.painter()
                                .rect_filled(open_rect, Rounding::same(10.0), open_bg);
                            icons::paint_windows_logo(
                                ui.painter(),
                                pos2(open_rect.center().x - 52.0, open_rect.center().y),
                                15.0,
                                Color32::from_rgb(22, 27, 34),
                            );
                            ui.painter().text(
                                pos2(open_rect.center().x + 8.0, open_rect.center().y),
                                egui::Align2::CENTER_CENTER,
                                "Abrir no app",
                                egui::FontId::proportional(13.5),
                                Color32::from_rgb(22, 27, 34),
                            );
                            if open_resp
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                let slug = crate::net::auth::encode_query_component(blocked_room);
                                crate::ui::external_link::request(&format!(
                                    "https://golive.nemtudo.me/watch/{}",
                                    slug
                                ));
                            }

                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Baixar para Windows")
                                            .size(13.0)
                                            .semibold()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .fill(BG_ELEVATED)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .rounding(Rounding::same(10.0))
                                    .min_size(Vec2::new(open_w, 38.0)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                crate::ui::external_link::request("https://golive.nemtudo.me/download");
                            }

                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(10.0);

                            ui.horizontal(|ui| {
                                let half = (ui.available_width() - 8.0) * 0.5;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Inicio").size(12.5).color(TEXT_PRIMARY),
                                        )
                                        .fill(BG_TILE)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(half, 34.0)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    app.protected_room_blocked = None;
                                    app.home_error = None;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Outras salas")
                                                .size(12.5)
                                                .color(TEXT_PRIMARY),
                                        )
                                        .fill(BG_TILE)
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(half, 34.0)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    crate::ui::external_link::request("https://golive.nemtudo.me/rooms");
                                }
                            });

                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                ui.add_space(((ui.available_width() - 250.0) * 0.5).max(0.0));
                                ui.label(
                                    RichText::new("Nao consegue abrir?")
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                                if ui
                                    .link(
                                        RichText::new("Fale no Discord")
                                            .size(11.5)
                                            .color(Color32::from_rgb(129, 140, 248)),
                                    )
                                    .clicked()
                                {
                                    crate::ui::external_link::request("https://discord.gg/golive");
                                }
                            });
                        });
                    });
            });
        });
}
