//! Minimal libmpv bindings, loaded at runtime.
//!
//! libmpv is loaded dynamically with `libloading`, so building BMPlayer needs no
//! mpv headers or import libraries. At runtime the shared library
//! (`libmpv-2.dll` on Windows, `libmpv.so.2` on Linux) must be next to the
//! executable or on the library search path.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;
pub const FORMAT_NODE: c_int = 6;
pub const FORMAT_NODE_ARRAY: c_int = 7;
pub const FORMAT_NODE_MAP: c_int = 8;

pub const EVENT_NONE: c_int = 0;
pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_START_FILE: c_int = 6;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;
pub const EVENT_VIDEO_RECONFIG: c_int = 17;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;

pub const END_FILE_REASON_ERROR: c_int = 4;

const RENDER_PARAM_INVALID: c_int = 0;
const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const RENDER_PARAM_OPENGL_FBO: c_int = 3;
const RENDER_PARAM_FLIP_Y: c_int = 4;
const RENDER_PARAM_SW_SIZE: c_int = 17;
const RENDER_PARAM_SW_FORMAT: c_int = 18;
const RENDER_PARAM_SW_STRIDE: c_int = 19;
const RENDER_PARAM_SW_POINTER: c_int = 20;

pub const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
pub struct RawEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
struct RawEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawEventEndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
union NodeUnion {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double: f64,
    list: *mut NodeList,
    ba: *mut c_void,
}

#[repr(C)]
struct Node {
    u: NodeUnion,
    format: c_int,
}

#[repr(C)]
struct NodeList {
    num: c_int,
    values: *mut Node,
    keys: *mut *mut c_char,
}

#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}

/// Layout compatible with both libmpv 1.x (which has the trailing
/// `extra_exts` field) and 2.x (which ignores it).
#[repr(C)]
struct OpenGlInitParams {
    get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    get_proc_address_ctx: *mut c_void,
    extra_exts: *const c_char,
}

#[repr(C)]
struct OpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

type UpdateFn = unsafe extern "C" fn(*mut c_void);

#[allow(clippy::type_complexity)]
pub struct Api {
    _lib: libloading::Library,
    create: unsafe extern "C" fn() -> *mut MpvHandle,
    initialize: unsafe extern "C" fn(*mut MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut MpvHandle),
    set_option_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(*mut MpvHandle, *mut *const c_char) -> c_int,
    command_async: unsafe extern "C" fn(*mut MpvHandle, u64, *mut *const c_char) -> c_int,
    set_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    set_property_string: unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    observe_property: unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int,
    wait_event: unsafe extern "C" fn(*mut MpvHandle, f64) -> *mut RawEvent,
    set_wakeup_callback: unsafe extern "C" fn(*mut MpvHandle, Option<UpdateFn>, *mut c_void),
    free: unsafe extern "C" fn(*mut c_void),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    client_api_version: unsafe extern "C" fn() -> std::ffi::c_ulong,
    render_create:
        unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut RenderParam) -> c_int,
    render_set_update_callback:
        unsafe extern "C" fn(*mut MpvRenderContext, Option<UpdateFn>, *mut c_void),
    render_update: unsafe extern "C" fn(*mut MpvRenderContext) -> u64,
    render_render: unsafe extern "C" fn(*mut MpvRenderContext, *mut RenderParam) -> c_int,
    render_free: unsafe extern "C" fn(*mut MpvRenderContext),
    stream_cb_add_ro: Option<StreamOpenAddFn>,
}

/// `mpv_stream_cb_info`: filled in by a stream open callback.
#[repr(C)]
pub struct StreamCbInfo {
    pub cookie: *mut c_void,
    pub read_fn: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64>,
    pub seek_fn: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    pub size_fn: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    pub close_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    pub cancel_fn: Option<unsafe extern "C" fn(*mut c_void)>,
}

pub type StreamOpenFn = unsafe extern "C" fn(*mut c_void, *mut c_char, *mut StreamCbInfo) -> c_int;
type StreamOpenAddFn = unsafe extern "C" fn(*mut MpvHandle, *const c_char, *mut c_void, StreamOpenFn) -> c_int;

#[allow(dead_code)]
pub const ERROR_UNSUPPORTED: c_int = -18;
#[allow(dead_code)]
pub const ERROR_GENERIC: c_int = -20;
#[allow(dead_code)]
pub const ERROR_LOADING_FAILED: c_int = -13;

static API: OnceLock<Result<Arc<Api>, String>> = OnceLock::new();
static LIB_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();

