//! Per-user installation on Windows: copy to `%LOCALAPPDATA%\Programs\BMPlayer`,
//! Start menu / desktop shortcuts, an "Apps & features" entry with uninstaller,
//! "Open with" registration and the Explorer thumbnail provider.
//!
//! No administrator rights are needed; everything lives under HKCU.

use std::path::{Path, PathBuf};

/// Commit time of this build (seconds since the Unix epoch); newer builds update older ones.
pub const BUILD_TIME: u64 = match u64::from_str_radix(env!("BMPLAYER_BUILD_TIME"), 10) {
    Ok(v) => v,
    Err(_) => 0,
};

/// "0.2.0 (2026-12-16, abc1234)"
pub fn build_label() -> String {
    format!("{} ({}, {})", env!("CARGO_PKG_VERSION"), build_date(BUILD_TIME), env!("BMPLAYER_COMMIT"))
}

fn build_date(t: u64) -> String {
    let (y, m, d) = crate::media::civil_from_days((t / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    Install,
    /// An older build is installed; the string describes it.
    Update(String),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub start_menu: bool,
    pub desktop: bool,
    pub open_with: bool,
    pub explorer_thumbs: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { start_menu: true, desktop: false, open_with: true, explorer_thumbs: true }
    }
}

#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod other {
    use super::*;
    pub fn offer() -> Option<Offer> {
        None
    }
    pub fn install_dir() -> Option<PathBuf> {
        None
    }
    pub fn installed() -> Option<(PathBuf, String)> {
        None
    }
    pub fn is_installed_copy() -> bool {
        false
    }
    pub fn install(_o: &Options, _update: bool) -> Result<PathBuf, String> {
        Err("Installation is only available on Windows".into())
    }
    pub fn relaunch(_exe: &Path, _paths: &[PathBuf]) -> Result<(), String> {
        Ok(())
    }
    pub fn start_uninstall() -> Result<(), String> {
        Err("Installation is only available on Windows".into())
    }
    pub fn uninstall_and_exit() -> ! {
        std::process::exit(0)
    }
    pub fn wait_for_pid(_pid: u32) {}
    pub fn install_and_exit(_args: &[String]) -> ! {
        eprintln!("Installation is only available on Windows");
        std::process::exit(1)
    }
    pub fn cleanup_old_files() {}
    pub fn thumbs_available() -> bool {
        false
    }
    pub fn thumbs_registered() -> bool {
        false
    }
    pub fn set_thumbs(_on: bool) -> Result<String, String> {
        Err("Explorer previews are only available on Windows".into())
    }
}

#[cfg(not(windows))]
pub use other::*;

