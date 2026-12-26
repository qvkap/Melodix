use crate::library::{Library, Repeat, Settings, Track};
use anyhow::{Context, Result};
use libmpv2::{Mpv, events::Event, mpv_end_file_reason};
use std::f64::consts::FRAC_PI_2;

pub fn next_index(queue: &[String], index: usize, settings: &Settings) -> Option<usize> {
    let id = queue.get(index)?;
    if settings.repeat == Repeat::One {
        return Some(index);
    }
    if settings.shuffle {
        let candidates: Vec<_> = queue
            .iter()
            .enumerate()
            .filter(|(_, s)| *s != id)
            .map(|(i, _)| i)
            .collect();
        return Some(fastrand::choice(candidates).unwrap_or(index));
    }
    if index + 1 < queue.len() {
        Some(index + 1)
    } else {
        (settings.repeat == Repeat::All).then_some(0)
    }
}

struct Deck {
    mpv: Mpv,
    index: usize,
    id: String,
    ready: bool,
    duration: f64,
    position: f64,
    gain: f64,
}
impl Deck {
    fn load(index: usize, track: &Track, settings: &Settings, silent: bool) -> Result<Self> {
        let source = track.source()?;
        let mpv = Mpv::with_initializer(|init| {
            init.set_option("vid", "no")?;
            init.set_option("audio-display", "no")?;
            init.set_option("pause", "yes")?;
            init.set_option("ytdl-format", "bestaudio/best")?;
            init.set_option("ytdl", if track.path().is_some() { "no" } else { "yes" })?;
            if silent {
                init.set_option("ao", "null")?;
            }
            if !settings.proxy.is_empty() && track.path().is_none() {
                if settings.proxy.starts_with("http://") {
                    init.set_option("http-proxy", settings.proxy.as_str())?;
                }
                init.set_option("ytdl-raw-options", format!("proxy={}", settings.proxy))?;
            }
            Ok(())
        })?;
        mpv.command("loadfile", &[source, "replace"])?;
        Ok(Self {
            mpv,
            index,
            id: track.id.clone(),
            ready: false,
            duration: track.duration,
            position: 0.,
            gain: -1.,
        })
    }
    fn poll(&mut self) -> Result<bool> {
        while let Some(event) = self.mpv.wait_event(0.) {
            match event? {
                Event::FileLoaded => {
                    self.ready = true;
                }
                Event::EndFile(mpv_end_file_reason::Eof) => return Ok(true),
                Event::EndFile(mpv_end_file_reason::Error) => anyhow::bail!("Cannot play track"),
                _ => {}
            }
        }
        if self.ready {
            if let Ok(d) = self.mpv.get_property::<f64>("duration") {
                self.duration = d;
            }
            if let Ok(t) = self.mpv.get_property::<f64>("time-pos") {
                self.position = t.max(0.);
            }
        }
        Ok(false)
    }
    fn gain(&mut self, gain: f64) {
        if self.gain != gain {
            let _ = self.mpv.set_property("volume", gain * 100.);
            self.gain = gain;
        }
    }
    fn pause(&self, paused: bool) {
        let _ = self.mpv.set_property("pause", paused);
    }
}

#[derive(Default)]
pub struct Player {
    current: Option<Deck>,
    pending: Option<Deck>,
    outgoing: Option<Deck>,
    fade: f64,
    preload_attempted: bool,
    pub paused: bool,
    pub muted: bool,
    silent: bool,
}

