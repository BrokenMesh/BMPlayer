//! Grab one video frame from a seekable byte source with libmpv.
//!
//! The source is only touched on the calling thread: mpv's stream callbacks
//! (which run on mpv's own threads) send requests over a channel and the
//! calling thread answers them. This matters for COM streams, which must be
//! used from the thread (apartment) they were handed to.

use std::ffi::{c_char, c_int, c_void};
use std::io::{Read, Seek, SeekFrom};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::mpv::{self, Event, Mpv, RenderContext, StreamCbInfo};

/// A decoded frame: RGB with an unused fourth byte, `width * height * 4` bytes, top-down.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb0: Vec<u8>,
}

enum Msg {
    Read(usize, Sender<Option<Vec<u8>>>),
    Seek(u64, Sender<i64>),
    Size(Sender<i64>),
    Done(Result<Frame, String>),
}

struct Cookie {
    tx: Sender<Msg>,
}

unsafe extern "C" fn open_fn(user: *mut c_void, _uri: *mut c_char, info: *mut StreamCbInfo) -> c_int {
    let tx = unsafe { &*(user as *const Sender<Msg>) }.clone();
    let cookie = Box::into_raw(Box::new(Cookie { tx })) as *mut c_void;
    let info = unsafe { &mut *info };
    info.cookie = cookie;
    info.read_fn = Some(read_fn);
    info.seek_fn = Some(seek_fn);
    info.size_fn = Some(size_fn);
    info.close_fn = Some(close_fn);
    0
}

unsafe extern "C" fn read_fn(cookie: *mut c_void, buf: *mut c_char, n: u64) -> i64 {
    let c = unsafe { &*(cookie as *const Cookie) };
    let (tx, rx) = channel();
    if c.tx.send(Msg::Read(n.min(16 << 20) as usize, tx)).is_err() {
        return -1;
    }
    match rx.recv() {
        Ok(Some(data)) => {
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), buf as *mut u8, data.len()) };
            data.len() as i64
        }
        _ => -1,
    }
}

unsafe extern "C" fn seek_fn(cookie: *mut c_void, pos: i64) -> i64 {
    let c = unsafe { &*(cookie as *const Cookie) };
    let (tx, rx) = channel();
    if pos < 0 || c.tx.send(Msg::Seek(pos as u64, tx)).is_err() {
        return mpv::ERROR_GENERIC as i64;
    }
    rx.recv().unwrap_or(mpv::ERROR_GENERIC as i64)
}

unsafe extern "C" fn size_fn(cookie: *mut c_void) -> i64 {
    let c = unsafe { &*(cookie as *const Cookie) };
    let (tx, rx) = channel();
    if c.tx.send(Msg::Size(tx)).is_err() {
        return mpv::ERROR_UNSUPPORTED as i64;
    }
    rx.recv().unwrap_or(mpv::ERROR_UNSUPPORTED as i64)
}

unsafe extern "C" fn close_fn(cookie: *mut c_void) {
    drop(unsafe { Box::from_raw(cookie as *mut Cookie) });
}

const OPTIONS: &[(&str, &str)] = &[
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
    ("start", "20%"),
];

/// Decode a frame at 20 % of the video from `src`, scaled to fit `max` x `max`.
pub fn grab<S: Read + Seek>(src: &mut S, max: u32, timeout: Duration) -> Result<Frame, String> {
    let (tx, rx) = channel::<Msg>();
    let opener: Box<Sender<Msg>> = Box::new(tx.clone());
    let opener_ptr = Box::into_raw(opener) as usize;
    let worker = std::thread::Builder::new()
        .name("bmthumb-mpv".into())
        .spawn(move || {
            let result = drive(opener_ptr as *mut c_void, max);
            // The mpv handle is gone at this point; no more callbacks can arrive.
            drop(unsafe { Box::from_raw(opener_ptr as *mut Sender<Msg>) });
            let _ = tx.send(Msg::Done(result));
        })
        .map_err(|e| e.to_string())?;
    let result = serve(src, &rx, Instant::now() + timeout);
    if result.is_ok() {
        let _ = worker.join();
    }
    result
}

fn serve<S: Read + Seek>(src: &mut S, rx: &Receiver<Msg>, deadline: Instant) -> Result<Frame, String> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let msg = rx.recv_timeout(left).map_err(|_| "timed out".to_string())?;
        match msg {
            Msg::Read(n, reply) => {
                let mut buf = vec![0u8; n];
                let mut got = 0;
                // Fill as much as possible; 0 means end of stream.
                while got < n {
                    match src.read(&mut buf[got..]) {
                        Ok(0) => break,
                        Ok(k) => got += k,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                buf.truncate(got);
                let _ = reply.send(Some(buf));
            }
            Msg::Seek(pos, reply) => {
                let r = src.seek(SeekFrom::Start(pos)).map(|p| p as i64).unwrap_or(mpv::ERROR_GENERIC as i64);
                let _ = reply.send(r);
            }
            Msg::Size(reply) => {
                let r = (|| {
                    let cur = src.stream_position()?;
                    let end = src.seek(SeekFrom::End(0))?;
                    src.seek(SeekFrom::Start(cur))?;
                    Ok::<_, std::io::Error>(end as i64)
                })()
                .unwrap_or(mpv::ERROR_UNSUPPORTED as i64);
                let _ = reply.send(r);
            }
            Msg::Done(r) => return r,
        }
    }
}

fn drive(opener: *mut c_void, max: u32) -> Result<Frame, String> {
    let mpv = Mpv::new(OPTIONS)?;
    unsafe { mpv.add_stream_protocol("bmthumb", opener, open_fn)? };
    let render = RenderContext::new_sw(&mpv)?;
    let result = (|| {
        mpv.command(&["loadfile", "bmthumb://video", "replace"])?;
        wait(&mpv, Duration::from_secs(20))?;
        let (Some(vw), Some(vh)) = (mpv.get_i64("dwidth"), mpv.get_i64("dheight")) else {
            return Err("no video".to_string());
        };
        if vw <= 0 || vh <= 0 {
            return Err("no video".to_string());
        }
        let scale = (max as f64 / vw as f64).min(max as f64 / vh as f64).min(1.0);
        let w = ((vw as f64 * scale).round() as i32).max(1);
        let h = ((vh as f64 * scale).round() as i32).max(1);
        let deadline = Instant::now() + Duration::from_secs(3);
        while render.update() & mpv::RENDER_UPDATE_FRAME == 0 && Instant::now() < deadline {
            let _ = mpv.wait_event(0.01);
        }
        let mut rgb0 = vec![0u8; (w * h * 4) as usize];
        render.render_sw(w, h, &mut rgb0)?;
        Ok(Frame { width: w as u32, height: h as u32, rgb0 })
    })();
    drop(render);
    drop(mpv);
    result
}

fn wait(mpv: &Mpv, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    let mut loaded = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("timed out".into());
        }
        match mpv.wait_event(left.as_secs_f64().min(0.1)) {
            Some(Event::FileLoaded) => loaded = true,
            Some(Event::PlaybackRestart) if loaded => return Ok(()),
            Some(Event::EndFile { reason, .. }) if reason == mpv::END_FILE_REASON_ERROR => {
                return Err("cannot open".into());
            }
            Some(Event::Shutdown) => return Err("shutdown".into()),
            _ => {}
        }
    }
}
