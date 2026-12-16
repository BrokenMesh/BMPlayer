//! The main playback engine: one mpv instance rendering through OpenGL into a
//! texture that egui draws.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::glow::{self, HasContext};
use serde_json::Value;

use crate::mpv::{self, Event, Mpv, RenderContext};
use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackType {
    Video,
    Audio,
    Sub,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub id: i64,
    pub kind: TrackType,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub selected: bool,
    pub external: bool,
    pub forced: bool,
    pub album_art: bool,
    pub channels: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

impl Track {
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(t) = &self.title {
            parts.push(t.clone());
        }
        if let Some(l) = &self.lang {
            parts.push(language_name(l));
        }
        if parts.is_empty() {
            parts.push(format!("Track {}", self.id));
        }
        let mut extra: Vec<String> = Vec::new();
        if let Some(c) = &self.codec {
            extra.push(c.to_uppercase());
        }
        if let Some(ch) = self.channels {
            extra.push(match ch {
                1 => "Mono".into(),
                2 => "Stereo".into(),
                6 => "5.1".into(),
                8 => "7.1".into(),
                n => format!("{n} ch"),
            });
        }
        if let (Some(w), Some(h)) = (self.width, self.height) {
            extra.push(format!("{w}x{h}"));
        }
        if self.forced {
            extra.push("Forced".into());
        }
        if self.external {
            extra.push("External".into());
        }
        if extra.is_empty() { parts.join(" - ") } else { format!("{}  ({})", parts.join(" - "), extra.join(", ")) }
    }
}

fn language_name(code: &str) -> String {
    let name = match code.to_ascii_lowercase().as_str() {
        "en" | "eng" => "English",
        "ja" | "jpn" => "Japanese",
        "de" | "ger" | "deu" => "German",
        "fr" | "fre" | "fra" => "French",
        "es" | "spa" => "Spanish",
        "it" | "ita" => "Italian",
        "pt" | "por" => "Portuguese",
        "ru" | "rus" => "Russian",
        "zh" | "chi" | "zho" => "Chinese",
        "ko" | "kor" => "Korean",
        "ar" | "ara" => "Arabic",
        "nl" | "dut" | "nld" => "Dutch",
        "pl" | "pol" => "Polish",
        "sv" | "swe" => "Swedish",
        "tr" | "tur" => "Turkish",
        "und" => "Unknown",
        _ => return code.to_string(),
    };
    name.to_string()
}

#[derive(Debug, Clone)]
pub struct Chapter {
    pub title: String,
    pub time: f64,
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub path: Option<PathBuf>,
    pub loaded: bool,
    pub time_pos: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub eof: bool,
    pub buffering: bool,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
    pub chapter: i64,
    pub video_size: Option<(i64, i64)>,
    pub audio_delay: f64,
    pub sub_delay: f64,
    pub media_title: String,
    pub error: Option<String>,
}

impl State {
    pub fn tracks_of(&self, kind: TrackType) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(move |t| t.kind == kind)
    }
    pub fn has_video(&self) -> bool {
        self.tracks.iter().any(|t| t.kind == TrackType::Video && !t.album_art)
    }
}

/// Things the app should react to, produced while pumping mpv events.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    FileLoaded,
    EndOfFile,
    LoadError(String),
    PauseChanged,
    Seeked,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adjustments {
    pub enabled: bool,
    pub brightness: i64,
    pub contrast: i64,
    pub saturation: i64,
    pub hue: i64,
    pub gamma: i64,
}

impl Default for Adjustments {
    fn default() -> Self {
        Adjustments { enabled: true, brightness: 0, contrast: 0, saturation: 0, hue: 0, gamma: 0 }
    }
}

impl Adjustments {
    pub fn is_neutral(&self) -> bool {
        self.brightness == 0 && self.contrast == 0 && self.saturation == 0 && self.hue == 0 && self.gamma == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aspect {
    Auto,
    R16x9,
    R4x3,
    R21x9,
    R235,
    R1x1,
    Stretch,
}

impl Aspect {
    pub const ALL: [Aspect; 7] =
        [Aspect::Auto, Aspect::R16x9, Aspect::R4x3, Aspect::R21x9, Aspect::R235, Aspect::R1x1, Aspect::Stretch];
    pub fn label(self) -> &'static str {
        match self {
            Aspect::Auto => "Original",
            Aspect::R16x9 => "16:9",
            Aspect::R4x3 => "4:3",
            Aspect::R21x9 => "21:9",
            Aspect::R235 => "2.35:1",
            Aspect::R1x1 => "1:1",
            Aspect::Stretch => "Stretch to window",
        }
    }
    fn mpv_value(self) -> &'static str {
        match self {
            Aspect::Auto | Aspect::Stretch => "-1",
            Aspect::R16x9 => "16:9",
            Aspect::R4x3 => "4:3",
            Aspect::R21x9 => "64:27",
            Aspect::R235 => "2.35",
            Aspect::R1x1 => "1",
        }
    }
}

