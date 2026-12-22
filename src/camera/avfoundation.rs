//! **A camera through AVFoundation**, on macOS and iOS: a capture session whose pictures come as
//! NV12 on a queue of their own. The system asks the player before the first one is opened, with
//! the words of the app's `Info.plist`.

use std::ffi::{c_char, c_void};
use std::sync::Mutex;
use std::sync::mpsc::channel;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject};
use objc2::{AnyThread, DefinedClass, class, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSNumber, NSString, ns_string};

use super::{Camera, Pace, Shot, Take};
use crate::room_ui::Device;

type Pixels = *mut c_void;
type Queue = *mut c_void;

/// NV12 from 16 to 235, and from 0 to 255.
const NV12: u32 = 0x3432_3076;
const NV12_FULL: u32 = 0x3432_3066;
const READ_ONLY: u64 = 1;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetImageBuffer(sample: *mut c_void) -> Pixels;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(pixels: Pixels, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pixels: Pixels, flags: u64) -> i32;
    fn CVPixelBufferGetPixelFormatType(pixels: Pixels) -> u32;
    fn CVPixelBufferGetPlaneCount(pixels: Pixels) -> usize;
    fn CVPixelBufferGetWidth(pixels: Pixels) -> usize;
    fn CVPixelBufferGetHeight(pixels: Pixels) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(pixels: Pixels, plane: usize) -> *const u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(pixels: Pixels, plane: usize) -> usize;
    fn CVPixelBufferGetHeightOfPlane(pixels: Pixels, plane: usize) -> usize;
}

// libSystem's.
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Queue;
    fn dispatch_sync_f(queue: Queue, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(queue: Queue);
}

/// An iPhone or iPad gives its pictures as the sensor lies in it. The connection between the camera
/// and its output turns them, and knows how each device's sensors lie.
#[cfg(target_os = "ios")]
mod upright {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSArray;

    /// The app's interface on the screen, as `UIInterfaceOrientation` has it.
    static INTERFACE: AtomicIsize = AtomicIsize::new(1);

    // libSystem's.
    #[repr(C)]
    struct MainQueue([u8; 0]);
    unsafe extern "C" {
        static _dispatch_main_q: MainQueue;
        fn dispatch_async_f(
            queue: *const MainQueue,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    /// UIKit answers on the main thread only.
    extern "C" fn look(_: *mut c_void) {
        // SAFETY: on the main thread, as the main queue is: the app is there, its scenes are a set
        // of objects, and only a window's scene is asked for its orientation, an NSInteger.
        unsafe {
            let app: Option<Retained<AnyObject>> =
                msg_send![class!(UIApplication), sharedApplication];
            let Some(app) = app else { return };
            let scenes: Retained<AnyObject> = msg_send![&*app, connectedScenes];
            let scenes: Retained<NSArray<AnyObject>> = msg_send![&*scenes, allObjects];
            for scene in scenes.to_vec() {
                let window: bool = msg_send![&*scene, isKindOfClass: class!(UIWindowScene)];
                if window {
                    INTERFACE.store(msg_send![&*scene, interfaceOrientation], Relaxed);
                }
            }
        }
    }

    /// Has the interface's orientation read soon.
    pub(super) fn ask() {
        // SAFETY: the main queue is there for as long as the app is, and `look` takes no context.
        unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), look) };
    }

    /// Has the pictures come upright from now on, as the interface was at the last [`ask`].
    pub(super) fn turn(connection: &AnyObject) {
        let Some(wanted) = super::super::video_orientation(INTERFACE.load(Relaxed)) else { return };
        // SAFETY: BOOL and NSInteger properties of a connection, set only where it has them.
        unsafe {
            let can: bool = msg_send![connection, isVideoOrientationSupported];
            if !can {
                return;
            }
            let now: isize = msg_send![connection, videoOrientation];
            // The pipeline is made anew by each setting.
            if now != wanted {
                let () = msg_send![connection, setVideoOrientation: wanted];
            }
        }
    }

    /// Has the pictures come as the others see the player: the player's own mirror is made later.
    pub(super) fn unmirrored(connection: &AnyObject) {
        // SAFETY: BOOL properties of a connection, set in the order that it asks for.
        unsafe {
            let can: bool = msg_send![connection, isVideoMirroringSupported];
            if can {
                let () = msg_send![connection, setAutomaticallyAdjustsVideoMirroring: false];
                let () = msg_send![connection, setVideoMirrored: false];
            }
        }
    }
}

/// What the player is asked for: AVFoundation's name for it, the key of the words that the app's
/// `Info.plist` has for it, and its name here.
pub(super) struct Kind {
    media: &'static str,
    words: &'static str,
    name: &'static str,
}

pub(super) const CAMERA: Kind =
    Kind { media: "vide", words: "NSCameraUsageDescription", name: "camera" };
