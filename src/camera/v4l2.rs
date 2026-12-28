//! **A camera through V4L2**, Linux's own interface, with no library: the driver's buffers are
//! mapped, and each picture is read where the driver put it.
//!
//! A camera that only libcamera or PipeWire offers (some laptops' and phones' MIPI cameras) has no
//! picture here that can be used, and is not listed.

use std::ffi::{CStr, c_int, c_ulong, c_void};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;

use super::{ASKED, ASKED_RATE, Camera, Pace, Shot, Take};
use crate::room_ui::Device;

// The kernel's `linux/videodev2.h`, for 64-bit systems.
const QUERYCAP: u32 = 0x8068_5600;
const ENUM_FMT: u32 = 0xc040_5602;
const S_FMT: u32 = 0xc0d0_5605;
const REQBUFS: u32 = 0xc014_5608;
const QUERYBUF: u32 = 0xc058_5609;
const QBUF: u32 = 0xc058_560f;
const DQBUF: u32 = 0xc058_5611;
const STREAMON: u32 = 0x4004_5612;
const STREAMOFF: u32 = 0x4004_5613;
const S_PARM: u32 = 0xc0cc_5616;

const CAPTURE: u32 = 1;
const MMAP: u32 = 1;
const CAN_CAPTURE: u32 = 1;
const CAN_STREAM: u32 = 0x0400_0000;
const HAS_DEVICE_CAPS: u32 = 0x8000_0000;
/// The picture in this buffer is damaged.
const DAMAGED: u32 = 0x40;
/// V4L2 colorspace / YCbCr encoding / quantization constants (`linux/videodev2.h`).
const COLORSPACE_REC709: u32 = 3;
const COLORSPACE_JPEG: u32 = 7;
const YCBCR_DEFAULT: u32 = 0;
const YCBCR_709: u32 = 2;
const YCBCR_XV709: u32 = 4;
const QUANTIZATION_FULL: u32 = 1;
/// How many pictures the driver has room for.
const BUFFERS: u32 = 4;

const fn fourcc(name: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*name)
}
const YUYV: u32 = fourcc(b"YUYV");
const NV12: u32 = fourcc(b"NV12");
const YU12: u32 = fourcc(b"YU12");
const MJPG: u32 = fourcc(b"MJPG");
const JPEG: u32 = fourcc(b"JPEG");
/// What is read, the cheapest first.
const READ: [u32; 5] = [YUYV, NV12, YU12, MJPG, JPEG];

#[repr(C)]
#[derive(Clone, Copy)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FormatDesc {
    index: u32,
    kind: u32,
    flags: u32,
    description: [u8; 32],
    pixels: u32,
    mbus: u32,
    reserved: [u32; 3],
}

/// `v4l2_format` with its picture's part (`v4l2_pix_format`), in the union's room.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    padding: u32,
    width: u32,
    height: u32,
    pixels: u32,
    field: u32,
    stride: u32,
    size: u32,
    colorspace: u32,
    private: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
    rest: [u32; 38],
}

