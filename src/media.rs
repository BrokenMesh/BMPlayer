//! File type detection, folder listing and sorting.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

pub const VIDEO_EXTS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "webm", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "vob", "ogv",
    "3gp", "3g2", "rm", "rmvb", "asf", "divx", "f4v", "hevc", "h264", "h265", "y4m", "mxf",
];
pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma", "alac", "ape", "mka", "aiff", "aif", "wv",
];
/// Images decoded natively (fast path, supports zoom and animation).
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "tif", "tiff", "ico", "tga", "qoi", "pnm",
    "pbm", "pgm", "ppm",
];
/// Images decoded by mpv/FFmpeg (formats the native decoder lacks).
pub const MPV_IMAGE_EXTS: &[&str] = &["avif", "heic", "heif", "jxl"];
pub const SUBTITLE_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Video,
    Audio,
    Image,
    /// Still image shown through mpv.
    MpvImage,
}

impl Kind {
    pub fn is_image(self) -> bool {
        matches!(self, Kind::Image | Kind::MpvImage)
    }
    pub fn uses_mpv(self) -> bool {
        !matches!(self, Kind::Image)
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Image | Kind::MpvImage => "Image",
        }
    }
}

fn ext_lower(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = ext_lower(path)?;
    let e = ext.as_str();
    if VIDEO_EXTS.contains(&e) {
        Some(Kind::Video)
    } else if IMAGE_EXTS.contains(&e) {
        Some(Kind::Image)
    } else if MPV_IMAGE_EXTS.contains(&e) {
        Some(Kind::MpvImage)
    } else if AUDIO_EXTS.contains(&e) {
        Some(Kind::Audio)
    } else {
        None
    }
}