const OBSERVED: &[(&str, i32)] = &[
    ("time-pos", mpv::FORMAT_DOUBLE),
    ("duration", mpv::FORMAT_DOUBLE),
    ("pause", mpv::FORMAT_FLAG),
    ("volume", mpv::FORMAT_DOUBLE),
    ("mute", mpv::FORMAT_FLAG),
    ("speed", mpv::FORMAT_DOUBLE),
    ("eof-reached", mpv::FORMAT_FLAG),
    ("paused-for-cache", mpv::FORMAT_FLAG),
    ("track-list", mpv::FORMAT_NODE),
    ("chapter-list", mpv::FORMAT_NODE),
    ("chapter", mpv::FORMAT_INT64),
    ("dwidth", mpv::FORMAT_INT64),
    ("dheight", mpv::FORMAT_INT64),
    ("audio-delay", mpv::FORMAT_DOUBLE),
    ("sub-delay", mpv::FORMAT_DOUBLE),
    ("media-title", mpv::FORMAT_STRING),
];

struct GlTarget {
    fbo: glow::Framebuffer,
    texture: glow::Texture,
    tex_id: egui::TextureId,
    size: [i32; 2],
}

pub struct Player {
    // Field order matters: the render context must be dropped before mpv.
    render: Option<RenderContext>,
    target: Option<GlTarget>,
    pub mpv: Mpv,
    pub state: State,
    pub adjustments: Adjustments,
    pub aspect: Aspect,
    pub fill: bool,
    pub normalize: bool,
    force_redraw: bool,
}

pub fn mpv_options(settings: &Settings) -> Vec<(String, String)> {
    let shot_dir = settings.screenshot_dir();
    let mut o: Vec<(String, String)> = vec![
        ("vo".into(), "libmpv".into()),
        ("config".into(), "no".into()),
        // Explicit float intermediate format: the auto choice renders 10-bit
        // video black on some drivers (seen with Mesa llvmpipe).
        ("fbo-format".into(), "rgba16f".into()),
        ("terminal".into(), if cfg!(debug_assertions) { "yes" } else { "no" }.into()),
        ("msg-level".into(), "all=warn".into()),
        ("input-default-bindings".into(), "no".into()),
        ("input-vo-keyboard".into(), "no".into()),
        ("osc".into(), "no".into()),
        ("osd-level".into(), "0".into()),
        ("load-scripts".into(), "no".into()),
        ("ytdl".into(), "no".into()),
        ("idle".into(), "yes".into()),
        ("keep-open".into(), "yes".into()),
        ("save-position-on-quit".into(), "no".into()),
        ("resume-playback".into(), "no".into()),
        ("volume-max".into(), "200".into()),
        ("image-display-duration".into(), "inf".into()),
        ("hwdec".into(), if settings.hwdec { "auto-safe" } else { "no" }.into()),
        ("sub-auto".into(), if settings.sub_auto_load { "fuzzy" } else { "no" }.into()),
        ("audio-file-auto".into(), "no".into()),
        ("sub-scale".into(), format!("{}", settings.sub_scale)),
        ("screenshot-directory".into(), shot_dir.to_string_lossy().into_owned()),
        ("screenshot-format".into(), settings.screenshot_format.clone()),
        ("screenshot-template".into(), "%F_%wH-%wM-%wS".into()),
        ("volume".into(), format!("{}", settings.volume)),
        ("mute".into(), if settings.muted { "yes" } else { "no" }.into()),
        ("audio-client-name".into(), "BMPlayer".into()),
        ("title".into(), "BMPlayer".into()),
    ];
    // Extra raw mpv options, e.g. BMPLAYER_MPV_OPTS="deband=yes;scale=ewa_lanczos".
    if let Ok(extra) = std::env::var("BMPLAYER_MPV_OPTS") {
        for kv in extra.split(';').filter(|s| !s.trim().is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, "yes"));
            o.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    if !settings.audio_langs.trim().is_empty() {
        o.push(("alang".into(), settings.audio_langs.trim().into()));
    }
    if !settings.sub_langs.trim().is_empty() {
        o.push(("slang".into(), settings.sub_langs.trim().into()));
    }
    o
}

