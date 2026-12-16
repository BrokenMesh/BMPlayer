//! Background thumbnail generation (gallery) and timeline hover previews.
//!
//! Video frames are grabbed with headless mpv instances using the software
//! render API; images are decoded with the `image` crate. All work happens on
//! worker threads, results are turned into textures on the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use egui::{ColorImage, TextureHandle, TextureOptions};

use crate::media::Kind;
use crate::mpv::{self, Event, Mpv, RenderContext};

pub const THUMB_MAX: u32 = 400;

/// A headless mpv instance that renders single frames into CPU memory.
pub struct FrameGrabber {
    render: RenderContext,
    mpv: Mpv,
    loaded: Option<PathBuf>,
}

pub struct Grab {
    pub image: Option<ColorImage>,
    pub duration: Option<f64>,
    pub size: Option<(u32, u32)>,
}

impl FrameGrabber {
    pub fn new() -> Result<Self, String> {
        let mpv = Mpv::new(&[
            ("vo", "libmpv"),
            ("config", "no"),
            ("terminal", "no"),
            ("idle", "yes"),
            ("pause", "yes"),
            ("keep-open", "yes"),
            ("aid", "no"),
            ("sid", "no"),
            ("ao", "null"),
            ("audio", "no"),
            ("hwdec", "no"),
            ("osd-level", "0"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("cover-art-auto", "no"),
            ("hr-seek", "no"),
            ("cache", "no"),
            ("demuxer-readahead-secs", "0"),
            ("vd-lavc-fast", "yes"),
            ("vd-lavc-skiploopfilter", "all"),
            ("vd-lavc-threads", "2"),
            ("image-display-duration", "inf"),
            ("save-position-on-quit", "no"),
            ("resume-playback", "no"),
            ("scale", "bilinear"),
            ("dscale", "bilinear"),
            ("correct-downscaling", "no"),
            ("sigmoid-upscaling", "no"),
        ])?;
        let render = RenderContext::new_sw(&mpv)?;
        Ok(FrameGrabber { render, mpv, loaded: None })
    }

    fn wait_for<F: FnMut(&Event) -> Option<Result<(), String>>>(&self, timeout: Duration, mut f: F) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("timeout".into());
            }
            if let Some(ev) = self.mpv.wait_event(left.as_secs_f64().min(0.1)) {
                if let Some(r) = f(&ev) {
                    return r;
                }
            }
        }
    }

    /// Load `path` and grab a frame at `start` (mpv time syntax, e.g. "20%").
    pub fn grab(&mut self, path: &Path, start: Option<&str>, max_w: u32, max_h: u32) -> Result<Grab, String> {
        let _ = self.mpv.set_string("start", start.unwrap_or("none"));
        // Audio is only decoded for audio files (to learn their duration).
        let audio = crate::media::kind_of(path) == Some(crate::media::Kind::Audio);
        let _ = self.mpv.set_string("aid", if audio { "auto" } else { "no" });
        self.loaded = None;
        self.mpv.command(&["loadfile", &path.to_string_lossy(), "replace"])?;
        let mut loaded = false;
        self.wait_for(Duration::from_secs(8), |ev| match ev {
            Event::FileLoaded => {
                loaded = true;
                None
            }
            Event::PlaybackRestart if loaded => Some(Ok(())),
            Event::EndFile { reason, error } if *reason == mpv::END_FILE_REASON_ERROR => {
                Some(Err(format!("cannot open: {error}")))
            }
            _ => None,
        })?;
        self.loaded = Some(path.to_path_buf());
        let duration = self.mpv.get_f64("duration").filter(|d| *d > 0.0);
        let mut g = self.render_frame(max_w, max_h)?;
        g.duration = duration;
        Ok(g)
    }

    /// Seek in the already loaded file and grab a frame (fast, keyframe-accurate).
    pub fn seek_grab(&mut self, path: &Path, time: f64, max_w: u32, max_h: u32) -> Result<Grab, String> {
        if self.loaded.as_deref() != Some(path) {
            return self.grab(path, Some(&format!("{time}")), max_w, max_h);
        }
        self.mpv.command(&["seek", &format!("{time}"), "absolute+keyframes"])?;
        self.wait_for(Duration::from_secs(5), |ev| match ev {
            Event::PlaybackRestart => Some(Ok(())),
            Event::EndFile { .. } => Some(Err("ended".into())),
            _ => None,
        })?;
        self.render_frame(max_w, max_h)
    }

    fn render_frame(&mut self, max_w: u32, max_h: u32) -> Result<Grab, String> {
        let (Some(vw), Some(vh)) = (self.mpv.get_i64("dwidth"), self.mpv.get_i64("dheight")) else {
            return Ok(Grab { image: None, duration: None, size: None });
        };
        if vw <= 0 || vh <= 0 {
            return Ok(Grab { image: None, duration: None, size: None });
        }
        let scale = (max_w as f64 / vw as f64).min(max_h as f64 / vh as f64).min(1.0);
        let w = ((vw as f64 * scale).round() as i32).max(1);
        let h = ((vh as f64 * scale).round() as i32).max(1);
        let mut buf = vec![0u8; (w * h * 4) as usize];
        // Wait until mpv has a frame ready, then render it.
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if self.render.update() & mpv::RENDER_UPDATE_FRAME != 0 {
                break;
            }
            if Instant::now() > deadline {
                break; // render whatever is current
            }
            let _ = self.mpv.wait_event(0.01);
        }
        self.render.render_sw(w, h, &mut buf)?;
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &buf);
        Ok(Grab { image: Some(image), duration: None, size: Some((vw as u32, vh as u32)) })
    }
}

