use melodix::{library::Track, player::Player};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::time::Duration;

pub struct Media {
    controls: MediaControls,
    previous: Option<(bool, u64, f64)>,
}

impl Media {
    pub fn new(
        _window: &slint::Window,
        send: impl Fn(MediaControlEvent) + Send + 'static,
    ) -> Option<Self> {
        #[cfg(target_os = "windows")]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let RawWindowHandle::Win32(handle) =
                _window.window_handle().window_handle().ok()?.as_raw()
            else {
                return None;
            };
            Some(handle.hwnd.get() as _)
        };
        #[cfg(not(target_os = "windows"))]
        let hwnd = None;
        let mut controls = MediaControls::new(PlatformConfig {
            dbus_name: "melodix",
            display_name: "Melodix",
            hwnd,
        })
        .ok()?;
        controls.attach(send).ok()?;
        Some(Self {
            controls,
            previous: None,
        })
    }
    pub fn track(&mut self, track: &Track) {
        self.previous = None;
        let _ = self.controls.set_metadata(MediaMetadata {
            title: Some(&track.title),
            artist: Some(&track.artist),
            album: Some(&track.album),
            duration: Duration::try_from_secs_f64(track.duration).ok(),
            cover_url: (!track.artwork.is_empty()).then_some(&track.artwork),
        });
    }
    pub fn sync(&mut self, p: &Player, volume: f64) {
        let state = (p.playing(), p.position() as u64, volume);
        if self.previous == Some(state) && p.id().is_some() {
            return;
        }
        if p.id().is_none() && self.previous.is_none() {
            return;
        }
        let progress = Duration::try_from_secs_f64(p.position())
            .ok()
            .map(MediaPosition);
        let playback = if p.id().is_none() {
            MediaPlayback::Stopped
        } else if p.paused {
            MediaPlayback::Paused { progress }
        } else {
            MediaPlayback::Playing { progress }
        };
        let _ = self.controls.set_playback(playback);
        #[cfg(target_os = "linux")]
        if self.previous.is_none_or(|s| s.2 != volume) {
            let _ = self.controls.set_volume(volume);
        }
        self.previous = p.id().map(|_| state);
    }
}
