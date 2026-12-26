use anyhow::{Context, Result, ensure};
use lofty::{prelude::*, tag::ItemKey};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

pub const AUDIO: &[&str] = &["mp3", "flac", "wav", "m4a", "ogg", "aac", "opus", "wma"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub artwork: String,
}

impl Track {
    pub fn path(&self) -> Option<&Path> {
        self.id.strip_prefix("local:").map(Path::new)
    }

    pub fn source(&self) -> Result<&str> {
        if let Some(path) = self.path() {
            ensure!(
                path.is_absolute() && path.is_file(),
                "File not found: {}",
                path.display()
            );
            return path.to_str().context("Unsupported file name");
        }
        if self.id.starts_with("ytdl://ytsearch1:") {
            return Ok(&self.id);
        }
        let url = reqwest::Url::parse(&self.id)?;
        ensure!(
            url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some("www.youtube.com" | "music.youtube.com" | "soundcloud.com")
                ),
            "Unsupported media source"
        );
        Ok(&self.id)
    }

    pub fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || [&self.title, &self.artist, &self.album]
                .iter()
                .any(|s| s.to_lowercase().contains(q))
    }
}

fn local_track(path: &Path) -> Option<Track> {
    let name = path.file_stem()?.to_str()?;
    let mut track = Track {
        id: format!("local:{}", path.to_str()?),
        title: name.into(),
        artist: "Локальный трек".into(),
        ..Default::default()
    };
    if let Ok(file) = lofty::read_from_path(path) {
        track.duration = file.properties().duration().as_secs_f64();
        if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
            if let Some(title) = tag.title() {
                track.title = title.into_owned();
            }
            if let Some(artist) = tag
                .artist()
                .or_else(|| tag.get_string(&ItemKey::AlbumArtist).map(Into::into))
            {
                track.artist = artist.into_owned();
            }
            if let Some(album) = tag.album() {
                track.album = album.into_owned();
            }
        }
    }
    Some(track)
}

pub fn scan(paths: &[PathBuf]) -> Result<Vec<Track>> {
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    for root in paths {
        let absolute = std::path::absolute(root)?;
        let files = WalkDir::new(absolute)
            .max_depth(5)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !e.file_type().is_dir()
                    || !e.file_name().to_string_lossy().starts_with('.')
            });
        for entry in files {
            let entry = match entry {
                Ok(e) => e,
                Err(e) if e.depth() > 0 => continue,
                Err(e) => return Err(e.into()),
            };
            let path = entry.path();
            if entry.file_type().is_file()
                && path
                    .extension()
                    .is_some_and(|ext| AUDIO.iter().any(|s| ext.eq_ignore_ascii_case(s)))
                && seen.insert(path.to_owned())
                && let Some(track) = local_track(path)
            {
                tracks.push(track);
            }
        }
    }
    Ok(tracks)
}

#[derive(Default, Serialize, Deserialize, Debug, Clone)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}
impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub english: bool,
    pub volume: f64,
    pub crossfade: f64,
    pub offset: f64,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub word_sync: bool,
    pub adaptive: bool,
    pub material: i32,
    pub blur: f32,
    pub accent: [u8; 3],
    pub online_lyrics: bool,
    pub translate: bool,
    pub scrobble: bool,
    pub proxy: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            english: false,
            volume: 0.8,
            crossfade: 5.,
            offset: 0.,
            shuffle: false,
            repeat: Repeat::Off,
            word_sync: true,
            adaptive: true,
            material: 0,
            blur: 75.,
            accent: [208, 188, 255],
            online_lyrics: false,
            translate: false,
            scrobble: false,
            proxy: String::new(),
        }
    }
}

#[derive(Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Library {
    pub settings: Settings,
    pub tracks: HashMap<String, Track>,
    pub local: Vec<String>,
    pub folders: Vec<PathBuf>,
    pub recent: Vec<String>,
    pub favorites: Vec<String>,
    pub playlists: Vec<Playlist>,
    pub queue: Vec<String>,
}

pub fn toggle(items: &mut Vec<String>, id: &str) {
    if items.iter().any(|s| s == id) {
        items.retain(|s| s != id);
    } else {
        items.insert(0, id.to_owned());
    }
}

impl Library {
    pub fn add_local(&mut self, tracks: Vec<Track>) {
        let mut known: HashSet<_> = self.local.iter().cloned().collect();
        for track in tracks {
            if known.insert(track.id.clone()) {
                self.local.push(track.id.clone());
            }
            self.tracks.insert(track.id.clone(), track);
        }
    }
    pub fn remember(&mut self, id: &str) {
        self.recent.retain(|s| s != id);
        self.recent.insert(0, id.to_owned());
        self.recent.truncate(50);
    }
    pub fn remove(&mut self, id: &str) {
        self.tracks.remove(id);
        for list in [
            &mut self.local,
            &mut self.favorites,
            &mut self.recent,
            &mut self.queue,
        ]
        .into_iter()
        .chain(self.playlists.iter_mut().map(|p| &mut p.tracks))
        {
            list.retain(|s| s != id);
        }
    }
    pub fn load(path: &Path) -> Result<Self> {
        match fs::File::open(path) {
            Ok(f) => {
                let mut lib: Self = serde_json::from_reader(io::BufReader::new(f))
                    .with_context(|| format!("Cannot read {}", path.display()))?;
                lib.settings.volume = lib.settings.volume.clamp(0., 1.);
                lib.settings.crossfade = lib.settings.crossfade.clamp(0., 12.);
                Ok(lib)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("Missing library directory")?;
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scan_depth_and_persistence() -> Result<()> {
        let d = tempfile::tempdir()?;
        for file in [
            "test.MP3",
            "test.txt",
            ".hidden/b.wav",
            "a/b/c/d/c.ogg",
            "a/b/c/d/e/f.flac",
        ] {
            let p = d.path().join(file);
            fs::create_dir_all(p.parent().unwrap())?;
            fs::write(p, [])?;
        }
        let mut lib = Library::default();
        for _ in 0..2 {
            lib.add_local(scan(&[d.path().into()])?);
        }
        assert_eq!(lib.local.len(), 2);
        let id = lib.local[0].clone();
        toggle(&mut lib.favorites, &id);
        lib.remember(&id);
        lib.remember(&id);
        let path = d.path().join("library.json");
        lib.save(&path)?;
        let mut restored = Library::load(&path)?;
        assert_eq!(restored.recent, std::slice::from_ref(&id));
        assert_eq!(restored.recent, restored.favorites);
        restored.remove(&id);
        assert!(restored.favorites.is_empty());
        assert_eq!(restored.local.len(), 1);
        fs::write(&path, "{")?;
        assert!(Library::load(&path).is_err());
        Ok(())
    }
}
