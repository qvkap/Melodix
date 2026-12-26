mod ui;

use crate::{MainWindow, Screen as Page, Song, media::Media};
use anyhow::{Context as _, Result};
use melodix::{
    library::{self, Library, Playlist, Track},
    player::Player,
    services::{self, Lyrics},
};
use slint::{Image, SharedPixelBuffer, VecModel};
use souvlaki::{MediaControlEvent as Command, SeekDirection};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

enum Message {
    Scan(Result<(Vec<PathBuf>, Vec<Track>)>),
    Results(String, Result<Vec<Track>>),
    Import(Result<(String, Vec<Track>)>),
    Art(u64, image::RgbaImage, image::RgbaImage),
    Thumbnail(String, Option<image::RgbaImage>),
    RequestThumbnail(usize),
    Drop(PathBuf),
    Lyrics(u64, Result<Lyrics>),
    Control(Command),
    Notice(String),
}

fn image(data: &image::RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        data.as_raw(),
        data.width(),
        data.height(),
    ))
}

struct Background {
    tx: Sender<Message>,
    rx: Receiver<Message>,
}
impl Background {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }
    fn run(&self, task: impl FnOnce() -> Option<Message> + Send + 'static) {
        let sender = self.tx.clone();
        std::thread::spawn(move || {
            if let Some(msg) = task() {
                let _ = sender.send(msg);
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
    previous: Page,
    list_index: usize,
    group: i32,
    import_favorites: bool,
    rows: Rc<VecModel<Song>>,
    visible: Vec<String>,
    refresh: bool,
    thumbnails: HashMap<String, Image>,
    requested: HashSet<String>,
    pending: Vec<String>,
    workers: usize,
    dropped: Vec<PathBuf>,
    filter: String,
    query: String,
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
    art: Image,
    backdrop: Image,
    palette: Option<image::RgbaImage>,
    details_changed: bool,
    started: u64,
    scrobbled: bool,
    dirty: Option<Instant>,
}

impl App {
    pub fn new(window: &MainWindow) -> Result<Self> {
        use slint::{
            ComponentHandle,
            winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent},
        };
        let dir = dirs::config_dir()
            .context("No user config directory")?
            .join("melodix-rust");
        let path = dir.join("library.json");
        let mut app = Self::open(path.clone())?;
        if !path.exists() {
            app.lib.playlists.push(Playlist {
                name: "Любимые треки".into(),
                tracks: vec![],
            });
            app.dirty();
        }
        let tx = app.background.tx.clone();
        app.media = Media::new(window.window(), move |cmd| {
            let _ = tx.send(Message::Control(cmd));
        });
        let tx = app.background.tx.clone();
        window.window().on_winit_window_event(move |_, event| {
            if let WindowEvent::DroppedFile(path) = event {
                let _ = tx.send(Message::Drop(path.clone()));
            }
            EventResult::Propagate
        });
        let paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !paths.is_empty() {
            app.scan(paths);
        }
        Ok(app)
    }
    fn open(path: PathBuf) -> Result<Self> {
        let lib = Library::load(&path)?;
        Ok(Self {
            path,
            lib,
            player: Player::default(),
            media: None,
            background: Background::new(),
            page: Page::Home,
            previous: Page::Home,
            list_index: 0,
            group: 0,
            import_favorites: false,
            rows: Rc::default(),
            visible: vec![],
            refresh: true,
            thumbnails: HashMap::new(),
            requested: HashSet::new(),
            pending: vec![],
            workers: 0,
            dropped: vec![],
            filter: String::new(),
            query: String::new(),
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
            art: Image::default(),
            backdrop: Image::default(),
            palette: None,
            details_changed: true,
            started: 0,
            scrobbled: false,
            dirty: None,
        })
    }
    fn dirty(&mut self) {
        self.dirty = Some(Instant::now());
    }
    pub fn flush(&mut self) {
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
        let page = if page == Page::Playlists && !self.lib.playlists.is_empty() {
            self.list_index = self.list_index.min(self.lib.playlists.len() - 1);
            Page::Playlist
        } else {
            page
        };
        if page == Page::Lyrics && self.page != Page::Lyrics {
            self.previous = self.page;
        }
        if page != Page::Lyrics && !(self.page == Page::Lyrics && page == self.previous) {
            self.filter.clear();
        }
        self.page = page;
        self.refresh = true;
    }
    fn scan(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.scanning {
            return;
        }
        self.scanning = true;
        self.status.clear();
        self.navigate(Page::Library);
        self.background.run(move || {
            Some(Message::Scan(
                library::scan(&paths).map(|tracks| (paths, tracks)),
            ))
        });
    }
    fn search(&mut self) {
        if self.query.trim().is_empty() {
            return;
        }
        self.navigate(Page::Search);
        self.results.clear();
        if self.searching {
            return;
        }
        self.searching = true;
        self.status.clear();
        self.run_search();
    }
    fn run_search(&self) {
        let q = self.query.clone();
        let s = self.lib.settings.clone();
        self.background.run(move || {
            let result = services::search(&q, &s);
            Some(Message::Results(q, result))
        });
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
        self.list_index = i;
        self.navigate(Page::Playlist);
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
                self.refresh = true;
                self.dirty();
            }
            // Keep at most one yt-dlp process running and skip superseded results.
            Message::Results(q, _) if q != self.query => self.run_search(),
            Message::Results(_, result) => {
                self.searching = false;
                self.results.clear();
                self.refresh = true;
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
                if self.import_favorites {
                    for id in ids.into_iter().rev() {
                        if !self.lib.favorites.contains(&id) {
                            self.lib.favorites.insert(0, id);
                        }
                    }
                    self.navigate(Page::Favorites);
                    self.dirty();
                    return Ok(());
                }
                self.add_playlist(
                    if name.is_empty() {
                        "Playlist".into()
                    } else {
                        name
                    },
                    ids,
                );
            }
            Message::Drop(path) => self.dropped.push(path),
            Message::RequestThumbnail(i) => self.request_thumbnail(i),
            Message::Thumbnail(id, data) => self.thumbnail(id, data),
            Message::Art(g, data, tiny) if g == self.generation => {
                self.art = image(&data);
                self.palette = Some(tiny);
                self.update_backdrop();
                self.details_changed = true;
            }
            Message::Lyrics(g, result) if g == self.generation => {
                self.loading_lyrics = false;
                self.lyrics = result?;
                self.details_changed = true;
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
            Command::Quit => {
                let _ = slint::quit_event_loop();
            }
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
                self.refresh = true;
                self.dirty();
            }
            Err(e) => {
                self.lib.queue = original;
                self.status = e.to_string();
            }
        }
    }
    fn update_backdrop(&mut self) {
        if let Some(palette) = &self.palette {
            let sigma = (self.lib.settings.blur / 15.).clamp(1., 10.);
            self.backdrop = image(&image::imageops::blur(palette, sigma));
        }
    }
    fn load_details(&mut self) {
        self.generation += 1;
        let g = self.generation;
        self.art = Image::default();
        self.backdrop = Image::default();
        self.palette = None;
        self.details_changed = true;
        self.lyrics = Lyrics::default();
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
        self.background.run(move || {
            services::artwork(&t, &s).ok().map(|a| {
                let tiny = image::imageops::thumbnail(&a, 52, 52);
                Message::Art(g, a, tiny)
            })
        });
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
            self.refresh = true;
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

impl App {
    pub fn tick(&mut self, window: &MainWindow) {
        use slint::{ComponentHandle, winit_030::WinitWindowAccessor};
        while let Ok(msg) = self.background.rx.try_recv() {
            if matches!(msg, Message::Import(Ok(_))) {
                let ui = window.global::<crate::State>();
                if ui.get_url() == self.playlist_url.as_str() {
                    ui.set_url(Default::default());
                }
            }
            if matches!(msg, Message::Control(Command::Raise)) {
                window.window().with_winit_window(|w| {
                    w.set_minimized(false);
                    w.focus_window();
                });
            }
            if let Err(e) = self.handle(msg) {
                self.status = e.to_string();
            }
        }
        if !self.scanning && !self.dropped.is_empty() {
            let paths = std::mem::take(&mut self.dropped);
            self.scan(paths);
        }
        self.update_player();
        self.sync(window);
        if self
            .dirty
            .is_some_and(|t| t.elapsed() > Duration::from_millis(400))
        {
            self.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slint_navigation_filter_queue_and_lyrics() -> Result<()> {
        use crate::State;
        use i_slint_backend_testing::{
            ElementHandle, TestingBackend, TestingBackendOptions, mock_elapsed_time,
        };
        use slint::{
            ComponentHandle, LogicalSize, Model,
            platform::{self, PointerEventButton, WindowEvent},
        };
        use std::cell::RefCell;

        platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        })))?;
        let dir = tempfile::tempdir()?;
        let app = Rc::new(RefCell::new(App::open(dir.path().join("library.json"))?));
        app.borrow_mut().lib.add_local(vec![Track {
            id: "example".into(),
            title: "Тест".into(),
            ..Default::default()
        }]);
        let window = MainWindow::new()?;
        window.show()?;
        window.window().set_size(LogicalSize::new(1180., 760.));
        App::connect(&app, &window);
        let ui = window.global::<State>();
        let render = || {
            app.borrow_mut().tick(&window);
            mock_elapsed_time(Duration::from_millis(50));
            window.window().take_snapshot().unwrap();
        };
        let element = |label: &str| {
            ElementHandle::find_by_accessible_label(&window, label)
                .next()
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let click = |label: &str| {
            element(label).mock_single_click(PointerEventButton::Left);
            render();
        };
        render();
        click("Мои файлы");
        assert_eq!(ui.get_page(), Page::Library);
        click("В избранное");
        assert!(ui.get_songs().row_data(0).unwrap().favorite);
        click("Ещё");
        click("В очередь");
        assert_eq!(app.borrow().lib.queue, ["example"]);
        click("Фильтр");
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: "x".into() });
        render();
        assert_eq!(ui.get_songs().row_count(), 0);
        click("Очистить");
        assert_eq!(ui.get_songs().row_count(), 1);
        window.window().set_size(LogicalSize::new(960., 640.));
        render();
        app.borrow_mut().handle(Message::Lyrics(
            0,
            Ok(Lyrics {
                synced: true,
                lines: (0..30)
                    .map(|i| melodix::lyrics::Line {
                        time: i as f64,
                        text: format!("Строка {i}"),
                        ..Default::default()
                    })
                    .collect(),
            }),
        ))?;
        click("Текст песни");
        assert_eq!(ui.get_page(), Page::Lyrics);
        ui.set_active(22);
        for _ in 0..4 {
            mock_elapsed_time(Duration::from_millis(250));
            window.window().take_snapshot()?;
        }
        let y = element("Строка 22").absolute_position().y;
        assert!((220.0..330.0).contains(&y), "active lyric at {y}");
        click("Свернуть");
        assert_eq!(ui.get_page(), Page::Library);
        click("Поиск");
        click("Поиск песен, артистов, альбомов...");
        for ch in "test track".chars() {
            window.window().dispatch_event(WindowEvent::KeyPressed {
                text: ch.to_string().into(),
            });
        }
        assert_eq!(ui.get_query(), "test track");
        // Simulate a search in progress so the test never launches yt-dlp.
        app.borrow_mut().searching = true;
        click("Найти");
        assert_eq!(app.borrow().query, "test track");
        app.borrow_mut().handle(Message::Results(
            "test track".into(),
            Ok(vec![Track {
                id: "result".into(),
                title: "Result".into(),
                ..Default::default()
            }]),
        ))?;
        render();
        assert_eq!(ui.get_songs().row_data(0).unwrap().title, "Result");
        click("Плейлисты");
        click("Создать плейлист");
        ui.set_new_name("Mix".into());
        click("Создать");
        click("Удалить плейлист");
        click("Отмена");
        assert_eq!(app.borrow().lib.playlists.len(), 1);
        click("Удалить плейлист");
        click("Удалить");
        assert!(app.borrow().lib.playlists.is_empty());
        click("Настройки");
        click("Выбрать язык");
        click("English");
        app.borrow_mut().flush();
        assert!(Library::load(&app.borrow().path)?.settings.english);
        Ok(())
    }

    #[test]
    fn import_filter_and_reopen_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.json");
        let mut app = App::open(path.clone())?;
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
        for page in [
            Page::Home,
            Page::Library,
            Page::Favorites,
            Page::Queue,
            Page::Playlists,
            Page::Playlist,
            Page::Search,
            Page::Lyrics,
            Page::Settings,
        ] {
            app.navigate(page);
            app.rebuild();
            if page == Page::Playlist {
                assert_eq!(app.visible, ["example"]);
                app.filter = "nothing".into();
                app.rebuild();
                assert!(app.visible.is_empty());
            }
        }
        app.flush();
        let restored = Library::load(&path)?;
        assert_eq!(restored.playlists[0].tracks, restored.local);
        Ok(())
    }
}