pub(super) const MICROPHONE: Kind =
    Kind { media: "soun", words: "NSMicrophoneUsageDescription", name: "microphone" };

/// Asks the player, the first time, and waits for the answer.
pub(super) fn allowed(kind: &Kind) -> Result<(), String> {
    let device: &AnyClass = class!(AVCaptureDevice);
    let media = NSString::from_str(kind.media);
    // SAFETY: the class method takes a media type and returns an NSInteger.
    let status: isize = unsafe { msg_send![device, authorizationStatusForMediaType: &*media] };
    let refused =
        || format!("The system's privacy settings do not let the app use the {}", kind.name);
    match status {
        3 => return Ok(()),
        0 => {}
        _ => return Err(refused()),
    }
    // The system ends an app that asks without having said what for.
    let bundle = NSBundle::mainBundle();
    let key = NSString::from_str(kind.words);
    // SAFETY: the method takes a string and returns an object or nil.
    let words: Option<Retained<AnyObject>> =
        unsafe { msg_send![&bundle, objectForInfoDictionaryKey: &*key] };
    if words.is_none() && bundle.bundlePath().to_string().ends_with(".app") {
        return Err(format!("This package of the app may not use the {}", kind.name));
    }
    let (tell, answer) = channel();
    let block = RcBlock::new(move |yes: Bool| {
        let _ = tell.send(yes.as_bool());
    });
    // SAFETY: the class method takes a media type and a block with a BOOL, which it keeps.
    let () = unsafe {
        msg_send![device, requestAccessForMediaType: &*media, completionHandler: &*block]
    };
    if answer.recv().unwrap_or(false) { Ok(()) } else { Err(refused()) }
}

/// Lets this app record while it plays, with its sound still from the speaker.
///
/// # Errors
/// The system did not.
#[cfg(target_os = "ios")]
pub(super) fn record_and_play() -> Result<(), String> {
    /// To the speaker, and to Bluetooth headphones.
    const OPTIONS: usize = 0x8 | 0x20;
    // SAFETY: the shared session is there for as long as the app is, and the method takes a
    // category's name, options and a place for an error.
    let set: bool = unsafe {
        let session: Retained<AnyObject> = msg_send![class!(AVAudioSession), sharedInstance];
        let error: *mut *mut AnyObject = std::ptr::null_mut();
        msg_send![
            &*session,
            setCategory: ns_string!("AVAudioSessionCategoryPlayAndRecord"),
            withOptions: OPTIONS,
            error: error
        ]
    };
    if set { Ok(()) } else { Err("The microphone did not start".to_owned()) }
}

fn devices() -> Vec<Retained<AnyObject>> {
    let media = NSString::from_str(CAMERA.media);
    // SAFETY: the class method takes a media type and returns an array of devices.
    let all: Option<Retained<NSArray<AnyObject>>> =
        unsafe { msg_send![class!(AVCaptureDevice), devicesWithMediaType: &*media] };
    all.map(|all| all.to_vec()).unwrap_or_default()
}

fn about(device: &AnyObject) -> Device {
    // SAFETY: both are string properties of a device.
    let (id, name): (Retained<NSString>, Retained<NSString>) =
        unsafe { (msg_send![device, uniqueID], msg_send![device, localizedName]) };
    Device { id: id.to_string(), name: name.to_string() }
}

/// The cameras there are.
pub(super) fn list() -> Vec<Device> {
    devices().iter().map(|device| about(device)).collect()
}

/// Whether a camera is on the front of a phone or tablet.
fn is_front(device: &AnyObject) -> bool {
    // SAFETY: a device's position is an NSInteger; 2 is the front.
    let position: isize = unsafe { msg_send![device, position] };
    position == 2
}

/// The camera that looks at the player on a phone, and the system's own choice elsewhere.
fn usual() -> Option<Retained<AnyObject>> {
    let facing = devices().into_iter().find(|device| is_front(device));
    facing.or_else(|| {
        let media = NSString::from_str(CAMERA.media);
        // SAFETY: the class method takes a media type and returns a device or nil.
        unsafe { msg_send![class!(AVCaptureDevice), defaultDeviceWithMediaType: &*media] }
    })
}

struct Taking {
    take: Mutex<(Take, Pace)>,
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this one has no Drop of its own.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[name = "EmuforgeCameraDelegate"]
    #[ivars = Taking]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn took(&self, _output: *mut AnyObject, sample: *mut c_void, connection: *mut AnyObject) {
            let Ok(mut taking) = self.ivars().take.lock() else { return };
            let (take, pace) = &mut *taking;
            if sample.is_null() || !pace.due(std::time::Instant::now()) {
                return;
            }
            // The player may turn the device while the camera runs.
            #[cfg(target_os = "ios")]
            {
                // SAFETY: the connection is the session's, which keeps it through this call.
                if let Some(connection) = unsafe { connection.as_ref() } {
                    upright::turn(connection);
                }
                upright::ask();
            }
            #[cfg(not(target_os = "ios"))]
            let _ = connection;
            // SAFETY: the sample is the session's, which keeps it through this call.
            let pixels = unsafe { CMSampleBufferGetImageBuffer(sample) };
            if !pixels.is_null() {
                read(pixels, take);
            }
        }
    }
);

