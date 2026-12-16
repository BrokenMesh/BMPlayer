//! Native image viewing: background decoding, animation, zoom and pan.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{ColorImage, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2};
use image::AnimationDecoder;

const MAX_SIDE: u32 = 8192;
const MAX_ANIM_BYTES: usize = 768 * 1024 * 1024;

pub struct Decoded {
    pub frames: Vec<(ColorImage, Duration)>,
    pub size: [usize; 2],
    pub original_size: (u32, u32),
    pub format: String,
}

fn to_color_image(img: image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

fn limit(img: image::DynamicImage) -> image::DynamicImage {
    if img.width() > MAX_SIDE || img.height() > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        img
    }
}

fn collect_anim(frames: image::Frames) -> Result<Vec<(ColorImage, Duration)>, String> {
    let mut out = Vec::new();
    let mut bytes = 0usize;
    for f in frames {
        let f = f.map_err(|e| e.to_string())?;
        let (n, d) = f.delay().numer_denom_ms();
        let ms = if d == 0 { 100 } else { n / d };
        let ms = if ms < 20 { 100 } else { ms }; // browsers treat tiny delays as 100ms
        let buf = f.into_buffer();
        bytes += buf.as_raw().len();
        out.push((to_color_image(buf), Duration::from_millis(ms as u64)));
        if bytes > MAX_ANIM_BYTES {
            break;
        }
    }
    if out.is_empty() {
        return Err("no frames".into());
    }
    Ok(out)
}

pub fn decode(path: &Path) -> Result<Decoded, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let open = || File::open(path).map(BufReader::new).map_err(|e| e.to_string());

    // Animated formats.
    let anim: Option<Vec<(ColorImage, Duration)>> = match ext.as_str() {
        "gif" => {
            let dec = image::codecs::gif::GifDecoder::new(open()?).map_err(|e| e.to_string())?;
            let frames = collect_anim(dec.into_frames())?;
            (frames.len() > 1).then_some(frames)
        }
        "webp" => {
            let dec = image::codecs::webp::WebPDecoder::new(open()?).map_err(|e| e.to_string())?;
            if dec.has_animation() { Some(collect_anim(dec.into_frames())?) } else { None }
        }
        "png" | "apng" => {
            let dec = image::codecs::png::PngDecoder::new(open()?).map_err(|e| e.to_string())?;
            if dec.is_apng().unwrap_or(false) {
                Some(collect_anim(dec.apng().map_err(|e| e.to_string())?.into_frames())?)
            } else {
                None
            }
        }
        _ => None,
    };
    let format = ext.to_uppercase();
    if let Some(frames) = anim {
        let size = frames[0].0.resolution();
        return Ok(Decoded { size, original_size: (size[0] as u32, size[1] as u32), frames, format });
    }
    let img = crate::thumbs::decode_image(path)?;
    let original_size = (img.width(), img.height());
    let img = limit(img).to_rgba8();
    let ci = to_color_image(img);
    Ok(Decoded { size: ci.resolution(), original_size, frames: vec![(ci, Duration::ZERO)], format })
}

/// Zoom and pan state shared by native images and mpv-rendered stills.
#[derive(Debug, Clone, Copy, Default)]
pub struct ZoomState {
    /// Image pixels to screen points. `None` = fit to window.
    pub scale: Option<f32>,
    pub pan: Vec2,
}

impl ZoomState {
    pub fn reset(&mut self) {
        *self = ZoomState::default();
    }

    fn fit_scale(avail: Vec2, img: Vec2, ppp: f32) -> f32 {
        // Shrink to fit, never enlarge beyond 1:1 physical pixels.
        let fit = (avail.x / img.x).min(avail.y / img.y);
        fit.min(1.0 / ppp)
    }

    pub fn current_scale(&self, avail: Vec2, img: Vec2, ppp: f32) -> f32 {
        self.scale.unwrap_or_else(|| Self::fit_scale(avail, img, ppp))
    }

