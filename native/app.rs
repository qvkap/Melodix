mod ui;

use crate::media::Media;
use anyhow::{Context as _, Result};
use eframe::egui::{self, Color32, Context, TextureHandle};
use melodix::{
    library::{self, Library, Playlist, Track},
    player::Player,
    services::{self, Lyrics},
};
use souvlaki::{MediaControlEvent as Command, SeekDirection};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
enum Page {
    #[default]
    Home,
    Local,
    Favorites,
    Queue,
    Playlists,
    Playlist(usize),
    Search,
    Lyrics,
    Settings,
}

enum Message {
    Scan(Result<(Vec<PathBuf>, Vec<Track>)>),
    Results(Result<Vec<Track>>),
    Import(Result<(String, Vec<Track>)>),
    Art(u64, image::RgbaImage),
    Lyrics(u64, Result<Lyrics>),
    Control(Command),
    Notice(String),
}

struct Art {
    texture: TextureHandle,
    tint: Color32,
}
impl Art {
    fn new(ctx: &Context, data: image::RgbaImage) -> Self {
        let tiny = image::imageops::resize(&data, 8, 8, image::imageops::FilterType::Triangle);
        let mut rgb = [0u32; 3];
        for pixel in tiny.pixels() {
            for i in 0..3 {
                rgb[i] += pixel[i] as u32;
            }
        }
        let [r, g, b] = rgb.map(|v| (v / 64) as u8);
        let tint = Color32::from_rgb(r, g, b);
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [data.width() as usize, data.height() as usize],
            &data,
        );
        Self {
            texture: ctx.load_texture("cover", image, egui::TextureOptions::LINEAR),
            tint,
        }
    }
}

struct Background {
    tx: Sender<Message>,
    rx: Receiver<Message>,
    ctx: Context,
}
impl Background {
    fn new(ctx: &Context) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            ctx: ctx.clone(),
        }
    }
    fn run(&self, task: impl FnOnce() -> Option<Message> + Send + 'static) {
        let sender = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            if let Some(msg) = task() {
                let _ = sender.send(msg);
                ctx.request_repaint();
            }
        });
    }
}

