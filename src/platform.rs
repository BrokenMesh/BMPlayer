//! Platform integration: app icon, dark title bar, "Open with" registration.

#[cfg(windows)]
use crate::media::{AUDIO_EXTS, IMAGE_EXTS, MPV_IMAGE_EXTS, VIDEO_EXTS};

/// Procedurally drawn app icon (orange rounded square with a play triangle).
pub fn app_icon(size: u32) -> egui::IconData {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let radius = s * 0.22;
    let (ax, ay) = (s * 0.38, s * 0.27);
    let (bx, by) = (s * 0.38, s * 0.73);
    let (cx, cy) = (s * 0.74, s * 0.5);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Rounded square coverage.
            let dx = (fx - s * 0.5).abs() - (s * 0.5 - radius);
            let dy = (fy - s * 0.5).abs() - (s * 0.5 - radius);
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - radius;
            let cov = (0.5 - outside).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            // Vertical gradient.
            let t = fy / s;
            let (mut r, mut g, mut b) = (255.0 - 20.0 * t, 150.0 - 40.0 * t, 60.0 - 30.0 * t);
            // Triangle (barycentric sign test with soft edge).
            let edge = |x0: f32, y0: f32, x1: f32, y1: f32| {
                let len = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
                ((x1 - x0) * (fy - y0) - (y1 - y0) * (fx - x0)) / len
            };
            // Inside the triangle all edge functions are negative for this winding.
            let d = edge(ax, ay, bx, by).max(edge(bx, by, cx, cy)).max(edge(cx, cy, ax, ay));
            let w = (0.5 - d).clamp(0.0, 1.0);
            r = r * (1.0 - w) + 255.0 * w;
            g = g * (1.0 - w) + 255.0 * w;
            b = b * (1.0 - w) + 255.0 * w;
            let i = ((y * size + x) * 4) as usize;
            rgba[i] = r as u8;
            rgba[i + 1] = g as u8;
            rgba[i + 2] = b as u8;
            rgba[i + 3] = (cov * 255.0) as u8;
        }
    }
    egui::IconData { rgba, width: size, height: size }
}

/// Ask Windows to draw a dark title bar for our window.
#[cfg(windows)]
pub fn dark_title_bar(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let Ok(handle) = frame.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
        let on: i32 = 1;
        unsafe {
            // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (19 on older Windows 10 builds).
            for attr in [20u32, 19u32] {
                if DwmSetWindowAttribute(hwnd, attr, &on as *const i32 as *const _, 4) == 0 {
                    break;
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub fn dark_title_bar(_frame: &eframe::Frame) {}

pub fn window_hwnd(frame: &eframe::Frame) -> Option<*mut std::ffi::c_void> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                return Some(h.hwnd.get() as *mut std::ffi::c_void);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = frame;
        None
    }
}

#[cfg(windows)]
fn all_exts() -> Vec<&'static str> {
    VIDEO_EXTS.iter().chain(AUDIO_EXTS).chain(IMAGE_EXTS).chain(MPV_IMAGE_EXTS).copied().collect()
}

// ---------------------------------------------------------------------------
// File associations

#[cfg(windows)]
mod assoc {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    const PROG_ID: &str = "BMPlayer.Media";
    const APP_KEY: &str = r"Software\Classes\Applications\bmplayer.exe";

    fn notify() {
        use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    }

    pub fn register() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        register_for(&exe)
    }

    pub fn register_for(exe: &std::path::Path) -> Result<String, String> {
        let exe = exe.to_string_lossy();
        let cmd = format!("\"{exe}\" \"%1\"");
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let e = |e: std::io::Error| e.to_string();

        let (prog, _) = hkcu.create_subkey(format!(r"Software\Classes\{PROG_ID}")).map_err(e)?;
        prog.set_value("", &"BMPlayer media file").map_err(e)?;
        let (icon, _) = prog.create_subkey("DefaultIcon").map_err(e)?;
        icon.set_value("", &format!("\"{exe}\",0")).map_err(e)?;
        let (c, _) = prog.create_subkey(r"shell\open\command").map_err(e)?;
        c.set_value("", &cmd).map_err(e)?;
        // FTA_NoRecentDocs: Explorer doesn't add files opened through this ProgID to Recent.
        prog.set_value("EditFlags", &0x0010_0000u32).map_err(e)?;

        let (app, _) = hkcu.create_subkey(APP_KEY).map_err(e)?;
        app.set_value("FriendlyAppName", &"BMPlayer").map_err(e)?;
        let (c, _) = app.create_subkey(r"shell\open\command").map_err(e)?;
        c.set_value("", &cmd).map_err(e)?;
        let (types, _) = app.create_subkey("SupportedTypes").map_err(e)?;

        let exts = super::all_exts();
        for ext in &exts {
            types.set_value(format!(".{ext}"), &"").map_err(e)?;
            let (owp, _) = hkcu.create_subkey(format!(r"Software\Classes\.{ext}\OpenWithProgids")).map_err(e)?;
            owp.set_value(PROG_ID, &"").map_err(e)?;
        }
        notify();
        Ok(format!(
            "BMPlayer is now listed under \"Open with\" for {} file types. To make it the default, right-click a file → Open with → Choose another app → BMPlayer → Always.",
            exts.len()
        ))
    }

    pub fn unregister() -> Result<String, String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\{PROG_ID}"));
        let _ = hkcu.delete_subkey_all(APP_KEY);
        for ext in super::all_exts() {
            if let Ok(k) = hkcu.open_subkey_with_flags(
                format!(r"Software\Classes\.{ext}\OpenWithProgids"),
                winreg::enums::KEY_ALL_ACCESS,
            ) {
                let _ = k.delete_value(PROG_ID);
            }
        }
        notify();
        Ok("BMPlayer file associations removed.".into())
    }

    pub fn open_default_apps() {
        let _ = std::process::Command::new("explorer").arg("ms-settings:defaultapps").spawn();
    }
}

