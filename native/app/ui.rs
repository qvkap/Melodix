use super::*;
use eframe::egui::{
    self as e, Align, Button, Color32, Frame, Key, Label, Layout, RichText, ScrollArea, Sense,
    Slider, Stroke, Ui, vec2,
};
use melodix::{
    library::{Repeat, toggle},
    lyrics,
    metadata::{self, format_time},
};

const BASE: Color32 = Color32::from_rgb(21, 19, 28);
const PANEL: Color32 = Color32::from_rgb(30, 28, 40);
const DIM: Color32 = Color32::from_rgb(177, 172, 193);
const INK: Color32 = Color32::from_rgb(243, 240, 251);

fn tr(en: bool, ru: &'static str, eng: &'static str) -> &'static str {
    if en { eng } else { ru }
}
fn page_name(page: Page, en: bool) -> &'static str {
    match page {
        Page::Home => tr(en, "Главная", "Home"),
        Page::Local => tr(en, "Медиатека", "Library"),
        Page::Favorites => tr(en, "Избранное", "Favorites"),
        Page::Queue => tr(en, "Очередь", "Queue"),
        Page::Playlists | Page::Playlist(_) => tr(en, "Плейлисты", "Playlists"),
        Page::Search => tr(en, "Поиск", "Search"),
        Page::Lyrics => tr(en, "Текст песни", "Lyrics"),
        Page::Settings => tr(en, "Настройки", "Settings"),
    }
}
fn pill(label: impl Into<String>, selected: bool, accent: Color32) -> Button<'static> {
    Button::new(
        RichText::new(label.into())
            .color(if selected { BASE } else { INK })
            .size(14.),
    )
    .fill(if selected {
        accent
    } else {
        Color32::from_white_alpha(15)
    })
    .stroke(Stroke::NONE)
    .corner_radius(18)
    .min_size(vec2(0., 32.))
}
fn picture(ui: &mut Ui, texture: &TextureHandle, size: f32) {
    let ratio = texture.aspect_ratio();
    let uv = if ratio > 1. {
        vec2(1. / ratio, 1.)
    } else {
        vec2(1., ratio)
    };
    ui.add(
        e::Image::new(texture)
            .uv(e::Rect::from_center_size(e::pos2(0.5, 0.5), uv))
            .fit_to_exact_size(vec2(size, size))
            .corner_radius((size * 0.12) as u8),
    );
}
fn transport(ui: &mut Ui, cmd: Command, accent: Color32) -> bool {
    let main = matches!(cmd, Command::Play | Command::Pause);
    let size = if main { 42. } else { 32. };
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let p = ui.painter();
    let center = rect.center();
    let ink = if main { BASE } else { INK };
    if main || r.hovered() {
        p.circle_filled(
            center,
            size / 2.,
            if main {
                accent
            } else {
                Color32::from_white_alpha(28)
            },
        );
    }
    if cmd == Command::Pause {
        for x in [-4., 4.] {
            p.rect_filled(
                e::Rect::from_center_size(center + vec2(x, 0.), vec2(4., 16.)),
                1.,
                ink,
            );
        }
    } else {
        let sign = if cmd == Command::Previous { -1. } else { 1. };
        let x = if main { 1. } else { -2. } * sign;
        let c = center + vec2(x, 0.);
        let h = if main { 9. } else { 6. };
        p.add(e::Shape::convex_polygon(
            vec![
                c + vec2(-0.65 * h * sign, -h),
                c + vec2(h * sign, 0.),
                c + vec2(-0.65 * h * sign, h),
            ],
            ink,
            Stroke::NONE,
        ));
        if !main {
            p.rect_filled(
                e::Rect::from_center_size(center + vec2(6. * sign, 0.), vec2(2.5, 13.)),
                1.,
                ink,
            );
        }
    }
    r.on_hover_cursor(e::CursorIcon::PointingHand).clicked()
}

