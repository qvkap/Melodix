use melodix::{lyrics::*, metadata::*};
use serde::Serialize;
use serde_json::{Value, from_value, json};

// JSON.stringify uses integer notation for whole seconds in the safe integer range.
struct JsNumbers;
impl serde_json::ser::Formatter for JsNumbers {
    fn write_f64<W: std::io::Write + ?Sized>(
        &mut self,
        writer: &mut W,
        n: f64,
    ) -> std::io::Result<()> {
        if n.fract() == 0. && n.abs() < 9_007_199_254_740_992. {
            self.write_i64(writer, n as i64)
        } else {
            serde_json::ser::CompactFormatter.write_f64(writer, n)
        }
    }
}

fn main() -> anyhow::Result<()> {
    let calls: Vec<Vec<Value>> = serde_json::from_reader(std::io::stdin())?;
    let mut results = Vec::new();
    for args in calls {
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
        let track = &args[1];
        let field = |key: &str| track[key].as_str().unwrap_or_default();
        results.push(match text(0) {
            "parseLrc" => json!(parse(text(1))),
            "generateWordTimings" => {
                let mut lines: Vec<Line> = from_value(args[1].clone())?;
                generate_timings(&mut lines);
                json!(lines)
            }
            "prepareLyricsWithInstrumentals" => json!(instrumentals(from_value(args[1].clone())?)),
            "getActiveLine" => {
                let lines: Vec<Line> = from_value(args[1].clone())?;
                json!(active(&lines, from_value(args[2].clone())?).map_or(-1, |i| i as i64))
            }
            "formatTime" => json!(format_time(from_value(args[1].clone())?)),
            "formatTrackCount" => json!(track_count(from_value(args[1].clone())?)),
            "cleanTitle" => json!(clean_title(
                text(1),
                &from_value::<Vec<String>>(args[2].clone())?
            )),
            "extractArtistAndTitle" => {
                let (artist, title) = extract(text(1), text(2));
                json!({"artist":artist,"title":title})
            }
            "isPlayableTrack" => json!(playable(
                field("title"),
                field("id"),
                track["duration"].as_f64().unwrap_or_default()
            )),
            "getThumbnail" => json!(thumbnail(field("id"), field("thumbnail"))),
            "detectExplicit" => json!(explicit(text(1)) || explicit(text(2))),
            name => anyhow::bail!("Unknown helper: {name}"),
        });
    }
    results.serialize(&mut serde_json::Serializer::with_formatter(
        std::io::stdout(),
        JsNumbers,
    ))?;
    println!();
    Ok(())
}
