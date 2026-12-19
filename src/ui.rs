use crate::{
    Action, Client, Event, Song, Source, State, Task, download,
    download::Batch,
    library,
    settings::{self, Settings},
};
use eframe::egui::{self, *};
use std::{path::Path, time::Duration};

pub const SMALL: [f32; 2] = [398., 192.];
const LARGE: [f32; 2] = [544., 438.];
const INK: Color32 = Color32::from_rgb(28, 30, 35);
const DIM: Color32 = Color32::from_rgb(98, 104, 115);
const SOFT: Color32 = Color32::from_rgb(242, 243, 246);
const LINE: Color32 = Color32::from_rgb(226, 228, 232);
const GOLD: Color32 = Color32::from_rgb(255, 209, 46);
const RED: Color32 = Color32::from_rgb(179, 47, 37);
const GREEN: Color32 = Color32::from_rgb(20, 119, 79);
const WHITE: Color32 = Color32::WHITE;

pub fn icon() -> IconData {
    let rgba = crate::icon::rgba(64);
    IconData {
        rgba,
        width: 64,
        height: 64,
    }
}

fn setup(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(win) = std::env::var_os("WINDIR") {
        for (key, file) in [("ui", "segoeui.ttf"), ("bold", "seguisb.ttf")] {
            if let Ok(bytes) = std::fs::read(Path::new(&win).join("Fonts").join(file)) {
                fonts
                    .font_data
                    .insert(key.to_owned(), FontData::from_owned(bytes).into());
                let mut family = fonts.families[&FontFamily::Proportional].clone();
                family.insert(0, key.into());
                let kind = if key == "ui" {
                    FontFamily::Proportional
                } else {
                    FontFamily::Name("strong".into())
                };
                fonts.families.insert(kind, family);
            }
        }
    }
    if !fonts
        .families
        .contains_key(&FontFamily::Name("strong".into()))
    {
        fonts.families.insert(
            FontFamily::Name("strong".into()),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);
    ctx.set_visuals(Visuals::light());
    ctx.style_mut(|s| {
        s.visuals.override_text_color = Some(INK);
        s.spacing.interact_size.y = 30.;
        s.spacing.button_padding = vec2(10., 4.);
        s.visuals.extreme_bg_color = SOFT;
        s.visuals.widgets.inactive.weak_bg_fill = SOFT;
        s.visuals.widgets.inactive.bg_fill = SOFT;
        s.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, Color32::from_gray(200));
        s.visuals.selection.bg_fill = Color32::from_rgb(255, 224, 127);
        s.visuals.selection.stroke = Stroke::new(1.3_f32, INK);
        s.visuals.hyperlink_color = INK;
        for w in [
            &mut s.visuals.widgets.inactive,
            &mut s.visuals.widgets.hovered,
            &mut s.visuals.widgets.active,
        ] {
            w.corner_radius = 7.into();
            w.expansion = 0.;
        }
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
    });
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}
fn rc(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w.max(1.), h))
}
fn text(ui: &Ui, at: Pos2, s: &str, size: f32, color: Color32, strong: bool) {
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        s,
        if strong {
            bold(size)
        } else {
            FontId::proportional(size)
        },
        color,
    );
}
fn clipped(ui: &Ui, r: Rect, s: &str, size: f32, color: Color32, strong: bool) {
    let font = if strong {
        bold(size)
    } else {
        FontId::proportional(size)
    };
    let mut job = egui::text::LayoutJob::simple_singleline(s.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        r.left_center() - vec2(0., galley.size().y / 2.),
        galley,
        color,
    );
}
fn btn(ui: &mut Ui, r: Rect, name: &str, primary: bool) -> bool {
    let b = Button::new(RichText::new(name).font(bold(14.)).color(INK))
        .fill(if primary { GOLD } else { SOFT })
        .stroke(Stroke::NONE)
        .corner_radius(8)
        .truncate();
    ui.place(r, b)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}
