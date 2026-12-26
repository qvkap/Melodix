use super::*;
use crate::{Action, Mix, State, Theme, TrackAction, Verse};
use chrono::Timelike;
use melodix::{
    library::{Repeat, toggle},
    lyrics,
    metadata::{format_time, track_count},
};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString};
use std::cell::RefCell;

fn count(n: usize, english: bool) -> SharedString {
    if english {
        format!("{n} track{}", if n == 1 { "" } else { "s" }).into()
    } else if n == 0 {
        "0 треков".into()
    } else {
        track_count(n as i64).into()
    }
}

fn greeting(english: bool) -> SharedString {
    let (ru, en) = match chrono::Local::now().hour() {
        5..12 => ("Доброе утро", "Good morning"),
        12..17 => ("Добрый день", "Good afternoon"),
        17..22 => ("Добрый вечер", "Good evening"),
        _ => ("Доброй ночи", "Good night"),
    };
    let text = if english { en } else { ru };
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    if user.is_empty() || user.chars().count() > 15 {
        return text.into();
    }
    let mut chars = user.chars();
    let first = chars.next().unwrap().to_uppercase();
    format!("{text}, {first}{}", chars.as_str()).into()
}

impl App {
    pub fn connect(app: &Rc<RefCell<Self>>, window: &MainWindow) {
        let ui = window.global::<State>();
        {
            let a = app.borrow();
            let s = &a.lib.settings;
            ui.set_songs(a.rows.clone().into());
            ui.set_english(s.english);
            ui.set_online(s.online_lyrics);
            ui.set_adaptive(s.adaptive);
            ui.set_material(if s.adaptive {
                s.material.clamp(0, 5)
            } else {
                6
            });
            ui.set_blur(s.blur);
            ui.set_word_sync(s.word_sync);
            ui.set_translate(s.translate);
            ui.set_scrobble(s.scrobble);
            ui.set_offset(s.offset as f32);
            ui.set_fade(s.crossfade as f32);
            ui.set_proxy(s.proxy.as_str().into());
            let [r, g, b] = s.accent;
            window
                .global::<Theme>()
                .set_accent(Color::from_rgb_u8(r, g, b));
        }
        let a = app.clone();
        ui.on_navigate(move |page| a.borrow_mut().navigate(page));
        let a = app.clone();
        ui.on_select_group(move |group| {
            let mut app = a.borrow_mut();
            app.group = group;
            app.refresh = true;
        });
        let a = app.clone();
        ui.on_play_list(move |i| {
            let mut app = a.borrow_mut();
            if let Some(list) = app.lib.playlists.get(i as usize) {
                let ids = list.tracks.clone();
                app.play(ids, 0);
            }
        });
        let a = app.clone();
        let w = window.as_weak();
        ui.on_act(move |action| {
            if let Some(win) = w.upgrade() {
                a.borrow_mut().action(action, &win.global::<State>());
            }
        });
        let a = app.clone();
        let tx = app.borrow().background.tx.clone();
        let w = window.as_weak();
        ui.on_track(move |action, i| {
            // A delegate can initialize while Slint is processing a row update.
            if action == TrackAction::Thumbnail {
                let _ = tx.send(Message::RequestThumbnail(i as usize));
            } else {
                let mut app = a.borrow_mut();
                app.track_action(action, i as usize);
                if action == TrackAction::Artist {
                    w.unwrap()
                        .global::<State>()
                        .set_query(app.query.as_str().into());
                }
            }
        });
        let a = app.clone();
        ui.on_seek(move |v| {
            let mut app = a.borrow_mut();
            let d = app.player.duration();
            app.player.seek(d * v as f64);
        });
        let a = app.clone();
        ui.on_set_volume(move |v| a.borrow_mut().control(Command::SetVolume(v.into())));
        let a = app.clone();
        ui.on_jump(move |i| {
            let mut app = a.borrow_mut();
            match i {
                -1 => app.control(Command::Seek(SeekDirection::Backward)),
                -2 => app.control(Command::Seek(SeekDirection::Forward)),
                _ => {
                    if app.lyrics.synced
                        && let Some(line) = app.lyrics.lines.get(i as usize)
                    {
                        let t = line.time - app.lib.settings.offset;
                        app.player.seek(t);
                    }
                }
            }
        });
        let a = app.clone();
        ui.on_open_list(move |i| {
            let mut app = a.borrow_mut();
            if (i as usize) < app.lib.playlists.len() {
                app.list_index = i as usize;
                app.navigate(Page::Playlist);
            }
        });
        let a = app.clone();
        ui.on_add_to(move |row, i| {
            let mut app = a.borrow_mut();
            if let Some(id) = app.visible.get(row as usize).cloned()
                && let Some(list) = app.lib.playlists.get_mut(i as usize)
                && !list.tracks.contains(&id)
            {
                list.tracks.push(id);
                app.refresh = true;
                app.dirty();
            }
        });
        let a = app.clone();
        let w = window.as_weak();
        ui.on_filtered(move || {
            let mut app = a.borrow_mut();
            app.filter = w.unwrap().global::<State>().get_filter().to_string();
            app.refresh = true;
        });
        let a = app.clone();
        let w = window.as_weak();
        ui.on_settings_changed(move || a.borrow_mut().settings(&w.unwrap()));
        app.borrow_mut().sync(window);
    }

