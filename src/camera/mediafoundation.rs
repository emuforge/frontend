//! **A camera through Media Foundation**, on Windows. Its DLLs are opened from `System32` when a
//! camera is first asked for, as an edition of Windows without media features has none. The
//! camera's own pictures (NV12, I420/IYUV, YUY2 or JPEG) are read as they are, on a thread that
//! has the camera to itself, preserving the camera's reported color matrix and nominal range.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library as WinLibrary};

use super::{ASKED, ASKED_RATE, Camera, Pace, Shot, Take};
use crate::room_ui::Device;

type HResult = i32;
type Ptr = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Guid(u32, u16, u16, [u8; 8]);

/// The key of what kind of device is looked for, and the kind: cameras.
const SOURCE_TYPE: Guid =
    Guid(0xc60a_c5fe, 0x252a, 0x478f, [0xa0, 0xef, 0xbc, 0x8f, 0xa5, 0xf7, 0xca, 0xd3]);
const CAMERAS: Guid =
    Guid(0x8ac3_587a, 0x4ae7, 0x42d8, [0x99, 0xe0, 0x0a, 0x60, 0x13, 0xee, 0xf9, 0x0f]);
const FRIENDLY_NAME: Guid =
    Guid(0x60d0_e559, 0x52f8, 0x4fa2, [0xbb, 0xce, 0xac, 0xdb, 0x34, 0xa8, 0xec, 0x01]);
const SYMBOLIC_LINK: Guid =
    Guid(0x58f0_aad8, 0x22bf, 0x4f8a, [0xbb, 0x3d, 0xd2, 0xc4, 0x97, 0x8c, 0x6e, 0x2f]);
const IMF_MEDIA_SOURCE: Guid =
    Guid(0x279a_808d, 0xaec7, 0x40c8, [0x9c, 0x6b, 0xa6, 0xb4, 0x92, 0xc7, 0x8a, 0x66]);