fn line(ui: &Ui, y: f32, w: f32) {
    ui.painter().hline(0.0..=w, y, Stroke::new(1_f32, LINE));
}
fn tick(ui: &Ui, p: Pos2, color: Color32) {
    let stroke = Stroke::new(1.8_f32, color);
    ui.painter()
        .line_segment([p + vec2(-4., 0.), p + vec2(-1., 3.)], stroke);
    ui.painter()
        .line_segment([p + vec2(-1., 3.), p + vec2(5., -3.)], stroke);
}
fn check(ui: &Ui, p: Pos2, on: bool, partial: bool) {
    let r = Rect::from_center_size(p, vec2(16., 16.));
    if on || partial {
        ui.painter().rect_filled(r, 4, GOLD);
        if partial {
            ui.painter().hline(
                r.left() + 4.0..=r.right() - 4.,
                p.y,
                Stroke::new(2_f32, INK),
            );
        } else {
            tick(ui, p, INK);
        }
    } else {
        ui.painter().rect_stroke(
            r,
            4,
            Stroke::new(1.2_f32, Color32::from_gray(174)),
            StrokeKind::Inside,
        );
    }
}
fn gear(ui: &mut Ui, x: f32) -> bool {
    let r = rc(x, 13., 32., 32.);
    let act = ui
        .interact(r, ui.id().with("settings"), Sense::click())
        .on_hover_text("Настройки")
        .on_hover_cursor(CursorIcon::PointingHand);
    if act.hovered() {
        ui.painter().rect_filled(r, 8, SOFT);
    }
    for (i, dx) in [-3., 3., -2.].iter().enumerate() {
        let p = r.center() + vec2(0., 6. * (i as f32 - 1.));
        ui.painter()
            .hline(p.x - 8.0..=p.x + 8., p.y, Stroke::new(1.5_f32, INK));
        ui.painter()
            .circle(p + vec2(*dx, 0.), 2.1, WHITE, Stroke::new(1.5_f32, INK));
    }
    act.clicked()
}
fn field(ui: &mut Ui, r: Rect, value: &mut String, hint: &str, secret: bool) -> Response {
    ui.painter().rect_filled(r, 8, SOFT);
    ui.place(
        r.shrink2(vec2(8., 0.)),
        TextEdit::singleline(value)
            .hint_text(hint)
            .password(secret)
            .desired_width(r.width() - 16.)
            .vertical_align(Align::Center)
            .frame(false)
            .char_limit(4096),
    )
}

#[derive(Default)]
struct Row {
    checked: bool,
    state: Option<State>,
}

pub struct App {
    settings: Settings,
    edit: Option<Settings>,
    edit_error: String,
    challenge: Option<crate::captcha::Challenge>,
    restore_size: Option<Vec2>,
    api: Option<Client>,
    task: Option<Task>,
    token_mode: bool,
    token: String,
    code: String,
    site: &'static str,
    sources: Vec<(Source, String)>,
    source: Source,
    name: String,
    songs: Vec<Song>,
    rows: Vec<Row>,
    search: String,
    link: Option<String>,
    status: String,
    error: bool,
    transfer: Option<Batch>,
    counts: [usize; 3],
    scroll_id: u64,
    partial_lists: bool,
}