impl Delegate {
    fn new(take: Take) -> Retained<Self> {
        let ivars = Taking { take: Mutex::new((take, Pace::default())) };
        let this = Self::alloc().set_ivars(ivars);
        // SAFETY: NSObject's init has this signature.
        unsafe { msg_send![super(this), init] }
    }
}

/// Hands a picture over while its memory is locked.
fn read(pixels: Pixels, take: &mut Take) {
    // SAFETY: the caller keeps the buffer, whose planes are read only between lock and unlock.
    unsafe {
        let format = CVPixelBufferGetPixelFormatType(pixels);
        if !matches!(format, NV12 | NV12_FULL)
            || CVPixelBufferGetPlaneCount(pixels) != 2
            || CVPixelBufferLockBaseAddress(pixels, READ_ONLY) != 0
        {
            return;
        }
        let plane = |at| {
            let start = CVPixelBufferGetBaseAddressOfPlane(pixels, at);
            let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, at);
            let len = stride * CVPixelBufferGetHeightOfPlane(pixels, at);
            let bytes: &[u8] =
                if start.is_null() { &[] } else { std::slice::from_raw_parts(start, len) };
            (bytes, stride)
        };
        let size = (CVPixelBufferGetWidth(pixels), CVPixelBufferGetHeight(pixels));
        if let Some(shot) = Shot::nv12(plane(0), plane(1), size, format == NV12_FULL) {
            take(&shot);
        }
        CVPixelBufferUnlockBaseAddress(pixels, READ_ONLY);
    }
}

struct Running {
    session: Retained<AnyObject>,
    output: Retained<AnyObject>,
    device: Retained<AnyObject>,
    _delegate: Retained<Delegate>,
    queue: Queue,
}

// SAFETY: a capture session and its parts may be used on any thread, one at a time, as this value
// is; the delegate is called on its queue only, and has a lock.
unsafe impl Send for Running {}

impl Camera for Running {
    fn is_gone(&self) -> bool {
        // SAFETY: a BOOL property of a device.
        let there: bool = unsafe { msg_send![&*self.device, isConnected] };
        !there
    }

    fn looks_at_player(&self) -> bool {
        cfg!(target_os = "ios") && is_front(&self.device)
    }
}

extern "C" fn nothing(_: *mut c_void) {}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: the session stops, the output lets go of the delegate, and whatever is still on
        // the queue ends before the queue and the delegate go.
        unsafe {
            let () = msg_send![&*self.session, stopRunning];
            let none: *const AnyObject = std::ptr::null();
            let no_queue: Queue = std::ptr::null_mut();
            let () = msg_send![&*self.output, setSampleBufferDelegate: none, queue: no_queue.cast::<AnyObject>()];
            dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            dispatch_release(self.queue);
        }
    }
}