#[cfg(not(windows))]
mod assoc {
    use crate::media::{AUDIO_EXTS, IMAGE_EXTS, MPV_IMAGE_EXTS, VIDEO_EXTS};

    fn desktop_path() -> Option<std::path::PathBuf> {
        dirs::data_dir().map(|d| d.join("applications").join("bmplayer.desktop"))
    }

    fn mime_types() -> String {
        let mut m: Vec<String> = Vec::new();
        for e in VIDEO_EXTS {
            m.push(match *e {
                "mkv" => "video/x-matroska".into(),
                "avi" => "video/x-msvideo".into(),
                "mov" => "video/quicktime".into(),
                "wmv" => "video/x-ms-wmv".into(),
                "flv" => "video/x-flv".into(),
                "ts" | "m2ts" | "mts" => "video/mp2t".into(),
                "mpg" | "mpeg" => "video/mpeg".into(),
                "3gp" => "video/3gpp".into(),
                other => format!("video/{other}"),
            });
        }
        for e in AUDIO_EXTS {
            m.push(match *e {
                "mp3" => "audio/mpeg".into(),
                "m4a" => "audio/mp4".into(),
                "mka" => "audio/x-matroska".into(),
                other => format!("audio/{other}"),
            });
        }
        for e in IMAGE_EXTS.iter().chain(MPV_IMAGE_EXTS) {
            m.push(match *e {
                "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg".into(),
                "tif" => "image/tiff".into(),
                "ico" => "image/vnd.microsoft.icon".into(),
                other => format!("image/{other}"),
            });
        }
        m.sort();
        m.dedup();
        m.join(";") + ";"
    }

    pub fn register() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let path = desktop_path().ok_or("no data directory")?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=BMPlayer\nComment=Media player and image viewer\nExec=\"{}\" %F\nTerminal=false\nCategories=AudioVideo;Video;Player;Graphics;Viewer;\nMimeType={}\n",
            exe.display(),
            mime_types()
        );
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
        let _ = std::process::Command::new("update-desktop-database")
            .arg(path.parent().unwrap())
            .status();
        Ok(format!("Desktop entry written to {}. BMPlayer now appears under \"Open with\".", path.display()))
    }

    pub fn unregister() -> Result<String, String> {
        if let Some(p) = desktop_path() {
            let _ = std::fs::remove_file(&p);
            let _ = std::process::Command::new("update-desktop-database").arg(p.parent().unwrap()).status();
        }
        Ok("Desktop entry removed.".into())
    }

    pub fn open_default_apps() {}
}