/// Decode an image file, applying EXIF orientation.
pub fn decode_image(path: &Path) -> Result<image::DynamicImage, String> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img)
}

fn image_thumb(path: &Path) -> Result<Grab, String> {
    let img = decode_image(path)?;
    let size = (img.width(), img.height());
    let t = img.thumbnail(THUMB_MAX, THUMB_MAX).to_rgba8();
    let image = ColorImage::from_rgba_unmultiplied([t.width() as usize, t.height() as usize], t.as_raw());
    Ok(Grab { image: Some(image), duration: None, size: Some(size) })
}

// ---------------------------------------------------------------------------

pub struct Thumb {
    pub texture: Option<TextureHandle>,
    pub duration: Option<f64>,
    pub size: Option<(u32, u32)>,
    last_used: u64,
}

enum Slot {
    Pending,
    Ready(Thumb),
}

struct Job {
    path: PathBuf,
    kind: Kind,
    requested: Instant,
}

#[derive(Default)]
struct Queue {
    jobs: HashMap<PathBuf, Job>,
    shutdown: bool,
}

enum Msg {
    Done(PathBuf, Result<Grab, String>),
    Dropped(PathBuf),
}

pub struct Thumbnailer {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    rx: Receiver<Msg>,
    cache: HashMap<PathBuf, Slot>,
    frame: u64,
    capacity: usize,
}

impl Thumbnailer {
    pub fn new(ctx: egui::Context, workers: usize) -> Self {
        let queue: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        for i in 0..workers.max(1) {
            let q = queue.clone();
            let tx: Sender<Msg> = tx.clone();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name(format!("thumb-{i}"))
                .spawn(move || worker(q, tx, ctx))
                .ok();
        }
        Thumbnailer { queue, rx, cache: HashMap::new(), frame: 0, capacity: 1500 }
    }

