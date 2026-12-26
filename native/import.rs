use crate::library::Track;
use anyhow::{Context, Result, ensure};
use reqwest::{Url, blocking::Client};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}
fn names(v: &Value, key: &str) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|a| text(&a[key]))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}
fn track(title: &str, artist: &str) -> Track {
    Track {
        id: format!("ytdl://ytsearch1:{artist} {title}"),
        artist: artist.into(),
        title: title.into(),
        ..Default::default()
    }
}
fn script(html: &str, marker: &str) -> Result<Value> {
    let body = html
        .split_once(marker)
        .and_then(|(_, s)| s.split_once('>'))
        .and_then(|(_, s)| s.split_once("</script>"))
        .context("No playlist data on this page")?
        .0;
    Ok(serde_json::from_str(body)?)
}
fn spotify(html: &str) -> Result<(String, Vec<Track>)> {
    let data = script(html, "__NEXT_DATA__")?;
    let item = data
        .pointer("/props/pageProps/state/data/entity")
        .context("No Spotify playlist")?;
    let title = text(&item["title"]);
    let tracks = item["trackList"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| !text(&t["title"]).is_empty())
        .map(|t| {
            track(
                text(&t["title"]),
                &text(&t["subtitle"]).replace('\u{a0}', " "),
            )
        })
        .collect();
    Ok((
        if title.is_empty() {
            text(&item["name"])
        } else {
            title
        }
        .into(),
        tracks,
    ))
}
fn apple(html: &str) -> Result<(String, Vec<Track>)> {
    fn visit(v: &Value, title: &mut String, tracks: &mut Vec<Track>, seen: &mut HashSet<String>) {
        if v["itemKind"] == "playlistHeaderLockup" && title.is_empty() {
            *title = text(&v["title"]).into();
        }
        if v["itemKind"] == "trackLockup" || v["contentDescriptor"]["kind"] == "song" {
            let t = track(text(&v["title"]), &names(&v["subtitleLinks"], "title"));
            if !t.title.is_empty() && seen.insert(t.id.to_lowercase()) {
                tracks.push(t);
            }
        }
        match v {
            Value::Array(items) => {
                for item in items {
                    visit(item, title, tracks, seen)
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    visit(item, title, tracks, seen)
                }
            }
            _ => {}
        }
    }
    let mut title = String::new();
    let mut tracks = Vec::new();
    visit(
        &script(html, "serialized-server-data")?,
        &mut title,
        &mut tracks,
        &mut HashSet::new(),
    );
    Ok((title, tracks))
}
fn yandex(client: &Client, html: &str) -> Result<(String, Vec<Track>)> {
    let mut title = String::new();
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    let mut by_id = HashMap::new();
    let id_of = |v: &Value| {
        v["id"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| v["id"].to_string())
    };
    let details = |v: &Value| track(text(&v["title"]), &names(&v["artists"], "name"));
    for chunk in html
        .split("</script>")
        .filter(|s| s.contains("__STATE_PATCHES__"))
    {
        let Some((_, s)) = chunk.split_once(".push(") else {
            continue;
        };
        let Some(ops) = serde_json::Deserializer::from_str(s.trim_start())
            .into_iter::<Vec<Value>>()
            .next()
            .and_then(Result::ok)
        else {
            continue;
        };
        for op in ops {
            let path = text(&op["path"]);
            let value = &op["value"];
            if path == "/playlist/meta" {
                title = text(&value["title"]).into();
            }
            if (path.starts_with("/playlist/items/") || path.starts_with("/playlist/initialItems/"))
                && !value["id"].is_null()
            {
                let id = id_of(value);
                if seen.insert(id.clone()) {
                    order.push(id.clone());
                }
                if value["data"]["title"].is_string() {
                    by_id.insert(id, details(&value["data"]));
                }
            }
        }
    }
    let missing: Vec<_> = order
        .iter()
        .filter(|id| !by_id.contains_key(*id))
        .cloned()
        .collect();
    for batch in missing.chunks(100) {
        let data: Value = client
            .post("https://api.music.yandex.net/tracks")
            .form(&[("track-ids", batch.join(","))])
            .send()?
            .error_for_status()?
            .json()?;
        for item in data["result"].as_array().into_iter().flatten() {
            by_id.insert(id_of(item), details(item));
        }
    }
    Ok((
        title,
        order
            .iter()
            .filter_map(|id| by_id.remove(id))
            .filter(|t| !t.title.is_empty())
            .collect(),
    ))
}

pub fn playlist(client: &Client, input: &str) -> Result<(String, Vec<Track>)> {
    let input = input
        .trim()
        .replace("spotify:playlist:", "https://open.spotify.com/playlist/");
    let mut url = Url::parse(&input)?;
    ensure!(url.scheme() == "https", "HTTPS required");
    let host = url.host_str().unwrap_or_default().to_owned();
    match host.as_str() {
        "open.spotify.com" => {
            let id = url
                .path()
                .split_once("playlist/")
                .context("Invalid Spotify URL")?
                .1
                .trim_end_matches('/');
            ensure!(
                !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()),
                "Invalid Spotify playlist"
            );
            url = Url::parse(&format!("https://open.spotify.com/embed/playlist/{id}"))?;
        }
        "music.apple.com" if url.path().contains("/playlist/") => {}
        "music.yandex.ru" | "music.yandex.com" | "music.yandex.by" | "music.yandex.kz" => {}
        _ => anyhow::bail!("Unsupported playlist URL"),
    }
    let html = client
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/124.0 Safari/537.36",
        )
        .send()?
        .error_for_status()?
        .text()?;
    let result = match host.as_str() {
        "open.spotify.com" => spotify(&html),
        "music.apple.com" => apple(&html),
        _ => yandex(client, &html),
    }?;
    ensure!(!result.1.is_empty(), "No tracks found in public playlist");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_metadata() -> Result<()> {
        let (title, list) = spotify(
            r#"<script id="__NEXT_DATA__">{"props":{"pageProps":{"state":{"data":{"entity":{"title":"Mix","trackList":[{"title":"One","subtitle":"Artist"}]}}}}}}</script>"#,
        )?;
        assert_eq!(title, "Mix");
        assert_eq!(list[0].artist, "Artist");
        let (_, list) = apple(
            r#"<script id="serialized-server-data">[{"itemKind":"trackLockup","title":"One"},{"itemKind":"trackLockup","title":"One"}]</script>"#,
        )?;
        assert_eq!(list.len(), 1);
        let (_, list) = yandex(
            &Client::new(),
            r#"<script>self.__STATE_PATCHES__.push([{"path":"/playlist/items/0","value":{"id":1,"data":{"title":"One","artists":[{"name":"A"}]}}}])</script>"#,
        )?;
        assert_eq!(list[0].artist, "A");
        Ok(())
    }
}
