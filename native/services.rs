use crate::{
    import,
    library::{Settings, Track},
    lyrics::{self, Line},
    metadata,
};
use anyhow::{Context, Result, ensure};
use lofty::prelude::*;
use reqwest::{Url, blocking::Client};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Cursor, Read},
    process::Command,
    time::Duration,
};

fn client(settings: &Settings) -> Result<Client> {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!(
            "Melodix/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/qvkap/Melodix)"
        ));
    if !settings.proxy.is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(&settings.proxy)?);
    }
    Ok(builder.build()?)
}

fn read_entry(entry: &Value, soundcloud: bool, album: bool) -> Option<Track> {
    let field = |key: &str| entry[key].as_str().unwrap_or_default();
    let id = field("id");
    let raw = field("title");
    let duration = entry["duration"].as_f64().unwrap_or_default();
    if id.is_empty() || raw.is_empty() || (!album && !metadata::playable(raw, id, duration)) {
        return None;
    }
    let channel = ["artist", "channel", "uploader"]
        .into_iter()
        .map(field)
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let (artist, title) = metadata::extract(raw, channel);
    let title = metadata::clean_title(
        &title,
        &[
            "Official Video".into(),
            "Official Audio".into(),
            "Official Music Video".into(),
            "HD".into(),
            "Lyrics".into(),
        ],
    );
    let image = entry["thumbnails"]
        .as_array()
        .and_then(|a| a.last())
        .and_then(|s| s["url"].as_str())
        .unwrap_or_else(|| field("thumbnail"));
    let (id, artwork) = if soundcloud {
        let url = [field("webpage_url"), field("url")]
            .into_iter()
            .find(|s| s.starts_with("https://soundcloud.com/"))?;
        (url.into(), image.into())
    } else {
        if !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return None;
        }
        (
            format!("https://www.youtube.com/watch?v={id}"),
            metadata::thumbnail(id, image),
        )
    };
    Some(Track {
        id,
        title,
        artist,
        album: field("album").into(),
        duration,
        artwork,
    })
}

fn query(
    input: &str,
    settings: &Settings,
    soundcloud: bool,
    album: bool,
) -> Result<(String, Vec<Track>)> {
    let mut cmd = Command::new("yt-dlp");
    cmd.args([
        "--ignore-config",
        "--socket-timeout",
        "10",
        "--retries",
        "1",
        "--flat-playlist",
        "--dump-single-json",
        "--skip-download",
        "--playlist-end",
        if album { "500" } else { "30" },
    ]);
    if !settings.proxy.is_empty() {
        cmd.args(["--proxy", &settings.proxy]);
    }
    let out = cmd
        .arg("--")
        .arg(input)
        .output()
        .context("Install yt-dlp and add it to PATH")?;
    ensure!(
        out.status.success(),
        "yt-dlp: no results or connection error"
    );
    let data: Value = serde_json::from_slice(&out.stdout)?;
    let items = data["entries"].as_array().context("Missing results")?;
    let tracks: Vec<_> = items
        .iter()
        .filter_map(|entry| read_entry(entry, soundcloud, album))
        .collect();
    ensure!(!tracks.is_empty(), "No playable tracks");
    Ok((data["title"].as_str().unwrap_or_default().into(), tracks))
}

pub fn search(input: &str, settings: &Settings) -> Result<Vec<Track>> {
    let q = input.trim();
    ensure!(!q.is_empty(), "Empty search");
    let result = query(&format!("ytsearch30:{q}"), settings, false, false)
        .or_else(|_| query(&format!("scsearch30:{q}"), settings, true, false))?;
    Ok(result.1)
}
pub fn playlist(input: &str, settings: &Settings) -> Result<(String, Vec<Track>)> {
    if let Ok(url) = Url::parse(input.trim())
        && url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("youtube.com" | "www.youtube.com" | "music.youtube.com")
        )
        && let Some((_, id)) = url.query_pairs().find(|(k, _)| k == "list")
    {
        ensure!(
            id.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "Invalid playlist ID"
        );
        return query(
            &format!("https://www.youtube.com/playlist?list={id}"),
            settings,
            false,
            true,
        );
    }
    import::playlist(&client(settings)?, input)
}

pub fn artwork(track: &Track, settings: &Settings) -> Result<image::RgbaImage> {
    let bytes = if let Some(path) = track.path() {
        let file = lofty::read_from_path(path)?;
        file.tags()
            .iter()
            .find_map(|t| t.pictures().first())
            .context("No artwork")?
            .data()
            .to_vec()
    } else {
        ensure!(track.artwork.starts_with("https://"), "No thumbnail");
        let mut buf = Vec::new();
        client(settings)?
            .get(&track.artwork)
            .send()?
            .error_for_status()?
            .take(12 * 1024 * 1024)
            .read_to_end(&mut buf)?;
        buf
    };
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.thumbnail(540, 540).to_rgba8())
}