pub struct App {
    path: PathBuf,
    lib: Library,
    player: Player,
    media: Option<Media>,
    background: Background,
    page: Page,
    filter: String,
    query: String,
    playlist_name: String,
    playlist_url: String,
    results: Vec<String>,
    status: String,
    scanning: bool,
    searching: bool,
    importing: bool,
    current: Option<String>,
    generation: u64,
    lyrics: Lyrics,
    loading_lyrics: bool,
    active: Option<usize>,
    art: Option<Art>,
    logo: Art,
    started: u64,
    scrobbled: bool,
    dirty: Option<Instant>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let dir = dirs::config_dir()
            .context("No user config directory")?
            .join("melodix-rust");
        let mut app = Self::open(&cc.egui_ctx, dir.join("library.json"))?;
        let tx = app.background.tx.clone();
        let ctx = cc.egui_ctx.clone();
        app.media = Media::new(cc, move |cmd| {
            let _ = tx.send(Message::Control(cmd));
            ctx.request_repaint();
        });
        let paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !paths.is_empty() {
            app.scan(paths);
        }
        Ok(app)
    }
    fn open(ctx: &Context, path: PathBuf) -> Result<Self> {
        let lib = Library::load(&path)?;
        let logo = Art::new(
            ctx,
            image::load_from_memory(include_bytes!("../public/logo.png"))?.to_rgba8(),
        );
        Ok(Self {
            path,
            lib,
            player: Player::default(),
            media: None,
            background: Background::new(ctx),
            page: Page::Home,
            filter: String::new(),
            query: String::new(),
            playlist_name: String::new(),
            playlist_url: String::new(),
            results: Vec::new(),
            status: String::new(),
            scanning: false,
            searching: false,
            importing: false,
            current: None,
            generation: 0,
            lyrics: Lyrics::default(),
            loading_lyrics: false,
            active: None,
            art: None,
            logo,
            started: 0,
            scrobbled: false,
            dirty: None,
        })
    }
    fn dirty(&mut self) {
        self.dirty = Some(Instant::now());
        self.background
            .ctx
            .request_repaint_after(Duration::from_millis(450));
    }
    fn flush(&mut self) {
        if self.dirty.is_some() {
            match self.lib.save(&self.path) {
                Ok(()) => self.dirty = None,
                Err(e) => {
                    self.status = e.to_string();
                    self.dirty = Some(Instant::now());
                }
            }
        }
    }
    fn navigate(&mut self, page: Page) {
        self.page = page;
        self.filter.clear();
        self.active = None;
    }
    fn scan(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.scanning {
            return;
        }
        self.scanning = true;
        self.status.clear();
        self.navigate(Page::Local);
        self.background.run(move || {
            Some(Message::Scan(
                library::scan(&paths).map(|tracks| (paths, tracks)),
            ))
        });
    }
    fn search(&mut self) {
        if self.searching || self.query.trim().is_empty() {
            return;
        }
        self.searching = true;
        self.status.clear();
        self.filter.clear();
        let q = self.query.clone();
        let s = self.lib.settings.clone();
        self.background
            .run(move || Some(Message::Results(services::search(&q, &s))));
    }
    fn import(&mut self) {
        if self.importing || self.playlist_url.trim().is_empty() {
            return;
        }
        self.importing = true;
        self.status.clear();
        let url = self.playlist_url.clone();
        let s = self.lib.settings.clone();
        self.background
            .run(move || Some(Message::Import(services::playlist(&url, &s))));
    }
    fn add_playlist(&mut self, name: String, tracks: Vec<String>) {
        let i = self.lib.playlists.len();
        self.lib.playlists.push(Playlist { name, tracks });
        self.navigate(Page::Playlist(i));
        self.dirty();
    }
    fn handle(&mut self, message: Message) -> Result<()> {
        match message {
            Message::Scan(result) => {
                self.scanning = false;
                let (paths, tracks) = result?;
                for path in paths {
                    if path.is_dir() && !self.lib.folders.contains(&path) {
                        self.lib.folders.push(path);
                    }
                }
                self.lib.add_local(tracks);
                self.dirty();
            }
            Message::Results(result) => {
                self.searching = false;
                self.results.clear();
                for t in result? {
                    self.results.push(t.id.clone());
                    self.lib.tracks.insert(t.id.clone(), t);
                }
            }
            Message::Import(result) => {
                self.importing = false;
                let (name, tracks) = result?;
                let mut ids = Vec::new();
                for t in tracks {
                    ids.push(t.id.clone());
                    self.lib.tracks.insert(t.id.clone(), t);
                }
                self.add_playlist(
                    if name.is_empty() {
                        "Playlist".into()
                    } else {
                        name
                    },
                    ids,
                );
                self.playlist_url.clear();
            }
            Message::Art(g, data) if g == self.generation => {
                self.art = Some(Art::new(&self.background.ctx, data))
            }
            Message::Lyrics(g, result) if g == self.generation => {
                self.loading_lyrics = false;
                self.lyrics = result?;
                self.active = None;
            }
            Message::Control(cmd) => self.command(cmd)?,
            Message::Notice(text) => self.status = text,
            _ => {}
        }
        Ok(())
    }
    fn command(&mut self, cmd: Command) -> Result<()> {
        match cmd {
            Command::Toggle | Command::Play if self.player.id().is_none() => {
                self.player.next(&self.lib)?
            }
            Command::Toggle => self.player.pause(!self.player.paused),
            Command::Play => self.player.pause(false),
            Command::Pause => self.player.pause(true),
            Command::Stop => self.player.stop(),
            Command::Next => self.player.next(&self.lib)?,
            Command::Previous => self.player.previous(&self.lib)?,
            Command::Seek(d) => self.command(Command::SeekBy(d, Duration::from_secs(5)))?,
            Command::SeekBy(d, t) => self.player.seek(
                self.player.position()
                    + if d == SeekDirection::Forward {
                        t.as_secs_f64()
                    } else {
                        -t.as_secs_f64()
                    },
            ),
            Command::SetPosition(t) => self.player.seek(t.0.as_secs_f64()),
            Command::SetVolume(v) => {
                self.lib.settings.volume = v.clamp(0., 1.);
                self.player.muted = false;
                self.dirty();
            }
            Command::SetShuffle(v) => {
                self.lib.settings.shuffle = v;
                self.player.invalidate_next();
                self.dirty();
            }
            Command::Quit => self
                .background
                .ctx
                .send_viewport_cmd(egui::ViewportCommand::Close),
            Command::Raise => self
                .background
                .ctx
                .send_viewport_cmd(egui::ViewportCommand::Focus),
            _ => {}
        }
        Ok(())
    }
    fn control(&mut self, cmd: Command) {
        if let Err(e) = self.command(cmd) {
            self.status = e.to_string();
        }
    }
    fn play(&mut self, queue: Vec<String>, index: usize) {
        let original = std::mem::replace(&mut self.lib.queue, queue);
        match self.player.play(index, &self.lib) {
            Ok(()) => {
                self.status.clear();
                self.dirty();
            }
            Err(e) => {
                self.lib.queue = original;
                self.status = e.to_string();
            }
        }
    }
    fn load_details(&mut self) {
        self.generation += 1;
        let g = self.generation;
        self.art = None;
        self.lyrics = Lyrics::default();
        self.active = None;
        self.loading_lyrics = false;
        let Some(track) = self
            .player
            .id()
            .and_then(|id| self.lib.tracks.get(id))
            .cloned()
        else {
            return;
        };
        self.loading_lyrics = true;
        let settings = self.lib.settings.clone();
        let t = track.clone();
        let s = settings.clone();
        self.background
            .run(move || services::artwork(&t, &s).ok().map(|a| Message::Art(g, a)));
        self.background
            .run(move || Some(Message::Lyrics(g, services::lyrics(&track, &settings))));
    }
    fn lastfm(&self, track: Track, time: Option<u64>) {
        let settings = self.lib.settings.clone();
        self.background.run(move || {
            services::lastfm(&track, &settings, time)
                .err()
                .map(|e| Message::Notice(format!("Last.fm: {e}")))
        });
    }
    fn update_player(&mut self) {
        if let Err(e) = self.player.tick(&self.lib) {
            self.status = e.to_string();
        }
        if self.current.as_deref() != self.player.id() {
            self.current = self.player.id().map(str::to_owned);
            self.load_details();
            if let Some(id) = &self.current {
                self.lib.remember(id);
                self.started = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                self.scrobbled = false;
                if let Some(t) = self.lib.tracks.get(id) {
                    if let Some(media) = &mut self.media {
                        media.track(t);
                    }
                    if self.lib.settings.scrobble {
                        self.lastfm(t.clone(), None);
                    }
                }
                self.dirty();
            }
        }
        if self.lib.settings.scrobble
            && !self.scrobbled
            && self.player.duration() > 30.
            && self.player.position() >= (self.player.duration() / 2.).min(240.)
            && let Some(track) = self.player.id().and_then(|id| self.lib.tracks.get(id))
        {
            self.scrobbled = true;
            self.lastfm(track.clone(), Some(self.started));
        }
        if let Some(media) = &mut self.media {
            media.sync(
                &self.player,
                if self.player.muted {
                    0.
                } else {
                    self.lib.settings.volume
                },
            );
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        while let Ok(msg) = self.background.rx.try_recv() {
            if let Err(e) = self.handle(msg) {
                self.status = e.to_string();
            }
        }
        let paths = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        self.scan(paths);
        self.update_player();
        self.draw(ctx);
        if self.player.id().is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if self
            .dirty
            .is_some_and(|t| t.elapsed() > Duration::from_millis(400))
        {
            self.flush();
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_every_page_and_reopen_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.json");
        let ctx = Context::default();
        let mut app = App::open(&ctx, path.clone())?;
        let track = Track {
            id: "example".into(),
            title: "Тест".into(),
            artist: "Test".into(),
            ..Default::default()
        };
        app.handle(Message::Import(Ok(("Test".into(), vec![track]))))?;
        app.lib.local = vec!["example".into()];
        app.lib.favorites = app.lib.local.clone();
        app.lib.queue = app.lib.local.clone();
        app.lib.recent = app.lib.local.clone();
        app.lyrics.lines = melodix::lyrics::parse("[00:00.00] Test");
        app.lyrics.synced = true;
        for page in [
            Page::Home,
            Page::Local,
            Page::Favorites,
            Page::Queue,
            Page::Playlists,
            Page::Playlist(0),
            Page::Search,
            Page::Lyrics,
            Page::Settings,
        ] {
            app.navigate(page);
            for size in [[800., 530.], [1160., 740.]] {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| app.draw(ctx));
                assert!(!out.shapes.is_empty());
                assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
            }
        }
        app.flush();
        let restored = Library::load(&path)?;
        assert_eq!(restored.playlists[0].tracks, restored.local);
        Ok(())
    }
}