impl Player {
    pub fn new(settings: &Settings) -> Result<Self, String> {
        let opts = mpv_options(settings);
        let opts_ref: Vec<(&str, &str)> = opts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mpv = Mpv::new(&opts_ref)?;
        for (i, (name, fmt)) in OBSERVED.iter().enumerate() {
            mpv.observe(i as u64 + 1, name, *fmt);
        }
        let mut p = Player {
            render: None,
            target: None,
            mpv,
            state: State { volume: settings.volume, muted: settings.muted, speed: 1.0, ..Default::default() },
            adjustments: Adjustments::default(),
            aspect: Aspect::Auto,
            fill: false,
            normalize: false,
            force_redraw: true,
        };
        p.set_normalize(settings.normalize_audio);
        Ok(p)
    }

    /// Set up OpenGL rendering. Must be called with the GL context current.
    pub fn init_gl(
        &mut self,
        proc_addr: Arc<dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void + Send + Sync>,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        let mut rc = RenderContext::new_gl(&self.mpv, proc_addr)?;
        rc.set_update_callback(Box::new(repaint));
        self.render = Some(rc);
        Ok(())
    }

    pub fn set_wakeup(&self, f: impl Fn() + Send + Sync + 'static) {
        self.mpv.set_wakeup_callback(Box::new(f));
    }

    // ----- Commands -------------------------------------------------------

    pub fn load(&mut self, path: &Path) {
        self.state.path = Some(path.to_path_buf());
        self.state.loaded = false;
        self.state.error = None;
        self.state.eof = false;
        self.state.tracks.clear();
        self.state.chapters.clear();
        self.state.time_pos = 0.0;
        self.state.duration = 0.0;
        self.state.video_size = None;
        let p = path.to_string_lossy();
        let _ = self.mpv.set_bool("pause", false);
        if let Err(e) = self.mpv.command(&["loadfile", &p, "replace"]) {
            self.state.error = Some(e);
        }
        self.force_redraw = true;
    }

    pub fn stop(&mut self) {
        let _ = self.mpv.command(&["stop"]);
        self.state.path = None;
        self.state.loaded = false;
        self.state.tracks.clear();
        self.state.chapters.clear();
        self.state.video_size = None;
    }

    pub fn is_active(&self) -> bool {
        self.state.path.is_some()
    }

    pub fn toggle_pause(&mut self) {
        if self.state.eof {
            // Restart from the beginning when finished.
            let _ = self.mpv.command(&["seek", "0", "absolute"]);
            let _ = self.mpv.set_bool("pause", false);
            return;
        }
        let _ = self.mpv.set_bool("pause", !self.state.paused);
    }

    pub fn set_pause(&mut self, paused: bool) {
        let _ = self.mpv.set_bool("pause", paused);
    }

    pub fn seek_relative(&mut self, secs: f64) {
        let _ = self.mpv.command(&["seek", &format!("{secs}"), "relative", "exact"]);
    }

    pub fn seek_absolute(&mut self, secs: f64, precise: bool) {
        let secs = secs.clamp(0.0, self.state.duration.max(0.0));
        let mode = if precise { "absolute+exact" } else { "absolute+keyframes" };
        let s = format!("{secs}");
        if precise {
            let _ = self.mpv.command(&["seek", &s, mode]);
        } else {
            let _ = self.mpv.command_async(&["seek", &s, mode]);
        }
        self.state.time_pos = secs;
    }

    pub fn frame_step(&mut self, forward: bool) {
        let _ = self.mpv.command(&[if forward { "frame-step" } else { "frame-back-step" }]);
    }

    pub fn set_volume(&mut self, v: f64) {
        let v = v.clamp(0.0, 200.0);
        self.state.volume = v;
        let _ = self.mpv.set_f64("volume", v);
        if self.state.muted && v > 0.0 {
            self.set_mute(false);
        }
    }

    pub fn set_mute(&mut self, m: bool) {
        self.state.muted = m;
        let _ = self.mpv.set_bool("mute", m);
    }