pub use assoc::{open_default_apps, register as register_file_types, unregister as unregister_file_types};
#[cfg(windows)]
pub use assoc::register_for as register_file_types_for;

// ---------------------------------------------------------------------------
// No history: keep Windows from listing opened files in BMPlayer's Jump List

/// Hide the "Recent" category of BMPlayer's taskbar / Start menu Jump List and delete the
/// entries Windows recorded there (Explorer and the file dialogs add every file they open).
#[cfg(windows)]
pub fn forget_recent() {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::IObjectArray;
    use windows::Win32::UI::Shell::{
        ApplicationDestinations, DestinationList, IApplicationDestinations, ICustomDestinationList,
    };
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // A committed custom list that doesn't append KDC_RECENT replaces the default one,
        // which always shows Recent.
        if let Ok(list) = CoCreateInstance::<_, ICustomDestinationList>(&DestinationList, None, CLSCTX_INPROC_SERVER) {
            let mut slots = 0u32;
            if list.BeginList::<IObjectArray>(&mut slots).is_ok() {
                let _ = list.CommitList();
            }
        }
        if let Ok(d) = CoCreateInstance::<_, IApplicationDestinations>(&ApplicationDestinations, None, CLSCTX_INPROC_SERVER) {
            let _ = d.RemoveAllDestinations();
        }
        if init.is_ok() {
            CoUninitialize();
        }
    }
}

#[cfg(not(windows))]
pub fn forget_recent() {}

#[cfg(all(test, windows))]
mod tests {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows::Win32::UI::Shell::Common::IObjectArray;
    use windows::Win32::UI::Shell::{
        ADLT_RECENT, ApplicationDocumentLists, IApplicationDocumentLists, SHARD_PATHW, SHAddToRecentDocs,
    };
    use windows::core::HSTRING;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    fn recent_count() -> u32 {
        unsafe {
            let lists: IApplicationDocumentLists =
                CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER).unwrap();
            lists.GetList::<IObjectArray>(ADLT_RECENT, 0).and_then(|a| a.GetCount()).unwrap_or(0)
        }
    }

    /// Windows only tracks Jump List entries for file types the program is registered for.
    fn register_test_exe(root: &RegKey, key: &str) -> bool {
        let exe = std::env::current_exe().unwrap();
        let Ok((app, _)) = root.create_subkey(key) else { return false };
        let ok = app.create_subkey(r"shell\open\command").and_then(|(c, _)| c.set_value("", &format!("\"{}\" \"%1\"", exe.display())));
        let types = app.create_subkey("SupportedTypes").and_then(|(t, _)| t.set_value(".bmptest", &""));
        ok.is_ok() && types.is_ok()
    }

    fn add_recent(path: &HSTRING) -> u32 {
        unsafe { SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(path.as_ptr() as *const _)) };
        std::thread::sleep(std::time::Duration::from_millis(800));
        recent_count()
    }

    #[test]
    fn forget_recent_clears_jump_list_entries() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let exe_name = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let key = format!(r"Software\Classes\Applications\{exe_name}");
        let file = std::env::temp_dir().join("bmplayer-recent-test.bmptest");
        std::fs::write(&file, b"x").unwrap();
        let path = HSTRING::from(file.as_os_str());

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        register_test_exe(&hkcu, &key);
        let mut before = add_recent(&path);
        if before == 0 && register_test_exe(&hklm, &key) {
            // Elevated processes (CI) may not see per-user registrations.
            before = add_recent(&path);
        }
        super::forget_recent();
        std::thread::sleep(std::time::Duration::from_millis(800));
        let after = recent_count();
        println!("jump list recent entries: before {before}, after {after}");

        let _ = hkcu.delete_subkey_all(&key);
        let _ = hklm.delete_subkey_all(&key);
        let _ = std::fs::remove_file(&file);
        assert!(before > 0, "Windows recorded no Jump List entry, so the test proves nothing");
        assert_eq!(after, 0);
    }
}