#[cfg(windows)]
mod win {
    use super::*;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS, KEY_READ};

    const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BMPlayer";
    const EXE_NAME: &str = "BMPlayer.exe";
    const THUMB_DLL: &str = "bmthumb.dll";
    /// Must match `CLSID_BMTHUMB` in the thumbnailer crate.
    const THUMB_CLSID: &str = "{7353244B-04FE-440D-8213-3E16343BC572}";
    const THUMB_SHELLEX: &str = "{e357fccd-a995-4576-b01f-234630154e96}";
    const THUMB_BACKUP_KEY: &str = r"Software\BMPlayer\ThumbnailBackup";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn e(e: std::io::Error) -> String {
        e.to_string()
    }

    fn same_dir(a: &Path, b: &Path) -> bool {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
            _ => false,
        }
    }

    pub fn install_dir() -> Option<PathBuf> {
        dirs::data_local_dir().map(|d| d.join("Programs").join("BMPlayer"))
    }

    fn exe_dir() -> Option<PathBuf> {
        std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
    }

    /// Installed location and build label, if BMPlayer is installed.
    pub fn installed() -> Option<(PathBuf, String)> {
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(UNINSTALL_KEY, KEY_READ).ok()?;
        let dir: String = key.get_value("InstallLocation").ok()?;
        let dir = PathBuf::from(dir);
        if !dir.join(EXE_NAME).exists() {
            return None;
        }
        let label: String = key.get_value("BuildLabel").or_else(|_| key.get_value("DisplayVersion")).unwrap_or_default();
        Some((dir, label))
    }

    fn installed_build_time() -> u64 {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(UNINSTALL_KEY, KEY_READ)
            .and_then(|k| k.get_value::<u64, _>("BuildTime"))
            .unwrap_or(0)
    }

    pub fn is_installed_copy() -> bool {
        match (exe_dir(), installed()) {
            (Some(here), Some((dir, _))) => same_dir(&here, &dir),
            (Some(here), None) => install_dir().is_some_and(|d| same_dir(&here, &d)),
            _ => false,
        }
    }

    /// What to offer when this copy runs from outside the install location.
    pub fn offer() -> Option<Offer> {
        if std::env::var_os("BMPLAYER_NO_INSTALL").is_some() || is_installed_copy() {
            return None;
        }
        match installed() {
            None => Some(Offer::Install),
            Some((_, label)) if BUILD_TIME > installed_build_time() => Some(Offer::Update(label)),
            Some(_) => None,
        }
    }

    /// Copy `src` over `dst`. Files in use (the running exe, a DLL loaded by
    /// Explorer) cannot be overwritten but can be renamed, so move them aside.
    fn replace_file(src: &Path, dst: &Path) -> Result<(), String> {
        if dst.exists() && std::fs::remove_file(dst).is_err() {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            let aside = dst.with_file_name(format!("{}.{stamp}.old", dst.file_name().unwrap_or_default().to_string_lossy()));
            std::fs::rename(dst, &aside).map_err(|err| format!("{} is in use: {err}", dst.display()))?;
        }
        std::fs::copy(src, dst).map_err(|err| format!("copying {}: {err}", src.display()))?;
        Ok(())
    }

    /// Remove files moved aside by earlier updates (best effort).
    pub fn cleanup_old_files() {
        let Some(dir) = exe_dir() else { return };
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                if entry.file_name().to_string_lossy().ends_with(".old") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    fn files_to_copy(src_dir: &Path) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            out.push((exe, EXE_NAME.to_string()));
        }
        if let Ok(rd) = std::fs::read_dir(src_dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".dll") || lower == "readme.md" || lower == "license" || lower == "license.txt" {
                    out.push((entry.path(), name));
                }
            }
        }
        out
    }

    fn dir_size_kb(dir: &Path) -> u32 {
        let bytes: u64 = std::fs::read_dir(dir)
            .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0);
        (bytes / 1024) as u32
    }

    fn start_menu_link() -> Option<PathBuf> {
        dirs::data_dir().map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs\BMPlayer.lnk"))
    }

    fn desktop_link() -> Option<PathBuf> {
        dirs::desktop_dir().map(|d| d.join("BMPlayer.lnk"))
    }

    /// Install (or update) into the install directory. Returns the installed exe.
    pub fn install(opts: &Options, update: bool) -> Result<PathBuf, String> {
        let src = exe_dir().ok_or("cannot locate the running program")?;
        let dst = install_dir().ok_or("cannot locate %LOCALAPPDATA%")?;
        std::fs::create_dir_all(&dst).map_err(e)?;

        // An update keeps the choices made at install time.
        let mut opts = opts.clone();
        if update {
            opts.start_menu = start_menu_link().is_some_and(|p| p.exists());
            opts.desktop = desktop_link().is_some_and(|p| p.exists());
            opts.open_with = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Classes\BMPlayer.Media").is_ok();
            opts.explorer_thumbs = thumbs_registered();
        }

        for (from, name) in files_to_copy(&src) {
            replace_file(&from, &dst.join(&name))?;
        }
        let exe = dst.join(EXE_NAME);

        write_uninstall_entry(&dst, &exe)?;
        if opts.start_menu {
            if let Some(l) = start_menu_link() {
                create_shortcut(&exe, &l)?;
            }
        }
        if opts.desktop {
            if let Some(l) = desktop_link() {
                create_shortcut(&exe, &l)?;
            }
        }
        if opts.open_with {
            crate::platform::register_file_types_for(&exe)?;
        }
        if opts.explorer_thumbs && dst.join(THUMB_DLL).exists() {
            register_thumbs(&dst.join(THUMB_DLL))?;
        }
        notify_assoc_changed();
        Ok(exe)
    }

    fn write_uninstall_entry(dir: &Path, exe: &Path) -> Result<(), String> {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(UNINSTALL_KEY).map_err(e)?;
        let exe_s = exe.to_string_lossy().into_owned();
        k.set_value("DisplayName", &"BMPlayer").map_err(e)?;
        k.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION")).map_err(e)?;
        k.set_value("BuildLabel", &build_label()).map_err(e)?;
        k.set_value("BuildTime", &BUILD_TIME).map_err(e)?;
        k.set_value("Publisher", &"BMPlayer").map_err(e)?;
        k.set_value("InstallLocation", &dir.to_string_lossy().into_owned()).map_err(e)?;
        k.set_value("DisplayIcon", &format!("\"{exe_s}\",0")).map_err(e)?;
        k.set_value("UninstallString", &format!("\"{exe_s}\" --uninstall")).map_err(e)?;
        k.set_value("QuietUninstallString", &format!("\"{exe_s}\" --uninstall --quiet")).map_err(e)?;
        k.set_value("NoModify", &1u32).map_err(e)?;
        k.set_value("NoRepair", &1u32).map_err(e)?;
        k.set_value("EstimatedSize", &dir_size_kb(dir)).map_err(e)?;
        let today = build_date(
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        )
        .replace('-', "");
        k.set_value("InstallDate", &today).map_err(e)?;
        Ok(())
    }

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn create_shortcut(target: &Path, link: &Path) -> Result<(), String> {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{Interface, PCWSTR};
        if let Some(d) = link.parent() {
            std::fs::create_dir_all(d).map_err(e)?;
        }
        let t = wide(target.as_os_str());
        let dir = wide(target.parent().unwrap_or(Path::new("")).as_os_str());
        let desc = wide(std::ffi::OsStr::new("Media player and image viewer"));
        let l = wide(link.as_os_str());
        unsafe {
            // Already initialized on the UI thread (drag and drop); a second call is harmless.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|x| x.to_string())?;
            sl.SetPath(PCWSTR(t.as_ptr())).map_err(|x| x.to_string())?;
            sl.SetWorkingDirectory(PCWSTR(dir.as_ptr())).map_err(|x| x.to_string())?;
            sl.SetDescription(PCWSTR(desc.as_ptr())).map_err(|x| x.to_string())?;
            sl.SetIconLocation(PCWSTR(t.as_ptr()), 0).map_err(|x| x.to_string())?;
            let pf: IPersistFile = sl.cast().map_err(|x| x.to_string())?;
            pf.Save(PCWSTR(l.as_ptr()), true).map_err(|x| format!("saving {}: {x}", link.display()))?;
        }
        Ok(())
    }

    fn notify_assoc_changed() {
        use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    }

    // -- Explorer thumbnails -------------------------------------------------

    /// bmthumb.dll ships next to the exe.
    pub fn thumbs_available() -> bool {
        exe_dir().is_some_and(|d| d.join(THUMB_DLL).exists())
    }

    pub fn thumbs_registered() -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(format!(r"Software\Classes\CLSID\{THUMB_CLSID}\InprocServer32"))
            .is_ok()
    }

    fn register_thumbs(dll: &Path) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (clsid, _) = hkcu.create_subkey(format!(r"Software\Classes\CLSID\{THUMB_CLSID}")).map_err(e)?;
        clsid.set_value("", &"BMPlayer video thumbnails").map_err(e)?;
        let (srv, _) = clsid.create_subkey("InprocServer32").map_err(e)?;
        srv.set_value("", &dll.to_string_lossy().into_owned()).map_err(e)?;
        srv.set_value("ThreadingModel", &"Apartment").map_err(e)?;
        let (backup, _) = hkcu.create_subkey(THUMB_BACKUP_KEY).map_err(e)?;
        for ext in crate::media::VIDEO_EXTS {
            let (k, _) = hkcu.create_subkey(format!(r"Software\Classes\.{ext}\ShellEx\{THUMB_SHELLEX}")).map_err(e)?;
            // Remember another per-user handler so that removing ours restores it.
            if let Ok(prev) = k.get_value::<String, _>("") {
                if !prev.eq_ignore_ascii_case(THUMB_CLSID) && !prev.is_empty() {
                    let _ = backup.set_value(format!(".{ext}"), &prev);
                }
            }
            k.set_value("", &THUMB_CLSID).map_err(e)?;
        }
        Ok(())
    }

    fn unregister_thumbs() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let backup = hkcu.open_subkey(THUMB_BACKUP_KEY).ok();
        for ext in crate::media::VIDEO_EXTS {
            let path = format!(r"Software\Classes\.{ext}\ShellEx\{THUMB_SHELLEX}");
            let Ok(k) = hkcu.open_subkey_with_flags(&path, KEY_ALL_ACCESS) else { continue };
            let ours = k.get_value::<String, _>("").is_ok_and(|v| v.eq_ignore_ascii_case(THUMB_CLSID));
            if !ours {
                continue;
            }
            match backup.as_ref().and_then(|b| b.get_value::<String, _>(format!(".{ext}")).ok()) {
                Some(prev) => {
                    let _ = k.set_value("", &prev);
                }
                None => {
                    drop(k);
                    let _ = hkcu.delete_subkey(&path);
                }
            }
        }
        let _ = hkcu.delete_subkey_all(THUMB_BACKUP_KEY);
        let _ = hkcu.delete_subkey(r"Software\BMPlayer");
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\CLSID\{THUMB_CLSID}"));
    }

    /// Turn Explorer video previews on or off for the DLL next to this exe.
    pub fn set_thumbs(on: bool) -> Result<String, String> {
        if on {
            let dll = exe_dir().map(|d| d.join(THUMB_DLL)).filter(|p| p.exists()).ok_or("bmthumb.dll is missing")?;
            register_thumbs(&dll)?;
            notify_assoc_changed();
            Ok("Explorer now shows video frames as thumbnails. Folders that already show icons may need a refresh; \
                if they don't change, clear the thumbnail cache (Disk Cleanup → Thumbnails)."
                .into())
        } else {
            unregister_thumbs();
            notify_assoc_changed();
            Ok("Explorer video previews turned off.".into())
        }
    }

    // -- Launch / uninstall --------------------------------------------------

    /// Start `exe` with `paths` after this process exits.
    pub fn relaunch(exe: &Path, paths: &[PathBuf]) -> Result<(), String> {
        std::process::Command::new(exe)
            .arg(format!("--wait-pid={}", std::process::id()))
            .args(paths)
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("starting {}: {err}", exe.display()))
    }

    /// Wait (up to 5 s) for a process to exit, so its single-instance socket is free.
    pub fn wait_for_pid(pid: u32) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 5000);
                CloseHandle(h);
            }
        }
    }

    /// Run the installed copy's uninstaller (it can delete its own folder after it exits).
    pub fn start_uninstall() -> Result<(), String> {
        let (dir, _) = installed().ok_or("BMPlayer is not installed")?;
        std::process::Command::new(dir.join(EXE_NAME))
            .arg("--uninstall")
            .arg(format!("--wait-pid={}", std::process::id()))
            .spawn()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    fn message_box(text: &str, error: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW};
        let t = wide(std::ffi::OsStr::new(text));
        let c = wide(std::ffi::OsStr::new("BMPlayer"));
        let flags = MB_OK | if error { MB_ICONERROR } else { MB_ICONINFORMATION };
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), flags) };
    }

    /// `--install [--desktop] [--no-start-menu] [--no-open-with] [--no-thumbs] [--quiet]`:
    /// install or update without the window, then exit (code 1 on failure).
    pub fn install_and_exit(args: &[String]) -> ! {
        let has = |f: &str| args.iter().any(|a| a == f);
        let opts = Options {
            start_menu: !has("--no-start-menu"),
            desktop: has("--desktop"),
            open_with: !has("--no-open-with"),
            explorer_thumbs: !has("--no-thumbs"),
        };
        let update = installed().is_some();
        match install(&opts, update) {
            Ok(exe) => {
                if !has("--quiet") {
                    message_box(&format!("BMPlayer was {} in {}.", if update { "updated" } else { "installed" }, exe.display()), false);
                }
                std::process::exit(0)
            }
            Err(err) => {
                eprintln!("{err}");
                if !has("--quiet") {
                    message_box(&format!("Installation failed: {err}"), true);
                }
                std::process::exit(1)
            }
        }
    }

    /// `--uninstall`: remove everything the installer created, then exit.
    pub fn uninstall_and_exit() -> ! {
        let quiet = std::env::args().any(|a| a == "--quiet");
        let dir = installed().map(|(d, _)| d).or_else(install_dir);
        unregister_thumbs();
        let _ = crate::platform::unregister_file_types();
        for l in [start_menu_link(), desktop_link()].into_iter().flatten() {
            let _ = std::fs::remove_file(l);
        }
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINSTALL_KEY);
        notify_assoc_changed();
        if let Some(dir) = dir.filter(|d| d.join(EXE_NAME).exists()) {
            // This exe is in that folder; delete it once we have exited.
            use std::os::windows::process::CommandExt;
            let script = format!("ping 127.0.0.1 -n 4 >NUL & rmdir /S /Q \"{}\"", dir.display());
            let _ = std::process::Command::new("cmd.exe").arg("/C").raw_arg(&script).creation_flags(CREATE_NO_WINDOW).spawn();
        }
        if !quiet {
            message_box("BMPlayer has been uninstalled. Your settings were kept.", false);
        }
        std::process::exit(0)
    }
}
