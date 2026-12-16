//! Media keys and OS media overlay integration (Windows SMTC, Linux MPRIS).

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};

pub struct MediaKeys {
    controls: MediaControls,
    pub events: Receiver<MediaControlEvent>,
    last_state: Option<(bool, bool)>,
}

impl MediaKeys {
    pub fn new(hwnd: Option<*mut std::ffi::c_void>, ctx: egui::Context) -> Option<Self> {
        #[cfg(windows)]
        if hwnd.is_none() {
            return None;
        }
        // souvlaki's MPRIS backend panics in a background thread without a session bus.
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
            let runtime_bus = std::env::var("XDG_RUNTIME_DIR").map(|d| std::path::Path::new(&d).join("bus").exists()).unwrap_or(false);
            let addr_ok = addr.strip_prefix("unix:path=").map(|p| std::path::Path::new(p.split(',').next().unwrap_or("")).exists()).unwrap_or(!addr.is_empty());
            if !(addr_ok || runtime_bus) {
                return None;
            }
        }
        let config = PlatformConfig { display_name: "BMPlayer", dbus_name: "bmplayer", hwnd };
        let mut controls = MediaControls::new(config).ok()?;
        let (tx, rx) = channel();
        controls
            .attach(move |ev| {
                let _ = tx.send(ev);
                ctx.request_repaint();
            })
            .ok()?;
        Some(MediaKeys { controls, events: rx, last_state: None })
    }

    pub fn set_metadata(&mut self, title: &str, duration: Option<f64>) {
        let _ = self.controls.set_metadata(MediaMetadata {
            title: Some(title),
            duration: duration.filter(|d| d.is_finite() && *d > 0.0).map(Duration::from_secs_f64),
            ..Default::default()
        });
    }

    /// Update the playback status; only talks to the OS when something changed
    /// or `force` is set (e.g. after a seek).
    pub fn set_state(&mut self, active: bool, playing: bool, position: f64, force: bool) {
        if !force && self.last_state == Some((active, playing)) {
            return;
        }
        self.last_state = Some((active, playing));
        let progress = Some(MediaPosition(Duration::from_secs_f64(position.max(0.0))));
        let pb = if !active {
            MediaPlayback::Stopped
        } else if playing {
            MediaPlayback::Playing { progress }
        } else {
            MediaPlayback::Paused { progress }
        };
        let _ = self.controls.set_playback(pb);
    }
}