impl Player {
    pub fn id(&self) -> Option<&str> {
        self.current.as_ref().map(|d| d.id.as_str())
    }
    pub fn index(&self) -> Option<usize> {
        self.current.as_ref().map(|d| d.index)
    }
    pub fn duration(&self) -> f64 {
        self.current.as_ref().map_or(0., |d| d.duration)
    }
    pub fn position(&self) -> f64 {
        self.current.as_ref().map_or(0., |d| d.position)
    }
    pub fn playing(&self) -> bool {
        self.current.is_some() && !self.paused
    }
    pub fn invalidate_next(&mut self) {
        self.pending = None;
        self.preload_attempted = false;
    }
    pub fn queue_removed(&mut self, index: usize) {
        self.invalidate_next();
        if let Some(deck) = &mut self.current {
            match index.cmp(&deck.index) {
                std::cmp::Ordering::Less => deck.index -= 1,
                std::cmp::Ordering::Equal => self.stop(),
                std::cmp::Ordering::Greater => {}
            }
        }
    }
    pub fn stop(&mut self) {
        self.current = None;
        self.outgoing = None;
        self.invalidate_next();
    }
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        for deck in self.current.iter().chain(&self.outgoing) {
            deck.pause(paused);
        }
    }
    pub fn seek(&mut self, t: f64) {
        self.outgoing = None;
        if let Some(deck) = &mut self.current {
            let t = t.clamp(0., (deck.duration - 0.05).max(0.));
            if deck
                .mpv
                .command("seek", &[&t.to_string(), "absolute+exact"])
                .is_ok()
            {
                deck.position = t;
            }
        }
    }
    fn prepare(&self, index: usize, lib: &Library) -> Result<Deck> {
        let track = lib
            .queue
            .get(index)
            .and_then(|id| lib.tracks.get(id))
            .context("Missing track in queue")?;
        Deck::load(index, track, &lib.settings, self.silent)
    }
    fn start(&mut self, mut deck: Deck, fade: f64, volume: f64) {
        self.outgoing = if fade > 0. && self.playing() {
            self.current.take()
        } else {
            None
        };
        self.fade = fade;
        deck.gain(if self.outgoing.is_some() || self.muted {
            0.
        } else {
            volume
        });
        deck.pause(false);
        self.current = Some(deck);
        self.paused = false;
        self.invalidate_next();
    }
    pub fn play(&mut self, index: usize, lib: &Library) -> Result<()> {
        let deck = self.prepare(index, lib)?;
        self.start(deck, 0., lib.settings.volume);
        Ok(())
    }
    pub fn next(&mut self, lib: &Library) -> Result<()> {
        if let Some(deck) = self.pending.take() {
            self.start(deck, lib.settings.crossfade.min(2.5), lib.settings.volume);
        } else if let Some(i) = self
            .index()
            .and_then(|i| next_index(&lib.queue, i, &lib.settings))
        {
            let deck = self.prepare(i, lib)?;
            self.start(deck, lib.settings.crossfade.min(2.5), lib.settings.volume);
        } else if self.current.is_none() && !lib.queue.is_empty() {
            self.play(0, lib)?;
        }
        Ok(())
    }
    pub fn previous(&mut self, lib: &Library) -> Result<()> {
        if self.position() > 3. {
            self.seek(0.);
        } else if !lib.queue.is_empty() {
            self.play(
                (self.index().unwrap_or(0) + lib.queue.len() - 1) % lib.queue.len(),
                lib,
            )?;
        }
        Ok(())
    }
    pub fn tick(&mut self, lib: &Library) -> Result<()> {
        let Some(current) = &mut self.current else {
            return Ok(());
        };
        let index = current.index;
        let ended = match current.poll() {
            Ok(end) => end,
            Err(e) => {
                self.stop();
                return Err(e);
            }
        };
        let volume = if self.muted { 0. } else { lib.settings.volume };
        // Drive both gains from playback time so buffering and pausing freeze the fade.
        if self.outgoing.is_some() && current.position >= self.fade {
            self.outgoing = None;
        }
        if let Some(old) = &mut self.outgoing {
            let angle = FRAC_PI_2 * current.position / self.fade;
            old.gain(volume * angle.cos());
            current.gain(volume * angle.sin());
        } else {
            current.gain(volume);
        }
        let left = current.duration - current.position;
        let fade = lib.settings.crossfade;
        let long_enough = current.duration > fade + 2.;
        if !self.preload_attempted && current.ready && long_enough && left <= 15. && !ended {
            self.preload_attempted = true;
            if let Some(i) = next_index(&lib.queue, index, &lib.settings) {
                self.pending = self.prepare(i, lib).ok();
            }
        }
        if let Some(deck) = &mut self.pending
            && !matches!(deck.poll(), Ok(false))
        {
            self.pending = None;
        }
        if ended {
            self.current = None;
            self.outgoing = None;
            if let Some(deck) = self.pending.take() {
                self.start(deck, 0., volume);
            } else if let Some(i) = next_index(&lib.queue, index, &lib.settings) {
                self.play(i, lib)?;
            }
        } else if !self.paused
            && long_enough
            && fade > 0.
            && left <= fade
            && self.pending.as_ref().is_some_and(|d| d.ready)
        {
            let next = self.pending.take().unwrap();
            self.start(next, left.max(0.), volume);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };
    #[test]
    fn queue_boundaries() {
        let q = ["a".into(), "a".into(), "b".into()];
        let mut s = Settings::default();
        assert_eq!(next_index(&[], 0, &s), None);
        assert_eq!(next_index(&q, 0, &s), Some(1));
        assert_eq!(next_index(&q, 2, &s), None);
        s.repeat = Repeat::All;
        assert_eq!(next_index(&q, 2, &s), Some(0));
        s.shuffle = true;
        assert_eq!(next_index(&q, 0, &s), Some(2));
        s.repeat = Repeat::One;
        assert_eq!(next_index(&q, 1, &s), Some(1));
    }
    fn silent_queue(d: &tempfile::TempDir, bytes: u32) -> Result<Library> {
        // Mono 16-bit PCM, 8 kHz. Keep test output independent of the host sound device.
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x40\x1f\x00\x00\x80\x3e\x00\x00\x02\x00\x10\x00data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(44 + bytes as usize, 0);
        for name in ["a.wav", "b.wav"] {
            fs::write(d.path().join(name), &wav)?;
        }
        let mut lib = Library::default();
        lib.add_local(crate::library::scan(&[d.path().into()])?);
        lib.queue = lib.local.clone();
        Ok(lib)
    }
    #[test]
    fn preload_seek_and_fade() -> Result<()> {
        let d = tempfile::tempdir()?;
        let mut lib = silent_queue(&d, 160_000)?;
        lib.settings.crossfade = 2.;
        let mut p = Player {
            silent: true,
            ..Default::default()
        };
        p.play(0, &lib)?;
        let start = Instant::now();
        while !p.pending.as_ref().is_some_and(|d| d.ready)
            && start.elapsed() < Duration::from_secs(5)
        {
            p.tick(&lib)?;
            thread::sleep(Duration::from_millis(10));
        }
        assert!(p.pending.as_ref().is_some_and(|d| d.ready));
        p.pause(true);
        p.seek(8.5);
        p.tick(&lib)?;
        assert_eq!(p.index(), Some(0));
        p.pause(false);
        while p.index() == Some(0) && start.elapsed() < Duration::from_secs(7) {
            p.tick(&lib)?;
            thread::sleep(Duration::from_millis(10));
        }
        p.tick(&lib)?;
        assert_eq!(p.index(), Some(1));
        let combined = p
            .outgoing
            .as_ref()
            .unwrap()
            .gain
            .hypot(p.current.as_ref().unwrap().gain);
        assert!((combined - lib.settings.volume).abs() < 1e-6);
        p.queue_removed(0);
        assert_eq!(p.index(), Some(0));
        p.queue_removed(0);
        assert_eq!(p.id(), None);
        Ok(())
    }
    #[test]
    fn play_silent_pcm_and_advance() -> Result<()> {
        let d = tempfile::tempdir()?;
        let lib = silent_queue(&d, 4096)?;
        let mut p = Player {
            silent: true,
            ..Default::default()
        };
        p.play(0, &lib)?;
        let start = Instant::now();
        let mut advanced = false;
        while p.id().is_some() && start.elapsed() < Duration::from_secs(6) {
            p.tick(&lib)?;
            advanced |= p.index() == Some(1);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(advanced);
        assert!(p.id().is_none());
        Ok(())
    }
}
