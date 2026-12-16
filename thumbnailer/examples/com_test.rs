//! Windows test for bmthumb.dll.
//!
//! `com_test direct <bmthumb.dll> <video>`: load the DLL and drive it through
//! COM exactly as Explorer does (class factory, IInitializeWithStream,
//! IThumbnailProvider::GetThumbnail).
//!
//! `com_test shell <video>`: ask the Windows shell for a thumbnail
//! (IShellItemImageFactory), which goes through the registered handler.
//!
//! Both print the bitmap size and fail unless the image has real content.

#[cfg(not(windows))]
fn main() {
    eprintln!("com_test only runs on Windows");
}

#[cfg(windows)]
fn main() {
    if let Err(e) = win::run() {
        eprintln!("FAILED: {e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IClassFactory};
    use windows::Win32::UI::Shell::PropertiesSystem::IInitializeWithStream;
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, IThumbnailProvider, SHCreateItemFromParsingName, SHCreateStreamOnFileEx,
        SIIGBF_THUMBNAILONLY, WTS_ALPHATYPE,
    };
    use windows_core::{GUID, HRESULT, HSTRING, Interface};

    const CLSID: GUID = GUID::from_u128(0x7353244b_04fe_440d_8213_3e16343bc572);
    type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;

    pub fn run() -> Result<(), String> {
        let args: Vec<String> = std::env::args().collect();
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| e.to_string())? };
        // Twice: the first call includes loading libmpv.
        let mut bmp = HBITMAP::default();
        for _ in 0..2 {
            let t = std::time::Instant::now();
            bmp = match args.get(1).map(String::as_str) {
                Some("direct") => direct(&args[2], &args[3])?,
                Some("shell") => shell(&args[2])?,
                _ => return Err("usage: com_test direct <dll> <video> | shell <video>".into()),
            };
            println!("got a thumbnail in {:?}", t.elapsed());
        }
        let (w, h, pixels) = read_bitmap(bmp)?;
        println!("thumbnail {w}x{h}");
        let first = &pixels[..4];
        let distinct = pixels.chunks_exact(4).filter(|p| p[..3] != first[..3]).count();
        let lit = pixels.chunks_exact(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 60).count();
        println!("{distinct} pixels differ from the first, {lit} are not dark");
        if w < 16 || h < 16 || distinct < (w * h / 10) as usize || lit < (w * h / 10) as usize {
            return Err("thumbnail looks empty".into());
        }
        Ok(())
    }

    fn direct(dll: &str, video: &str) -> Result<HBITMAP, String> {
        let lib = unsafe { libloading::Library::new(dll) }.map_err(|e| e.to_string())?;
        let get: libloading::Symbol<GetClassObject> =
            unsafe { lib.get(b"DllGetClassObject\0") }.map_err(|e| e.to_string())?;
        let mut factory: *mut c_void = std::ptr::null_mut();
        unsafe { get(&CLSID, &IClassFactory::IID, &mut factory) }.ok().map_err(|e| format!("DllGetClassObject: {e}"))?;
        let factory = unsafe { IClassFactory::from_raw(factory) };
        let provider: IThumbnailProvider =
            unsafe { factory.CreateInstance(None) }.map_err(|e| format!("CreateInstance: {e}"))?;
        let init: IInitializeWithStream = provider.cast().map_err(|e| e.to_string())?;
        let stream = unsafe { SHCreateStreamOnFileEx(&HSTRING::from(video), 0, 0, false, None) }
            .map_err(|e| format!("SHCreateStreamOnFileEx: {e}"))?;
        unsafe { init.Initialize(&stream, 0) }.map_err(|e| format!("Initialize: {e}"))?;
        let mut bmp = HBITMAP::default();
        let mut alpha = WTS_ALPHATYPE::default();
        unsafe { provider.GetThumbnail(256, &mut bmp, &mut alpha) }.map_err(|e| format!("GetThumbnail: {e}"))?;
        std::mem::forget(lib); // the provider's objects live in it
        Ok(bmp)
    }

    fn shell(video: &str) -> Result<HBITMAP, String> {
        let item: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&HSTRING::from(video), None) }
            .map_err(|e| format!("SHCreateItemFromParsingName: {e}"))?;
        unsafe { item.GetImage(SIZE { cx: 256, cy: 256 }, SIIGBF_THUMBNAILONLY) }.map_err(|e| format!("GetImage: {e}"))
    }

    fn read_bitmap(bmp: HBITMAP) -> Result<(i32, i32, Vec<u8>), String> {
        let mut info = BITMAP::default();
        let n = unsafe { GetObjectW(HGDIOBJ(bmp.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut c_void)) };
        if n == 0 {
            return Err("GetObject failed".into());
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = unsafe { GetDC(None) };
        let lines = unsafe { GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS) };
        if lines != h {
            return Err(format!("GetDIBits returned {lines}"));
        }
        Ok((w, h, px))
    }
}