impl App {
    fn accent(&self) -> Color32 {
        let [r, g, b] = self.lib.settings.accent;
        Color32::from_rgb(r, g, b)
    }
    fn cover(&self) -> &TextureHandle {
        &self.art.as_ref().unwrap_or(&self.logo).texture
    }
    pub(super) fn draw(&mut self, ctx: &Context) {
        let accent = self.accent();
        ctx.style_mut(|style| {
            style.spacing.item_spacing = vec2(8., 8.);
            style.spacing.button_padding = vec2(12., 7.);
            style.visuals.override_text_color = Some(INK);
            style.visuals.selection.bg_fill = accent.gamma_multiply(0.5);
            style.visuals.widgets.active.bg_fill = accent;
            style.visuals.widgets.hovered.bg_fill = accent.gamma_multiply(0.7);
            style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(67, 61, 81);
            style.visuals.slider_trailing_fill = true;
        });
        if !ctx.wants_keyboard_input() {
            for (key, cmd) in [
                (Key::Space, Command::Toggle),
                (Key::ArrowLeft, Command::Seek(SeekDirection::Backward)),
                (Key::ArrowRight, Command::Seek(SeekDirection::Forward)),
            ] {
                if ctx.input(|i| i.key_pressed(key)) {
                    self.control(cmd);
                }
            }
        }
        let en = self.lib.settings.english;
        e::TopBottomPanel::bottom("transport")
            .frame(
                Frame::new()
                    .inner_margin(e::Margin::symmetric(22, 12))
                    .fill(PANEL),
            )
            .show(ctx, |ui| self.transport_bar(ui));
        if !self.status.is_empty() {
            e::TopBottomPanel::bottom("notice")
                .frame(
                    Frame::new()
                        .inner_margin(8)
                        .fill(Color32::from_rgb(87, 42, 65)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("×").clicked() {
                            self.status.clear();
                        }
                        ui.label(&self.status);
                    });
                });
        }
        e::SidePanel::left("menu")
            .exact_width(195.)
            .resizable(false)
            .frame(Frame::new().inner_margin(16).fill(BASE))
            .show(ctx, |ui| {
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    picture(ui, &self.logo.texture, 36.);
                    ui.label(RichText::new("Melodix").size(24.).strong());
                });
                ui.add_space(24.);
                for page in [
                    Page::Home,
                    Page::Search,
                    Page::Local,
                    Page::Favorites,
                    Page::Playlists,
                    Page::Queue,
                    Page::Lyrics,
                    Page::Settings,
                ] {
                    if page == Page::Local || page == Page::Settings {
                        ui.add_space(6.);
                        ui.separator();
                        ui.add_space(6.);
                    }
                    let selected = self.page == page
                        || (page == Page::Playlists && matches!(self.page, Page::Playlist(_)));
                    let button = pill(page_name(page, en), selected, accent)
                        .min_size(vec2(ui.available_width(), 36.));
                    if ui.add(button).clicked() {
                        self.navigate(page);
                    }
                }
            });
        let tint = self
            .art
            .as_ref()
            .filter(|_| self.lib.settings.adaptive)
            .map_or(accent, |a| a.tint);
        let bg = BASE.lerp_to_gamma(tint, 0.10);
        e::CentralPanel::default()
            .frame(Frame::new().inner_margin(24).fill(bg))
            .show(ctx, |ui| {
                let page = self.page;
                let title = if let Page::Playlist(i) = page {
                    &self.lib.playlists[i].name
                } else {
                    page_name(page, en)
                };
                ui.add(Label::new(RichText::new(title).size(28.).strong()).truncate());
                ui.add_space(8.);
                match page {
                    Page::Settings => self.settings(ui),
                    Page::Playlists => self.playlists(ui),
                    Page::Lyrics => self.lyric_view(ui),
                    _ => {
                        self.list_header(ui, page, tint);
                        if self.page == page {
                            self.track_list(ui, page);
                        }
                    }
                }
            });
    }
    fn transport_bar(&mut self, ui: &mut Ui) {
        let en = self.lib.settings.english;
        let accent = self.accent();
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() * 0.28).min(360.), 50.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    picture(ui, self.cover(), 48.);
                    ui.vertical(|ui| {
                        if let Some(track) = self.player.id().and_then(|id| self.lib.tracks.get(id))
                        {
                            if ui
                                .add(
                                    Label::new(RichText::new(&track.title).size(16.).strong())
                                        .truncate()
                                        .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                self.navigate(Page::Lyrics);
                                return;
                            }
                            ui.add(Label::new(RichText::new(&track.artist).color(DIM)).truncate());
                        } else {
                            ui.label(
                                RichText::new(tr(en, "Выберите трек", "Select a track")).color(DIM),
                            );
                        }
                    });
                },
            );
            let shuffle = self.lib.settings.shuffle;
            if ui
                .add(pill("⇄", shuffle, accent))
                .on_hover_text(tr(en, "Перемешать", "Shuffle"))
                .clicked()
            {
                self.control(Command::SetShuffle(!shuffle));
            }
            if transport(ui, Command::Previous, accent) {
                self.control(Command::Previous);
            }
            if transport(
                ui,
                if self.player.playing() {
                    Command::Pause
                } else {
                    Command::Play
                },
                accent,
            ) {
                self.control(Command::Toggle);
            }
            if transport(ui, Command::Next, accent) {
                self.control(Command::Next);
            }
            let repeat = self.lib.settings.repeat;
            if ui
                .add(pill(
                    if repeat == Repeat::One {
                        "↻ 1"
                    } else {
                        "↻"
                    },
                    repeat != Repeat::Off,
                    accent,
                ))
                .on_hover_text(tr(en, "Повтор", "Repeat"))
                .clicked()
            {
                self.lib.settings.repeat = repeat.cycle();
                self.player.invalidate_next();
                self.dirty();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().slider_width = 100.;
                if ui
                    .add(Slider::new(&mut self.lib.settings.volume, 0.0..=1.).show_value(false))
                    .changed()
                {
                    self.player.muted = false;
                    self.dirty();
                }
                if ui
                    .add(pill(
                        if self.player.muted { "×" } else { "Vol" },
                        self.player.muted,
                        accent,
                    ))
                    .clicked()
                {
                    self.player.muted = !self.player.muted;
                }
                if let Some(id) = self.player.id() {
                    let fav = self.lib.favorites.iter().any(|s| s == id);
                    if ui.add(pill("♥", fav, accent)).clicked() {
                        toggle(&mut self.lib.favorites, id);
                        self.dirty();
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            let mut t = self.player.position();
            let duration = self.player.duration();
            ui.label(RichText::new(format_time(t)).color(DIM).monospace());
            ui.spacing_mut().slider_width = (ui.available_width() - 68.).max(10.);
            if ui
                .add_enabled(
                    duration > 0.,
                    Slider::new(&mut t, 0.0..=duration.max(0.01)).show_value(false),
                )
                .changed()
            {
                self.player.seek(t);
            }
            ui.label(RichText::new(format_time(duration)).color(DIM).monospace());
        });
    }
    fn add_buttons(&mut self, ui: &mut Ui) {
        let en = self.lib.settings.english;
        let accent = self.accent();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(pill(tr(en, "+ Файлы", "+ Files"), true, accent))
                .clicked()
                && let Some(paths) = rfd::FileDialog::new()
                    .add_filter("Audio", library::AUDIO)
                    .pick_files()
            {
                self.scan(paths);
            }
            if ui
                .add(pill(tr(en, "+ Папка", "+ Folder"), false, accent))
                .clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                self.scan(vec![path]);
            }
            if !self.lib.folders.is_empty()
                && ui
                    .add(pill(tr(en, "Обновить", "Rescan"), false, accent))
                    .clicked()
            {
                self.scan(self.lib.folders.clone());
            }
            if self.scanning {
                ui.spinner();
            }
        });
    }
    fn list_header(&mut self, ui: &mut Ui, page: Page, tint: Color32) {
        let en = self.lib.settings.english;
        let accent = self.accent();
        match page {
            Page::Home => {
                Frame::new()
                    .fill(PANEL.lerp_to_gamma(tint, 0.24))
                    .inner_margin(20)
                    .corner_radius(18)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let size = if ui.available_height() < 330. {
                                88.
                            } else {
                                136.
                            };
                            picture(ui, self.cover(), size);
                            ui.add_space(12.);
                            ui.vertical(|ui| {
                                if let Some(t) =
                                    self.player.id().and_then(|s| self.lib.tracks.get(s))
                                {
                                    ui.label(
                                        RichText::new(tr(en, "Сейчас играет", "Now playing"))
                                            .color(accent),
                                    );
                                    ui.add(
                                        Label::new(RichText::new(&t.title).size(23.).strong())
                                            .truncate(),
                                    );
                                    ui.add(
                                        Label::new(RichText::new(&t.artist).size(16.).color(DIM))
                                            .truncate(),
                                    );
                                    if ui
                                        .add(pill(page_name(Page::Lyrics, en), true, accent))
                                        .clicked()
                                    {
                                        self.navigate(Page::Lyrics);
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(tr(en, "Ваша музыка", "Your music"))
                                            .size(23.)
                                            .strong(),
                                    );
                                    ui.label(tr(
                                        en,
                                        "Перетащите файлы или папку в окно",
                                        "Drop files or a folder into the window",
                                    ));
                                    self.add_buttons(ui);
                                }
                            });
                        });
                    });
                ui.add_space(10.);
                ui.heading(tr(en, "Недавно слушали", "Recently played"));
            }
            Page::Local => self.add_buttons(ui),
            Page::Search => {
                ui.horizontal(|ui| {
                    let r = ui.add(
                        e::TextEdit::singleline(&mut self.query)
                            .desired_width((ui.available_width() - 155.).max(120.))
                            .hint_text(tr(en, "Исполнитель или трек", "Artist or track")),
                    );
                    if ui
                        .add(pill(tr(en, "Найти", "Search"), true, accent))
                        .clicked()
                        || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        self.search();
                    }
                    if self.searching {
                        ui.spinner();
                    }
                });
                ui.label(RichText::new("YouTube  /  SoundCloud  ·  yt-dlp").color(DIM));
            }
            Page::Playlist(i) => {
                ui.horizontal(|ui| {
                    if ui
                        .button(tr(en, "← Все плейлисты", "← All playlists"))
                        .clicked()
                    {
                        self.navigate(Page::Playlists);
                    }
                    ui.menu_button(tr(en, "Удалить", "Delete"), |ui| {
                        if ui
                            .button(tr(en, "Удалить плейлист", "Delete playlist"))
                            .clicked()
                        {
                            self.lib.playlists.remove(i);
                            self.navigate(Page::Playlists);
                            self.dirty();
                            ui.close();
                        }
                    });
                });
            }
            _ => {}
        }
    }
    fn track_list(&mut self, ui: &mut Ui, page: Page) {
        let en = self.lib.settings.english;
        let accent = self.accent();
        let source = match page {
            Page::Local => &self.lib.local,
            Page::Favorites => &self.lib.favorites,
            Page::Queue => &self.lib.queue,
            Page::Playlist(i) => &self.lib.playlists[i].tracks,
            Page::Search => &self.results,
            _ => &self.lib.recent,
        };
        if source.is_empty() {
            ui.add_space(14.);
            ui.label(
                RichText::new(tr(en, "Здесь пока нет треков", "No tracks here yet")).color(DIM),
            );
            return;
        }
        ui.add_space(6.);
        ui.horizontal(|ui| {
            let count = source.len();
            ui.label(
                RichText::new(if en {
                    format!("{count} tracks")
                } else {
                    metadata::track_count(count as i64)
                })
                .color(DIM),
            );
            if page != Page::Queue {
                ui.add(e::TextEdit::singleline(&mut self.filter).hint_text(tr(
                    en,
                    "Фильтр",
                    "Filter",
                )));
            }
        });
        let filter = self.filter.trim().to_lowercase();
        let ids: Vec<_> = source
            .iter()
            .filter(|id| self.lib.tracks.get(*id).is_some_and(|t| t.matches(&filter)))
            .cloned()
            .collect();
        let mut play = None;
        let mut remove = None;
        let mut changed = false;
        ScrollArea::vertical()
            .id_salt(page)
            .auto_shrink([false, false])
            .show_rows(ui, 49., ids.len(), |ui, range| {
                for i in range {
                    let id = &ids[i];
                    let t = &self.lib.tracks[id];
                    let selected = if page == Page::Queue {
                        self.player.index() == Some(i)
                    } else {
                        self.player.id() == Some(id)
                    };
                    ui.horizontal(|ui| {
                        let (rect, response) = ui.allocate_exact_size(
                            vec2((ui.available_width() - 169.).max(80.), 49.),
                            Sense::click(),
                        );
                        let p = ui.painter_at(rect);
                        if response.hovered() || selected {
                            p.rect_filled(
                                rect,
                                9.,
                                Color32::from_white_alpha(if selected { 20 } else { 9 }),
                            );
                        }
                        let x = rect.left() + 42.;
                        let y = rect.center().y;
                        p.text(
                            e::pos2(rect.left() + 20., y),
                            e::Align2::CENTER_CENTER,
                            if selected {
                                "▶".to_owned()
                            } else {
                                (i + 1).to_string()
                            },
                            e::FontId::proportional(13.),
                            if selected { accent } else { DIM },
                        );
                        p.text(
                            e::pos2(x, y - 9.),
                            e::Align2::LEFT_CENTER,
                            &t.title,
                            e::FontId::proportional(16.),
                            if selected { accent } else { INK },
                        );
                        let sub = if t.album.is_empty() {
                            t.artist.clone()
                        } else {
                            format!("{}   ·   {}", t.artist, t.album)
                        };
                        p.text(
                            e::pos2(x, y + 10.),
                            e::Align2::LEFT_CENTER,
                            sub,
                            e::FontId::proportional(13.),
                            DIM,
                        );
                        if response
                            .on_hover_cursor(e::CursorIcon::PointingHand)
                            .on_hover_text(format!("{} — {}", t.artist, t.title))
                            .clicked()
                        {
                            play = Some(i);
                        }
                        ui.add_sized(
                            [46., 26.],
                            Label::new(
                                RichText::new(if t.duration > 0. {
                                    format_time(t.duration)
                                } else {
                                    "–:– –".into()
                                })
                                .color(DIM),
                            ),
                        );
                        let fav = self.lib.favorites.contains(id);
                        if ui.add(pill("♥", fav, accent)).clicked() {
                            toggle(&mut self.lib.favorites, id);
                            changed = true;
                        }
                        ui.push_id((page, i), |ui| {
                            ui.menu_button("•••", |ui| {
                                if ui.button(tr(en, "В очередь", "Add to queue")).clicked()
                                {
                                    self.lib.queue.push(id.clone());
                                    self.player.invalidate_next();
                                    changed = true;
                                    ui.close();
                                }
                                for list in &mut self.lib.playlists {
                                    if !list.tracks.contains(id)
                                        && ui.button(format!("+ {}", list.name)).clicked()
                                    {
                                        list.tracks.push(id.clone());
                                        changed = true;
                                        ui.close();
                                    }
                                }
                                if ui
                                    .button(tr(en, "Найти исполнителя", "Search artist"))
                                    .clicked()
                                {
                                    self.query = t.artist.clone();
                                    self.page = Page::Search;
                                    self.filter.clear();
                                    ui.close();
                                }
                                if matches!(page, Page::Local | Page::Playlist(_) | Page::Queue)
                                    && ui
                                        .button(tr(en, "Убрать из списка", "Remove from list"))
                                        .clicked()
                                {
                                    remove = Some(i);
                                    ui.close();
                                }
                            });
                        });
                    });
                }
            });
        if let Some(i) = remove {
            match page {
                Page::Playlist(p) => self.lib.playlists[p].tracks.retain(|id| id != &ids[i]),
                Page::Queue => {
                    self.player.queue_removed(i);
                    self.lib.queue.remove(i);
                }
                Page::Local => {
                    self.lib.local.retain(|id| id != &ids[i]);
                }
                _ => {}
            }
            changed = true;
        }
        if changed {
            self.dirty();
        }
        if let Some(i) = play {
            self.play(ids, i);
        }
    }
    fn playlists(&mut self, ui: &mut Ui) {
        let en = self.lib.settings.english;
        let accent = self.accent();
        ui.horizontal(|ui| {
            ui.add(
                e::TextEdit::singleline(&mut self.playlist_name)
                    .desired_width(290.)
                    .hint_text(tr(en, "Название плейлиста", "Playlist name")),
            );
            if ui
                .add(pill(tr(en, "Создать", "Create"), true, accent))
                .clicked()
                && !self.playlist_name.trim().is_empty()
            {
                self.add_playlist(self.playlist_name.trim().into(), vec![]);
                self.playlist_name.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                e::TextEdit::singleline(&mut self.playlist_url)
                    .desired_width(290.)
                    .hint_text(tr(
                        en,
                        "Ссылка на публичный плейлист",
                        "Public playlist URL",
                    )),
            );
            if ui
                .add(pill(tr(en, "Импорт", "Import"), false, accent))
                .clicked()
            {
                self.import();
            }
            if self.importing {
                ui.spinner();
            }
        });
        ui.label(
            RichText::new("Spotify   ·   Apple Music   ·   Яндекс Музыка   ·   YouTube Music")
                .color(DIM),
        );
        ui.add_space(14.);
        ScrollArea::vertical().show(ui, |ui| {
            for i in 0..self.lib.playlists.len() {
                let p = &self.lib.playlists[i];
                if ui
                    .add(
                        pill(
                            format!("{}   ·   {}", p.name, p.tracks.len()),
                            false,
                            accent,
                        )
                        .min_size(vec2(ui.available_width(), 46.)),
                    )
                    .clicked()
                {
                    self.navigate(Page::Playlist(i));
                }
            }
        });
    }
    fn lyric_view(&mut self, ui: &mut Ui) {
        let en = self.lib.settings.english;
        let accent = self.accent();
        let t = self.player.position() + self.lib.settings.offset;
        let active = if self.lyrics.synced {
            lyrics::active(&self.lyrics.lines, t)
        } else {
            None
        };
        ui.horizontal(|ui| {
            if ui
                .add(
                    Slider::new(&mut self.lib.settings.offset, -5.0..=5.)
                        .step_by(0.05)
                        .suffix(" s")
                        .text(tr(en, "Сдвиг", "Offset")),
                )
                .changed()
            {
                self.dirty();
            }
            if ui.button(tr(en, "Обновить", "Refresh")).clicked() {
                self.load_details();
            }
        });
        ui.add_space(12.);
        if self.loading_lyrics {
            ui.spinner();
            return;
        }
        if self.lyrics.lines.is_empty() {
            ui.label(tr(
                en,
                "Добавьте .lrc рядом с аудиофайлом или включите LRCLIB в настройках.",
                "Add a matching .lrc file or enable LRCLIB in settings.",
            ));
            return;
        }
        let follow = self.active != active;
        self.active = active;
        ScrollArea::vertical()
            .id_salt(self.generation)
            .show(ui, |ui| {
                for (i, line) in self.lyrics.lines.iter().enumerate() {
                    let selected = active == Some(i);
                    let color = if selected || !self.lyrics.synced {
                        INK
                    } else {
                        DIM
                    };
                    let response = ui
                        .vertical(|ui| {
                            if selected && self.lib.settings.word_sync && !line.words.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    for word in &line.words {
                                        let color = if t >= word.start_time { accent } else { INK };
                                        ui.label(
                                            RichText::new(&word.text)
                                                .size(25.)
                                                .color(color)
                                                .strong(),
                                        );
                                    }
                                });
                            } else {
                                ui.label(RichText::new(&line.text).size(24.).color(color));
                            }
                            if let Some(tr) = &line.translation {
                                ui.label(RichText::new(tr).size(16.).color(DIM));
                            }
                        })
                        .response;
                    if selected && follow {
                        response.scroll_to_me(Some(Align::Center));
                    }
                    if self.lyrics.synced
                        && ui
                            .interact(response.rect, ui.id().with(i), Sense::click())
                            .on_hover_cursor(e::CursorIcon::PointingHand)
                            .clicked()
                    {
                        self.player.seek(line.time - self.lib.settings.offset);
                    }
                    ui.add_space(10.);
                }
            });
    }
    fn settings(&mut self, ui: &mut Ui) {
        let s = &mut self.lib.settings;
        let en = s.english;
        let mut changed = false;
        let mut refresh = false;
        ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal(|ui| {
                changed |= ui
                    .selectable_value(&mut s.english, false, "Русский")
                    .changed();
                changed |= ui
                    .selectable_value(&mut s.english, true, "English")
                    .changed();
            });
            ui.separator();
            ui.heading(tr(en, "Оформление и звук", "Appearance and audio"));
            ui.horizontal(|ui| {
                changed |= ui.color_edit_button_srgb(&mut s.accent).changed();
                ui.label(tr(en, "Акцентный цвет", "Accent color"));
            });
            changed |= ui
                .checkbox(
                    &mut s.adaptive,
                    tr(en, "Фон в цвет обложки", "Adapt background to artwork"),
                )
                .changed();
            changed |= ui
                .add(
                    Slider::new(&mut s.crossfade, 0.0..=12.)
                        .step_by(0.5)
                        .suffix(" s")
                        .text(tr(en, "Кроссфейд", "Crossfade")),
                )
                .changed();
            ui.separator();
            ui.heading(page_name(Page::Lyrics, en));
            changed |= ui
                .checkbox(
                    &mut s.word_sync,
                    tr(en, "Подсветка слов", "Highlight words"),
                )
                .changed();
            refresh |= ui
                .checkbox(
                    &mut s.online_lyrics,
                    tr(
                        en,
                        "Искать текст в LRCLIB по названию и исполнителю",
                        "Look up lyrics on LRCLIB by artist and title",
                    ),
                )
                .changed();
            refresh |= ui
                .checkbox(
                    &mut s.translate,
                    tr(
                        en,
                        "Отправлять текст в Google для перевода на русский",
                        "Send lyrics to Google for translation to English",
                    ),
                )
                .changed();
            ui.separator();
            ui.heading(tr(en, "Сервисы", "Services"));
            changed |= ui
                .checkbox(
                    &mut s.scrobble,
                    tr(en, "Скробблинг Last.fm", "Last.fm scrobbling"),
                )
                .changed();
            ui.label(
                RichText::new("LASTFM_API_KEY  ·  LASTFM_SECRET  ·  LASTFM_SESSION_KEY").color(DIM),
            );
            ui.label(tr(
                en,
                "Прокси для запросов и поиска (без пароля)",
                "Proxy for requests and search (no password)",
            ));
            changed |= ui
                .add(
                    e::TextEdit::singleline(&mut s.proxy)
                        .hint_text("http://localhost:8080  /  socks5://localhost:1080"),
                )
                .changed();
            ui.separator();
            ui.label(RichText::new(self.path.display().to_string()).color(DIM));
        });
        if refresh || (en != s.english && s.translate) {
            self.load_details();
        }
        if changed || refresh {
            self.dirty();
        }
    }
}
