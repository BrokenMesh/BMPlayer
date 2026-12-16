//! COM in-process server: `IThumbnailProvider` + `IInitializeWithStream`.
//!
//! Explorer loads this DLL in an isolated surrogate process, hands us an
//! `IStream` of the file and asks for a bitmap of at most `cx` x `cx` pixels.

use std::cell::RefCell;
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, E_UNEXPECTED, HINSTANCE, HMODULE, S_FALSE,
    S_OK,
};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, HBITMAP};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl, ISequentialStream, IStream, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithStream, IInitializeWithStream_Impl};
use windows::Win32::UI::Shell::{IThumbnailProvider, IThumbnailProvider_Impl, WTS_ALPHATYPE, WTSAT_RGB};
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, implement};

/// CLSID of the thumbnail provider. Keep in sync with the app's installer.
pub const CLSID_BMTHUMB: GUID = GUID::from_u128(0x7353244b_04fe_440d_8213_3e16343bc572);

static MODULE: AtomicIsize = AtomicIsize::new(0);

#[unsafe(no_mangle)]
extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(hinst.0 as isize, Ordering::Relaxed);
    }
    BOOL(1)
}

/// libmpv lives next to this DLL, not next to the host process.
fn init_library_dir() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        let module = HMODULE(MODULE.load(Ordering::Relaxed) as *mut c_void);
        let mut buf = [0u16; 1024];
        let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
        if n > 0 && n < buf.len() {
            let path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n]));
            if let Some(dir) = path.parent() {
                crate::mpv::set_library_dir(dir.to_path_buf());
            }
        }
    });
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if unsafe { *rclsid } != CLSID_BMTHUMB {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    unsafe { factory.query(riid, ppv) }
}

/// mpv may keep helper threads alive briefly; never unload.
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, riid: *const GUID, ppv: *mut *mut c_void) -> windows_core::Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let provider: IThumbnailProvider = Provider { stream: RefCell::new(None) }.into();
        unsafe { provider.query(riid, ppv) }.ok()
    }

    fn LockServer(&self, _lock: BOOL) -> windows_core::Result<()> {
        Ok(())
    }
}

#[implement(IThumbnailProvider, IInitializeWithStream)]
struct Provider {
    stream: RefCell<Option<IStream>>,
}

impl IInitializeWithStream_Impl for Provider_Impl {
    fn Initialize(&self, stream: Ref<IStream>, _mode: u32) -> windows_core::Result<()> {
        let s = stream.ok()?.clone();
        let mut slot = self.stream.borrow_mut();
        if slot.is_some() {
            return Err(E_UNEXPECTED.into());
        }
        *slot = Some(s);
        Ok(())
    }
}

impl IThumbnailProvider_Impl for Provider_Impl {
    fn GetThumbnail(&self, cx: u32, phbmp: *mut HBITMAP, palpha: *mut WTS_ALPHATYPE) -> windows_core::Result<()> {
        if phbmp.is_null() || palpha.is_null() {
            return Err(E_POINTER.into());
        }
        let stream = self.stream.borrow().clone().ok_or(windows_core::Error::from(E_UNEXPECTED))?;
        init_library_dir();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut src = ComStream { stream: &stream };
            crate::grab::grab(&mut src, cx.clamp(16, 1024), Duration::from_secs(25))
        }));
        let frame = match result {
            Ok(Ok(f)) => f,
            _ => return Err(E_FAIL.into()),
        };
        let bmp = to_hbitmap(&frame)?;
        unsafe {
            *phbmp = bmp;
            *palpha = WTSAT_RGB;
        }
        Ok(())
    }
}

fn to_hbitmap(frame: &crate::grab::Frame) -> windows_core::Result<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: frame.width as i32,
            biHeight: -(frame.height as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
    if bits.is_null() {
        return Err(E_FAIL.into());
    }
    let dst = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, frame.rgb0.len()) };
    for (d, s) in dst.chunks_exact_mut(4).zip(frame.rgb0.chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = 255;
    }
    Ok(bmp)
}

/// `Read + Seek` over a COM stream (used only on the thread that received it).
struct ComStream<'a> {
    stream: &'a IStream,
}

impl Read for ComStream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut got = 0u32;
        let len = buf.len().min(u32::MAX as usize) as u32;
        let seq: &ISequentialStream = self.stream;
        let hr = unsafe { seq.Read(buf.as_mut_ptr() as *mut c_void, len, Some(&mut got)) };
        // S_FALSE means fewer bytes than requested (end of stream).
        if hr == S_OK || hr == S_FALSE {
            Ok(got as usize)
        } else {
            Err(std::io::Error::other(format!("IStream::Read failed: {hr:?}")))
        }
    }
}

impl Seek for ComStream<'_> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let (off, origin) = match pos {
            SeekFrom::Start(p) => (p as i64, STREAM_SEEK_SET),
            SeekFrom::Current(p) => (p, STREAM_SEEK_CUR),
            SeekFrom::End(p) => (p, STREAM_SEEK_END),
        };
        let mut new = 0u64;
        unsafe { self.stream.Seek(off, origin, Some(&mut new)) }.map_err(std::io::Error::other)?;
        Ok(new)
    }
}