#[derive(Default, Debug)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    pub synced: bool,
}
impl Lyrics {
    fn new(synced: &str, plain: &str) -> Self {
        let lines = lyrics::instrumentals(lyrics::parse(synced));
        if !lines.is_empty() {
            Self {
                lines,
                synced: true,
            }
        } else {
            Self {
                synced: false,
                lines: plain
                    .lines()
                    .map(|s| Line {
                        text: s.into(),
                        ..Default::default()
                    })
                    .collect(),
            }
        }
    }
    fn from_data(v: &Value) -> Self {
        Self::new(
            v["syncedLyrics"].as_str().unwrap_or_default(),
            v["plainLyrics"].as_str().unwrap_or_default(),
        )
    }
}
fn local_lyrics(track: &Track) -> Lyrics {
    if let Some(path) = track.path() {
        if let Ok(s) = fs::read_to_string(path.with_extension("lrc")) {
            return Lyrics::new(&s, &s);
        }
        if let Ok(file) = lofty::read_from_path(path)
            && let Some(s) = file
                .tags()
                .iter()
                .find_map(|tag| tag.get_string(&ItemKey::Lyrics))
        {
            return Lyrics::new(s, s);
        }
    }
    Lyrics::default()
}
fn lookup(track: &Track, client: &Client) -> Result<Lyrics> {
    let mut req = client
        .get("https://lrclib.net/api/get")
        .query(&[("track_name", &track.title), ("artist_name", &track.artist)]);
    if track.duration > 0. {
        req = req.query(&[("duration", track.duration.round() as u64)]);
    }
    if let Ok(response) = req.send()?.error_for_status() {
        let lines = Lyrics::from_data(&response.json()?);
        if !lines.lines.is_empty() {
            return Ok(lines);
        }
    }
    let items: Vec<Value> = client
        .get("https://lrclib.net/api/search")
        .query(&[("q", format!("{} {}", track.artist, track.title))])
        .send()?
        .error_for_status()?
        .json()?;
    Ok(items
        .iter()
        .map(Lyrics::from_data)
        .max_by_key(|l| (l.synced, !l.lines.is_empty()))
        .unwrap_or_default())
}
fn translate(lines: &mut [Line], client: &Client, lang: &str) -> Result<()> {
    for group in lines.chunks_mut(40) {
        let body = group
            .iter()
            .map(|l| match l.text.trim() {
                "" | "•••" | "..." => "§§§",
                s => s,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let data: Value = client
            .post("https://translate.googleapis.com/translate_a/single")
            .query(&[("client", "gtx"), ("sl", "auto"), ("tl", lang), ("dt", "t")])
            .form(&[("q", body)])
            .send()?
            .error_for_status()?
            .json()?;
        if data[2] == lang {
            continue;
        }
        let result: String = data[0]
            .as_array()
            .context("No translation")?
            .iter()
            .filter_map(|x| x[0].as_str())
            .collect();
        if result.lines().count() == group.len() {
            for (line, t) in group.iter_mut().zip(result.lines()) {
                if !t.contains("§§§") {
                    line.translation = Some(t.trim().into());
                }
            }
        }
    }
    Ok(())
}
pub fn lyrics(track: &Track, settings: &Settings) -> Result<Lyrics> {
    let mut result = local_lyrics(track);
    if result.lines.is_empty() && settings.online_lyrics {
        result = lookup(track, &client(settings)?)?;
    }
    if !result.lines.is_empty() && settings.translate {
        let _ = translate(
            &mut result.lines,
            &client(settings)?,
            if settings.english { "en" } else { "ru" },
        );
    }
    Ok(result)
}

pub fn lastfm(track: &Track, settings: &Settings, started: Option<u64>) -> Result<()> {
    let api = env::var("LASTFM_API_KEY")?;
    let session = env::var("LASTFM_SESSION_KEY")?;
    let secret = env::var("LASTFM_SECRET")?;
    let mut params = BTreeMap::from([
        ("api_key", api),
        ("sk", session),
        ("artist", track.artist.clone()),
        ("track", track.title.clone()),
    ]);
    if let Some(t) = started {
        params.insert("method", "track.scrobble".into());
        params.insert("timestamp", t.to_string());
    } else {
        params.insert("method", "track.updateNowPlaying".into());
    }
    let mut input: String = params.iter().map(|(k, v)| format!("{k}{v}")).collect();
    input.push_str(&secret);
    params.insert("api_sig", format!("{:x}", md5::compute(input)));
    params.insert("format", "json".into());
    let data: Value = client(settings)?
        .post("https://ws.audioscrobbler.com/2.0/")
        .form(&params)
        .send()?
        .error_for_status()?
        .json()?;
    ensure!(data["error"].is_null(), "Last.fm rejected request");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_result() {
        let data = serde_json::json!({"id":"q1","title":"Artist - Example [HD]","duration":34,"channel":"Music Label"});
        let t = read_entry(&data, false, false).unwrap();
        assert_eq!(t.artist, "Artist");
        assert_eq!(t.title, "Example");
        assert!(t.source().is_ok());
        assert!(read_entry(&data, true, false).is_none());
    }
    #[test]
    fn sidecar() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.wav");
        fs::write(path.with_extension("lrc"), "[00:01.00]Test")?;
        let l = lyrics(
            &Track {
                id: format!("local:{}", path.display()),
                ..Default::default()
            },
            &Settings::default(),
        )?;
        assert!(l.synced);
        assert_eq!(l.lines[0].words[0].text, "Test");
        Ok(())
    }
}
