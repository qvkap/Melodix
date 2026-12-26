use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub text: String,
    pub start_time: f64,
    pub end_time: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Line {
    pub time: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

static LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([0-9]{2}):([0-9]{2})\.([0-9]{2,3})\]([^\r\n]*)").unwrap());
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[<(]([0-9]{2}):([0-9]{2})\.([0-9]{2,3})[>)]").unwrap());
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:[<(][0-9]{2}:[0-9]{2}\.[0-9]{2,3}[>)]\s*)*([^<>()\[\]\n\r]+)").unwrap()
});

fn time(m: &Captures<'_>) -> f64 {
    let n = |i: usize| m[i].parse::<u32>().unwrap();
    (n(1) * 60 + n(2)) as f64 + (n(3) * if m[3].len() == 2 { 10 } else { 1 }) as f64 / 1000.
}

fn enhanced(text: &str, mut start: f64) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    if !TAG.is_match(text) {
        return words;
    }
    for token in TOKEN.captures_iter(text) {
        let text = token[1].trim();
        if text.is_empty() {
            continue;
        }
        if let Some(tag) = TAG.captures(&token[0]) {
            start = time(&tag);
        }
        if let Some(prev) = words.last_mut() {
            prev.end_time = (prev.start_time + 0.1).max(start);
        }
        words.push(Word {
            text: text.into(),
            start_time: start,
            end_time: start + 0.6,
        });
    }
    words
}

pub fn parse(lrc: &str) -> Vec<Line> {
    let mut lines: Vec<_> = lrc
        .lines()
        .filter_map(|raw| {
            let parts = LINE.captures(raw)?;
            let time = time(&parts);
            let content = parts[4].trim();
            let text = TAG
                .replace_all(content, "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            (!text.is_empty()).then(|| Line {
                time,
                text,
                words: enhanced(content, time),
                translation: None,
            })
        })
        .collect();
    lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    generate_timings(&mut lines);
    lines
}

fn weight(word: &str, i: usize, len: usize) -> f64 {
    let letters: usize = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(char::len_utf16)
        .sum();
    let vowels = word
        .to_lowercase()
        .chars()
        .filter(|&c| "aeiouyаеёиоуыэюя".contains(c))
        .count()
        .max(1);
    let mut d = vowels as f64 * 0.22 + letters.saturating_sub(vowels) as f64 * 0.025;
    if letters <= 2 && vowels == 1 {
        d = 0.22;
    }
    if i == 0 && len > 2 {
        d *= 0.92;
    }
    if i + 1 == len {
        d = (d * 1.75).max(0.55);
    }
    if word.ends_with([',', ';', ':', '-']) {
        d += 0.12;
    } else if word.ends_with(['.', '!', '?']) {
        d += 0.22;
    }
    d
}

pub fn generate_timings(lines: &mut [Line]) {
    for i in 0..lines.len() {
        let next = lines.get(i + 1).map(|line| line.time);
        let line = &mut lines[i];
        if !line.words.is_empty() || matches!(line.text.as_str(), "•••" | "...") {
            continue;
        }
        let words: Vec<_> = line.text.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let gap = (next.unwrap_or_else(|| line.time + (words.len() as f64 * 0.5).max(3.))
            - line.time)
            .max(0.4);
        let durations: Vec<_> = words
            .iter()
            .enumerate()
            .map(|(i, w)| weight(w, i, words.len()))
            .collect();
        let total: f64 = durations.iter().sum();
        // Bound an estimated vocal phrase even when the next line is far away.
        let window = (gap - (gap * 0.1).min(0.35)).max(0.3);
        let scale = (total * 1.3).min(window) / total;
        let mut start = line.time;
        for (text, duration) in words.into_iter().zip(durations) {
            let end = start + duration * scale;
            line.words.push(Word {
                text: text.into(),
                start_time: start,
                end_time: end,
            });
            start = end;
        }
    }
}

pub fn instrumentals(lines: Vec<Line>) -> Vec<Line> {
    let mut result = Vec::with_capacity(lines.len());
    let mut prev = None;
    for line in lines {
        let pause = match prev {
            None if line.time > 4. => Some(0.),
            Some(t) if line.time - t >= 7. => Some(t + 4.5_f64.min((line.time - t) * 0.45)),
            _ => None,
        };
        if let Some(time) = pause {
            result.push(Line {
                time,
                text: "•••".into(),
                ..Default::default()
            });
        }
        prev = Some(line.time);
        result.push(line);
    }
    result
}

pub fn active(lines: &[Line], seconds: f64) -> Option<usize> {
    lines.partition_point(|l| l.time <= seconds).checked_sub(1)
}
