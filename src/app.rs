//! Application state, file navigation, keyboard shortcuts and top-level layout.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use egui::{Color32, CursorIcon, Key, Modifiers, Pos2, Rect, Sense, Vec2};
use egui_phosphor::regular as icon;

use crate::gallery::{self, Gallery};
use crate::imageview::{ImageView, ZoomState};
use crate::media::{self, Kind};
use crate::media_keys::MediaKeys;
use crate::player::{Aspect, Notice, Player, TrackType};
use crate::settings::Settings;
use crate::thumbs::{Previewer, Thumbnailer};
use crate::ui_util::{self, TEXT_DIM};

pub const CONTROLS_H: f32 = 104.0;
const HIDE_AFTER: Duration = Duration::from_millis(2500);

pub struct App {
    pub(crate) settings: Settings,
    saved_settings: Settings,
    settings_changed_at: Option<Instant>,
    pub(crate) player: Option<Player>,
    pub(crate) mpv_error: Option<String>,
    pub(crate) images: ImageView,
    pub(crate) mpv_zoom: ZoomState,
    pub(crate) thumbs: Thumbnailer,
    pub(crate) previewer: Previewer,
    pub(crate) gallery: Gallery,
    pub(crate) current: Option<(PathBuf, Kind)>,
    pub(crate) playlist: Vec<PathBuf>,
    pub(crate) osd: Option<(String, Instant)>,
    pub(crate) fullscreen: bool,
    last_activity: Instant,
    last_pointer: Option<Pos2>,
    pub(crate) show_adjust: bool,
    pub(crate) show_props: bool,
    pub(crate) show_settings: bool,
    pub(crate) show_help: bool,
    pub(crate) seek_drag: Option<f64>,
    pub(crate) settings_msg: Option<String>,
    pub(crate) controls_rect: Rect,
    ipc: Option<Receiver<Vec<PathBuf>>>,
    media_keys: Option<MediaKeys>,
    pending_open: Vec<PathBuf>,
    initialized: bool,
    pub(crate) install_offer: Option<crate::install::Offer>,
    pub(crate) install_opts: crate::install::Options,
    pub(crate) install_error: Option<String>,
    pub(crate) confirm_uninstall: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Vec<PathBuf>, ipc: Option<Receiver<Vec<PathBuf>>>) -> Self {
        let ctx = cc.egui_ctx.clone();
        ui_util::setup_style(&ctx);
        let settings = Settings::load();

        let (player, mpv_error) = match Player::new(&settings) {
            Ok(mut p) => {
                // mpv's full shader pipeline is unreliable on software OpenGL
                // (VMs without GPU drivers); use its simple path there.
                if let Some(gl) = &cc.gl {
                    use eframe::glow::HasContext;
                    let renderer = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) }.to_lowercase();
                    if ["llvmpipe", "softpipe", "swiftshader", "basic render", "gdi generic"].iter().any(|s| renderer.contains(s)) {
                        let _ = p.mpv.set_string("gpu-dumb-mode", "yes");
                    }
                }
                let c1 = ctx.clone();
                let c2 = ctx.clone();
                p.set_wakeup(move || c1.request_repaint());
                match cc.get_proc_address.clone() {
                    Some(gpa) => match p.init_gl(gpa, move || c2.request_repaint()) {
                        Ok(()) => (Some(p), None),
                        Err(e) => (None, Some(e)),
                    },
                    None => (None, Some("OpenGL is not available".into())),
                }
            }
            Err(e) => (None, Some(e)),
        };
        if let Some(e) = &mpv_error {
            eprintln!("{e}");
        }

        let install_offer = match crate::install::offer() {
            Some(crate::install::Offer::Install) if settings.never_offer_install => None,
            Some(crate::install::Offer::Update(_)) if settings.skip_update_build == crate::install::BUILD_TIME => None,
            o => o,
        };
        let workers = std::thread::available_parallelism().map(|n| n.get() / 2).unwrap_or(2).clamp(2, 4);
        App {
            saved_settings: settings.clone(),
            settings,
            settings_changed_at: None,
            player,
            mpv_error,
            images: ImageView::default(),
            mpv_zoom: ZoomState::default(),
            thumbs: Thumbnailer::new(ctx.clone(), workers),
            previewer: Previewer::new(ctx.clone()),
            gallery: Gallery::default(),
            current: None,
            playlist: Vec::new(),
            osd: None,
            fullscreen: false,
            last_activity: Instant::now(),
            last_pointer: None,
            show_adjust: false,
            show_props: false,
            show_settings: false,
            show_help: false,
            seek_drag: None,
            settings_msg: None,
            controls_rect: Rect::NOTHING,
            ipc,
            media_keys: None,
            pending_open: paths,
            initialized: false,
            install_offer,
            install_opts: Default::default(),
            install_error: None,
            confirm_uninstall: false,
        }
    }

    // ----- Opening & navigation ---------------------------------------------

    pub(crate) fn osd(&mut self, text: impl Into<String>) {
        self.osd = Some((text.into(), Instant::now()));
    }

    pub(crate) fn open_path(&mut self, ctx: &egui::Context, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if path.is_dir() {
            self.gallery.show_dir(&path, None);
            return;
        }
        if media::is_subtitle(&path) {
            if let (Some(p), Some((_, Kind::Video))) = (self.player.as_mut(), &self.current) {
                match p.add_subtitle(&path) {
                    Ok(()) => self.osd(format!("Subtitle loaded: {}", file_name(&path))),
                    Err(e) => self.osd(format!("Cannot load subtitle: {e}")),
                }
            } else {
                self.osd("Open a video first to add subtitles");
            }
            return;
        }
        let Some(kind) = media::kind_of(&path) else {
            // Unknown extension: let mpv try it.
            self.open_file(ctx, &path, Kind::Video);
            return;
        };
        self.open_file(ctx, &path, kind);
    }

    pub(crate) fn open_file(&mut self, ctx: &egui::Context, path: &Path, kind: Kind) {
        if kind.uses_mpv() && self.player.is_none() {
            let err = self.mpv_error.clone().unwrap_or_default();
            self.osd(format!("Playback unavailable: {err}"));
            return;
        }
        let dir_changed = self.current.as_ref().and_then(|(p, _)| p.parent()) != path.parent();
        self.current = Some((path.to_path_buf(), kind));
        if dir_changed || !self.playlist.iter().any(|p| p == path) {
            self.rebuild_playlist();
        }
        self.gallery.close();
        self.previewer.reset();
        match kind {
            Kind::Image => {
                if let Some(p) = self.player.as_mut() {
                    p.stop();
                }
                self.images.open(path);
                self.prefetch_neighbours();
            }
            _ => {
                self.images.close();
                self.mpv_zoom.reset();
                if let Some(p) = self.player.as_mut() {
                    p.load(path);
                }
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - BMPlayer", file_name(path))));
        if let Some(mk) = self.media_keys.as_mut() {
            mk.set_metadata(&file_name(path), None);
            mk.set_state(kind.uses_mpv(), kind.uses_mpv(), 0.0, true);
        }
    }

    pub(crate) fn rebuild_playlist(&mut self) {
        let Some((path, kind)) = self.current.clone() else { return };
        let Some(dir) = path.parent() else { return };
        let filter = if self.settings.filter.accepts(kind) { self.settings.filter } else { media::Filter::All };
        self.playlist = media::list_dir(dir, filter, self.settings.sort, self.settings.sort_desc, false)
            .into_iter()
            .map(|e| e.path)
            .collect();
    }

    fn current_index(&self) -> Option<usize> {
        let (p, _) = self.current.as_ref()?;
        self.playlist.iter().position(|x| x == p)
    }

    pub(crate) fn has_neighbour(&self, delta: isize) -> bool {
        match self.current_index() {
            Some(i) => {
                let j = i as isize + delta;
                j >= 0 && (j as usize) < self.playlist.len()
            }
            None => false,
        }
    }

    pub(crate) fn navigate(&mut self, ctx: &egui::Context, delta: isize) {
        if self.current_index().is_none() {
            self.rebuild_playlist();
        }
        let Some(i) = self.current_index() else { return };
        let j = i as isize + delta;
        if j < 0 {
            self.osd("First file");
            return;
        }
        if j as usize >= self.playlist.len() {
            self.osd("Last file");
            return;
        }
        let p = self.playlist[j as usize].clone();
        let kind = media::kind_of(&p).unwrap_or(Kind::Video);
        self.open_file(ctx, &p, kind);
    }

    fn play_next_after_end(&mut self, ctx: &egui::Context) {
        let Some(i) = self.current_index() else { return };
        let next = self.playlist[i + 1..]
            .iter()
            .find(|p| matches!(media::kind_of(p), Some(Kind::Video | Kind::Audio)))
            .cloned();
        if let Some(p) = next {
            let kind = media::kind_of(&p).unwrap_or(Kind::Video);
            self.open_file(ctx, &p, kind);
        }
    }

    fn prefetch_neighbours(&mut self) {
        let Some(i) = self.current_index() else { return };
        for j in [i + 1, i.wrapping_sub(1)] {
            if let Some(p) = self.playlist.get(j) {
                if media::kind_of(p) == Some(Kind::Image) {
                    let p = p.clone();
                    self.images.prefetch(&p);
                }
            }
        }
    }

    pub(crate) fn open_file_dialog(&mut self, ctx: &egui::Context) {
        let mut exts: Vec<&str> = Vec::new();
        exts.extend(media::VIDEO_EXTS);
        exts.extend(media::AUDIO_EXTS);
        exts.extend(media::IMAGE_EXTS);
        exts.extend(media::MPV_IMAGE_EXTS);
        let mut dlg = rfd::FileDialog::new().add_filter("Media files", &exts).add_filter("All files", &["*"]);
        if let Some(dir) = self.current_dir() {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_path(ctx, &p);
        }
    }

    pub(crate) fn open_folder_dialog(&mut self, ctx: &egui::Context) {
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = self.current_dir() {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_folder() {
            self.open_path(ctx, &p);
        }
    }

    pub(crate) fn open_subtitle_dialog(&mut self, ctx: &egui::Context) {
        let mut dlg = rfd::FileDialog::new().add_filter("Subtitles", media::SUBTITLE_EXTS);
        if let Some(dir) = self.current_dir() {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_path(ctx, &p);
        }
    }

    fn current_dir(&self) -> Option<PathBuf> {
        self.current.as_ref().and_then(|(p, _)| p.parent().map(|d| d.to_path_buf())).or_else(|| self.gallery.dir.clone())
    }

    pub(crate) fn toggle_gallery(&mut self) {
        if self.gallery.open {
            self.gallery.close();
        } else if let Some((p, _)) = &self.current {
            let dir = p.parent().map(|d| d.to_path_buf());
            if let Some(d) = dir {
                let p = p.clone();
                self.gallery.show_dir(&d, Some(&p));
            }
        } else if let Some(d) = self.gallery.dir.clone() {
            self.gallery.show_dir(&d, None);
        } else if let Some(d) = std::env::current_dir().ok().or_else(dirs::video_dir).or_else(dirs::home_dir) {
            self.gallery.show_dir(&d, None);
        }
    }

    pub(crate) fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    pub(crate) fn current_kind(&self) -> Option<Kind> {
        self.current.as_ref().map(|(_, k)| *k)
    }

    pub(crate) fn is_av(&self) -> bool {
        matches!(self.current_kind(), Some(Kind::Video | Kind::Audio))
    }

    pub(crate) fn screenshot(&mut self, with_subs: bool) {
        if !self.is_av() {
            return;
        }
        let dir = self.settings.screenshot_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Some(p) = self.player.as_mut() {
            match p.screenshot(with_subs) {
                Ok(()) => self.osd(format!("Screenshot saved to {}", dir.display())),
                Err(e) => self.osd(format!("Screenshot failed: {e}")),
            }
        }
    }

    // ----- Event handling --------------------------------------------------

    fn handle_notices(&mut self, ctx: &egui::Context) {
        let Some(player) = self.player.as_mut() else { return };
        let notices = player.pump();
        for n in notices {
            match n {
                Notice::FileLoaded => {
                    let dur = self.player.as_ref().map(|p| p.state.duration).unwrap_or(0.0);
                    if let (Some(mk), Some((p, _))) = (self.media_keys.as_mut(), &self.current) {
                        mk.set_metadata(&file_name(p), Some(dur));
                    }
                }
                Notice::EndOfFile => {
                    if self.settings.autoplay_next && self.is_av() {
                        self.play_next_after_end(ctx);
                        return;
                    }
                }
                Notice::LoadError(e) => {
                    let name = self.current.as_ref().map(|(p, _)| file_name(p)).unwrap_or_default();
                    self.osd = Some((format!("Cannot play {name}: {e}"), Instant::now() + Duration::from_secs(3)));
                }
                Notice::PauseChanged | Notice::Seeked => {
                    if let (Some(mk), Some(p)) = (self.media_keys.as_mut(), self.player.as_ref()) {
                        mk.set_state(p.is_active(), !p.state.paused, p.state.time_pos, true);
                    }
                }
            }
            if self.player.is_none() {
                break;
            }
        }
    }

    fn handle_media_keys(&mut self, ctx: &egui::Context) {
        let events: Vec<_> = match self.media_keys.as_ref() {
            Some(mk) => mk.events.try_iter().collect(),
            None => return,
        };
        use souvlaki::{MediaControlEvent as E, SeekDirection};
        for ev in events {
            match ev {
                E::Play => self.with_player(|p| p.set_pause(false)),
                E::Pause => self.with_player(|p| p.set_pause(true)),
                E::Toggle => self.with_player(|p| p.toggle_pause()),
                E::Stop => self.with_player(|p| p.set_pause(true)),
                E::Next => self.navigate(ctx, 1),
                E::Previous => self.navigate(ctx, -1),
                E::Seek(d) => {
                    let s = if d == SeekDirection::Forward { 10.0 } else { -10.0 };
                    self.with_player(|p| p.seek_relative(s));
                }
                E::SeekBy(d, dur) => {
                    let s = dur.as_secs_f64() * if d == SeekDirection::Forward { 1.0 } else { -1.0 };
                    self.with_player(|p| p.seek_relative(s));
                }
                E::SetPosition(pos) => self.with_player(|p| p.seek_absolute(pos.0.as_secs_f64(), true)),
                E::SetVolume(v) => self.with_player(|p| p.set_volume(v * 100.0)),
                E::Raise => ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
                E::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
        }
        if let (Some(mk), Some(p)) = (self.media_keys.as_mut(), self.player.as_ref()) {
            mk.set_state(p.is_active(), !p.state.paused, p.state.time_pos, false);
        }
    }

    pub(crate) fn with_player(&mut self, f: impl FnOnce(&mut Player)) {
        if self.is_av() {
            if let Some(p) = self.player.as_mut() {
                f(p);
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Text fields and open menus get the keyboard (Esc closes menus).
        if ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let none = Modifiers::NONE;
        let shift = Modifiers::SHIFT;
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        // Global shortcuts that also work over the gallery.
        if pressed(none, Key::F1) {
            self.show_help = !self.show_help;
        }
        if pressed(cmd_shift, Key::O) {
            self.open_folder_dialog(ctx);
        }
        if pressed(cmd, Key::O) {
            self.open_file_dialog(ctx);
        }
        if pressed(cmd, Key::Comma) {
            self.show_settings = !self.show_settings;
        }
        if pressed(none, Key::F11) {
            self.set_fullscreen(ctx, !self.fullscreen);
        }
        if self.gallery.open {
            if pressed(none, Key::Tab) || pressed(none, Key::G) {
                self.gallery.close();
            }
            return;
        }
        if pressed(none, Key::Escape) {
            if self.show_help || self.show_props || self.show_adjust || self.show_settings {
                self.show_help = false;
                self.show_props = false;
                self.show_adjust = false;
                self.show_settings = false;
            } else if self.fullscreen {
                self.set_fullscreen(ctx, false);
            }
        }
        if pressed(none, Key::Tab) || pressed(none, Key::G) {
            self.toggle_gallery();
        }
        if pressed(none, Key::F) || pressed(none, Key::Enter) {
            self.set_fullscreen(ctx, !self.fullscreen);
        }
        if pressed(cmd, Key::I) {
            self.show_props = !self.show_props;
        }
        if pressed(cmd_shift, Key::V) {
            self.show_adjust = !self.show_adjust;
        }
        if pressed(shift, Key::PageUp) {
            self.with_player(|p| {
                let c = p.state.chapter;
                if c > 0 { p.set_chapter(c - 1) } else { p.seek_absolute(0.0, true) }
            });
        }
        if pressed(shift, Key::PageDown) {
            self.with_player(|p| {
                let c = p.state.chapter;
                if (c + 1) < p.state.chapters.len() as i64 {
                    p.set_chapter(c + 1)
                }
            });
        }
        if pressed(none, Key::PageUp) || pressed(none, Key::P) || pressed(none, Key::BrowserBack) {
            self.navigate(ctx, -1);
        }
        if pressed(none, Key::PageDown) || pressed(none, Key::N) || pressed(none, Key::BrowserForward) {
            self.navigate(ctx, 1);
        }
        if self.media_keys.is_none() {
            if pressed(none, Key::MediaTrackNext) {
                self.navigate(ctx, 1);
            }
            if pressed(none, Key::MediaTrackPrevious) {
                self.navigate(ctx, -1);
            }
            if pressed(none, Key::MediaPlayPause) {
                self.with_player(|p| p.toggle_pause());
            }
        }

        match self.current_kind() {
            Some(Kind::Image | Kind::MpvImage) => self.image_shortcuts(ctx),
            Some(Kind::Video | Kind::Audio) => self.video_shortcuts(ctx),
            None => {}
        }
    }

    fn image_shortcuts(&mut self, ctx: &egui::Context) {
        let none = Modifiers::NONE;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(none, Key::ArrowLeft) {
            self.navigate(ctx, -1);
        }
        let animated = self.images.is_animated();
        let space = pressed(none, Key::Space);
        if pressed(none, Key::ArrowRight) || (space && !animated) {
            self.navigate(ctx, 1);
        }
        if (space && animated) | pressed(none, Key::K) {
            self.images.toggle_animation();
        }
        let zoom_in = pressed(none, Key::Plus) || pressed(none, Key::Equals) || pressed(Modifiers::SHIFT, Key::Equals);
        let zoom_out = pressed(none, Key::Minus);
        if zoom_in || zoom_out {
            self.zoom_image(ctx, if zoom_in { 1.25 } else { 0.8 });
        }
        if pressed(none, Key::Num0) {
            self.zoom_state().reset();
        }
        if pressed(none, Key::Num1) {
            let ppp = ctx.pixels_per_point();
            self.zoom_state().set_actual_size(ppp);
        }
    }

    pub(crate) fn zoom_state(&mut self) -> &mut ZoomState {
        if self.current_kind() == Some(Kind::MpvImage) { &mut self.mpv_zoom } else { &mut self.images.zoom }
    }

    pub(crate) fn image_size(&self) -> Option<Vec2> {
        match self.current_kind() {
            Some(Kind::MpvImage) => {
                self.player.as_ref()?.state.video_size.map(|(w, h)| Vec2::new(w as f32, h as f32))
            }
            Some(Kind::Image) => self.images.image_size(),
            _ => None,
        }
    }

    pub(crate) fn zoom_image(&mut self, ctx: &egui::Context, factor: f32) {
        let Some(img) = self.image_size() else { return };
        let rect = self.media_rect(ctx);
        let ppp = ctx.pixels_per_point();
        let center = rect.center();
        self.zoom_state().zoom_at(factor, center, rect, img, ppp);
    }

    pub(crate) fn media_rect(&self, ctx: &egui::Context) -> Rect {
        let full = ctx.content_rect();
        if self.fullscreen { full } else { Rect::from_min_max(full.min, Pos2::new(full.max.x, full.max.y - CONTROLS_H)) }
    }

    fn video_shortcuts(&mut self, ctx: &egui::Context) {
        let none = Modifiers::NONE;
        let shift = Modifiers::SHIFT;
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let s = self.settings.clone();
        let Some(p) = self.player.as_mut() else { return };
        let mut osd: Option<String> = None;

        if pressed(none, Key::Space) || pressed(none, Key::K) {
            p.toggle_pause();
        }
        if pressed(cmd, Key::ArrowLeft) {
            p.seek_relative(-s.seek_back);
        }
        if pressed(cmd, Key::ArrowRight) {
            p.seek_relative(s.seek_forward);
        }
        if pressed(shift, Key::ArrowLeft) {
            p.seek_relative(-1.0);
        }
        if pressed(shift, Key::ArrowRight) {
            p.seek_relative(1.0);
        }
        if pressed(none, Key::ArrowLeft) || pressed(none, Key::J) {
            p.seek_relative(-s.seek_short);
        }
        if pressed(none, Key::ArrowRight) || pressed(none, Key::L) {
            p.seek_relative(s.seek_short);
        }
        if pressed(none, Key::Home) {
            p.seek_absolute(0.0, true);
        }
        let vol = |p: &mut Player, d: f64| {
            let v = (p.state.volume + d).clamp(0.0, 200.0);
            p.set_volume(v);
            format!("Volume {:.0}%", v)
        };
        if pressed(none, Key::ArrowUp) {
            osd = Some(vol(p, 5.0));
        }
        if pressed(none, Key::ArrowDown) {
            osd = Some(vol(p, -5.0));
        }
        if self.media_keys.is_none() {
            if pressed(none, Key::AudioVolumeUp) {
                osd = Some(vol(p, 5.0));
            }
            if pressed(none, Key::AudioVolumeDown) {
                osd = Some(vol(p, -5.0));
            }
        }
        if pressed(none, Key::M) {
            let m = !p.state.muted;
            p.set_mute(m);
            osd = Some(if m { "Muted".into() } else { "Unmuted".into() });
        }
        if pressed(none, Key::Period) {
            p.frame_step(true);
        }
        if pressed(none, Key::Comma) {
            p.frame_step(false);
        }
        if pressed(none, Key::CloseBracket) {
            let v = p.state.speed + 0.1;
            p.set_speed(v);
            osd = Some(format!("Speed {:.2}x", p.state.speed));
        }
        if pressed(none, Key::OpenBracket) {
            let v = p.state.speed - 0.1;
            p.set_speed(v);
            osd = Some(format!("Speed {:.2}x", p.state.speed));
        }
        if pressed(none, Key::Backspace) {
            p.set_speed(1.0);
            osd = Some("Speed 1.00x".into());
        }
        if pressed(none, Key::V) {
            p.cycle_track(TrackType::Sub);
        }
        if pressed(none, Key::B) {
            p.cycle_track(TrackType::Audio);
        }
        if pressed(shift, Key::Z) {
            let d = p.state.audio_delay - 0.1;
            p.set_audio_delay(d);
            osd = Some(format!("Audio delay {:+.0} ms", d * 1000.0));
        }
        if pressed(shift, Key::X) {
            let d = p.state.audio_delay + 0.1;
            p.set_audio_delay(d);
            osd = Some(format!("Audio delay {:+.0} ms", d * 1000.0));
        }
        if pressed(cmd_shift, Key::Z) {
            let f = !p.fill;
            p.set_fill(f);
            osd = Some(if f { "Fill (zoom): on".into() } else { "Fill (zoom): off".into() });
        }
        if pressed(none, Key::Z) {
            let d = p.state.sub_delay - 0.1;
            p.set_sub_delay(d);
            osd = Some(format!("Subtitle delay {:+.0} ms", d * 1000.0));
        }
        if pressed(none, Key::X) {
            let d = p.state.sub_delay + 0.1;
            p.set_sub_delay(d);
            osd = Some(format!("Subtitle delay {:+.0} ms", d * 1000.0));
        }
        if pressed(none, Key::A) {
            let i = Aspect::ALL.iter().position(|a| *a == p.aspect).unwrap_or(0);
            let next = Aspect::ALL[(i + 1) % Aspect::ALL.len()];
            p.set_aspect(next);
            osd = Some(format!("Aspect ratio: {}", next.label()));
        }
        let shot = if pressed(shift, Key::S) {
            Some(false)
        } else if pressed(none, Key::S) {
            Some(true)
        } else {
            None
        };
        if let Some(o) = osd {
            self.osd(o);
        }
        if let Some(with_subs) = shot {
            self.screenshot(with_subs);
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if dropped.is_empty() {
            return;
        }
        // Subtitles are added to the current video; the first media file is opened.
        let (subs, other): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|p| media::is_subtitle(p));
        if let Some(first) = other.first() {
            self.open_path(ctx, first);
        }
        for s in subs {
            self.open_path(ctx, &s);
        }
    }

    fn update_settings_persistence(&mut self) {
        if self.settings != self.saved_settings {
            let now = Instant::now();
            match self.settings_changed_at {
                None => self.settings_changed_at = Some(now),
                Some(t) if now.duration_since(t) > Duration::from_millis(800) => {
                    let mut s = self.settings.clone();
                    // Window geometry is written on exit only.
                    s.window_size = self.saved_settings.window_size;
                    s.maximized = self.saved_settings.maximized;
                    let playlist_affecting = s.filter != self.saved_settings.filter
                        || s.sort != self.saved_settings.sort
                        || s.sort_desc != self.saved_settings.sort_desc;
                    s.save();
                    self.saved_settings = self.settings.clone();
                    self.settings_changed_at = None;
                    if playlist_affecting {
                        self.rebuild_playlist();
                    }
                }
                _ => {}
            }
        }
    }

    // ----- Drawing -----------------------------------------------------------

    fn draw_media(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, rect: Rect) -> Option<egui::Response> {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        match self.current_kind() {
            None => {
                self.welcome(ui, rect);
                None
            }
            Some(Kind::Image) => {
                if let Some(e) = &self.images.error {
                    centered_message(ui, rect, icon::WARNING, &format!("Cannot open image: {e}"));
                    return Some(ui.interact(rect, ui.scope_id().with("media"), Sense::click()));
                }
                if self.images.is_loading() {
                    ui.put(Rect::from_center_size(rect.center(), Vec2::splat(32.0)), egui::Spinner::new().size(32.0));
                    return Some(ui.interact(rect, ui.scope_id().with("media"), Sense::click()));
                }
                self.images.ui(ui, rect)
            }
            Some(kind) => {
                let player = self.player.as_mut()?;
                let gl = frame.gl()?.clone();
                if kind == Kind::MpvImage {
                    let (w, h) = player.state.video_size?;
                    let tex = player.render(&gl, frame, [w as i32, h as i32])?;
                    let img = Vec2::new(w as f32, h as f32);
                    return Some(self.mpv_zoom.show(ui, rect, tex, img, egui::Id::unique("mpv-image")));
                }
                let has_video = player.state.has_video();
                if has_video {
                    let px = [(rect.width() * ppp).round() as i32, (rect.height() * ppp).round() as i32];
                    if let Some(tex) = player.render(&gl, frame, px) {
                        ui.painter().image(tex, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                } else if player.state.loaded {
                    let title = self.current.as_ref().map(|(p, _)| file_name(p)).unwrap_or_default();
                    let ic = if kind == Kind::Audio { icon::MUSIC_NOTE } else { icon::FILM_STRIP };
                    centered_message(ui, rect, ic, &title);
                } else if let Some(e) = &player.state.error {
                    centered_message(ui, rect, icon::WARNING, &format!("Cannot play this file: {e}"));
                }
                Some(ui.interact(rect, ui.scope_id().with("media"), Sense::click()))
            }
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Center)));
        child.add_space((rect.height() * 0.5 - 130.0).max(10.0));
        child.label(egui::RichText::new(icon::PLAY_CIRCLE).size(72.0).color(ui_util::ACCENT));
        child.add_space(4.0);
        child.label(egui::RichText::new("BMPlayer").size(26.0));
        child.add_space(14.0);
        if let Some(e) = &self.mpv_error {
            child.label(egui::RichText::new(format!("{} Video playback is unavailable", icon::WARNING)).color(Color32::from_rgb(255, 120, 100)));
            child.label(egui::RichText::new(e).small().color(TEXT_DIM));
            child.add_space(10.0);
        }
        let btn = |ui: &mut egui::Ui, text: String| ui.add_sized([220.0, 34.0], egui::Button::new(text));
        if btn(&mut child, format!("{}  Open file…", icon::FILE)).clicked() {
            self.open_file_dialog(&ctx);
        }
        if btn(&mut child, format!("{}  Open folder…", icon::FOLDER_OPEN)).clicked() {
            self.open_folder_dialog(&ctx);
        }
        if btn(&mut child, format!("{}  Browse current folder", icon::SQUARES_FOUR)).clicked() {
            self.toggle_gallery();
        }
        child.add_space(14.0);
        child.label(egui::RichText::new("or drop files and folders here · F1 shows all shortcuts").color(TEXT_DIM));
    }

    fn draw_osd(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some((text, at)) = self.osd.clone() else { return };
        let age = at.elapsed().as_secs_f32();
        let life = 1.8;
        if Instant::now() < at {
            ui.ctx().request_repaint_after(at - Instant::now());
        } else if age > life {
            self.osd = None;
            return;
        }
        let alpha = if Instant::now() < at { 1.0 } else { ((life - age) / 0.3).clamp(0.0, 1.0) };
        ui.ctx().request_repaint_after(Duration::from_millis(50));
        let p = ui.painter();
        let galley = p.layout(text, egui::FontId::proportional(16.0), Color32::WHITE, rect.width() - 80.0);
        let size = galley.size() + Vec2::new(28.0, 16.0);
        let r = Rect::from_min_size(Pos2::new(rect.left() + 24.0, rect.top() + 24.0), size);
        p.rect_filled(r, egui::CornerRadius::same(8), Color32::from_black_alpha((190.0 * alpha) as u8));
        p.galley(r.min + Vec2::new(14.0, 8.0), galley, Color32::WHITE.gamma_multiply(alpha));
    }

    fn controls_visible(&mut self, ctx: &egui::Context, media_rect: Rect) -> bool {
        let (moved, pos, any_down) = ctx.input(|i| {
            let pos = i.pointer.latest_pos();
            let keys = i.events.iter().any(|e| matches!(e, egui::Event::Key { .. }));
            (i.pointer.delta() != Vec2::ZERO || keys, pos, i.pointer.any_down())
        });
        if moved || any_down || pos != self.last_pointer {
            self.last_activity = Instant::now();
        }
        self.last_pointer = pos;
        if !self.fullscreen {
            return true;
        }
        let idle = self.last_activity.elapsed();
        let playing = self.player.as_ref().is_some_and(|p| !p.state.paused) && self.is_av();
        let over_controls = pos.is_some_and(|p| p.y > media_rect.bottom() - CONTROLS_H - 10.0);
        let visible = idle < HIDE_AFTER
            || !playing && !self.current_kind().is_some_and(|k| k.is_image())
            || over_controls
            || self.seek_drag.is_some()
            || egui::Popup::is_any_open(ctx)
            || self.gallery.open;
        if visible && idle < HIDE_AFTER {
            ctx.request_repaint_after(HIDE_AFTER - idle + Duration::from_millis(30));
        }
        visible
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.initialized {
            self.initialized = true;
            crate::platform::dark_title_bar(frame);
            if self.settings.media_keys {
                self.media_keys = MediaKeys::new(crate::platform::window_hwnd(frame), ctx.clone());
            }
            let paths = std::mem::take(&mut self.pending_open);
            if let Some(p) = paths.first() {
                self.open_path(&ctx, p);
            }
        }
        // Messages from other instances.
        let msgs: Vec<Vec<PathBuf>> = self.ipc.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for paths in msgs {
            if let Some(p) = paths.first() {
                self.open_path(&ctx, p);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        self.handle_notices(&ctx);
        self.handle_media_keys(&ctx);
        self.images.poll(&ctx);
        self.thumbs.poll(&ctx);
        self.previewer.poll(&ctx);
        self.handle_drops(&ctx);
        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen) {
            self.fullscreen = fs;
        }
        self.handle_shortcuts(&ctx);

        let full = ui.max_rect();
        ui.painter().rect_filled(full, egui::CornerRadius::ZERO, Color32::BLACK);
        let media_rect = self.media_rect(&ctx);
        let visible = self.controls_visible(&ctx, media_rect);

        let resp = self.draw_media(ui, frame, media_rect);
        if let Some(resp) = resp {
            self.media_interactions(&ctx, &resp);
        }
        if !visible && media_rect.contains(ctx.pointer_hover_pos().unwrap_or(Pos2::ZERO)) {
            ctx.set_cursor_icon(CursorIcon::None);
        }
        // Hint while dragging files over the window.
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect_filled(full, egui::CornerRadius::ZERO, Color32::from_black_alpha(160));
            ui.painter().text(full.center(), egui::Align2::CENTER_CENTER, format!("{}  Drop to open", icon::DOWNLOAD_SIMPLE), egui::FontId::proportional(24.0), Color32::WHITE);
        }

        let controls_rect = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - CONTROLS_H), full.max);
        self.controls_rect = controls_rect;
        if visible {
            self.controls_ui(ui, controls_rect);
        }
        self.draw_osd(ui, media_rect);
        self.dialogs(&ctx);

        let current = self.current.as_ref().map(|(p, _)| p.clone());
        if let Some(action) = self.gallery.ui(&ctx, &mut self.settings, &mut self.thumbs, current.as_deref()) {
            match action {
                gallery::Action::Open(p) => self.open_path(&ctx, &p),
                gallery::Action::OpenFolderDialog => self.open_folder_dialog(&ctx),
                gallery::Action::Close => {}
            }
        }

        // Remember window geometry for the next start.
        ctx.input(|i| {
            let vp = i.viewport();
            if vp.fullscreen != Some(true) {
                if let Some(m) = vp.maximized {
                    self.settings.maximized = m;
                }
                if vp.maximized != Some(true) {
                    if let Some(r) = vp.inner_rect {
                        self.settings.window_size = Some([r.width(), r.height()]);
                    }
                }
            }
        });
        self.update_settings_persistence();
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(p) = self.player.as_mut() {
            self.settings.volume = p.state.volume;
            self.settings.muted = p.state.muted;
            p.destroy_gl(gl);
        }
        self.settings.save();
        self.player = None;
        // Files opened through the file dialogs this session were added to the Jump List.
        crate::platform::forget_recent();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }
}

impl App {
    fn media_interactions(&mut self, ctx: &egui::Context, resp: &egui::Response) {
        let kind = self.current_kind();
        if resp.double_clicked() {
            self.set_fullscreen(ctx, !self.fullscreen);
            // Undo the pause toggle from the first click of the double-click.
            if self.is_av() {
                self.with_player(|p| p.toggle_pause());
            }
            return;
        }
        if resp.clicked() && self.is_av() {
            self.with_player(|p| p.toggle_pause());
        }
        if resp.secondary_clicked() {
            self.toggle_gallery();
        }
        if resp.hovered() && matches!(kind, Some(Kind::Video | Kind::Audio)) {
            let lines = ui_util::wheel_lines(ctx);
            if lines != 0.0 {
                let mut msg = None;
                self.with_player(|p| {
                    let v = (p.state.volume + lines as f64 * 5.0).clamp(0.0, 200.0);
                    p.set_volume(v.round());
                    msg = Some(format!("Volume {:.0}%", v.round()));
                });
                if let Some(m) = msg {
                    self.osd(m);
                }
            }
        }
    }
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

pub fn centered_message(ui: &mut egui::Ui, rect: Rect, ic: &str, text: &str) {
    let p = ui.painter();
    crate::ui_util::paint_icon(p, rect.center() - Vec2::new(0.0, 24.0), ic, 56.0, TEXT_DIM);
    let galley = p.layout(text.to_string(), egui::FontId::proportional(15.0), TEXT_DIM, rect.width() - 60.0);
    p.galley(Pos2::new(rect.center().x - galley.size().x * 0.5, rect.center().y + 16.0), galley, TEXT_DIM);
}