/// Opens the camera of this id, or the usual one.
pub(super) fn open(id: &str, take: Take) -> Result<Box<dyn Camera>, String> {
    let device = if id.is_empty() {
        usual().ok_or("No camera was found")?
    } else {
        devices()
            .into_iter()
            .find(|device| about(device).id == id)
            .ok_or("The camera is not connected")?
    };
    allowed(&CAMERA)?;
    #[cfg(target_os = "ios")]
    upright::ask();
    log::info!(target: "camera", "{}", about(&device).name);
    // SAFETY: each message is one of the class it is sent to, with the types that its
    // documentation gives; `new` returns a new object.
    unsafe {
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let input: Option<Retained<AnyObject>> = msg_send![
            class!(AVCaptureDeviceInput), deviceInputWithDevice: &*device, error: &raw mut error
        ];
        let input = input.ok_or("The camera did not start: another program may use it")?;
        let session: Retained<AnyObject> = msg_send![class!(AVCaptureSession), new];
        let output: Retained<AnyObject> = msg_send![class!(AVCaptureVideoDataOutput), new];
        let () = msg_send![&*session, beginConfiguration];
        let preset = ns_string!("AVCaptureSessionPreset640x480");
        let can: bool = msg_send![&*session, canSetSessionPreset: preset];
        if can {
            let () = msg_send![&*session, setSessionPreset: preset];
        }
        let takes: bool = msg_send![&*session, canAddInput: &*input];
        let gives: bool = msg_send![&*session, canAddOutput: &*output];
        if !takes || !gives {
            return Err("The camera's pictures cannot be read".to_owned());
        }
        let () = msg_send![&*session, addInput: &*input];
        let () = msg_send![&*session, addOutput: &*output];
        let settings = NSDictionary::from_slices(
            &[ns_string!("PixelFormatType")],
            &[&*NSNumber::new_u32(NV12)],
        );
        let () = msg_send![&*output, setVideoSettings: &*settings];
        let () = msg_send![&*output, setAlwaysDiscardsLateVideoFrames: true];
        let delegate = Delegate::new(take);
        let queue = dispatch_queue_create(c"org.emuforge.camera".as_ptr(), std::ptr::null());
        let () = msg_send![&*output, setSampleBufferDelegate: &*delegate, queue: queue.cast::<AnyObject>()];
        #[cfg(target_os = "ios")]
        {
            let media = NSString::from_str(CAMERA.media);
            let connection: Option<Retained<AnyObject>> =
                msg_send![&*output, connectionWithMediaType: &*media];
            if let Some(connection) = connection {
                upright::unmirrored(&connection);
                upright::turn(&connection);
            }
        }
        let () = msg_send![&*session, commitConfiguration];
        let running = Running { session, output, device, _delegate: delegate, queue };
        let () = msg_send![&*running.session, startRunning];
        let runs: bool = msg_send![&*running.session, isRunning];
        if !runs {
            return Err("The camera did not start: another program may use it".to_owned());
        }
        Ok(Box::new(running))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "CoreMedia", kind = "framework")]
    unsafe extern "C" {
        fn CVPixelBufferCreate(
            allocator: *const c_void,
            width: usize,
            height: usize,
            format: u32,
            attributes: *const c_void,
            out: *mut Pixels,
        ) -> i32;
        fn CMVideoFormatDescriptionCreateForImageBuffer(
            allocator: *const c_void,
            pixels: Pixels,
            out: *mut *const c_void,
        ) -> i32;
        fn CMSampleBufferCreateReadyWithImageBuffer(
            allocator: *const c_void,
            pixels: Pixels,
            format: *const c_void,
            timing: *const Timing,
            out: *mut *mut c_void,
        ) -> i32;
        fn CFRelease(object: *const c_void);
    }

    #[repr(C)]
    #[derive(Default)]
    struct Time(i64, i32, u32, i64);
    #[repr(C)]
    #[derive(Default)]
    struct Timing(Time, Time, Time);

    #[test]
    fn a_sample_of_the_sessions_reaches_the_taker_through_the_delegate() {
        let (tell, seen) = channel();
        let delegate = Delegate::new(Box::new(move |shot: &Shot<'_>| {
            let [y, u, v] = shot.planes;
            let last = |p: super::super::Plane<'_>| {
                p.data[(p.height - 1) * p.stride + (p.width - 1) * p.step]
            };
            let _ = tell.send((y.width, y.height, last(y), last(u), last(v), shot.full));
        }));
        // SAFETY: the buffer, its description and its sample are made and let go here, and each
        // pointer is written before it is read.
        unsafe {
            let mut pixels = std::ptr::null_mut();
            let none = std::ptr::null();
            assert_eq!(CVPixelBufferCreate(none, 322, 242, NV12, none, &raw mut pixels), 0);
            assert_eq!(CVPixelBufferLockBaseAddress(pixels, 0), 0);
            for plane in 0..2 {
                let start = CVPixelBufferGetBaseAddressOfPlane(pixels, plane).cast_mut();
                let len = CVPixelBufferGetBytesPerRowOfPlane(pixels, plane)
                    * CVPixelBufferGetHeightOfPlane(pixels, plane);
                for at in 0..len {
                    *start.add(at) = if plane == 0 { 77 } else { [90, 200][at % 2] };
                }
            }
            CVPixelBufferUnlockBaseAddress(pixels, 0);
            let (mut format, mut sample) = (none, std::ptr::null_mut());
            let made = CMVideoFormatDescriptionCreateForImageBuffer(none, pixels, &raw mut format);
            assert_eq!(made, 0);
            let timing = Timing::default();
            let made = CMSampleBufferCreateReadyWithImageBuffer(
                none,
                pixels,
                format,
                &raw const timing,
                &raw mut sample,
            );
            assert_eq!(made, 0);
            let nil: *mut AnyObject = std::ptr::null_mut();
            let () = msg_send![
                &*delegate, captureOutput: nil, didOutputSampleBuffer: sample, fromConnection: nil
            ];
            CFRelease(sample);
            CFRelease(format);
            CFRelease(pixels);
        }
        assert_eq!(seen.try_recv(), Ok((322, 242, 77, 90, 200, false)));
    }

    #[test]
    fn the_cameras_are_listed_without_one_being_opened() {
        for device in list() {
            assert!(!device.id.is_empty() && !device.name.is_empty());
        }
    }
}
