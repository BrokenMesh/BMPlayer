//! BMPlayer thumbnail provider: shows video frames in Windows Explorer for every
//! format libmpv can decode (HEVC, AV1, MKV, ...).
//!
//! The COM part is Windows only; the frame grabbing in [`grab`] is portable.

#[allow(dead_code)]
#[path = "../../src/mpv.rs"]
mod mpv;

pub mod grab;

#[cfg(windows)]
mod com;

pub use mpv::set_library_dir;