/// `v4l2_streamparm` with its camera's part.
#[repr(C)]
#[derive(Clone, Copy)]
struct Parameters {
    kind: u32,
    capability: u32,
    mode: u32,
    numerator: u32,
    denominator: u32,
    rest: [u32; 46],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Buffer {
    index: u32,
    kind: u32,
    used: u32,
    flags: u32,
    field: u32,
    padding: u32,
    timestamp: [i64; 2],
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    /// Where it is mapped from, of the kernel's union.
    offset: u64,
    length: u32,
    reserved: [u32; 3],
}

const _: () = assert!(size_of::<Capability>() == 104);
const _: () = assert!(size_of::<FormatDesc>() == 64);
const _: () = assert!(size_of::<Format>() == 208);
const _: () = assert!(size_of::<Parameters>() == 204);
const _: () = assert!(size_of::<Request>() == 20);
const _: () = assert!(size_of::<Buffer>() == 88);

/// The kernel's call, which the tests answer themselves.
type Ioctl = fn(RawFd, u32, *mut c_void) -> c_int;

fn kernel(fd: RawFd, request: u32, about: *mut c_void) -> c_int {
    // SAFETY: each caller gives the structure that the request is for, by `ask`.
    unsafe { libc::ioctl(fd, c_ulong::from(request) as _, about) }
}

/// A device's file.
struct File {
    fd: OwnedFd,
    ioctl: Ioctl,
}

impl File {
    /// Asks the driver something, again when a signal came in between.
    fn ask<T: Copy>(&self, request: u32, about: &mut T) -> io::Result<()> {
        // The number has the structure's size in it.
        debug_assert_eq!(request >> 16 & 0x3fff, size_of::<T>() as u32);
        loop {
            if (self.ioctl)(self.fd.as_raw_fd(), request, std::ptr::from_mut(about).cast()) >= 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    /// Its name, when it is a camera.
    fn camera(&self) -> io::Result<Option<(String, String)>> {
        let mut can = Capability {
            driver: [0; 16],
            card: [0; 32],
            bus: [0; 32],
            version: 0,
            capabilities: 0,
            device_caps: 0,
            reserved: [0; 3],
        };
        self.ask(QUERYCAP, &mut can)?;
        let caps = if can.capabilities & HAS_DEVICE_CAPS != 0 {
            can.device_caps
        } else {
            can.capabilities
        };
        if caps & CAN_CAPTURE == 0 || caps & CAN_STREAM == 0 || self.formats().is_empty() {
            return Ok(None);
        }
        let text = |bytes: &[u8]| {
            CStr::from_bytes_until_nul(bytes).map_or_else(
                |_| String::from_utf8_lossy(bytes).into_owned(),
                |text| text.to_string_lossy().into_owned(),
            )
        };
        let name = text(&can.card);
        let id = format!("{name} ({})", text(&can.bus));
        Ok(Some((id, name)))
    }

    /// What it offers of what is read here, the cheapest first.
    fn formats(&self) -> Vec<u32> {
        let mut has = Vec::new();
        for index in 0..64 {
            let mut one = FormatDesc {
                index,
                kind: CAPTURE,
                flags: 0,
                description: [0; 32],
                pixels: 0,
                mbus: 0,
                reserved: [0; 3],
            };
            if self.ask(ENUM_FMT, &mut one).is_err() {
                break;
            }
            has.push(one.pixels);
        }
        READ.into_iter().filter(|format| has.contains(format)).collect()
    }
}

fn open_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    Ok(File { fd: file.into(), ioctl: kernel })
}

/// The devices' files, the first one first.
fn paths() -> Vec<std::path::PathBuf> {
    let Ok(found) = std::fs::read_dir("/dev") else { return Vec::new() };
    let mut numbers: Vec<u32> = found
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.strip_prefix("video")?.parse().ok())
        .collect();
    numbers.sort_unstable();
    numbers.into_iter().map(|n| format!("/dev/video{n}").into()).collect()
}

/// The cameras that can be opened.
pub(super) fn list() -> Vec<Device> {
    let mut all = Vec::new();
    for path in paths() {
        if let Ok(Some((id, name))) = open_file(&path).and_then(|file| file.camera()) {
            all.push(Device { id, name });
        }
    }
    all
}

/// What an error of the system means for the player.
fn words(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(libc::EBUSY) => "Another program uses the camera".to_owned(),
        Some(libc::EACCES | libc::EPERM) => {
            "The system does not let this user open the camera (its group is often \"video\")"
                .to_owned()
        }
        Some(libc::ENODEV | libc::ENXIO | libc::ENOENT) => "The camera is not connected".to_owned(),
        _ => format!("The camera did not start: {error}"),
    }
}

/// Opens the camera of this id, or the first working one.
pub(super) fn open(id: &str, take: Take) -> Result<Box<dyn Camera>, String> {
    let mut refused = None;
    let mut start_error = None;
    let mut take = Some(take);
    for path in paths() {
        match open_file(&path).and_then(|file| Ok((file.camera()?, file))) {
            Ok((Some((found, name)), file)) if id.is_empty() || found == id => {
                let current_take = take.take().expect("take is restored on failure");
                match start(file, current_take) {
                    Ok(running) => {
                        log::info!(target: "camera", "{}: {name}", path.display());
                        return Ok(Box::new(running));
                    }
                    Err((why, returned_take)) => {
                        if !id.is_empty() {
                            return Err(why);
                        }
                        log::debug!(target: "camera", "{}: {name}: {why}", path.display());
                        start_error = start_error.or(Some(why));
                        take = Some(returned_take);
                    }
                }
            }
            Ok(_) => {}
            Err(e) => refused = refused.or(Some(e)),
        }
    }
    Err(match (start_error, refused) {
        (Some(why), _) => why,
        (None, Some(e)) if id.is_empty() => words(&e),
        _ if id.is_empty() => "No camera was found".to_owned(),
        _ => "The camera is not connected".to_owned(),
    })
}