pub fn is_subtitle(path: &Path) -> bool {
    ext_lower(path).is_some_and(|e| SUBTITLE_EXTS.contains(&e.as_str()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortKey {
    #[default]
    Name,
    Date,
    Size,
    Type,
}

impl SortKey {
    pub const ALL: [SortKey; 4] = [SortKey::Name, SortKey::Date, SortKey::Size, SortKey::Type];
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Date => "Date modified",
            SortKey::Size => "Size",
            SortKey::Type => "Type",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Filter {
    #[default]
    All,
    Videos,
    Images,
}

impl Filter {
    pub fn accepts(self, kind: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::Videos => matches!(kind, Kind::Video | Kind::Audio),
            Filter::Images => kind.is_image(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: Option<Kind>, // None = directory
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind.is_none()
    }
    fn ext(&self) -> String {
        ext_lower(&self.path).unwrap_or_default()
    }
}

/// List subfolders and media files of `dir`, filtered and sorted.
pub fn list_dir(dir: &Path, filter: Filter, sort: SortKey, desc: bool, include_dirs: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for item in rd.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(ft) = item.file_type() else { continue };
        let is_dir = ft.is_dir() || (ft.is_symlink() && path.is_dir());
        if is_dir {
            if !include_dirs || is_hidden(&name, &item) {
                continue;
            }
            let modified = item.metadata().ok().and_then(|m| m.modified().ok());
            out.push(Entry { path, name, kind: None, size: 0, modified });
            continue;
        }
        let Some(kind) = kind_of(&path) else { continue };
        if !filter.accepts(kind) {
            continue;
        }
        let md = item.metadata().ok();
        out.push(Entry {
            path,
            name,
            kind: Some(kind),
            size: md.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: md.and_then(|m| m.modified().ok()),
        });
    }
    sort_entries(&mut out, sort, desc);
    out
}

#[cfg(windows)]
fn is_hidden(name: &str, item: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    name.starts_with('.')
        || name.starts_with('$')
        || item.metadata().map(|m| m.file_attributes() & (HIDDEN | SYSTEM) != 0).unwrap_or(false)
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _item: &std::fs::DirEntry) -> bool {
    name.starts_with('.')
}

pub fn sort_entries(entries: &mut [Entry], sort: SortKey, desc: bool) {
    entries.sort_by(|a, b| {
        // Folders always first, sorted by name.
        match (a.is_dir(), b.is_dir()) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (true, true) => return natural_cmp(&a.name, &b.name),
            _ => {}
        }
        let ord = match sort {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Date => a.modified.cmp(&b.modified).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Size => a.size.cmp(&b.size).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Type => a.ext().cmp(&b.ext()).then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if desc { ord.reverse() } else { ord }
    });
}

/// Natural, case-insensitive comparison: "Episode 2" < "Episode 10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na = String::new();
                    while let Some(&c) = ai.peek() {
                        if c.is_ascii_digit() { na.push(c); ai.next(); } else { break; }
                    }
                    let mut nb = String::new();
                    while let Some(&c) = bi.peek() {
                        if c.is_ascii_digit() { nb.push(c); bi.next(); } else { break; }
                    }
                    let ta = na.trim_start_matches('0');
                    let tb = nb.trim_start_matches('0');
                    let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    let la = ca.to_lowercase().next().unwrap_or(ca);
                    let lb = cb.to_lowercase().next().unwrap_or(cb);
                    if la != lb {
                        return la.cmp(&lb);
                    }
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{bytes} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

pub fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "--:--".into();
    }
    let s = secs as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

/// Format a timestamp as local-ish "YYYY-MM-DD HH:MM" (UTC; no tz database needed).
pub fn format_date(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let Ok(d) = t.duration_since(SystemTime::UNIX_EPOCH) else { return String::new() };
    let secs = d.as_secs() as i64 + local_offset_secs();
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, dd) = civil_from_days(days);
    format!("{y:04}-{m:02}-{dd:02} {:02}:{:02}", rem / 3600, (rem / 60) % 60)
}

fn local_offset_secs() -> i64 {
    // Computed once from the environment where possible; falls back to UTC.
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(platform_offset)
}

#[cfg(windows)]
fn platform_offset() -> i64 {
    #[repr(C)]
    struct SystemTimeW {
        y: u16, m: u16, dow: u16, d: u16, h: u16, min: u16, s: u16, ms: u16,
    }
    #[repr(C)]
    struct Tzi {
        bias: i32,
        std_name: [u16; 32],
        std_date: SystemTimeW,
        std_bias: i32,
        dl_name: [u16; 32],
        dl_date: SystemTimeW,
        dl_bias: i32,
    }
    unsafe extern "system" {
        fn GetTimeZoneInformation(tzi: *mut Tzi) -> u32;
    }
    unsafe {
        let mut tzi: Tzi = std::mem::zeroed();
        let r = GetTimeZoneInformation(&mut tzi);
        let mut bias = tzi.bias;
        if r == 2 {
            bias += tzi.dl_bias;
        } else if r == 1 {
            bias += tzi.std_bias;
        }
        -(bias as i64) * 60
    }
}

#[cfg(not(windows))]
fn platform_offset() -> i64 {
    // Use `date +%z` (e.g. "+0100"); cheap and done once.
    std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            let s = s.trim();
            if s.len() != 5 {
                return None;
            }
            let sign = if s.starts_with('-') { -1 } else { 1 };
            let h: i64 = s[1..3].parse().ok()?;
            let m: i64 = s[3..5].parse().ok()?;
            Some(sign * (h * 3600 + m * 60))
        })
        .unwrap_or(0)
}

pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["Ep 10.mkv", "ep 2.mkv", "Ep 1.mkv", "Ep 02b.mkv", "a.mkv"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["a.mkv", "Ep 1.mkv", "ep 2.mkv", "Ep 02b.mkv", "Ep 10.mkv"]);
    }

    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19723), (2024, 1, 1));
    }

    #[test]
    fn times() {
        assert_eq!(format_time(65.0), "01:05");
        assert_eq!(format_time(3725.0), "1:02:05");
    }
}