    /// Get the thumbnail for `path`, queueing it if needed.
    pub fn get(&mut self, path: &Path, kind: Kind) -> Option<&Thumb> {
        let frame = self.frame;
        match self.cache.get(path) {
            Some(Slot::Ready(_)) => {}
            Some(Slot::Pending) => {
                // Keep the job fresh so it is not dropped as stale.
                let (lock, _) = &*self.queue;
                if let Some(j) = lock.lock().unwrap().jobs.get_mut(path) {
                    j.requested = Instant::now();
                }
                return None;
            }
            None => {
                self.cache.insert(path.to_path_buf(), Slot::Pending);
                let (lock, cv) = &*self.queue;
                lock.lock().unwrap().jobs.insert(
                    path.to_path_buf(),
                    Job { path: path.to_path_buf(), kind, requested: Instant::now() },
                );
                cv.notify_one();
                return None;
            }
        }
        match self.cache.get_mut(path) {
            Some(Slot::Ready(t)) => {
                t.last_used = frame;
                Some(t)
            }
            _ => None,
        }
    }

    pub fn peek(&self, path: &Path) -> Option<&Thumb> {
        match self.cache.get(path) {
            Some(Slot::Ready(t)) => Some(t),
            _ => None,
        }
    }

    /// Process finished jobs; call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Dropped(p) => {
                    if matches!(self.cache.get(&p), Some(Slot::Pending)) {
                        self.cache.remove(&p);
                    }
                }
                Msg::Done(p, r) => {
                    let thumb = match r {
                        Ok(g) => Thumb {
                            texture: g.image.map(|img| {
                                ctx.load_texture(format!("thumb:{}", p.display()), img, TextureOptions::LINEAR)
                            }),
                            duration: g.duration,
                            size: g.size,
                            last_used: self.frame,
                        },
                        Err(_) => Thumb { texture: None, duration: None, size: None, last_used: self.frame },
                    };
                    self.cache.insert(p, Slot::Ready(thumb));
                }
            }
        }
        if self.cache.len() > self.capacity {
            let mut ready: Vec<(PathBuf, u64)> = self
                .cache
                .iter()
                .filter_map(|(p, s)| match s {
                    Slot::Ready(t) => Some((p.clone(), t.last_used)),
                    _ => None,
                })
                .collect();
            ready.sort_by_key(|(_, u)| *u);
            let excess = self.cache.len() - self.capacity;
            for (p, _) in ready.into_iter().take(excess) {
                self.cache.remove(&p);
            }
        }
    }
}

impl Drop for Thumbnailer {
    fn drop(&mut self) {
        let (lock, cv) = &*self.queue;
        lock.lock().unwrap().shutdown = true;
        cv.notify_all();
    }
}

fn worker(queue: Arc<(Mutex<Queue>, Condvar)>, tx: Sender<Msg>, ctx: egui::Context) {
    let mut grabber: Option<FrameGrabber> = None;
    let mut grabber_failed = false;
    loop {
        let job = {
            let (lock, cv) = &*queue;
            let mut q = lock.lock().unwrap();
            loop {
                if q.shutdown {
                    return;
                }
                // Drop jobs nobody asked for recently (scrolled out of view).
                let stale: Vec<PathBuf> = q
                    .jobs
                    .values()
                    .filter(|j| j.requested.elapsed() > Duration::from_millis(1500))
                    .map(|j| j.path.clone())
                    .collect();
                for p in stale {
                    q.jobs.remove(&p);
                    let _ = tx.send(Msg::Dropped(p));
                }
                // Most recently requested first.
                let next = q.jobs.values().max_by_key(|j| j.requested).map(|j| j.path.clone());
                if let Some(p) = next {
                    break q.jobs.remove(&p).unwrap();
                }
                q = cv.wait_timeout(q, Duration::from_millis(500)).unwrap().0;
            }
        };
        let result = match job.kind {
            Kind::Image => image_thumb(&job.path),
            Kind::Video | Kind::Audio | Kind::MpvImage => {
                if grabber.is_none() && !grabber_failed {
                    match FrameGrabber::new() {
                        Ok(g) => grabber = Some(g),
                        Err(e) => {
                            eprintln!("thumbnailer: {e}");
                            grabber_failed = true;
                        }
                    }
                }
                match grabber.as_mut() {
                    Some(g) => {
                        let start = if job.kind == Kind::Video { Some("20%") } else { None };
                        let r = g.grab(&job.path, start, THUMB_MAX, THUMB_MAX);
                        if r.is_err() {
                            // Recreate the instance after failures (e.g. timeouts).
                            grabber = None;
                        }
                        r
                    }
                    None => Err("mpv unavailable".into()),
                }
            }
        };
        let _ = tx.send(Msg::Done(job.path, result));
        ctx.request_repaint();
    }
}