    pub fn set_speed(&mut self, s: f64) {
        let s = (s.clamp(0.1, 4.0) * 100.0).round() / 100.0;
        self.state.speed = s;
        let _ = self.mpv.set_f64("speed", s);
    }

    pub fn select_track(&mut self, kind: TrackType, id: Option<i64>) {
        let prop = match kind {
            TrackType::Video => "vid",
            TrackType::Audio => "aid",
            TrackType::Sub => "sid",
        };
        let _ = match id {
            Some(id) => self.mpv.set_i64(prop, id),
            None => self.mpv.set_string(prop, "no"),
        };
    }

    pub fn cycle_track(&mut self, kind: TrackType) {
        let prop = match kind {
            TrackType::Video => "vid",
            TrackType::Audio => "aid",
            TrackType::Sub => "sid",
        };
        let _ = self.mpv.command(&["cycle", prop]);
    }

    pub fn add_subtitle(&mut self, path: &Path) -> Result<(), String> {
        self.mpv.command(&["sub-add", &path.to_string_lossy(), "select"])
    }

    pub fn set_audio_delay(&mut self, d: f64) {
        let d = (d * 1000.0).round() / 1000.0;
        self.state.audio_delay = d;
        let _ = self.mpv.set_f64("audio-delay", d);
    }

    pub fn set_sub_delay(&mut self, d: f64) {
        let d = (d * 1000.0).round() / 1000.0;
        self.state.sub_delay = d;
        let _ = self.mpv.set_f64("sub-delay", d);
    }

    pub fn set_chapter(&mut self, idx: i64) {
        let _ = self.mpv.set_i64("chapter", idx);
    }

    pub fn apply_adjustments(&mut self) {
        let a = self.adjustments;
        let on = a.enabled;
        let v = |x: i64| if on { x } else { 0 };
        let _ = self.mpv.set_i64("brightness", v(a.brightness));
        let _ = self.mpv.set_i64("contrast", v(a.contrast));
        let _ = self.mpv.set_i64("saturation", v(a.saturation));
        let _ = self.mpv.set_i64("hue", v(a.hue));
        let _ = self.mpv.set_i64("gamma", v(a.gamma));
        self.force_redraw = true;
    }

    pub fn set_aspect(&mut self, a: Aspect) {
        self.aspect = a;
        let _ = self.mpv.set_string("video-aspect-override", a.mpv_value());
        let _ = self.mpv.set_bool("keepaspect", a != Aspect::Stretch);
        self.force_redraw = true;
    }

    pub fn set_fill(&mut self, fill: bool) {
        self.fill = fill;
        let _ = self.mpv.set_f64("panscan", if fill { 1.0 } else { 0.0 });
        self.force_redraw = true;
    }

    pub fn set_normalize(&mut self, on: bool) {
        self.normalize = on;
        let af = if on { "lavfi=[dynaudnorm=f=250:g=31:p=0.5:m=10]" } else { "" };
        let _ = self.mpv.set_string("af", af);
    }

    pub fn set_hwdec(&mut self, on: bool) {
        let _ = self.mpv.set_string("hwdec", if on { "auto-safe" } else { "no" });
    }

    pub fn screenshot(&mut self, with_subs: bool) -> Result<(), String> {
        self.mpv.command(&["screenshot", if with_subs { "subtitles" } else { "video" }])
    }

    /// Apply settings that can change at runtime.
    pub fn apply_settings(&mut self, s: &Settings) {
        let _ = self.mpv.set_string("sub-auto", if s.sub_auto_load { "fuzzy" } else { "no" });
        let _ = self.mpv.set_f64("sub-scale", s.sub_scale);
        let _ = self.mpv.set_string("alang", s.audio_langs.trim());
        let _ = self.mpv.set_string("slang", s.sub_langs.trim());
        let _ = self.mpv.set_string("screenshot-directory", &s.screenshot_dir().to_string_lossy());
        let _ = self.mpv.set_string("screenshot-format", &s.screenshot_format);
        self.set_hwdec(s.hwdec);
    }

    // ----- Info -----------------------------------------------------------

