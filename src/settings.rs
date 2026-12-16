//! Persistent user settings. No playback history is ever stored.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::media::{Filter, SortKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GalleryView {
    #[default]
    Grid,
    List,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Playback
    pub volume: f64,
    pub muted: bool,
    pub autoplay_next: bool,
    pub hwdec: bool,
    pub normalize_audio: bool,
    pub seek_short: f64,
    pub seek_back: f64,
    pub seek_forward: f64,

    // Subtitles & languages
    pub sub_auto_load: bool,
    pub audio_langs: String,
    pub sub_langs: String,
    pub sub_scale: f64,

    // Screenshots
    pub screenshot_dir: Option<PathBuf>,
    pub screenshot_format: String,

    // Gallery
    pub gallery_view: GalleryView,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub filter: Filter,
    pub thumb_size: f32,

    // System
    pub single_instance: bool,
    pub media_keys: bool,
    pub window_size: Option<[f32; 2]>,
    pub maximized: bool,
    /// Never offer to install this copy (Windows).
    pub never_offer_install: bool,
    /// Build time of an update the user chose to skip.
    pub skip_update_build: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 100.0,
            muted: false,
            autoplay_next: true,
            hwdec: true,
            normalize_audio: false,
            seek_short: 5.0,
            seek_back: 10.0,
            seek_forward: 30.0,
            sub_auto_load: true,
            audio_langs: String::new(),
            sub_langs: "eng,en".into(),
            sub_scale: 1.0,
            screenshot_dir: None,
            screenshot_format: "png".into(),
            gallery_view: GalleryView::Grid,
            sort: SortKey::Name,
            sort_desc: false,
            filter: Filter::All,
            thumb_size: 200.0,
            single_instance: true,
            media_keys: true,
            window_size: None,
            maximized: false,
            never_offer_install: false,
            skip_update_build: 0,
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("BMPlayer"))
}

fn path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    pub fn screenshot_dir(&self) -> PathBuf {
        self.screenshot_dir
            .clone()
            .or_else(|| dirs::picture_dir().map(|d| d.join("BMPlayer")))
            .or_else(|| dirs::home_dir().map(|d| d.join("BMPlayer Screenshots")))
            .unwrap_or_else(|| PathBuf::from("."))
    }
}