// ---------------------------------------------------------------------------

/// Generates preview frames for the seek bar hover tooltip.
pub struct Previewer {
    req: Arc<(Mutex<Option<(PathBuf, f64)>>, Condvar)>,
    result: Arc<Mutex<Option<(PathBuf, f64, ColorImage)>>>,
    pub texture: Option<(PathBuf, f64, TextureHandle)>,
    last_req: Option<(PathBuf, f64)>,
}

pub const PREVIEW_W: u32 = 288;
pub const PREVIEW_H: u32 = 162;

impl Previewer {
    pub fn new(ctx: egui::Context) -> Self {
        let req: Arc<(Mutex<Option<(PathBuf, f64)>>, Condvar)> = Arc::default();
        let result: Arc<Mutex<Option<(PathBuf, f64, ColorImage)>>> = Arc::default();
        let (rq, rs) = (req.clone(), result.clone());
        std::thread::Builder::new()
            .name("preview".into())
            .spawn(move || {
                let mut grabber: Option<FrameGrabber> = None;
                loop {
                    let (path, time) = {
                        let (lock, cv) = &*rq;
                        let mut g = lock.lock().unwrap();
                        while g.is_none() {
                            g = cv.wait(g).unwrap();
                        }
                        g.take().unwrap()
                    };
                    if grabber.is_none() {
                        grabber = FrameGrabber::new().ok();
                    }
                    let Some(gr) = grabber.as_mut() else { continue };
                    match gr.seek_grab(&path, time, PREVIEW_W, PREVIEW_H) {
                        Ok(Grab { image: Some(img), .. }) => {
                            *rs.lock().unwrap() = Some((path, time, img));
                            ctx.request_repaint();
                        }
                        Ok(_) => {}
                        Err(_) => grabber = None,
                    }
                }
            })
            .ok();
        Previewer { req, result, texture: None, last_req: None }
    }

    /// Ask for a preview at `time`; cheap to call every frame.
    pub fn request(&mut self, path: &Path, time: f64) {
        // Quantize to avoid flooding the worker with near-identical requests.
        let t = (time * 2.0).round() / 2.0;
        if let Some((p, lt)) = &self.last_req {
            if p == path && (lt - t).abs() < 0.25 {
                return;
            }
        }
        self.last_req = Some((path.to_path_buf(), t));
        let (lock, cv) = &*self.req;
        *lock.lock().unwrap() = Some((path.to_path_buf(), t));
        cv.notify_one();
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some((p, t, img)) = self.result.lock().unwrap().take() {
            match &mut self.texture {
                Some((tp, tt, tex)) => {
                    tex.set(img, TextureOptions::LINEAR);
                    *tp = p;
                    *tt = t;
                }
                None => {
                    let tex = ctx.load_texture("seek-preview", img, TextureOptions::LINEAR);
                    self.texture = Some((p, t, tex));
                }
            }
        }
    }

    /// The current preview texture if it belongs to `path`.
    pub fn texture_for(&self, path: &Path) -> Option<&TextureHandle> {
        self.texture.as_ref().filter(|(p, _, _)| p == path).map(|(_, _, t)| t)
    }

    pub fn reset(&mut self) {
        self.last_req = None;
    }
}