/// Look for libmpv in `dir` first. Must be called before the first [`api`] call.
#[allow(dead_code)]
pub fn set_library_dir(dir: std::path::PathBuf) {
    let _ = LIB_DIR.set(dir);
}

fn candidate_names() -> Vec<std::path::PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll", "mpv-1.dll", "libmpv.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so.1", "libmpv.so"]
    };
    let mut out = Vec::new();
    if let Some(dir) = LIB_DIR.get() {
        for n in names {
            out.push(dir.join(n));
        }
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())) {
        for n in names {
            out.push(dir.join(n));
        }
    }
    for n in names {
        out.push(std::path::PathBuf::from(n));
    }
    out
}

/// Load libmpv once and return the function table.
pub fn api() -> Result<Arc<Api>, String> {
    API.get_or_init(|| unsafe { load() }).clone()
}

unsafe fn open_library(path: &std::path::Path) -> Result<libloading::Library, libloading::Error> {
    #[cfg(windows)]
    if path.is_absolute() {
        // Resolve libmpv's own dependencies from its directory, not the host process's.
        const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x8;
        return unsafe { libloading::os::windows::Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }
            .map(Into::into);
    }
    unsafe { libloading::Library::new(path) }
}

unsafe fn load() -> Result<Arc<Api>, String> {
    let mut errors = Vec::new();
    let mut lib = None;
    for path in candidate_names() {
        if path.is_absolute() && !path.exists() {
            continue;
        }
        match unsafe { open_library(&path) } {
            Ok(l) => {
                lib = Some(l);
                break;
            }
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    let lib = lib.ok_or_else(|| {
        format!(
            "libmpv could not be loaded. Place {} next to the executable.\n{}",
            if cfg!(windows) { "libmpv-2.dll" } else { "libmpv.so.2" },
            errors.join("\n")
        )
    })?;

    macro_rules! sym {
        ($name:literal) => {
            *unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                .map_err(|e| format!("libmpv is missing symbol {}: {e}", $name))?
        };
    }

    let api = Api {
        create: sym!("mpv_create"),
        initialize: sym!("mpv_initialize"),
        terminate_destroy: sym!("mpv_terminate_destroy"),
        set_option_string: sym!("mpv_set_option_string"),
        command: sym!("mpv_command"),
        command_async: sym!("mpv_command_async"),
        set_property: sym!("mpv_set_property"),
        set_property_string: sym!("mpv_set_property_string"),
        get_property: sym!("mpv_get_property"),
        observe_property: sym!("mpv_observe_property"),
        wait_event: sym!("mpv_wait_event"),
        set_wakeup_callback: sym!("mpv_set_wakeup_callback"),
        free: sym!("mpv_free"),
        error_string: sym!("mpv_error_string"),
        client_api_version: sym!("mpv_client_api_version"),
        render_create: sym!("mpv_render_context_create"),
        render_set_update_callback: sym!("mpv_render_context_set_update_callback"),
        render_update: sym!("mpv_render_context_update"),
        render_render: sym!("mpv_render_context_render"),
        render_free: sym!("mpv_render_context_free"),
        stream_cb_add_ro: unsafe { lib.get::<StreamOpenAddFn>(b"mpv_stream_cb_add_ro\0") }.ok().map(|s| *s),
        _lib: lib,
    };
    Ok(Arc::new(api))
}

impl Api {
    pub fn version_string(&self) -> String {
        let v = unsafe { (self.client_api_version)() } as u64;
        format!("{}.{}", v >> 16, v & 0xffff)
    }
}

pub fn error_string(api: &Api, code: c_int) -> String {
    unsafe {
        let s = (api.error_string)(code);
        if s.is_null() {
            format!("mpv error {code}")
        } else {
            CStr::from_ptr(s).to_string_lossy().into_owned()
        }
    }
}

/// Events delivered by [`Mpv::poll_event`].
#[derive(Debug, Clone)]
pub enum Event {
    Shutdown,
    StartFile,
    EndFile { reason: i32, error: i32 },
    FileLoaded,
    VideoReconfig,
    PlaybackRestart,
    PropertyChange { name: String, value: Value },
    Other,
}

/// An owned mpv client handle.
pub struct Mpv {
    api: Arc<Api>,
    handle: *mut MpvHandle,
}

// The mpv client API is thread safe.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

impl Mpv {
    /// Create an mpv instance, apply `options` before initialization and initialize it.
    pub fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        let api = api()?;
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create failed".into());
        }
        let mpv = Mpv { api, handle };
        for (k, v) in options {
            // Ignore unknown options so that older mpv versions still work.
            if let Err(e) = mpv.set_option(k, v) {
                eprintln!("mpv: option {k}={v} rejected: {e}");
            }
        }
        let r = unsafe { (mpv.api.initialize)(mpv.handle) };
        if r < 0 {
            return Err(format!("mpv_initialize failed: {}", error_string(&mpv.api, r)));
        }
        Ok(mpv)
    }

    pub fn api(&self) -> &Api {
        &self.api
    }

    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        let r = unsafe { (self.api.set_option_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.check(r)
    }

    fn check(&self, r: c_int) -> Result<(), String> {
        if r < 0 { Err(error_string(&self.api, r)) } else { Ok(()) }
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let r = unsafe { (self.api.command)(self.handle, ptrs.as_mut_ptr()) };
        self.check(r)
    }

    /// Run a command without waiting for it to finish (used for seeks during dragging).
    pub fn command_async(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let r = unsafe { (self.api.command_async)(self.handle, 0, ptrs.as_mut_ptr()) };
        self.check(r)
    }

    pub fn set_string(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        let r = unsafe { (self.api.set_property_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.check(r)
    }

    pub fn set_f64(&self, name: &str, mut value: f64) -> Result<(), String> {
        let n = cstr(name);
        let r = unsafe {
            (self.api.set_property)(self.handle, n.as_ptr(), FORMAT_DOUBLE, &mut value as *mut f64 as *mut c_void)
        };
        self.check(r)
    }

    pub fn set_i64(&self, name: &str, mut value: i64) -> Result<(), String> {
        let n = cstr(name);
        let r = unsafe {
            (self.api.set_property)(self.handle, n.as_ptr(), FORMAT_INT64, &mut value as *mut i64 as *mut c_void)
        };
        self.check(r)
    }

    pub fn set_bool(&self, name: &str, value: bool) -> Result<(), String> {
        let n = cstr(name);
        let mut v: c_int = value as c_int;
        let r = unsafe {
            (self.api.set_property)(self.handle, n.as_ptr(), FORMAT_FLAG, &mut v as *mut c_int as *mut c_void)
        };
        self.check(r)
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = cstr(name);
        let mut v = 0f64;
        let r = unsafe {
            (self.api.get_property)(self.handle, n.as_ptr(), FORMAT_DOUBLE, &mut v as *mut f64 as *mut c_void)
        };
        (r >= 0).then_some(v)
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        let n = cstr(name);
        let mut v = 0i64;
        let r = unsafe {
            (self.api.get_property)(self.handle, n.as_ptr(), FORMAT_INT64, &mut v as *mut i64 as *mut c_void)
        };
        (r >= 0).then_some(v)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        let mut p: *mut c_char = ptr::null_mut();
        let r = unsafe {
            (self.api.get_property)(self.handle, n.as_ptr(), FORMAT_STRING, &mut p as *mut *mut c_char as *mut c_void)
        };
        if r < 0 || p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() };
        unsafe { (self.api.free)(p as *mut c_void) };
        Some(s)
    }

    pub fn observe(&self, id: u64, name: &str, format: c_int) {
        let n = cstr(name);
        unsafe { (self.api.observe_property)(self.handle, id, n.as_ptr(), format) };
    }

    /// Wait up to `timeout` seconds for the next event. Returns `None` when there is none.
    pub fn wait_event(&self, timeout: f64) -> Option<Event> {
        let ev = unsafe { &*(self.api.wait_event)(self.handle, timeout) };
        let out = match ev.event_id {
            EVENT_NONE => return None,
            EVENT_SHUTDOWN => Event::Shutdown,
            EVENT_START_FILE => Event::StartFile,
            EVENT_END_FILE => {
                let d = ev.data as *const RawEventEndFile;
                let (reason, error) = if d.is_null() { (0, 0) } else { unsafe { ((*d).reason, (*d).error) } };
                Event::EndFile { reason, error }
            }
            EVENT_FILE_LOADED => Event::FileLoaded,
            EVENT_VIDEO_RECONFIG => Event::VideoReconfig,
            EVENT_PLAYBACK_RESTART => Event::PlaybackRestart,
            EVENT_PROPERTY_CHANGE => {
                let p = unsafe { &*(ev.data as *const RawEventProperty) };
                let name = unsafe { CStr::from_ptr(p.name).to_string_lossy().into_owned() };
                let value = unsafe { raw_to_json(p.format, p.data) };
                Event::PropertyChange { name, value }
            }
            _ => Event::Other,
        };
        Some(out)
    }

    /// Register a read-only stream protocol (`proto://...`) served by `open`.
    ///
    /// # Safety
    /// `user_data` must stay valid until this handle is destroyed, and `open`
    /// must fill `StreamCbInfo` according to the libmpv stream_cb contract.
    #[allow(dead_code)]
    pub unsafe fn add_stream_protocol(&self, proto: &str, user_data: *mut c_void, open: StreamOpenFn) -> Result<(), String> {
        let f = self.api.stream_cb_add_ro.ok_or("libmpv has no stream callback support")?;
        let p = cstr(proto);
        let r = unsafe { f(self.handle, p.as_ptr(), user_data, open) };
        self.check(r)
    }

    pub fn poll_event(&self) -> Option<Event> {
        self.wait_event(0.0)
    }

    /// Install a callback invoked (from an mpv thread) whenever new events are available.
    pub fn set_wakeup_callback(&self, cb: Box<dyn Fn() + Send + Sync>) {
        let boxed: Box<Box<dyn Fn() + Send + Sync>> = Box::new(cb);
        // Leaked intentionally: lives as long as the mpv handle.
        let raw = Box::into_raw(boxed) as *mut c_void;
        unsafe { (self.api.set_wakeup_callback)(self.handle, Some(trampoline), raw) };
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe {
            (self.api.set_wakeup_callback)(self.handle, None, ptr::null_mut());
            (self.api.terminate_destroy)(self.handle);
        }
    }
}

unsafe extern "C" fn trampoline(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let cb = unsafe { &*(ctx as *const Box<dyn Fn() + Send + Sync>) };
    cb();
}

unsafe fn raw_to_json(format: c_int, data: *mut c_void) -> Value {
    if data.is_null() {
        return Value::Null;
    }
    unsafe {
        match format {
            FORMAT_STRING => {
                let s = *(data as *const *const c_char);
                if s.is_null() { Value::Null } else { Value::String(CStr::from_ptr(s).to_string_lossy().into_owned()) }
            }
            FORMAT_FLAG => Value::Bool(*(data as *const c_int) != 0),
            FORMAT_INT64 => Value::from(*(data as *const i64)),
            FORMAT_DOUBLE => serde_json::Number::from_f64(*(data as *const f64)).map(Value::Number).unwrap_or(Value::Null),
            FORMAT_NODE => node_to_json(&*(data as *const Node)),
            _ => Value::Null,
        }
    }
}

unsafe fn node_to_json(node: &Node) -> Value {
    unsafe {
        match node.format {
            FORMAT_STRING => {
                let s = node.u.string;
                if s.is_null() { Value::Null } else { Value::String(CStr::from_ptr(s).to_string_lossy().into_owned()) }
            }
            FORMAT_FLAG => Value::Bool(node.u.flag != 0),
            FORMAT_INT64 => Value::from(node.u.int64),
            FORMAT_DOUBLE => serde_json::Number::from_f64(node.u.double).map(Value::Number).unwrap_or(Value::Null),
            FORMAT_NODE_ARRAY => {
                let list = &*node.u.list;
                let mut out = Vec::with_capacity(list.num.max(0) as usize);
                for i in 0..list.num.max(0) as usize {
                    out.push(node_to_json(&*list.values.add(i)));
                }
                Value::Array(out)
            }
            FORMAT_NODE_MAP => {
                let list = &*node.u.list;
                let mut out = serde_json::Map::new();
                for i in 0..list.num.max(0) as usize {
                    let k = *list.keys.add(i);
                    let key = if k.is_null() { String::new() } else { CStr::from_ptr(k).to_string_lossy().into_owned() };
                    out.insert(key, node_to_json(&*list.values.add(i)));
                }
                Value::Object(out)
            }
            _ => Value::Null,
        }
    }
}

// ---------------------------------------------------------------------------
// Render API

type ProcAddr = dyn Fn(&CStr) -> *const c_void + Send + Sync;

unsafe extern "C" fn get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return ptr::null_mut();
    }
    let f = unsafe { &*(ctx as *const Arc<ProcAddr>) };
    let name = unsafe { CStr::from_ptr(name) };
    f(name) as *mut c_void
}