    fn settings(&mut self, window: &MainWindow) {
        let ui = window.global::<State>();
        let s = &mut self.lib.settings;
        let reload = s.online_lyrics != ui.get_online()
            || s.translate != ui.get_translate()
            || (s.english != ui.get_english() && s.translate);
        self.refresh |= s.english != ui.get_english();
        s.english = ui.get_english();
        s.online_lyrics = ui.get_online();
        s.translate = ui.get_translate();
        s.word_sync = ui.get_word_sync();
        s.adaptive = ui.get_adaptive();
        s.material = ui.get_material();
        let blur_changed = s.blur != ui.get_blur();
        s.blur = ui.get_blur();
        s.scrobble = ui.get_scrobble();
        s.offset = ui.get_offset().into();
        s.crossfade = ui.get_fade().into();
        s.proxy = ui.get_proxy().to_string();
        let c = window.global::<Theme>().get_accent();
        s.accent = [c.red(), c.green(), c.blue()];
        if blur_changed {
            self.update_backdrop();
            ui.set_backdrop(self.backdrop.clone());
        }
        self.dirty();
        if reload {
            self.load_details();
        }
    }

    fn action(&mut self, action: Action, ui: &State<'_>) {
        match action {
            Action::Play => self.control(Command::Toggle),
            Action::Previous => self.control(Command::Previous),
            Action::Next => self.control(Command::Next),
            Action::Shuffle => self.control(Command::SetShuffle(!self.lib.settings.shuffle)),
            Action::Repeat => {
                self.lib.settings.repeat = self.lib.settings.repeat.cycle();
                self.player.invalidate_next();
                self.dirty();
            }
            Action::Mute => self.player.muted = !self.player.muted,
            Action::Like => {
                if let Some(id) = self.player.id() {
                    toggle(&mut self.lib.favorites, id);
                    self.refresh = true;
                    self.dirty();
                }
            }
            Action::Expand => self.navigate(Page::Lyrics),
            Action::Back => self.navigate(self.previous),
            Action::Files => {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("Audio", library::AUDIO)
                    .pick_files()
                {
                    self.scan(paths);
                }
            }
            Action::Folder => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.scan(vec![path]);
                }
            }
            Action::Rescan => self.scan(self.lib.folders.clone()),
            Action::Search => {
                let query = ui.get_query();
                if !query.trim().is_empty() {
                    self.query = query.trim().to_string();
                    self.search();
                }
            }
            Action::Create => {
                let name = ui.get_new_name().trim().to_string();
                if !name.is_empty() {
                    self.add_playlist(name, vec![]);
                    ui.set_dialog(0);
                    ui.set_new_name(SharedString::new());
                }
            }
            Action::ImportList => {
                if self.importing || ui.get_url().trim().is_empty() {
                    return;
                }
                self.import_favorites = self.page == Page::Favorites;
                ui.set_dialog(0);
                self.playlist_url = ui.get_url().to_string();
                self.import();
            }
            Action::DeleteList => {
                if self.page == Page::Playlist && ui.get_list_index() == self.list_index as i32 {
                    self.lib.playlists.remove(self.list_index);
                    self.navigate(Page::Playlists);
                    self.dirty();
                }
            }
            Action::ReloadLyrics => self.load_details(),
            Action::Dismiss => self.status.clear(),
            Action::Quit => self.control(Command::Quit),
        }
    }

    fn track_action(&mut self, action: TrackAction, i: usize) {
        let Some(id) = self.visible.get(i).cloned() else {
            return;
        };
        match action {
            TrackAction::Play => {
                if self.current.as_ref() == Some(&id)
                    && (self.page != Page::Queue || self.player.index() == Some(i))
                {
                    self.control(Command::Toggle);
                } else if self.page == Page::Home {
                    let n = self.lib.recent.len().min(5);
                    if i < n {
                        self.play(self.lib.recent.clone(), i);
                    } else {
                        self.play(self.lib.favorites.clone(), i - n);
                    }
                } else {
                    self.play(self.visible.clone(), i);
                }
                return;
            }
            TrackAction::Like => toggle(&mut self.lib.favorites, &id),
            TrackAction::Enqueue => {
                self.lib.queue.push(id);
                self.player.invalidate_next();
            }
            TrackAction::Artist => {
                self.query = self.lib.tracks[&id].artist.clone();
                self.search();
                return;
            }
            TrackAction::Remove => match self.page {
                Page::Library => self.lib.local.retain(|s| *s != id),
                Page::Queue if self.lib.queue.get(i) == Some(&id) => {
                    self.player.queue_removed(i);
                    self.lib.queue.remove(i);
                }
                Page::Playlist => self.lib.playlists[self.list_index]
                    .tracks
                    .retain(|s| *s != id),
                _ => return,
            },
            TrackAction::Thumbnail => return,
        }
        self.refresh = true;
        self.dirty();
    }

    pub(super) fn rebuild(&mut self) {
        let home: Vec<_> = self
            .lib
            .recent
            .iter()
            .take(5)
            .chain(self.lib.favorites.iter().take(5))
            .cloned()
            .collect();
        let source = match self.page {
            Page::Library => &self.lib.local,
            Page::Queue => &self.lib.queue,
            Page::Favorites => &self.lib.favorites,
            Page::Search => &self.results,
            Page::Playlist => &self.lib.playlists[self.list_index].tracks,
            Page::Home => &home,
            _ => &Vec::new(),
        };
        let q = self.filter.trim().to_lowercase();
        self.visible = source
            .iter()
            .filter(|s| self.lib.tracks.get(*s).is_some_and(|t| t.matches(&q)))
            .cloned()
            .collect();
        let liked: HashSet<_> = self.lib.favorites.iter().collect();
        if self.page == Page::Favorites && self.group != 0 {
            let key = |id: &String| {
                let t = &self.lib.tracks[id];
                if self.group == 1 { &t.album } else { &t.artist }
            };
            self.visible.retain(|id| !key(id).is_empty());
            self.visible.sort_by(|a, b| key(a).cmp(key(b)));
        }
        let rows = self
            .visible
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let t = &self.lib.tracks[id];
                Song {
                    title: t.title.as_str().into(),
                    artist: t.artist.as_str().into(),
                    album: t.album.as_str().into(),
                    length: if t.duration > 0. {
                        format_time(t.duration).into()
                    } else {
                        "–:––".into()
                    },
                    favorite: liked.contains(id),
                    selected: if self.page == Page::Queue {
                        self.player.index() == Some(i)
                    } else {
                        self.page != Page::Home && self.current.as_ref() == Some(id)
                    },
                    cover: self.thumbnails.get(id).cloned().unwrap_or_default(),
                }
            })
            .collect::<Vec<_>>();
        self.rows.set_vec(rows);
        self.refresh = false;
    }

    pub(super) fn request_thumbnail(&mut self, i: usize) {
        if let Some(id) = self.visible.get(i)
            && !self.thumbnails.contains_key(id)
            && self.requested.insert(id.clone())
        {
            self.pending.push(id.clone());
            self.start_thumbnails();
        }
    }
    fn start_thumbnails(&mut self) {
        while self.workers < 4
            && let Some(id) = self.pending.pop()
        {
            if !self.visible.contains(&id) {
                self.requested.remove(&id);
                continue;
            }
            self.workers += 1;
            let track = self.lib.tracks[&id].clone();
            let settings = self.lib.settings.clone();
            self.background.run(move || {
                let thumb = services::artwork(&track, &settings)
                    .ok()
                    .map(|a| image::imageops::thumbnail(&a, 96, 96));
                Some(Message::Thumbnail(id, thumb))
            });
        }
    }
    pub(super) fn thumbnail(&mut self, id: String, data: Option<image::RgbaImage>) {
        self.workers -= 1;
        self.requested.remove(&id);
        if self.thumbnails.len() >= 256 {
            self.thumbnails.clear();
        }
        let art = data.as_ref().map(image).unwrap_or_default();
        for (i, row) in self.visible.iter().enumerate() {
            if *row == id
                && let Some(mut song) = self.rows.row_data(i)
            {
                song.cover = art.clone();
                self.rows.set_row_data(i, song);
            }
        }
        self.thumbnails.insert(id, art);
        self.start_thumbnails();
    }

    pub(super) fn sync(&mut self, window: &MainWindow) {
        let ui = window.global::<State>();
        if self.refresh {
            self.rebuild();
            let en = self.lib.settings.english;
            ui.set_menu(-1);
            ui.set_page(self.page);
            ui.set_filter(self.filter.as_str().into());
            ui.set_greeting(greeting(en));
            ui.set_period(match chrono::Local::now().hour() {
                5..12 => 0,
                12..17 => 1,
                17..22 => 2,
                _ => 3,
            });
            ui.set_recent_count(self.lib.recent.len().min(5) as i32);
            ui.set_favorite_count(self.lib.favorites.len() as i32);
            ui.set_group(self.group);
            ui.set_queue_index(self.player.index().map_or(-1, |i| i as i32));
            if matches!(self.page, Page::Favorites) {
                let tracks = self
                    .lib
                    .favorites
                    .iter()
                    .filter_map(|id| self.lib.tracks.get(id));
                let albums = tracks
                    .clone()
                    .map(|t| &t.album)
                    .filter(|s| !s.is_empty())
                    .collect::<HashSet<_>>();
                let artists = tracks
                    .map(|t| &t.artist)
                    .filter(|s| !s.is_empty())
                    .collect::<HashSet<_>>();
                ui.set_totals(ModelRc::new(VecModel::from(vec![
                    self.lib.favorites.len() as i32,
                    albums.len() as i32,
                    artists.len() as i32,
                ])));
            }
            if ui.get_list_index() != self.list_index as i32 || self.page != Page::Playlist {
                ui.set_confirm_delete(false);
            }
            ui.set_count(count(self.visible.len(), en));
            ui.set_has_folders(!self.lib.folders.is_empty());
            ui.set_mixes(ModelRc::new(VecModel::from(
                self.lib
                    .playlists
                    .iter()
                    .map(|p| Mix {
                        name: p.name.as_str().into(),
                        count: count(p.tracks.len(), en),
                        playable: !p.tracks.is_empty(),
                    })
                    .collect::<Vec<_>>(),
            )));
            ui.set_list_index(if self.page == Page::Playlist {
                self.list_index as i32
            } else {
                -1
            });
            if let Some(list) = self.lib.playlists.get(self.list_index) {
                ui.set_list_name(list.name.as_str().into());
            }
            let track = self.current.as_ref().and_then(|id| self.lib.tracks.get(id));
            ui.set_title(track.map_or("", |t| &t.title).into());
            ui.set_artist(track.map_or("", |t| &t.artist).into());
            ui.set_liked(
                self.current
                    .as_ref()
                    .is_some_and(|id| self.lib.favorites.contains(id)),
            );
        }
        if self.details_changed {
            self.details_changed = false;
            ui.set_cover(self.art.clone());
            ui.set_backdrop(self.backdrop.clone());
            ui.set_lines(ModelRc::new(VecModel::from(
                self.lyrics
                    .lines
                    .iter()
                    .map(|l| Verse {
                        text: l.text.as_str().into(),
                        translation: l.translation.as_deref().unwrap_or_default().into(),
                    })
                    .collect::<Vec<_>>(),
            )));
            ui.set_synced(self.lyrics.synced);
        }
        let s = &self.lib.settings;
        let p = &self.player;
        ui.set_playing(p.playing());
        ui.set_muted(p.muted);
        ui.set_shuffle(s.shuffle);
        ui.set_volume(s.volume as f32);
        ui.set_repeat_mode(match s.repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        });
        ui.set_busy(self.scanning || self.searching || self.importing);
        ui.set_loading_lyrics(self.loading_lyrics);
        ui.set_notice(self.status.as_str().into());
        ui.set_progress(if p.duration() > 0. {
            (p.position() / p.duration()) as f32
        } else {
            0.
        });
        ui.set_elapsed(format_time(p.position()).into());
        ui.set_duration(format_time(p.duration()).into());
        if self.page == Page::Lyrics {
            let t = p.position() + s.offset;
            let active = if self.lyrics.synced {
                lyrics::active(&self.lyrics.lines, t)
            } else {
                None
            };
            ui.set_active(active.map_or(-1, |i| i as i32));
            let sung = active
                .map(|i| {
                    self.lyrics.lines[i]
                        .words
                        .iter()
                        .take_while(|w| w.start_time <= t)
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            ui.set_sung(sung.into());
        }
    }
}