    /// Zoom by `factor` keeping `anchor` (screen position) fixed.
    pub fn zoom_at(&mut self, factor: f32, anchor: Pos2, rect: Rect, img: Vec2, ppp: f32) {
        let old = self.current_scale(rect.size(), img, ppp);
        let new = (old * factor).clamp(0.02, 50.0);
        let center = rect.center() + self.pan;
        let rel = anchor - center;
        self.pan += rel - rel * (new / old);
        self.scale = Some(new);
    }

    pub fn set_actual_size(&mut self, ppp: f32) {
        self.scale = Some(1.0 / ppp);
        self.pan = Vec2::ZERO;
    }

    pub fn percent(&self, avail: Vec2, img: Vec2, ppp: f32) -> f32 {
        self.current_scale(avail, img, ppp) * ppp * 100.0
    }

    /// Interact with and paint a zoomable texture.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: Rect, tex: egui::TextureId, img: Vec2, id: egui::Id) -> egui::Response {
        let ppp = ui.ctx().pixels_per_point();
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        if resp.dragged() && self.scale.is_some() {
            self.pan += resp.drag_delta();
        }
        if resp.hovered() {
            let lines = crate::ui_util::wheel_lines(ui.ctx());
            let mut factor = ui.input(|i| i.zoom_delta());
            if lines != 0.0 {
                factor = 1.2f32.powf(lines);
            }
            if (factor - 1.0).abs() > 1e-4 {
                if let Some(p) = resp.hover_pos() {
                    self.zoom_at(factor, p, rect, img, ppp);
                }
            }
        }
        let scale = self.current_scale(rect.size(), img, ppp);
        let size = img * scale;
        if self.scale.is_none() {
            self.pan = Vec2::ZERO;
        } else {
            // Keep the image from being dragged completely out of view.
            let max = ((size - rect.size()) * 0.5).max(Vec2::ZERO) + rect.size() * 0.25;
            self.pan = self.pan.clamp(-max, max);
        }
        let center = rect.center() + self.pan;
        let mut r = Rect::from_center_size(center, size);
        // Snap to physical pixels for crisp 1:1 display.
        r.min = Pos2::new((r.min.x * ppp).round() / ppp, (r.min.y * ppp).round() / ppp);
        r.max = r.min + size;
        ui.painter().with_clip_rect(rect).image(tex, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
        resp
    }
}

struct Loaded {
    textures: Vec<(TextureHandle, Duration)>,
    size: [usize; 2],
    original_size: (u32, u32),
    format: String,
}

pub struct ImageView {
    pub path: Option<PathBuf>,
    current: Option<Loaded>,
    pending: HashMap<PathBuf, Receiver<Result<Decoded, String>>>,
    cache: HashMap<PathBuf, (Loaded, u64)>,
    counter: u64,
    pub error: Option<String>,
    pub zoom: ZoomState,
    anim_start: Instant,
    paused_anim: Option<Duration>,
}

impl Default for ImageView {
    fn default() -> Self {
        ImageView {
            path: None,
            current: None,
            pending: HashMap::new(),
            cache: HashMap::new(),
            counter: 0,
            error: None,
            zoom: ZoomState::default(),
            anim_start: Instant::now(),
            paused_anim: None,
        }
    }
}

impl ImageView {
    pub fn open(&mut self, path: &Path) {
        if let Some(prev) = self.path.take() {
            if let Some(cur) = self.current.take() {
                self.counter += 1;
                self.cache.insert(prev, (cur, self.counter));
            }
        }
        self.path = Some(path.to_path_buf());
        self.error = None;
        self.zoom.reset();
        self.anim_start = Instant::now();
        self.paused_anim = None;
        if let Some((l, _)) = self.cache.remove(path) {
            self.current = Some(l);
        } else {
            self.start_decode(path);
        }
        self.trim_cache();
    }

    pub fn close(&mut self) {
        if let (Some(p), Some(cur)) = (self.path.take(), self.current.take()) {
            self.counter += 1;
            self.cache.insert(p, (cur, self.counter));
        }
        self.error = None;
        self.trim_cache();
    }