const SUBTYPE: Guid =
    Guid(0xf7e3_4c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
const FRAME_SIZE: Guid =
    Guid(0x1652_c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
const FRAME_RATE: Guid =
    Guid(0xc459_a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
const DEFAULT_STRIDE: Guid =
    Guid(0x644b_4e48, 0x1e02, 0x4516, [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6]);
const YUV_MATRIX: Guid =
    Guid(0x3e23_d450, 0x2c75, 0x4d25, [0xa0, 0x0e, 0xb9, 0x16, 0x70, 0xd1, 0x23, 0x27]);
const NOMINAL_RANGE: Guid =
    Guid(0xc21b_8ee5, 0xb956, 0x4071, [0x8d, 0xaf, 0x32, 0x5e, 0xdf, 0x5c, 0xab, 0x11]);

/// The media type of a four letter code.
const fn four(code: [u8; 4]) -> Guid {
    let tail = [0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
    Guid(u32::from_le_bytes(code), 0, 0x10, tail)
}

const VERSION: u32 = 0x0002_0070;
const STARTUP_LITE: u32 = 1;
const MULTITHREADED: u32 = 0;
const ALL_STREAMS: u32 = 0xffff_fffe;
const FIRST_VIDEO: u32 = 0xffff_fffc;
/// Upper bound on native media types queried per camera.
const MAX_MEDIA_TYPES: u32 = 1024;
/// Upper bound on one locked sample buffer (32 MiB).
const MAX_SAMPLE_BYTES: usize = 32 * 1024 * 1024;
/// `MFVideoTransferMatrix_BT709` and `MFNominalRange_0_255`.
const MATRIX_BT709: u32 = 1;
const RANGE_FULL: u32 = 1;
/// What [`Reader::read`] is told beside a sample: an error, or the end of the stream.
const READ_ENDED: u32 = 1 | 2;
const RPC_E_CHANGED_MODE: HResult = 0x8001_0106_u32 as i32;
const ACCESS_DENIED: HResult = 0x8007_0005_u32 as i32;
const SHARING_VIOLATION: HResult = 0x8007_0020_u32 as i32;
const ERROR_BUSY: HResult = 0x8007_00aa_u32 as i32;
const HW_MFT_FAILED: HResult = 0xc00d_3704_u32 as i32;
const MF_SHUTDOWN: HResult = 0xc00d_3e85_u32 as i32;
const DEVICE_INVALIDATED: HResult = 0xc00d_3ea2_u32 as i32;
const DEVICE_PREEMPTED: HResult = 0xc00d_3ea3_u32 as i32;
const NO_CAPTURE_DEVICES: HResult = 0xc00d_abe0_u32 as i32;

struct Libs {
    co_initialize_ex: unsafe extern "system" fn(Ptr, u32) -> HResult,
    co_uninitialize: unsafe extern "system" fn(),
    co_task_mem_free: unsafe extern "system" fn(Ptr),
    startup: unsafe extern "system" fn(u32, u32) -> HResult,
    shutdown: unsafe extern "system" fn() -> HResult,
    create_attributes: unsafe extern "system" fn(*mut Ptr, u32) -> HResult,
    enum_device_sources: unsafe extern "system" fn(Ptr, *mut *mut Ptr, *mut u32) -> HResult,
    create_reader: unsafe extern "system" fn(Ptr, Ptr, *mut Ptr) -> HResult,
    #[cfg(test)]
    create_sample: unsafe extern "system" fn(*mut Ptr) -> HResult,
    #[cfg(test)]
    create_buffer: unsafe extern "system" fn(u32, *mut Ptr) -> HResult,
    _open: [libloading::Library; 4],
}

impl Libs {
    fn load() -> Result<Self, String> {
        let open = |name: &str| {
            // SAFETY: load only Windows' own system DLLs from System32.
            unsafe { WinLibrary::load_with_flags(name, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .map(libloading::Library::from)
                .map_err(|_| {
                    "This Windows has no media features, which the camera needs".to_owned()
                })
        };
        let [ole, plat, mf, reader] =
            [open("ole32.dll")?, open("mfplat.dll")?, open("mf.dll")?, open("mfreadwrite.dll")?];
        macro_rules! get {
            ($lib:expr, $name:literal) => {
                // SAFETY: the field has the function's type in the Windows SDK, and the DLL stays
                // open as long as the field.
                *unsafe { $lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| e.to_string())?
            };
        }
        Ok(Self {
            co_initialize_ex: get!(ole, "CoInitializeEx"),
            co_uninitialize: get!(ole, "CoUninitialize"),
            co_task_mem_free: get!(ole, "CoTaskMemFree"),
            startup: get!(plat, "MFStartup"),
            shutdown: get!(plat, "MFShutdown"),
            create_attributes: get!(plat, "MFCreateAttributes"),
            enum_device_sources: get!(mf, "MFEnumDeviceSources"),
            create_reader: get!(reader, "MFCreateSourceReaderFromMediaSource"),
            #[cfg(test)]
            create_sample: get!(plat, "MFCreateSample"),
            #[cfg(test)]
            create_buffer: get!(plat, "MFCreateMemoryBuffer"),
            _open: [ole, plat, mf, reader],
        })
    }
}

/// COM and Media Foundation initialized on the current thread, undone cleanly on drop.
struct Begun {
    libs: &'static Libs,
    co_owned: bool,
}

impl Begun {
    fn new() -> Result<Self, String> {
        static LIBS: OnceLock<Result<Libs, String>> = OnceLock::new();
        let libs = LIBS.get_or_init(Libs::load).as_ref().map_err(Clone::clone)?;
        // SAFETY: `CoInitializeEx` and `MFStartup` are paired with `CoUninitialize` and
        // `MFShutdown` in `Drop` (or immediately on failure). If the thread already has another
        // COM apartment (`RPC_E_CHANGED_MODE`), COM stays owned by its existing caller.
        let (co_owned, started) = unsafe {
            let co = (libs.co_initialize_ex)(ptr::null_mut(), MULTITHREADED);
            let co_owned = if co >= 0 {
                true
            } else if co == RPC_E_CHANGED_MODE {
                false
            } else {
                worked(co)?;
                false
            };
            let started = (libs.startup)(VERSION, STARTUP_LITE);
            if started < 0 && co_owned {
                (libs.co_uninitialize)();
            }
            (co_owned, started)
        };
        worked(started)?;
        Ok(Self { libs, co_owned })
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        // SAFETY: pairs the `MFStartup` and optional `CoInitializeEx` from `Begun::new` on this
        // same thread (`Begun` is `!Send` by usage on the thread that created it).
        unsafe {
            let _ = (self.libs.shutdown)();
            if self.co_owned {
                (self.libs.co_uninitialize)();
            }
        }
    }
}

/// What a failure is in words.
fn worked(result: HResult) -> Result<(), String> {
    match result {
        0.. => Ok(()),
        ACCESS_DENIED => {
            Err("Windows' privacy settings do not let the app use the camera".to_owned())
        }
        HW_MFT_FAILED | DEVICE_PREEMPTED | SHARING_VIOLATION | ERROR_BUSY => {
            Err("Another program uses the camera".to_owned())
        }
        DEVICE_INVALIDATED | MF_SHUTDOWN => Err("The camera stopped".to_owned()),
        NO_CAPTURE_DEVICES => Err("No camera was found".to_owned()),
        _ => Err(format!("The camera did not start: another program may use it ({result:08x})")),
    }
}

/// A COM object, let go when it is dropped.
struct Com(Ptr);

impl Com {
    /// The object that `make` writes.
    fn new(make: impl FnOnce(*mut Ptr) -> HResult) -> Result<Self, String> {
        let mut out = ptr::null_mut();
        worked(make(&raw mut out))?;
        if out.is_null() { Err("The camera did not start".to_owned()) } else { Ok(Self(out)) }
    }

    /// The method in this place of the object's table.
    ///
    /// # Safety
    /// `T` is the type of that method, for an object that has it.
    unsafe fn method<T: Copy>(&self, place: usize) -> T {
        // SAFETY: a COM object starts with the pointer to its table of methods.
        unsafe { (*self.0.cast::<*const Ptr>()).add(place).cast::<T>().read() }
    }

    // The methods of IMFAttributes, which devices, media types and samples have.

    fn number(&self, key: &Guid) -> Option<u32> {
        let mut out = 0;
        // SAFETY: IMFAttributes::GetUINT32 is at 7.
        let result = unsafe {
            let get: unsafe extern "system" fn(Ptr, *const Guid, *mut u32) -> HResult =
                self.method(7);
            get(self.0, key, &raw mut out)
        };
        (result >= 0).then_some(out)
    }

    /// Two numbers in one, as sizes and rates are.
    fn pair(&self, key: &Guid) -> Option<(u32, u32)> {
        let mut out = 0u64;
        // SAFETY: IMFAttributes::GetUINT64 is at 8.
        let result = unsafe {
            let get: unsafe extern "system" fn(Ptr, *const Guid, *mut u64) -> HResult =
                self.method(8);
            get(self.0, key, &raw mut out)
        };
        (result >= 0).then_some(((out >> 32) as u32, out as u32))
    }

    fn guid(&self, key: &Guid) -> Option<Guid> {
        let mut out = Guid(0, 0, 0, [0; 8]);
        // SAFETY: IMFAttributes::GetGUID is at 10.
        let result = unsafe {
            let get: unsafe extern "system" fn(Ptr, *const Guid, *mut Guid) -> HResult =
                self.method(10);
            get(self.0, key, &raw mut out)
        };
        (result >= 0).then_some(out)
    }

    fn string(&self, libs: &Libs, key: &Guid) -> Option<String> {
        let (mut text, mut len) = (ptr::null_mut::<u16>(), 0u32);
        // SAFETY: IMFAttributes::GetAllocatedString is at 13; it gives `len` characters, which are
        // the caller's to free.
        unsafe {
            let get: unsafe extern "system" fn(
                Ptr,
                *const Guid,
                *mut *mut u16,
                *mut u32,
            ) -> HResult = self.method(13);
            if get(self.0, key, &raw mut text, &raw mut len) < 0 || text.is_null() {
                return None;
            }
            let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len as usize));
            (libs.co_task_mem_free)(text.cast());
            Some(out)
        }
    }
    fn clone_ref(&self) -> Self {
        // SAFETY: IUnknown::AddRef is at 1, and adds a reference balanced by `Drop`.
        unsafe {
            let add_ref: unsafe extern "system" fn(Ptr) -> u32 = self.method(1);
            let _ = add_ref(self.0);
        }
        Self(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release is at 2, and this is this value's own reference.
        unsafe {
            let release: unsafe extern "system" fn(Ptr) -> u32 = self.method(2);
            release(self.0);
        }
    }
}

/// The cameras as Media Foundation has them (`IMFActivate`).
fn cameras(libs: &Libs) -> Result<Vec<Com>, String> {
    // SAFETY: the attributes are made here, IMFAttributes::SetGUID is at 24, and the array and the
    // references in it are the caller's.
    unsafe {
        let what = Com::new(|out| (libs.create_attributes)(out, 1))?;
        let set: unsafe extern "system" fn(Ptr, *const Guid, *const Guid) -> HResult =
            what.method(24);
        worked(set(what.0, &SOURCE_TYPE, &CAMERAS))?;
        let (mut all, mut count) = (ptr::null_mut::<Ptr>(), 0u32);
        worked((libs.enum_device_sources)(what.0, &raw mut all, &raw mut count))?;
        if all.is_null() {
            return Ok(Vec::new());
        }
        let found = (0..count as usize).map(|at| Com(all.add(at).read())).collect();
        (libs.co_task_mem_free)(all.cast());
        Ok(found)
    }
}

/// The cameras there are.
pub(super) fn list() -> Vec<Device> {
    let Ok(begun) = Begun::new() else { return Vec::new() };
    let libs = begun.libs;
    let cameras = cameras(libs).unwrap_or_default();
    let about = |camera: &Com| {
        let id = camera.string(libs, &SYMBOLIC_LINK)?;
        let name = camera.string(libs, &FRIENDLY_NAME).unwrap_or_else(|| "Camera".to_owned());
        Some(Device { id, name })
    };
    cameras.iter().filter_map(about).collect()
}

/// How a camera's pictures come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Nv12,
    I420,
    Yuy2,
    Jpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kind {
    format: Format,
    size: (u32, u32),
    /// Pictures a second.
    rate: u32,
    /// The bytes of a row, or 0 where the camera does not say.
    stride: u32,
    /// Whether the camera reports BT.709 transfer matrix.
    bt709: bool,
    /// Whether the camera reports full 0..255 nominal range.
    full: bool,
}

impl Kind {
    /// What a media type is, if its pictures can be read.
    fn of(media: &Com) -> Option<Self> {
        let subtype = media.guid(&SUBTYPE)?;
        let format = [
            (four(*b"NV12"), Format::Nv12),
            (four(*b"I420"), Format::I420),
            (four(*b"IYUV"), Format::I420),
            (four(*b"YUY2"), Format::Yuy2),
            (four(*b"MJPG"), Format::Jpeg),
        ]
        .into_iter()
        .find_map(|(guid, format)| (guid == subtype).then_some(format))?;
        let size = media.pair(&FRAME_SIZE)?;
        let (num, den) = media.pair(&FRAME_RATE).unwrap_or((30, 1));
        let row = match format {
            Format::Jpeg => 0,
            Format::Yuy2 => size.0.saturating_mul(2),
            Format::Nv12 | Format::I420 => size.0,
        };
        // A bottom-up picture has a negative stride; accept only sane positive row widths.
        let stride =
            media.number(&DEFAULT_STRIDE).filter(|s| (row..=1 << 20).contains(s)).unwrap_or(0);
        let bt709 = media.number(&YUV_MATRIX) == Some(MATRIX_BT709);
        let full = media.number(&NOMINAL_RANGE) == Some(RANGE_FULL);
        Some(Self { format, size, rate: num / den.max(1), stride, bt709, full })
    }

    /// How far it is from what a room needs: the least is taken.
    fn cost(&self) -> u64 {
        let (w, h) = (u64::from(self.size.0), u64::from(self.size.1));
        let small = w < u64::from(ASKED.0) || h < u64::from(ASKED.1);
        let slow = self.rate < ASKED_RATE;
        // A JPEG is decoded first, and more pictures than are sent are read for nothing.
        let work = w * h * if self.format == Format::Jpeg { 4 } else { 1 };
        let work = work * (30 + u64::from(self.rate.max(ASKED_RATE)));
        work + if small { 1 << 50 } else { 0 } + if slow { 1 << 48 } else { 0 }
    }
}

/// Hands a picture over.
fn show(kind: &Kind, data: &[u8], take: &mut Take) {
    let size = (kind.size.0 as usize, kind.size.1 as usize);
    match kind.format {
        Format::Yuy2 => {
            let stride = (kind.stride as usize).max(size.0 * 2);
            if let Some(shot) = Shot::yuyv(data, stride, size) {
                take(&shot.with_color(kind.bt709, kind.full));
            }
        }
        Format::Nv12 => {
            let stride = (kind.stride as usize).max(size.0);
            let Some((y, uv)) = data.split_at_checked(stride * size.1) else { return };
            if let Some(shot) = Shot::nv12((y, stride), (uv, stride), size, kind.full) {
                take(&shot.with_color(kind.bt709, kind.full));
            }
        }
        Format::I420 => {
            let stride = (kind.stride as usize).max(size.0);
            if let Some(shot) = Shot::planar(data, stride, size) {
                take(&shot.with_color(kind.bt709, kind.full));
            }
        }
        Format::Jpeg => {
            if let Some((pixels, size)) = super::jpeg(data)
                && let Some(shot) = Shot::jpeg(&pixels, size)
            {
                take(&shot);
            }
        }
    }
}

/// The bytes of a sample, while they are locked.
fn with_bytes(sample: &Com, see: impl FnOnce(&[u8])) -> Result<(), String> {
    // SAFETY: IMFSample::ConvertToContiguousBuffer is at 41, and IMFMediaBuffer's Lock and Unlock
    // are at 3 and 4; the bytes are read only between the two.
    unsafe {
        let join: unsafe extern "system" fn(Ptr, *mut Ptr) -> HResult = sample.method(41);
        let buffer = Com::new(|out| join(sample.0, out))?;
        let lock: unsafe extern "system" fn(Ptr, *mut *mut u8, *mut u32, *mut u32) -> HResult =
            buffer.method(3);
        let unlock: unsafe extern "system" fn(Ptr) -> HResult = buffer.method(4);
        let (mut start, mut most, mut len) = (ptr::null_mut(), 0, 0);
        worked(lock(buffer.0, &raw mut start, &raw mut most, &raw mut len))?;
        if !start.is_null() && (len as usize) <= MAX_SAMPLE_BYTES {
            see(std::slice::from_raw_parts(start, len as usize));
        }
        let _ = unlock(buffer.0);
    }
    Ok(())
}

/// Free-threaded `IMFMediaSource` handle so `Running::drop` can call `Shutdown()` and unblock a
/// reader thread waiting inside `IMFSourceReader::ReadSample`.
struct SourceShutdown(Com);

// SAFETY: `IMFMediaSource` is free-threaded in Media Foundation; `Shutdown` and `Release` may be
// called safely from any thread.
unsafe impl Send for SourceShutdown {}
// SAFETY: `IMFMediaSource::Shutdown` is explicitly documented as thread-safe and idempotent.
unsafe impl Sync for SourceShutdown {}

impl SourceShutdown {
    fn shutdown(&self) {
        // SAFETY: IMFMediaSource::Shutdown is at vtable slot 12 (IUnknown 0..=2,
        // IMFMediaEventGenerator 3..=6, IMFMediaSource 7..=12).
        unsafe {
            let stop: unsafe extern "system" fn(Ptr) -> HResult = self.0.method(12);
            let _ = stop(self.0.0);
        }
    }
}

/// A camera's pictures (`IMFSourceReader`).
struct Reader {
    reader: Com,
    source: SourceShutdown,
    kind: Kind,
    /// The camera itself, which is closed with this.
    camera: Com,
}

impl Reader {
    fn open(libs: &Libs, id: &str) -> Result<Self, String> {
        let all = cameras(libs)?;
        if id.is_empty() {
            let mut first_err = None;
            for camera in all {
                match Self::open_one(libs, camera) {
                    Ok(reader) => return Ok(reader),
                    Err(why) => first_err = first_err.or(Some(why)),
                }
            }
            return Err(first_err.unwrap_or_else(|| "No camera was found".to_owned()));
        }
        let camera = all
            .into_iter()
            .find(|camera| camera.string(libs, &SYMBOLIC_LINK).as_deref() == Some(id))
            .ok_or("The camera is not connected")?;
        Self::open_one(libs, camera)
    }

    fn open_one(libs: &Libs, camera: Com) -> Result<Self, String> {
        log::info!(target: "camera", "{}", camera.string(libs, &FRIENDLY_NAME).unwrap_or_default());
        // SAFETY: IMFActivate::ActivateObject is at 33; IMFSourceReader::SetStreamSelection is at
        // 4, GetNativeMediaType at 5, and SetCurrentMediaType at 7.
        unsafe {
            let activate: unsafe extern "system" fn(Ptr, *const Guid, *mut Ptr) -> HResult =
                camera.method(33);
            let source = Com::new(|out| activate(camera.0, &IMF_MEDIA_SOURCE, out))?;
            let reader = Com::new(|out| (libs.create_reader)(source.0, ptr::null_mut(), out));
            let source = SourceShutdown(source);
            let reader = match reader {
                Ok(reader) => reader,
                Err(err) => {
                    source.shutdown();
                    return Err(err);
                }
            };
            // From here on dropping `this` shuts down both source and activation cleanly.
            let mut this = Self {
                reader,
                source,
                kind: Kind {
                    format: Format::Jpeg,
                    size: (0, 0),
                    rate: 0,
                    stride: 0,
                    bt709: false,
                    full: false,
                },
                camera,
            };
            let native: unsafe extern "system" fn(Ptr, u32, u32, *mut Ptr) -> HResult =
                this.reader.method(5);
            let kinds = (0..MAX_MEDIA_TYPES)
                .map_while(|at| Com::new(|out| native(this.reader.0, FIRST_VIDEO, at, out)).ok());
            let (media, kind) = kinds
                .filter_map(|media| Kind::of(&media).map(|kind| (media, kind)))
                .min_by_key(|(_, kind)| kind.cost())
                .ok_or("The camera's pictures cannot be read")?;
            // Deselect auxiliary streams (IR/depth/audio) and keep only the first video stream.
            let select: unsafe extern "system" fn(Ptr, u32, i32) -> HResult = this.reader.method(4);
            worked(select(this.reader.0, ALL_STREAMS, 0))?;
            worked(select(this.reader.0, FIRST_VIDEO, 1))?;
            let choose: unsafe extern "system" fn(Ptr, u32, *mut u32, Ptr) -> HResult =
                this.reader.method(7);
            worked(choose(this.reader.0, FIRST_VIDEO, ptr::null_mut(), media.0))?;
            log::info!(target: "camera", "{kind:?}");
            this.kind = kind;
            Ok(this)
        }
    }

    fn shutdown_handle(&self) -> SourceShutdown {
        SourceShutdown(self.source.0.clone_ref())
    }

    /// Waits for the next picture; whether there will be more. `None` is a moment without one.
    fn read(&self) -> Result<Option<Com>, String> {
        let (mut stream, mut flags, mut at, mut sample) = (0u32, 0u32, 0i64, ptr::null_mut());
        // SAFETY: IMFSourceReader::ReadSample is at 9, and all that it writes to is here.
        let result = unsafe {
            let read: unsafe extern "system" fn(
                Ptr,
                u32,
                u32,
                *mut u32,
                *mut u32,
                *mut i64,
                *mut Ptr,
            ) -> HResult = self.reader.method(9);
            read(
                self.reader.0,
                FIRST_VIDEO,
                0,
                &raw mut stream,
                &raw mut flags,
                &raw mut at,
                &raw mut sample,
            )
        };
        let sample = (!sample.is_null()).then_some(Com(sample));
        worked(result)?;
        if flags & READ_ENDED != 0 {
            return Err("The camera stopped".to_owned());
        }
        Ok(sample)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.source.shutdown();
        // SAFETY: IMFActivate::ShutdownObject is at 34, and closes what ActivateObject opened.
        unsafe {
            let close: unsafe extern "system" fn(Ptr) -> HResult = self.camera.method(34);
            let _ = close(self.camera.0);
        }
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    gone: Arc<AtomicBool>,
    source: Option<SourceShutdown>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Camera for Running {
    fn is_gone(&self) -> bool {
        self.gone.load(Relaxed)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Shutting down the media source immediately unblocks `ReadSample` on the camera thread.
        if let Some(source) = self.source.take() {
            source.shutdown();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Opens the camera of this id, or the first one.
pub(super) fn open(id: &str, take: Take) -> Result<Box<dyn Camera>, String> {
    let (stop, gone) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
    let (stops, goes, id) = (stop.clone(), gone.clone(), id.to_owned());
    let (tell, told) = channel();
    let thread = std::thread::Builder::new()
        .name("camera".into())
        .spawn(move || run(&id, take, &stops, &goes, &tell))
        .map_err(|e| e.to_string())?;
    let mut running = Running { stop, gone, source: None, thread: Some(thread) };
    let source = told.recv().unwrap_or_else(|_| Err("The camera did not start".to_owned()))?;
    running.source = Some(source);
    Ok(Box::new(running))
}

fn run(
    id: &str,
    mut take: Take,
    stop: &AtomicBool,
    gone: &AtomicBool,
    tell: &Sender<Result<SourceShutdown, String>>,
) {
    let begun = match Begun::new() {
        Ok(begun) => begun,
        Err(why) => return drop(tell.send(Err(why))),
    };
    // The first picture shows that the camera works: some are refused only then.
    let opened = Reader::open(begun.libs, id).and_then(|reader| reader.read().map(|_| reader));
    let reader = match opened {
        Ok(reader) => reader,
        Err(why) => return drop(tell.send(Err(why))),
    };
    let _ = tell.send(Ok(reader.shutdown_handle()));
    let mut pace = Pace::default();
    while !stop.load(Relaxed) {
        match reader.read() {
            Ok(Some(sample)) if pace.due(Instant::now()) => {
                let _ = with_bytes(&sample, |data| show(&reader.kind, data, &mut take));
            }
            Ok(_) => {}
            Err(why) => {
                if !stop.load(Relaxed) {
                    log::warn!(target: "camera", "{why}");
                    gone.store(true, Relaxed);
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_samples_picture_is_read_out_of_its_buffer() {
        let begun = Begun::new().unwrap();
        let libs = begun.libs;
        let kind = Kind {
            format: Format::Yuy2,
            size: (320, 240),
            rate: 30,
            stride: 0,
            bt709: false,
            full: false,
        };
        let bytes = [90u8, 100, 90, 150].repeat(320 * 240 / 2);
        // SAFETY: IMFMediaBuffer's Lock, Unlock and SetCurrentLength are at 3, 4 and 6, and
        // IMFSample::AddBuffer is at 42; the buffer has room for the bytes.
        let sample = unsafe {
            let sample = Com::new(|out| (libs.create_sample)(out)).unwrap();
            let buffer = Com::new(|out| (libs.create_buffer)(bytes.len() as u32, out)).unwrap();
            let lock: unsafe extern "system" fn(Ptr, *mut *mut u8, *mut u32, *mut u32) -> HResult =
                buffer.method(3);
            let unlock: unsafe extern "system" fn(Ptr) -> HResult = buffer.method(4);
            let set_len: unsafe extern "system" fn(Ptr, u32) -> HResult = buffer.method(6);
            let add: unsafe extern "system" fn(Ptr, Ptr) -> HResult = sample.method(42);
            let mut start = ptr::null_mut();
            assert!(lock(buffer.0, &raw mut start, ptr::null_mut(), ptr::null_mut()) >= 0);
            start.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            assert!(unlock(buffer.0) >= 0 && set_len(buffer.0, bytes.len() as u32) >= 0);
            assert!(add(sample.0, buffer.0) >= 0);
            sample
        };
        let (tell, seen) = channel();
        let mut take: Take = Box::new(move |shot: &Shot<'_>| {
            let [y, u, v] = shot.planes;
            let _ = tell.send((y.width, y.height, y.data[0], u.data[0], v.data[0]));
        });
        with_bytes(&sample, |data| show(&kind, data, &mut take)).unwrap();
        assert_eq!(seen.try_recv(), Ok((320, 240, 90, 100, 150)));
    }

    #[test]
    fn the_smallest_kind_that_is_enough_is_taken() {
        let kind =
            |format, size, rate| Kind { format, size, rate, stride: 0, bt709: false, full: false };
        let kinds = [
            kind(Format::Yuy2, (160, 120), 30),
            kind(Format::Jpeg, (320, 240), 30),
            kind(Format::Yuy2, (640, 480), 5),
            kind(Format::Yuy2, (320, 240), 30),
            kind(Format::Nv12, (1920, 1080), 30),
        ];
        assert_eq!(kinds.iter().min_by_key(|kind| kind.cost()), Some(&kinds[3]));
    }

    #[test]
    fn error_codes_map_to_clear_messages() {
        assert!(worked(ACCESS_DENIED).unwrap_err().contains("privacy"));
        assert!(worked(DEVICE_PREEMPTED).unwrap_err().contains("Another program"));
        assert!(worked(SHARING_VIOLATION).unwrap_err().contains("Another program"));
        assert!(worked(DEVICE_INVALIDATED).unwrap_err().contains("stopped"));
        assert!(worked(NO_CAPTURE_DEVICES).unwrap_err().contains("No camera"));
    }

    #[test]
    fn the_cameras_are_listed_without_one_being_opened() {
        for device in list() {
            assert!(!device.id.is_empty() && !device.name.is_empty());
        }
    }
}