    /// Technical details of the current file for the properties dialog.
    pub fn file_info(&self) -> Vec<(String, String)> {
        let m = &self.mpv;
        let mut out = Vec::new();
        let mut push = |k: &str, v: Option<String>| {
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                out.push((k.to_string(), v));
            }
        };
        push("Container", m.get_string("file-format"));
        push("Duration", m.get_f64("duration").map(crate::media::format_time));
        push("Video codec", m.get_string("video-format").map(|s| s.to_uppercase()));
        push("Video decoder", m.get_string("video-codec"));
        if let (Some(w), Some(h)) = (m.get_i64("width"), m.get_i64("height")) {
            push("Resolution", Some(format!("{w} x {h}")));
        }
        push("Frame rate", m.get_f64("container-fps").map(|f| format!("{f:.3} fps")));
        push("Pixel format", m.get_string("video-params/pixelformat"));
        push("Color", m.get_string("video-params/colormatrix").map(|c| {
            let prim = m.get_string("video-params/primaries").unwrap_or_default();
            let gamma = m.get_string("video-params/gamma").unwrap_or_default();
            format!("{c} / {prim} / {gamma}")
        }));
        push("HDR", m.get_f64("video-params/max-cll").filter(|v| *v > 0.0).map(|v| format!("MaxCLL {v:.0} nits")));
        push("Hardware decoding", m.get_string("hwdec-current").map(|s| if s == "no" { "Off".into() } else { s }));
        push("Video bitrate", m.get_f64("video-bitrate").map(|b| format!("{:.0} kbps", b / 1000.0)));
        push("Audio codec", m.get_string("audio-codec-name").map(|s| s.to_uppercase()));
        push("Audio", m.get_string("audio-params/hr-channels").map(|c| {
            let rate = m.get_i64("audio-params/samplerate").unwrap_or(0);
            format!("{c}, {:.1} kHz", rate as f64 / 1000.0)
        }));
        push("Audio bitrate", m.get_f64("audio-bitrate").map(|b| format!("{:.0} kbps", b / 1000.0)));
        out
    }

    // ----- Event pump ---------------------------------------------------------

    pub fn pump(&mut self) -> Vec<Notice> {
        let mut notices = Vec::new();
        while let Some(ev) = self.mpv.poll_event() {
            match ev {
                Event::FileLoaded => {
                    self.state.loaded = true;
                    self.state.eof = false;
                    self.force_redraw = true;
                    notices.push(Notice::FileLoaded);
                }
                Event::EndFile { reason, error } => {
                    if reason == mpv::END_FILE_REASON_ERROR {
                        let msg = mpv::error_string(self.mpv.api(), error);
                        self.state.error = Some(msg.clone());
                        notices.push(Notice::LoadError(msg));
                    }
                }
                Event::PlaybackRestart => {
                    self.force_redraw = true;
                    notices.push(Notice::Seeked);
                }
                Event::VideoReconfig => self.force_redraw = true,
                Event::PropertyChange { name, value, .. } => self.on_property(&name, value, &mut notices),
                _ => {}
            }
        }
        notices
    }

    fn on_property(&mut self, name: &str, v: Value, notices: &mut Vec<Notice>) {
        let f = || v.as_f64();
        let b = || v.as_bool().unwrap_or(false);
        let s = &mut self.state;
        match name {
            "time-pos" => s.time_pos = f().unwrap_or(0.0),
            "duration" => s.duration = f().unwrap_or(0.0),
            "pause" => {
                s.paused = b();
                notices.push(Notice::PauseChanged);
            }
            "volume" => s.volume = f().unwrap_or(s.volume),
            "mute" => s.muted = b(),
            "speed" => s.speed = f().unwrap_or(1.0),
            "eof-reached" => {
                let eof = b();
                if eof && !s.eof && s.loaded {
                    notices.push(Notice::EndOfFile);
                }
                s.eof = eof;
            }
            "paused-for-cache" => s.buffering = b(),
            "track-list" => s.tracks = parse_tracks(&v),
            "chapter-list" => s.chapters = parse_chapters(&v),
            "chapter" => s.chapter = v.as_i64().unwrap_or(-1),
            "dwidth" | "dheight" => {
                let w = self.mpv.get_i64("dwidth");
                let h = self.mpv.get_i64("dheight");
                s.video_size = match (w, h) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
                    _ => None,
                };
            }
            "audio-delay" => s.audio_delay = f().unwrap_or(0.0),
            "sub-delay" => s.sub_delay = f().unwrap_or(0.0),
            "media-title" => s.media_title = v.as_str().unwrap_or_default().to_string(),
            _ => {}
        }
    }

    // ----- Rendering ------------------------------------------------------

    /// Render the current video frame into a texture of `size` pixels and
    /// return its egui id. Call from `App::ui` (GL context is current).
    pub fn render(&mut self, gl: &glow::Context, frame: &mut eframe::Frame, size: [i32; 2]) -> Option<egui::TextureId> {
        let render = self.render.as_ref()?;
        let size = [size[0].clamp(1, 16384), size[1].clamp(1, 16384)];
        unsafe {
            if self.target.is_none() {
                let texture = gl.create_texture().ok()?;
                let fbo = gl.create_framebuffer().ok()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.bind_texture(glow::TEXTURE_2D, None);
                let tex_id = frame.register_native_glow_texture(texture);
                self.target = Some(GlTarget { fbo, texture, tex_id, size: [0, 0] });
            }
            let t = self.target.as_mut()?;
            let resized = t.size != size;
            if resized {
                gl.bind_texture(glow::TEXTURE_2D, Some(t.texture));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    size[0],
                    size[1],
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(t.texture),
                    0,
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                t.size = size;
            }
            let flags = render.update();
            if resized || self.force_redraw || flags & mpv::RENDER_UPDATE_FRAME != 0 {
                self.force_redraw = false;
                let fbo_id = t.fbo.0.get() as i32;
                prepare_gl_state(gl, size);
                let t0 = std::time::Instant::now();
                if let Err(e) = render.render_gl(fbo_id, size[0], size[1], false) {
                    eprintln!("mpv render failed: {e}");
                }
                if std::env::var_os("BMPLAYER_DEBUG").is_some() {
                    eprintln!("render flags={flags} resized={resized} {:?} {:?}", size, t0.elapsed());
                }
                restore_gl_state(gl);
            }
            Some(t.tex_id)
        }
    }

    /// Free GL resources. Must be called with the GL context current.
    pub fn destroy_gl(&mut self, gl: Option<&glow::Context>) {
        self.render = None;
        if let (Some(gl), Some(t)) = (gl, self.target.take()) {
            unsafe { gl.delete_framebuffer(t.fbo) };
        }
    }
}