    /// Decode neighbours in the background so switching is instant.
    pub fn prefetch(&mut self, path: &Path) {
        if self.cache.contains_key(path) || self.pending.contains_key(path) || self.path.as_deref() == Some(path) {
            return;
        }
        if std::fs::metadata(path).map(|m| m.len() > 80 * 1024 * 1024).unwrap_or(true) {
            return;
        }
        self.start_decode(path);
    }

    fn start_decode(&mut self, path: &Path) {
        if self.pending.contains_key(path) {
            return;
        }
        let (tx, rx) = channel();
        let p = path.to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(decode(&p));
        });
        self.pending.insert(path.to_path_buf(), rx);
    }

    fn trim_cache(&mut self) {
        while self.cache.len() > 4 {
            let oldest = self.cache.iter().min_by_key(|(_, (_, c))| *c).map(|(p, _)| p.clone());
            if let Some(p) = oldest {
                self.cache.remove(&p);
            }
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        for (p, rx) in &self.pending {
            if let Ok(r) = rx.try_recv() {
                done.push((p.clone(), r));
            }
        }
        for (p, r) in done {
            self.pending.remove(&p);
            match r {
                Ok(d) => {
                    let textures = d
                        .frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (img, dur))| {
                            (ctx.load_texture(format!("img:{}:{i}", p.display()), img, TextureOptions::LINEAR), dur)
                        })
                        .collect();
                    let loaded = Loaded { textures, size: d.size, original_size: d.original_size, format: d.format };
                    if self.path.as_deref() == Some(p.as_path()) {
                        self.current = Some(loaded);
                        self.anim_start = Instant::now();
                    } else {
                        self.counter += 1;
                        self.cache.insert(p, (loaded, self.counter));
                        self.trim_cache();
                    }
                }
                Err(e) => {
                    if self.path.as_deref() == Some(p.as_path()) {
                        self.error = Some(e);
                    }
                }
            }
        }
    }

    pub fn is_loading(&self) -> bool {
        self.current.is_none() && self.error.is_none() && self.path.is_some()
    }

    pub fn is_animated(&self) -> bool {
        self.current.as_ref().is_some_and(|c| c.textures.len() > 1)
    }

    pub fn toggle_animation(&mut self) {
        self.paused_anim = match self.paused_anim {
            Some(e) => {
                self.anim_start = Instant::now() - e;
                None
            }
            None => Some(self.anim_start.elapsed()),
        };
    }

    pub fn info(&self) -> Option<(u32, u32, String, usize)> {
        self.current.as_ref().map(|c| (c.original_size.0, c.original_size.1, c.format.clone(), c.textures.len()))
    }

    pub fn image_size(&self) -> Option<Vec2> {
        self.current.as_ref().map(|c| Vec2::new(c.size[0] as f32, c.size[1] as f32))
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect) -> Option<egui::Response> {
        let cur = self.current.as_ref()?;
        let idx = if cur.textures.len() > 1 {
            let total: Duration = cur.textures.iter().map(|(_, d)| *d).sum();
            let total_ms = total.as_millis().max(1);
            let elapsed = self.paused_anim.unwrap_or_else(|| self.anim_start.elapsed());
            let mut t = elapsed.as_millis() % total_ms;
            let mut i = 0;
            for (k, (_, d)) in cur.textures.iter().enumerate() {
                let dm = d.as_millis();
                if t < dm {
                    i = k;
                    if self.paused_anim.is_none() {
                        ui.ctx().request_repaint_after(Duration::from_millis((dm - t) as u64));
                    }
                    break;
                }
                t -= dm;
            }
            i
        } else {
            0
        };
        let tex = cur.textures[idx].0.id();
        let size = Vec2::new(cur.size[0] as f32, cur.size[1] as f32);
        Some(self.zoom.show(ui, rect, tex, size, egui::Id::unique("image-view")))
    }
}
