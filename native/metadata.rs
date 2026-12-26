use regex::Regex;
use std::sync::LazyLock;

pub fn format_time(seconds: f64) -> String {
    let n = if seconds.is_finite() {
        seconds as u64
    } else {
        0
    };
    format!("{}:{:02}", n / 60, n % 60)
}

pub fn track_count(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    let suffix = match (n % 100, n % 10) {
        (11..=19, _) => "треков",
        (_, 1) => "трек",
        (_, 2..=4) => "трека",
        _ => "треков",
    };
    format!("{n} {suffix}")
}

pub fn clean_title(title: &str, exclusions: &[String]) -> String {
    let mut clean = title.to_owned();
    for word in exclusions {
        let w = regex::escape(word);
        for pattern in [
            format!(r"(?i)[\[(]\s*{w}\s*[\])]"),
            format!(r"(?i)[-–|]\s*{w}\s*"),
            format!(r"(?i)\s*{w}\s*$"),
        ] {
            if let Ok(re) = Regex::new(&pattern) {
                clean = re.replace_all(&clean, "").into_owned();
            }
        }
    }
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    clean
        .strip_suffix(['-', '–', '|'])
        .unwrap_or(&clean)
        .trim_end()
        .into()
}

pub fn extract(title: &str, channel: &str) -> (String, String) {
    static SUFFIX: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"(?i)\s*-\s*Topic$",
            r"^@",
            r"(?i)VEVO$",
            r"(?i)\s*Official\s*$",
        ]
        .map(|s| Regex::new(s).unwrap())
        .into()
    });
    static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)records|recording|label|music\s*video|channel|vevo|entertainment|media|uploads|topics|lyrics|audio").unwrap()
    });
    let mut artist = channel.to_owned();
    for re in SUFFIX.iter() {
        artist = re.replace(&artist, "").into_owned();
    }
    let mut artist = artist.trim();
    let mut title = title;
    if let Some((prefix, rest)) = title.split_once(" - ") {
        let prefix = prefix.trim();
        let generic = artist.is_empty() || artist == "Unknown Artist" || GENERIC.is_match(artist);
        let same = artist.to_lowercase() == prefix.to_lowercase();
        if generic
            || same
            || ((2..35).contains(&prefix.encode_utf16().count())
                && !title.to_lowercase().starts_with("http"))
        {
            if generic || !same {
                artist = prefix;
            }
            title = rest.trim();
        }
    }
    (
        if artist.is_empty() {
            "Unknown Artist"
        } else {
            artist
        }
        .into(),
        title.into(),
    )
}

pub fn playable(title: &str, id: &str, duration: f64) -> bool {
    static EXCLUDE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"playlist|full album|compilation|greatest hits album|1 hour|10 hour|discography|(?-u:\b)(reaction|reacting|interview|review|podcast|guitar lesson|chords|tabs|how to play|vlog|trailer|teaser|behind the scenes)(?-u:\b)").unwrap()
    });
    !title.trim().is_empty()
        && !EXCLUDE.is_match(&title.to_lowercase())
        && !["PL", "VL", "RD", "UC"]
            .iter()
            .any(|prefix| id.starts_with(prefix))
        && (duration == 0. || (15.0..=900.).contains(&duration))
}

pub fn thumbnail(id: &str, url: &str) -> String {
    if ["http", "data:", "blob:"]
        .iter()
        .any(|p| url.starts_with(p))
    {
        url.into()
    } else {
        format!("https://img.youtube.com/vi/{id}/mqdefault.jpg")
    }
}

pub fn explicit(text: &str) -> bool {
    // JS without the Unicode flag uses ASCII word boundaries.
    static EXPLICIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?-u:\b)(fuck|fucking|fucked|shit|bitch|cunt|dick|pussy|asshole|motherfucker|nigga|nigger|хуй|хуя|хуе|нахуй|похуй|пизд|пиздец|ебат|ебан|выеб|въеб|заеб|бля|бляд|сука|сучка|мудак|гондон|дроч)(?-u:\b)").unwrap()
    });
    EXPLICIT.is_match(text)
}