impl App {
    pub fn new(ctx: &Context) -> Self {
        setup(ctx);
        Self {
            settings: Settings::load(),
            edit: None,
            edit_error: String::new(),
            challenge: None,
            restore_size: None,
            api: None,
            task: None,
            token_mode: false,
            token: String::new(),
            code: String::new(),
            site: "",
            sources: vec![(Source::Likes, "Мне нравится".into())],
            source: Source::Likes,
            name: "Мне нравится".into(),
            songs: vec![],
            rows: vec![],
            search: String::new(),
            link: None,
            status: String::new(),
            error: false,
            transfer: None,
            counts: [0; 3],
            scroll_id: 0,
            partial_lists: false,
        }
    }
    fn busy(&self, action: Action) -> bool {
        self.task.as_ref().is_some_and(|t| t.action == action)
    }
    fn message(&mut self, s: impl Into<String>, error: bool) {
        self.status = s.into();
        self.error = error;
    }
    fn start_login(&mut self, ctx: &Context, token: Option<String>) {
        self.code.clear();
        self.message("Вход…", false);
        self.task = Some(Task::start(ctx, Action::Login, |tx| async move {
            let api = library::login(token, &tx).await?;
            tx.send(Event::Online(api));
            Ok(())
        }));
    }
    fn load(&mut self, ctx: &Context, source: Source, refresh: bool) {
        let Some(api) = self.api.clone() else { return };
        self.link = None;
        self.search.clear();
        self.songs.clear();
        self.rows.clear();
        self.scroll_id += 1;
        self.name = self
            .sources
            .iter()
            .find(|(s, _)| *s == source)
            .map(|p| p.1.clone())
            .unwrap_or("По ссылке".into());
        self.source = source.clone();
        self.message("Загрузка…", false);
        self.task = Some(Task::start(ctx, Action::Read, |tx| async move {
            if refresh {
                library::sources(&api, &tx).await;
            }
            library::load(&api, &source, &tx).await
        }));
    }
    fn start_download(&mut self, ctx: &Context, ids: &[usize]) {
        if ids.is_empty() || self.task.is_some() {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        let folder = self.settings.folder.clone();
        let todo = ids
            .iter()
            .map(|&i| {
                self.rows[i].state = None;
                (i, self.songs[i].clone())
            })
            .collect();
        self.counts = [0; 3];
        let parallel = self.settings.parallel;
        self.transfer = Some(Batch::new(ids.len()));
        self.message("", false);
        self.link = None;
        self.task = Some(Task::start(ctx, Action::Download, |tx| async move {
            download::run(api, todo, &folder, parallel, &tx).await
        }));
    }
    fn cancel(&mut self) {
        self.challenge = None;
        self.task = None;
        self.transfer = None;
        self.code.clear();
        self.message(
            if self.api.is_some() {
                "Остановлено"
            } else {
                ""
            },
            false,
        );
    }
    fn events(&mut self, ctx: &Context) {
        while let Some(task) = self.task.as_ref() {
            let action = task.action;
            let event = match task.rx.try_recv() {
                Ok(e) => e,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => Event::Finished(Err("Задача прервана".into())),
            };
            match event {
                Event::Challenge(c) => {
                    self.challenge = Some(c);
                    break;
                }
                Event::Code(code, site) => {
                    self.site = site;
                    self.code = code;
                    self.message("", false);
                }
                Event::Online(api) => {
                    self.api = Some(api);
                    self.code.clear();
                    self.token_mode = false;
                }
                Event::Choices(items, partial) => {
                    self.sources = items;
                    self.partial_lists = partial;
                }
                Event::Reading(n, total) => {
                    self.message(format!("Загрузка  ·  {n} из {total}"), false)
                }
                Event::Songs(src, name, songs, missing) => {
                    self.source = src;
                    self.name = name;
                    self.rows = (0..songs.len()).map(|_| Row::default()).collect();
                    self.songs = songs;
                    if missing > 0 {
                        self.message(
                            format!("В ответе Яндекса не хватает {missing} треков"),
                            true,
                        );
                    } else if self.songs.is_empty() {
                        self.message("Список пуст", false);
                    } else {
                        self.message("", false);
                    }
                }
                Event::Progress(p) => {
                    if let Some(b) = self.transfer.as_mut() {
                        b.update(p);
                    }
                }
                Event::Track(row, state) => {
                    if let Some(p) = self.transfer.as_mut() {
                        p.finish(row);
                    }
                    self.counts[match state {
                        State::Saved | State::WithoutCover => 0,
                        State::Existing => 1,
                        State::Failed(_) => 2,
                    }] += 1;
                    if !matches!(state, State::Failed(_)) {
                        self.rows[row].checked = false;
                    }
                    if let State::Failed(reason) = &state {
                        self.status.clone_from(reason);
                    }
                    self.rows[row].state = Some(state);
                }
                Event::Finished(result) => {
                    self.transfer = None;
                    self.task = None;
                    self.code.clear();
                    if let Err(e) = result {
                        self.message(e, true);
                    } else if action == Action::Login {
                        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(465., 312.)));
                        ctx.send_viewport_cmd(ViewportCommand::InnerSize(LARGE.into()));
                        self.load(ctx, Source::Likes, true);
                    } else if action == Action::Download {
                        let [saved, existing, failed] = self.counts;
                        let mut parts = Vec::new();
                        if saved + existing > 1 && failed == 0 {
                            parts.push("100%".to_string());
                        }
                        parts.push(format!("Скачано {saved}"));
                        if existing > 0 {
                            parts.push(format!("уже есть {existing}"));
                        }
                        if failed > 0 {
                            parts.push(format!("ошибок {failed}"));
                        }
                        if [saved, existing, failed] == [0, 0, 1] {
                            self.error = true;
                        } else {
                            self.message(parts.join("  ·  "), failed > 0);
                        }
                        if self.settings.sound {
                            settings::chime();
                        }
                    }
                    break;
                }
            }
        }
    }

    fn open_settings(&mut self, ctx: &Context) {
        if !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            self.restore_size = Some(ctx.screen_rect().size());
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(398., 230.)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(398., 230.)));
        }
        self.edit_error.clear();
        self.edit = Some(self.settings.clone());
    }
    fn verification(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let Some(challenge) = self.challenge.as_ref() else {
            return;
        };
        let x = (w - 360.) / 2.;
        let y = (h - 162.) / 2.;
        text(ui, pos2(x, y + 15.), "Проверка Яндекса", 18., INK, true);
        let link = challenge.link.as_ref();
        let fallback = if !self.code.is_empty() {
            format!("https://{}", self.site)
        } else if self.api.is_none() {
            "https://id.yandex.ru/".into()
        } else {
            "https://music.yandex.ru/".into()
        };
        let target = link.map(|u| u.as_str()).unwrap_or(&fallback);
        let desc = if link.is_some() {
            "Пройдите капчу в браузере и вернитесь сюда."
        } else {
            "Яндекс запросил проверку без прямой ссылки."
        };
        text(ui, pos2(x, y + 46.), desc, 14., DIM, false);
        if btn(
            ui,
            rc(x, y + 68., 360., 39.),
            if link.is_some() {
                "Пройти капчу"
            } else {
                "Открыть Яндекс"
            },
            true,
        ) {
            ui.ctx().open_url(OpenUrl::new_tab(target));
        }
        if btn(ui, rc(x, y + 118., 118., 36.), "Стоп", false) {
            self.cancel();
        } else if btn(ui, rc(x + 127., y + 118., 233., 36.), "Продолжить", false)
            && let Some(ch) = self.challenge.take()
        {
            let _ = ch.resume.send(());
        }
    }

    fn settings_page(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let Some(edit) = self.edit.as_mut() else {
            return;
        };
        text(ui, pos2(17., 25.), "Настройки", 18., INK, true);
        text(ui, pos2(17., 54.), "Папка для скачивания", 13., DIM, false);
        let path = edit.folder.display().to_string();
        let r = rc(17., 65., w - 137., 31.);
        clipped(ui, r, &path, 14., INK, false);
        ui.interact(r, ui.id().with("path"), Sense::hover())
            .on_hover_text(&path);
        if btn(ui, rc(w - 111., 65., 94., 31.), "Изменить", false) {
            let mut dialog = rfd::FileDialog::new().set_title("Папка для скачивания");
            if let Some(parent) = edit.folder.ancestors().find(|p| p.is_dir()) {
                dialog = dialog.set_directory(parent);
            }
            if let Some(folder) = dialog.pick_folder() {
                edit.folder = folder;
                self.edit_error.clear();
            }
        }
        let sound = ui
            .interact(
                rc(16., 99., 214., 30.),
                ui.id().with("sound"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if sound.clicked() {
            edit.sound = !edit.sound;
        }
        check(ui, pos2(25., 114.), edit.sound, false);
        text(ui, pos2(42., 114.), "Звук по завершении", 14., INK, false);
        if btn(ui, rc(w - 111., 99., 94., 30.), "Проверить", false) {
            settings::chime();
        }
        text(
            ui,
            pos2(17., 151.),
            "Параллельных загрузок",
            14.,
            INK,
            false,
        );
        if btn(ui, rc(w - 133., 136., 34., 30.), "−", false) {
            edit.parallel = edit.parallel.saturating_sub(1).max(1);
        }
        ui.painter().text(
            pos2(w - 75., 151.),
            Align2::CENTER_CENTER,
            edit.parallel.to_string(),
            bold(15.),
            INK,
        );
        if btn(ui, rc(w - 51., 136., 34., 30.), "+", false) {
            edit.parallel = (edit.parallel + 1).min(settings::MAX_PARALLEL);
        }
        let y = h - 45.;
        if !self.edit_error.is_empty() {
            clipped(
                ui,
                rc(16., y, w - 232., 32.),
                &self.edit_error,
                12.,
                RED,
                false,
            );
            ui.interact(
                rc(16., y, w - 232., 32.),
                ui.id().with("saveerr"),
                Sense::hover(),
            )
            .on_hover_text(&self.edit_error);
        }
        if btn(ui, rc(w - 206., y, 84., 32.), "Отмена", false)
            || ui.input(|i| i.key_pressed(Key::Escape))
        {
            self.edit = None;
        } else if btn(ui, rc(w - 113., y, 96., 32.), "Сохранить", true) {
            match edit.store() {
                Ok(()) => {
                    self.settings = edit.clone();
                    self.edit = None;
                }
                Err(e) => self.edit_error = e,
            }
        }
    }
    fn sign_in(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let ctx = ui.ctx().clone();
        let offset = (h - 192.) * 0.5;
        let y = offset + 28.;
        ui.painter()
            .rect_filled(rc(18., y - 13., 26., 26.), 7, GOLD);
        for (i, len) in [5., 10., 16., 10., 5.].into_iter().enumerate() {
            let x = 23. + 4. * i as f32;
            ui.painter()
                .rect_filled(rc(x - 1., y - len / 2., 2., len), 1, INK);
        }
        text(ui, pos2(54., y), crate::APP_NAME, 18., INK, true);
        ui.interact(
            rc(18., y - 15., 264., 30.),
            ui.id().with("about"),
            Sense::hover(),
        )
        .on_hover_text(env!("CARGO_PKG_DESCRIPTION"));
        if !self.busy(Action::Login) && gear(ui, w - 49.) {
            self.open_settings(&ctx);
        }
        if self.busy(Action::Login) {
            if self.code.is_empty() {
                text(
                    ui,
                    pos2(18., y + 51.),
                    if self.token_mode {
                        "Вход…"
                    } else {
                        "Получение кода…"
                    },
                    15.,
                    DIM,
                    false,
                );
            } else {
                text(
                    ui,
                    pos2(18., y + 34.),
                    &format!("Код для {}", self.site),
                    14.,
                    DIM,
                    false,
                );
                text(ui, pos2(18., y + 69.), &self.code, 25., INK, true);
                if btn(ui, rc(w - 142., y + 53., 124., 32.), "Скопировать", false) {
                    ctx.copy_text(self.code.clone());
                }
                if btn(ui, rc(18., y + 106., w - 136., 38.), "Открыть Яндекс", true) {
                    ctx.open_url(OpenUrl::new_tab(format!("https://{}", self.site)));
                }
            }
            if btn(ui, rc(w - 108., y + 106., 90., 38.), "Отмена", false) {
                self.cancel();
            }
        } else if self.token_mode {
            let response = field(
                ui,
                rc(18., y + 33., w - 36., 35.),
                &mut self.token,
                "OAuth-токен Музыки",
                true,
            );
            if btn(ui, rc(18., y + 106., w - 136., 38.), "Войти", true)
                || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            {
                let raw = std::mem::take(&mut self.token);
                let token = raw
                    .trim()
                    .strip_prefix("OAuth ")
                    .unwrap_or(raw.trim())
                    .trim();
                if token.is_empty() || token.contains(char::is_whitespace) {
                    self.message("Проверьте токен", true);
                } else {
                    self.start_login(&ctx, Some(token.to_string()));
                }
            }
            if btn(ui, rc(w - 108., y + 106., 90., 38.), "Назад", false) {
                self.token.clear();
                self.token_mode = false;
                self.message("", false);
            }
            clipped(
                ui,
                rc(18., y + 71., w - 36., 28.),
                &self.status,
                13.,
                if self.error { RED } else { DIM },
                false,
            );
        } else {
            if btn(
                ui,
                rc(18., y + 36., w - 36., 41.),
                "Войти через Яндекс",
                true,
            ) {
                self.start_login(&ctx, None);
            }
            if btn(ui, rc(18., y + 84., w - 36., 34.), "По токену", false) {
                self.token_mode = true;
                self.message("", false);
            }
            if self.error {
                clipped(
                    ui,
                    rc(18., y + 119., w - 36., 26.),
                    &self.status,
                    13.,
                    RED,
                    false,
                );
            }
        }
    }
    fn toolbar(&mut self, ui: &mut Ui, w: f32) {
        let ctx = ui.ctx().clone();
        if let Some(value) = self.link.as_mut() {
            let response = field(
                ui,
                rc(14., 12., w - 202., 34.),
                value,
                "Ссылка на плейлист, трек или ID",
                false,
            );
            if btn(ui, rc(w - 179., 12., 84., 34.), "Открыть", true)
                || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            {
                match library::parse_input(value) {
                    Ok(src) => self.load(&ctx, src, false),
                    Err(msg) => self.message(msg, true),
                }
            } else if btn(ui, rc(w - 87., 12., 73., 34.), "Назад", false)
                || ui.input(|i| i.key_pressed(Key::Escape))
            {
                self.link = None;
                self.message("", false);
            }
            return;
        }
        let mut selected = None;
        let mut combo = ui.new_child(UiBuilder::new().max_rect(rc(14., 13., w - 272., 32.)));
        combo.spacing_mut().interact_size.y = 32.;
        ComboBox::from_id_salt("lists")
            .selected_text(RichText::new(&self.name).font(bold(15.)))
            .width(w - 272.)
            .height(260.)
            .truncate()
            .show_ui(&mut combo, |ui| {
                ui.set_min_width(w - 290.);
                for (s, label) in &self.sources {
                    if ui
                        .add(Button::selectable(s == &self.source, label).truncate())
                        .on_hover_text(label)
                        .clicked()
                    {
                        selected = Some(s.clone());
                    }
                }
                if self.partial_lists {
                    ui.small("Загружены не все плейлисты");
                }
            });
        if let Some(source) = selected {
            self.load(&ctx, source, false);
        }
        if btn(ui, rc(w - 250., 13., 93., 32.), "По ссылке", false) {
            self.link = Some(String::new());
        }
        let refresh = ui
            .interact(
                rc(w - 151., 13., 32., 32.),
                ui.id().with("refresh"),
                Sense::click(),
            )
            .on_hover_text("Обновить")
            .on_hover_cursor(CursorIcon::PointingHand);
        let p = refresh.rect.center();
        if refresh.hovered() {
            ui.painter().rect_filled(refresh.rect, 7, SOFT);
        }
        let stroke = Stroke::new(1.6_f32, INK);
        let arc = (0..=26)
            .map(|i| p + Vec2::angled(0.35 + i as f32 * 0.197) * 7.)
            .collect();
        ui.painter().add(Shape::line(arc, stroke));
        ui.painter()
            .line_segment([p + vec2(4.9, -5.), p + vec2(4.9, -10.)], stroke);
        ui.painter()
            .line_segment([p + vec2(4.9, -5.), p + vec2(-0.2, -4.8)], stroke);
        if refresh.clicked() {
            self.load(&ctx, self.source.clone(), true);
        }
        if gear(ui, w - 115.) {
            self.open_settings(&ctx);
        }
        if btn(ui, rc(w - 78., 13., 64., 32.), "Выйти", false) {
            *self = Self::new(&ctx);
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SMALL.into()));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(SMALL.into()));
        }
    }

    fn tracks(&mut self, ui: &mut Ui, w: f32, h: f32) -> Vec<usize> {
        let locked = self.busy(Action::Download);
        let width = w - 165.;
        if field(
            ui,
            rc(14., 55., width, 31.),
            &mut self.search,
            "Поиск",
            false,
        )
        .changed()
        {
            self.scroll_id += 1;
        }
        let needle = self.search.trim().to_lowercase();
        let indices: Vec<_> = self
            .songs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.filter.contains(&needle))
            .map(|(i, _)| i)
            .collect();
        let checked = indices.iter().filter(|&&i| self.rows[i].checked).count();
        let all = checked > 0 && checked == indices.len();
        let toggle = ui
            .interact(
                rc(w - 137., 55., 123., 31.),
                ui.id().with("all"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        check(ui, pos2(w - 121., 70.5), all, !all && checked > 0);
        text(
            ui,
            pos2(w - 104., 70.),
            &format!("Все ({})", indices.len()),
            14.,
            DIM,
            false,
        );
        if !locked && toggle.clicked() {
            for &idx in &indices {
                self.rows[idx].checked = !all;
            }
        }
        line(ui, 96., w);
        let mut list =
            ui.new_child(UiBuilder::new().max_rect(rc(0., 97., w, h - 98. - self.footer_height())));
        list.spacing_mut().item_spacing.y = 0.;
        let id = self.scroll_id;
        ScrollArea::vertical()
            .id_salt(("tracks", id))
            .auto_shrink([false, false])
            .show_rows(&mut list, 34., indices.len(), |ui, range| {
                for i in range {
                    let idx = indices[i];
                    let song = &self.songs[idx];
                    let row = &mut self.rows[idx];
                    let progress = self.transfer.as_ref().and_then(|b| b.active.get(&idx));
                    let active = progress.is_some();
                    let (r, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
                    if !locked && response.clicked() {
                        row.checked = !row.checked;
                    }
                    let color = if active {
                        Color32::from_rgb(255, 244, 204)
                    } else if response.hovered() {
                        SOFT
                    } else if row.checked {
                        Color32::from_rgb(255, 250, 232)
                    } else {
                        WHITE
                    };
                    ui.painter().rect_filled(r, 0, color);
                    let y = r.center().y;
                    check(ui, pos2(25., y), row.checked, false);
                    clipped(
                        ui,
                        rc(45., y - 15., w - 155., 30.),
                        &song.label,
                        14.,
                        INK,
                        active,
                    );
                    if let Some(p) = progress {
                        Self::bar(
                            ui,
                            rc(45., r.bottom() - 3., w - 69., 2.),
                            p.fraction(),
                            GOLD,
                        );
                        let value = match p.fraction() {
                            Some(1.) => "Запись…".into(),
                            Some(f) => format!("{}%", (f * 100.) as u32),
                            None if p.done > 0 => format!("{:.1} МБ", p.done as f32 / 1e6),
                            None => "Подготовка".into(),
                        };
                        ui.painter().text(
                            pos2(w - 24., y),
                            Align2::RIGHT_CENTER,
                            value,
                            bold(13.),
                            INK,
                        );
                        response.on_hover_text(format!("{}    {}", song.label, p.text()));
                        continue;
                    }
                    let seconds = song.ms / 1000;
                    let (right, color, hover) = match &row.state {
                        Some(State::Saved) => ("Скачано".to_string(), GREEN, song.label.clone()),
                        Some(State::WithoutCover) => (
                            "Без обложки".to_owned(),
                            DIM,
                            "MP3 сохранён. Обложка недоступна".to_owned(),
                        ),
                        Some(State::Existing) => ("Уже есть".to_string(), DIM, song.label.clone()),
                        Some(State::Failed(reason)) => ("Ошибка".to_string(), RED, reason.clone()),
                        None => {
                            let time = if seconds == 0 {
                                String::new()
                            } else {
                                format!("{}:{:02}", seconds / 60, seconds % 60)
                            };
                            (time, DIM, song.label.clone())
                        }
                    };
                    ui.painter().text(
                        pos2(w - 24., y),
                        Align2::RIGHT_CENTER,
                        right,
                        FontId::proportional(13.),
                        color,
                    );
                    response.on_hover_text(hover).on_hover_cursor(if locked {
                        CursorIcon::Default
                    } else {
                        CursorIcon::PointingHand
                    });
                }
            });
        if indices.is_empty() {
            let msg = if self.busy(Action::Read) {
                "Загрузка…"
            } else if self.error {
                "Нет треков"
            } else if !needle.is_empty() {
                "Ничего не найдено"
            } else {
                "Список пуст"
            };
            ui.painter().text(
                pos2(w * 0.5, (h + 30.) * 0.5),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(15.),
                DIM,
            );
        }
        indices
    }
    fn footer_height(&self) -> f32 {
        if self.transfer.as_ref().is_some_and(|p| p.count > 1) {
            72.
        } else {
            65.
        }
    }
    fn bar(ui: &Ui, r: Rect, amount: Option<f32>, color: Color32) {
        let paint = ui.painter();
        paint.rect_filled(r, 3, LINE);
        if let Some(f) = amount {
            if f > 0. {
                paint.rect_filled(
                    Rect::from_min_size(r.min, vec2(r.width() * f, r.height())),
                    3,
                    color,
                );
            }
        } else {
            let x = ui.input(|i| i.time as f32 * 2.7).sin() * 0.5 + 0.5;
            paint.rect_filled(
                rc(
                    r.left() + x * r.width() * 0.8,
                    r.top(),
                    r.width() * 0.2,
                    r.height(),
                ),
                3,
                color,
            );
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
    }
    fn footer(&mut self, ui: &mut Ui, w: f32, h: f32, visible: Vec<usize>) {
        let height = self.footer_height();
        let y = h - height;
        line(ui, y, w);
        let ctx = ui.ctx().clone();
        if let Some(batch) = self.transfer.as_ref() {
            let width = w - 132.;
            if batch.count > 1 {
                text(
                    ui,
                    pos2(16., y + 15.),
                    &batch.overall_text(),
                    14.,
                    INK,
                    true,
                );
                ui.painter().text(
                    pos2(16. + width, y + 15.),
                    Align2::RIGHT_CENTER,
                    format!("Обработано {} из {}", batch.complete, batch.count),
                    FontId::proportional(13.),
                    DIM,
                );
                Self::bar(
                    ui,
                    rc(16., y + 29., width, 7.),
                    Some(batch.total_fraction() as f32),
                    GOLD,
                );
                let mut stats = format!(
                    "Активно {}  ·  {:.1} МБ/с",
                    batch.active.len(),
                    batch.speed() / 1e6
                );
                if self.counts[2] > 0 {
                    stats.push_str(&format!("  ·  Ошибок {}", self.counts[2]));
                }
                clipped(ui, rc(16., y + 42., width, 22.), &stats, 13., DIM, false);
            } else if let Some(p) = batch.active.values().next() {
                clipped(
                    ui,
                    rc(16., y + 4., width, 21.),
                    &self.songs[p.row].label,
                    13.,
                    INK,
                    true,
                );
                Self::bar(ui, rc(16., y + 29., width, 5.), p.fraction(), GOLD);
                text(ui, pos2(16., y + 48.), &p.text(), 13., DIM, false);
            } else {
                text(ui, pos2(16., y + 30.), "Подготовка…", 13., DIM, false);
            }
            if btn(
                ui,
                rc(w - 100., y + (height - 37.) / 2., 84., 37.),
                "Стоп",
                false,
            ) {
                self.cancel();
            }
            return;
        }
        let limit = if self.task.is_some() {
            w - 135.
        } else {
            w - 209.
        };
        let folder = self.settings.folder.display().to_string();
        let status = if self.status.is_empty() {
            &folder
        } else {
            &self.status
        };
        let r = rc(16., y + 13., limit, 38.);
        clipped(
            ui,
            r,
            status,
            13.,
            if self.error { RED } else { DIM },
            false,
        );
        if ui
            .interact(r, ui.id().with("folder"), Sense::click())
            .on_hover_text(format!("{status}\nНастройки папки"))
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            self.open_settings(&ctx);
        }
        if self.busy(Action::Read) {
            if btn(ui, rc(w - 100., y + 14., 84., 37.), "Стоп", false) {
                self.cancel();
            }
        } else {
            let selected: Vec<_> = self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, v)| v.checked)
                .map(|(i, _)| i)
                .collect();
            let (batch, label) = if selected.is_empty() {
                let caption = if self.search.trim().is_empty() {
                    "Скачать все".to_string()
                } else {
                    format!("Скачать ({})", visible.len())
                };
                (visible, caption)
            } else {
                let caption = format!("Скачать ({})", selected.len());
                (selected, caption)
            };
            let mut action =
                ui.new_child(UiBuilder::new().max_rect(rc(w - 181., y + 13., 165., 39.)));
            if batch.is_empty() || self.link.is_some() {
                action.disable();
            }
            if btn(&mut action, rc(w - 181., y + 13., 165., 39.), &label, true) {
                self.start_download(&ctx, &batch);
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.events(ctx);
        CentralPanel::default()
            .frame(Frame::NONE.fill(WHITE))
            .show(ctx, |ui| {
                let w = ui.max_rect().width();
                let h = ui.max_rect().height();
                if self.challenge.is_some() {
                    self.verification(ui, w, h);
                    return;
                }
                if self.edit.is_some() {
                    self.settings_page(ui, w, h);
                    if self.edit.is_none()
                        && let Some(size) = self.restore_size.take()
                    {
                        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(
                            if self.api.is_some() {
                                vec2(465., 312.)
                            } else {
                                SMALL.into()
                            },
                        ));
                        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
                    }
                    return;
                }
                if self.api.is_none() {
                    self.sign_in(ui, w, h);
                    return;
                }
                let mut top = ui.new_child(UiBuilder::new().max_rect(rc(0., 0., w, 54.)));
                if self.busy(Action::Download) {
                    top.disable();
                }
                self.toolbar(&mut top, w);
                if self.api.is_none() {
                    return;
                }
                let visible = self.tracks(ui, w, h);
                self.footer(ui, w, h, visible);
            });
    }
}