/// egui leaves scissoring, blending etc. enabled after painting; mpv expects
/// default state, otherwise parts of the video are clipped away.
unsafe fn prepare_gl_state(gl: &glow::Context, size: [i32; 2]) {
    unsafe {
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::STENCIL_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::FRAMEBUFFER_SRGB);
        gl.color_mask(true, true, true, true);
        gl.viewport(0, 0, size[0], size[1]);
        gl.use_program(None);
        gl.bind_vertex_array(None);
        gl.active_texture(glow::TEXTURE0);
    }
}

unsafe fn restore_gl_state(gl: &glow::Context) {
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.active_texture(glow::TEXTURE0);
        gl.use_program(None);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::STENCIL_TEST);
        gl.color_mask(true, true, true, true);
    }
}

fn parse_tracks(v: &Value) -> Vec<Track> {
    let Some(arr) = v.as_array() else { return Vec::new() };
    arr.iter()
        .filter_map(|t| {
            let kind = match t.get("type")?.as_str()? {
                "video" => TrackType::Video,
                "audio" => TrackType::Audio,
                "sub" => TrackType::Sub,
                _ => return None,
            };
            let s = |k: &str| t.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
            let b = |k: &str| t.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
            let i = |k: &str| t.get(k).and_then(|x| x.as_i64());
            Some(Track {
                id: i("id")?,
                kind,
                title: s("title"),
                lang: s("lang"),
                codec: s("codec"),
                selected: b("selected"),
                external: b("external"),
                forced: b("forced"),
                album_art: b("albumart"),
                channels: i("demux-channel-count"),
                width: i("demux-w"),
                height: i("demux-h"),
            })
        })
        .collect()
}

fn parse_chapters(v: &Value) -> Vec<Chapter> {
    let Some(arr) = v.as_array() else { return Vec::new() };
    arr.iter()
        .enumerate()
        .map(|(i, c)| Chapter {
            title: c
                .get("title")
                .and_then(|t| t.as_str())
                .filter(|t| !t.is_empty())
                .map(|t| t.to_string())
                .unwrap_or_else(|| format!("Chapter {}", i + 1)),
            time: c.get("time").and_then(|t| t.as_f64()).unwrap_or(0.0),
        })
        .collect()
}