/// A render context drawing into OpenGL framebuffers or CPU memory.
pub struct RenderContext {
    api: Arc<Api>,
    ctx: *mut MpvRenderContext,
    _proc: Option<Box<Arc<ProcAddr>>>,
    _update_cb: Option<Box<Box<dyn Fn() + Send + Sync>>>,
}

unsafe impl Send for RenderContext {}

impl RenderContext {
    /// Create an OpenGL render context. The GL context must be current.
    pub fn new_gl(mpv: &Mpv, proc_addr: Arc<ProcAddr>) -> Result<Self, String> {
        let api = mpv.api.clone();
        let proc_box: Box<Arc<ProcAddr>> = Box::new(proc_addr);
        let mut init = OpenGlInitParams {
            get_proc_address: Some(get_proc_address),
            get_proc_address_ctx: &*proc_box as *const Arc<ProcAddr> as *mut c_void,
            extra_exts: ptr::null(),
        };
        let api_type = c"opengl";
        let mut params = [
            RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_INVALID, data: ptr::null_mut() },
        ];
        let mut ctx = ptr::null_mut();
        let r = unsafe { (api.render_create)(&mut ctx, mpv.handle, params.as_mut_ptr()) };
        if r < 0 {
            return Err(format!("mpv_render_context_create (opengl) failed: {}", error_string(&api, r)));
        }
        Ok(RenderContext { api, ctx, _proc: Some(proc_box), _update_cb: None })
    }

    /// Create a software (CPU) render context.
    pub fn new_sw(mpv: &Mpv) -> Result<Self, String> {
        let api = mpv.api.clone();
        let api_type = c"sw";
        let mut params = [
            RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_INVALID, data: ptr::null_mut() },
        ];
        let mut ctx = ptr::null_mut();
        let r = unsafe { (api.render_create)(&mut ctx, mpv.handle, params.as_mut_ptr()) };
        if r < 0 {
            return Err(format!("mpv_render_context_create (sw) failed: {}", error_string(&api, r)));
        }
        Ok(RenderContext { api, ctx, _proc: None, _update_cb: None })
    }

    pub fn set_update_callback(&mut self, cb: Box<dyn Fn() + Send + Sync>) {
        let boxed: Box<Box<dyn Fn() + Send + Sync>> = Box::new(cb);
        let raw = &*boxed as *const Box<dyn Fn() + Send + Sync> as *mut c_void;
        unsafe { (self.api.render_set_update_callback)(self.ctx, Some(trampoline), raw) };
        self._update_cb = Some(boxed);
    }

    /// Returns flags; `RENDER_UPDATE_FRAME` means a new frame should be rendered.
    pub fn update(&self) -> u64 {
        unsafe { (self.api.render_update)(self.ctx) }
    }

    /// Render into an OpenGL framebuffer object.
    pub fn render_gl(&self, fbo: i32, w: i32, h: i32, flip_y: bool) -> Result<(), String> {
        let mut fbo = OpenGlFbo { fbo, w, h, internal_format: 0 };
        let mut flip: c_int = flip_y as c_int;
        let mut params = [
            RenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: &mut fbo as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
            RenderParam { kind: RENDER_PARAM_INVALID, data: ptr::null_mut() },
        ];
        let r = unsafe { (self.api.render_render)(self.ctx, params.as_mut_ptr()) };
        if r < 0 { Err(error_string(&self.api, r)) } else { Ok(()) }
    }

    /// Render into an RGBA (`rgb0`, alpha byte undefined) CPU buffer of `w*h*4` bytes.
    pub fn render_sw(&self, w: i32, h: i32, buf: &mut [u8]) -> Result<(), String> {
        assert!(buf.len() >= (w * h * 4) as usize);
        let mut size: [c_int; 2] = [w, h];
        let format = c"rgb0";
        let mut stride: usize = (w * 4) as usize;
        let mut params = [
            RenderParam { kind: RENDER_PARAM_SW_SIZE, data: size.as_mut_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_SW_FORMAT, data: format.as_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_SW_STRIDE, data: &mut stride as *mut usize as *mut c_void },
            RenderParam { kind: RENDER_PARAM_SW_POINTER, data: buf.as_mut_ptr() as *mut c_void },
            RenderParam { kind: RENDER_PARAM_INVALID, data: ptr::null_mut() },
        ];
        let r = unsafe { (self.api.render_render)(self.ctx, params.as_mut_ptr()) };
        if r < 0 { Err(error_string(&self.api, r)) } else { Ok(()) }
    }
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        unsafe {
            (self.api.render_set_update_callback)(self.ctx, None, ptr::null_mut());
            (self.api.render_free)(self.ctx);
        }
    }
}