/// A buffer of the driver's, in this program's memory.
struct Mapped {
    at: *mut c_void,
    len: usize,
}

// SAFETY: the memory is this value's alone, wherever it is used.
unsafe impl Send for Mapped {}

impl Mapped {
    fn new(fd: RawFd, len: usize, offset: u64) -> io::Result<Self> {
        // SAFETY: the driver gave this length and offset for the buffer, and the memory is new.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                offset as libc::off_t,
            )
        };
        if at == libc::MAP_FAILED { Err(io::Error::last_os_error()) } else { Ok(Self { at, len }) }
    }

    /// The bytes of a picture, while the driver has lent the buffer.
    fn bytes(&self, used: usize) -> &[u8] {
        // SAFETY: it is mapped for `len` bytes until this is dropped, and the driver writes to a
        // buffer only between QBUF and DQBUF.
        unsafe { std::slice::from_raw_parts(self.at.cast(), used.min(self.len)) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: it was mapped with this address and length.
        unsafe { libc::munmap(self.at, self.len) };
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    gone: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Camera for Running {
    fn is_gone(&self) -> bool {
        self.gone.load(Relaxed)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How the pictures come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    pixels: u32,
    width: usize,
    height: usize,
    stride: usize,
    bt709: bool,
    full: bool,
}

/// Matrix and range reported by a V4L2 `v4l2_pix_format`.
fn color(format: &Format) -> (bool, bool) {
    let bt709 = match format.ycbcr_enc {
        YCBCR_709 | YCBCR_XV709 => true,
        YCBCR_DEFAULT if format.colorspace == COLORSPACE_REC709 => true,
        _ => false,
    };
    let full = format.quantization == QUANTIZATION_FULL
        || (format.quantization == 0 && format.colorspace == COLORSPACE_JPEG);
    (bt709, full)
}

/// Has the driver choose the size nearest to what is asked, and maps its buffers.
fn prepare(file: &File) -> io::Result<(Layout, Vec<Mapped>)> {
    let mut chosen = None;
    for pixels in file.formats() {
        let mut format = Format {
            kind: CAPTURE,
            padding: 0,
            width: ASKED.0,
            height: ASKED.1,
            pixels,
            field: 1,
            stride: 0,
            size: 0,
            colorspace: 0,
            private: 0,
            flags: 0,
            ycbcr_enc: 0,
            quantization: 0,
            xfer_func: 0,
            rest: [0; 38],
        };
        file.ask(S_FMT, &mut format)?;
        if format.pixels == pixels && format.width >= 2 && format.height >= 2 {
            chosen = Some(format);
            break;
        }
    }
    let format = chosen.ok_or_else(|| io::Error::other("no picture that can be read"))?;
    // Not every driver can, and then the pictures are thinned out (`Pace`).
    let mut rate = Parameters {
        kind: CAPTURE,
        capability: 0,
        mode: 0,
        numerator: 1,
        denominator: ASKED_RATE,
        rest: [0; 46],
    };
    let _ = file.ask(S_PARM, &mut rate);
    let mut request =
        Request { count: BUFFERS, kind: CAPTURE, memory: MMAP, capabilities: 0, flags: 0 };
    file.ask(REQBUFS, &mut request)?;
    let mut buffers = Vec::new();
    for index in 0..request.count {
        let mut buffer = buffer(index);
        file.ask(QUERYBUF, &mut buffer)?;
        buffers.push(Mapped::new(file.fd.as_raw_fd(), buffer.length as usize, buffer.offset)?);
        file.ask(QBUF, &mut buffer)?;
    }
    if buffers.is_empty() {
        return Err(io::Error::other("the driver gave no buffers"));
    }
    file.ask(STREAMON, &mut (CAPTURE as c_int))?;
    let (bt709, full) = color(&format);
    let layout = Layout {
        pixels: format.pixels,
        width: format.width as usize,
        height: format.height as usize,
        stride: format.stride as usize,
        bt709,
        full,
    };
    Ok((layout, buffers))
}

fn buffer(index: u32) -> Buffer {
    Buffer {
        index,
        kind: CAPTURE,
        used: 0,
        flags: 0,
        field: 0,
        padding: 0,
        timestamp: [0; 2],
        timecode: [0; 4],
        sequence: 0,
        memory: MMAP,
        offset: 0,
        length: 0,
        reserved: [0; 3],
    }
}

fn start(file: File, mut take: Take) -> Result<Running, (String, Take)> {
    let (layout, buffers) = match prepare(&file) {
        Ok(ready) => ready,
        Err(e) => return Err((words(&e), take)),
    };
    log::info!(
        target: "camera", "{}x{} {}", layout.width, layout.height,
        String::from_utf8_lossy(&layout.pixels.to_le_bytes())
    );
    let stop = Arc::<AtomicBool>::default();
    let gone = Arc::<AtomicBool>::default();
    let (stops, ended) = (stop.clone(), gone.clone());
    let thread = match std::thread::Builder::new().name("camera".to_owned()).spawn(move || {
        if let Err(e) = run(&file, layout, &buffers, &stops, &mut take) {
            log::warn!(target: "camera", "{e}");
            ended.store(true, Relaxed);
        }
        // Stop streaming before unmapping buffers and closing the device descriptor.
        let _ = file.ask(STREAMOFF, &mut (CAPTURE as c_int));
        drop(buffers);
        drop(file);
    }) {
        Ok(thread) => thread,
        Err(e) => return Err((e.to_string(), Box::new(|_| {}))),
    };
    Ok(Running { stop, gone, thread: Some(thread) })
}

fn run(
    file: &File,
    layout: Layout,
    buffers: &[Mapped],
    stop: &AtomicBool,
    take: &mut Take,
) -> io::Result<()> {
    let mut pace = Pace::default();
    while !stop.load(Relaxed) {
        let mut wait = libc::pollfd { fd: file.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: it is one structure, which lives through the call.
        let ready = unsafe { libc::poll(&raw mut wait, 1, 200) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if ready == 0 {
            continue;
        }
        let mut filled = buffer(0);
        match file.ask(DQBUF, &mut filled) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if wait.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                    return Err(io::Error::other("the camera stopped"));
                }
                continue;
            }
            Err(e) => return Err(e),
        }
        if let Some(memory) = buffers.get(filled.index as usize)
            && filled.flags & DAMAGED == 0
            && pace.due(std::time::Instant::now())
        {
            read(layout, memory.bytes(filled.used as usize), take);
        }
        file.ask(QBUF, &mut buffer(filled.index))?;
    }
    Ok(())
}

/// Hands a picture over. One that stopped in the middle is left out.
fn read(layout: Layout, data: &[u8], take: &mut Take) {
    let size = (layout.width, layout.height);
    let shot = match layout.pixels {
        YUYV => Shot::yuyv(data, layout.stride, size)
            .map(|shot| shot.with_color(layout.bt709, layout.full)),
        NV12 => data
            .split_at_checked(layout.stride * layout.height)
            .and_then(|(y, uv)| {
                Shot::nv12((y, layout.stride), (uv, layout.stride), size, layout.full)
            })
            .map(|shot| shot.with_color(layout.bt709, layout.full)),
        YU12 => Shot::planar(data, layout.stride, size)
            .map(|shot| shot.with_color(layout.bt709, layout.full)),
        _ => {
            if let Some((data, size)) = super::jpeg(data)
                && let Some(shot) = Shot::jpeg(&data, size)
            {
                take(&shot);
            }
            return;
        }
    };
    if let Some(shot) = shot {
        take(&shot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    /// The driver of a camera that is not there: which buffers it has, and its pictures' number.
    static QUEUED: Mutex<(Vec<u32>, u32)> = Mutex::new((Vec::new(), 0));
    const SIZE: u32 = 640 * 2 * 480;

    fn fail(error: c_int) -> c_int {
        // SAFETY: the location is this thread's own.
        unsafe { *libc::__errno_location() = error };
        -1
    }

    fn driver(fd: RawFd, request: u32, about: *mut c_void) -> c_int {
        let mut queued = QUEUED.lock().unwrap();
        // SAFETY: `File::ask` gives the structure that each request is for.
        unsafe {
            match request {
                QUERYCAP => {
                    let can = &mut *about.cast::<Capability>();
                    can.card[..6].copy_from_slice(b"Tester");
                    can.bus[..3].copy_from_slice(b"usb");
                    can.capabilities = HAS_DEVICE_CAPS | CAN_CAPTURE | CAN_STREAM;
                    can.device_caps = CAN_CAPTURE | CAN_STREAM;
                }
                ENUM_FMT => {
                    let format = &mut *about.cast::<FormatDesc>();
                    match format.index {
                        0 => format.pixels = MJPG,
                        1 => format.pixels = YUYV,
                        _ => return fail(libc::EINVAL),
                    }
                }
                S_FMT => {
                    let format = &mut *about.cast::<Format>();
                    // It has one size only.
                    (format.width, format.height) = (640, 480);
                    (format.stride, format.size) = (1280, SIZE);
                }
                S_PARM => return fail(libc::ENOTTY),
                REQBUFS => (*about.cast::<Request>()).count = 2,
                QUERYBUF => {
                    let buffer = &mut *about.cast::<Buffer>();
                    buffer.length = SIZE;
                    buffer.offset = u64::from(buffer.index * SIZE.next_multiple_of(4096));
                }
                QBUF => queued.0.push((*about.cast::<Buffer>()).index),
                STREAMON | STREAMOFF => {}
                DQBUF => {
                    if queued.1 == 3 {
                        return fail(libc::ENODEV);
                    }
                    let buffer = &mut *about.cast::<Buffer>();
                    if queued.0.is_empty() {
                        return fail(libc::EAGAIN);
                    }
                    buffer.index = queued.0.remove(0);
                    buffer.used = SIZE;
                    queued.1 += 1;
                    let bytes = [100 + queued.1 as u8, 90].repeat(SIZE as usize / 2);
                    let at = buffer.index * SIZE.next_multiple_of(4096);
                    libc::pwrite(fd, bytes.as_ptr().cast(), bytes.len(), i64::from(at));
                    drop(queued);
                    std::thread::sleep(Duration::from_millis(70));
                }
                _ => return fail(libc::ENOTTY),
            }
        }
        0
    }

    #[test]
    fn a_cameras_pictures_are_read_from_the_drivers_buffers_until_it_goes_away() {
        // SAFETY: the name is a C string, and the file is this test's own from here on.
        let fd = unsafe {
            let fd = libc::memfd_create(c"camera".as_ptr(), 0);
            assert!(
                fd >= 0 && libc::ftruncate(fd, i64::from(SIZE.next_multiple_of(4096)) * 2) == 0
            );
            OwnedFd::from_raw_fd(fd)
        };
        let file = File { fd, ioctl: driver };
        let about = file.camera().unwrap().unwrap();
        assert_eq!(about, ("Tester (usb)".to_owned(), "Tester".to_owned()));
        let (tell, seen) = mpsc::channel();
        let take: Take = Box::new(move |shot| {
            let y = shot.planes[0];
            let _ = tell.send((y.width, y.height, y.data[0], shot.planes[1].data[0]));
        });
        let running = start(file, take).map_err(|(e, _)| e).unwrap();
        for n in 1..=3 {
            let shot = seen.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(shot, (640, 480, 100 + n, 90));
        }
        assert!(seen.recv_timeout(Duration::from_secs(5)).is_err(), "it went away");
        assert!(running.is_gone());
    }

    #[test]
    fn what_the_system_says_is_in_words() {
        assert!(words(&io::Error::from_raw_os_error(libc::EBUSY)).contains("Another program"));
        assert!(words(&io::Error::from_raw_os_error(libc::EACCES)).contains("does not let"));
        assert!(words(&io::Error::from_raw_os_error(libc::ENXIO)).contains("not connected"));
    }

    #[test]
    fn v4l2_colorspace_and_quantization_are_detected() {
        let mut format = Format {
            kind: CAPTURE,
            padding: 0,
            width: 640,
            height: 480,
            pixels: NV12,
            field: 1,
            stride: 640,
            size: 640 * 480 * 3 / 2,
            colorspace: COLORSPACE_REC709,
            private: 0,
            flags: 0,
            ycbcr_enc: YCBCR_DEFAULT,
            quantization: 0,
            xfer_func: 0,
            rest: [0; 38],
        };
        assert_eq!(color(&format), (true, false));
        format.quantization = QUANTIZATION_FULL;
        assert_eq!(color(&format), (true, true));
        format.colorspace = COLORSPACE_JPEG;
        format.ycbcr_enc = YCBCR_DEFAULT;
        format.quantization = 0;
        assert_eq!(color(&format), (false, true));
    }
}
