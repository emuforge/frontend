//! **This device's microphone and camera in a room**: captured, encoded and sent as the browser's
//! are (`forge_stream::room`): H.264 in 240x180 at 15 pictures a second, and Opus of one channel in
//! packets of 20 ms.
//!
//! The window asks ([`RoomCapture::ask`]) and hears what came of it ([`RoomCapture::said`]);
//! everything that can take a moment is on other threads: `room-devices` opens and closes the
//! devices, the camera's own thread encodes its pictures, and `room-voice` the sound. Encoded
//! frames go to the room's socket through an [`Outbox`], which leaves pictures out before sound
//! when the connection is behind. Both devices are closed when a room starts, and nothing opens
//! them but the person's own press.
//!
//! **Echo.** The system's echo canceller is used where it offers one ([`forge_app::mic`]).
//! [`Gate`] sends nothing while nobody speaks, in every case.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use forge_stream::room::{MEDIA_AUDIO_OPUS, MEDIA_VIDEO, encode_client_frame};

use crate::camera::{self, Camera, Shot, Small};
use crate::draw::Image;
use crate::room_ui::Device;
use crate::voice::{PACKET, RATE, Speaking};

/// The size of the pictures, as the browser sends them.
pub const PICTURE: (usize, usize) = (240, 180);
/// Their bits a second.
const PICTURE_BITS: u32 = 350_000;
/// How many pictures there are from one key frame to the next: 4 seconds, as the browser's.
const KEY_EVERY: u32 = camera::RATE * 4;
/// The sound's bits a second.
const SOUND_BITS: i32 = 32_000;

/// **What waits for the room's socket**, whose thread takes it ([`Outbox::take`]).
#[derive(Default)]
pub struct Outbox {
    waiting: Mutex<VecDeque<(u8, Vec<u8>)>>,
    /// Pictures were left out: the next one has to be a key frame.
    key_wanted: AtomicBool,
}

impl Outbox {
    /// The most pictures that wait: a quarter of a second of them.
    const PICTURES: usize = 4;
    /// The most packets of sound that wait: half a second.
    const SOUNDS: usize = 25;

    fn put(&self, kind: u8, flags: u8, payload: &[u8]) {
        let Some(frame) = encode_client_frame(kind, flags, payload) else { return };
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let same = waiting.iter().filter(|(k, _)| *k == kind).count();
        if kind == MEDIA_VIDEO && same >= Self::PICTURES {
            // What follows predicts from each of them, so all of them are of no use any more.
            waiting.retain(|(k, _)| *k != MEDIA_VIDEO);
            self.key_wanted.store(true, Relaxed);
            return;
        }
        if kind == MEDIA_AUDIO_OPUS
            && same >= Self::SOUNDS
            && let Some(oldest) = waiting.iter().position(|(k, _)| *k == kind)
        {
            waiting.remove(oldest);
        }
        waiting.push_back((kind, frame));
    }

    /// The next frame to send.
    pub fn take(&self) -> Option<Vec<u8>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).pop_front().map(|(_, f)| f)
    }

    /// Someone new is in the room, who sees a camera from its next key frame on.
    pub fn want_key(&self) {
        self.key_wanted.store(true, Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn put_for_test(&self, kind: u8, byte: u8) {
        self.put(kind, 0, &[byte]);
    }

    fn forget(&self, kind: u8) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.retain(|(k, _)| *k != kind);
    }
}

/// The camera's pictures as the room's stream: constrained baseline, a key frame when it is wanted
/// and every [`KEY_EVERY`] pictures, with its parameters in it.
pub struct PictureEncoder {
    encoder: openh264::encoder::Encoder,
    small: Small,
    since_key: u32,
}

impl PictureEncoder {
    /// An encoder.
    ///
    /// # Errors
    /// openh264 did not start.
    pub fn new() -> Result<Self, String> {
        use openh264::encoder::{
            BitRate, Complexity, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, Profile,
            RateControlMode, SpsPpsStrategy, UsageType, VuiConfig,
        };
        let config = EncoderConfig::new()
            .usage_type(UsageType::CameraVideoRealTime)
            .profile(Profile::Baseline)
            .complexity(Complexity::Low)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(PICTURE_BITS))
            .max_frame_rate(FrameRate::from_hz(camera::RATE as f32))
            .intra_frame_period(IntraFramePeriod::from_num_frames(KEY_EVERY))
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .scene_change_detect(false)
            .skip_frames(true)
            .num_threads(1)
            .vui(VuiConfig::bt709());
        let api = openh264::OpenH264API::from_source();
        let encoder = Encoder::with_api_config(api, config).map_err(|e| e.to_string())?;
        Ok(Self { encoder, small: Small::new(PICTURE.0, PICTURE.1), since_key: 0 })
    }

    /// Encodes a camera's picture. `out` gets the frame, which is empty where one is left out to
    /// keep to the bitrate; whether it is a key frame.
    ///
    /// # Errors
    /// openh264 failed.
    pub fn encode(
        &mut self,
        shot: &Shot<'_>,
        key: bool,
        out: &mut Vec<u8>,
    ) -> Result<bool, String> {
        self.small.take(shot);
        if key || self.since_key >= KEY_EVERY {
            self.encoder.force_intra_frame();
        }
        let stream = self.encoder.encode(&self.small).map_err(|e| e.to_string())?;
        out.clear();
        stream.write_vec(out);
        use openh264::encoder::FrameType;
        let is_key = matches!(stream.frame_type(), FrameType::IDR | FrameType::I);
        self.since_key = if is_key { 1 } else { self.since_key + 1 };
        Ok(is_key)
    }

    /// The last picture as it was encoded, for this device's own tile, as in a mirror or as it is.
    #[must_use]
    pub fn preview(&self, mirrored: bool) -> Image {
        Image::new(self.small.rgba(mirrored), (PICTURE.0 as u32, PICTURE.1 as u32))
    }
}

/// **Whether a packet of the microphone's is sent**: one that is clearly louder than the room's
/// own noise is, with the packet before it and those of a moment after it, so that no word is cut.
/// The noise is what is heard at the quietest times; what is as loud as speech is always sent.
pub struct Gate {
    noise: f32,
    open_for: u32,
}

impl Default for Gate {
    fn default() -> Self {
        Self { noise: Self::QUIET / Self::CLEAR, open_for: 0 }
    }
}

impl Gate {
    /// Below this nothing is sent, however quiet it is: -54 dB.
    const QUIET: f32 = 65.0;
    /// From this on everything is: -34 dB.
    const LOUD: f32 = 650.0;
    /// How much louder than the noise a voice is: 9 dB.
    const CLEAR: f32 = 2.8;
    /// How many packets go on after the last loud one: 400 ms.
    const HOLD: u32 = 20;
    /// How fast the noise is taken to grow, for a packet: twice as loud in 5 seconds.
    const GROWS: f32 = 1.0028;

    /// Whether this packet is sent.
    pub fn hear(&mut self, samples: &[i16]) -> bool {
        let sum: f32 = samples.iter().map(|&s| f32::from(s) * f32::from(s)).sum();
        let level = (sum / samples.len().max(1) as f32).sqrt();
        self.noise = level.max(1.0).min(self.noise * Self::GROWS);
        let least = (self.noise * Self::CLEAR).clamp(Self::QUIET, Self::LOUD);
        if level >= least {
            self.open_for = Self::HOLD;
        } else {
            self.open_for = self.open_for.saturating_sub(1);
        }
        self.open_for > 0
    }
}

/// The microphone's samples as the room's packets.
pub struct SoundEncoder {
    encoder: opus::Encoder,
    gate: Gate,
    speaking: Speaking,
    waiting: Vec<i16>,
    /// The packet before the one at hand, which is sent when the gate opens.
    before: Vec<i16>,
    was_open: bool,
}

impl SoundEncoder {
    /// An encoder.
    ///
    /// # Errors
    /// libopus did not start.
    pub fn new() -> Result<Self, String> {
        let words = |e: opus::Error| e.to_string();
        let mut encoder = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)
            .map_err(words)?;
        encoder.set_bitrate(opus::Bitrate::Bits(SOUND_BITS)).map_err(words)?;
        Ok(Self {
            encoder,
            gate: Gate::default(),
            speaking: Speaking::default(),
            waiting: Vec::new(),
            before: vec![0; PACKET],
            was_open: false,
        })
    }

    /// Takes samples as they come, and hands over each packet that is full and is sent. Each comes
    /// a packet later than it was spoken.
    pub fn hear(&mut self, samples: &[i16], mut send: impl FnMut(&[u8])) {
        self.waiting.extend_from_slice(samples);
        let mut out = [0u8; 1275];
        while self.waiting.len() >= PACKET {
            let rest = self.waiting.split_off(PACKET);
            let packet = std::mem::replace(&mut self.waiting, rest);
            let open = self.gate.hear(&packet);
            if open || self.was_open {
                self.speaking.hear(&self.before);
                if let Ok(len) = self.encoder.encode(&self.before, &mut out) {
                    send(&out[..len]);
                }
            } else {
                self.speaking.silence();
            }
            self.was_open = open;
            self.before = packet;
        }
    }

    /// Whether this person speaks, by the measure that the others see them by.
    #[must_use]
    pub fn speaks(&self) -> bool {
        self.speaking.is_on()
    }
}

/// What keeps a microphone open.
pub trait Microphone: Send {
    /// Whether it went away.
    fn is_gone(&self) -> bool {
        false
    }
}

impl Microphone for forge_app::mic::Mic {
    fn is_gone(&self) -> bool {
        self.is_gone()
    }
}

/// Where a microphone's samples go, on a thread that is not to be held up.
pub type TakeSound = Box<dyn FnMut(&[i16]) + Send>;

/// **Where pictures and sound come from**: this device's own, or made ones ([`Generated`]).
pub trait Sources: Send {
    /// The microphones there are.
    fn mics(&self) -> Vec<Device>;
    /// The cameras there are.
    fn cameras(&self) -> Vec<Device>;
    /// Asks the player whether the camera, or else the microphone, may be used, where the system
    /// wants that, and waits for the answer.
    ///
    /// # Errors
    /// It may not, in words for the player.
    fn allowed(&self, camera: bool) -> Result<(), String> {
        let _ = camera;
        Ok(())
    }
    /// Opens a microphone by its id, or the system's choice.
    ///
    /// # Errors
    /// Why it cannot be used, in words for the player.
    fn open_mic(&self, id: &str, take: TakeSound) -> Result<Box<dyn Microphone>, String>;
    /// Opens a camera by its id, or the first.
    ///
    /// # Errors
    /// Why it cannot be used, in words for the player.
    fn open_camera(&self, id: &str, take: camera::Take) -> Result<Box<dyn Camera>, String>;
}

/// This device's own microphones and cameras.
pub struct System;

impl Sources for System {
    fn mics(&self) -> Vec<Device> {
        forge_app::mic::mics().into_iter().map(|m| Device { id: m.id, name: m.name }).collect()
    }

    fn cameras(&self) -> Vec<Device> {
        camera::list()
    }

    fn allowed(&self, camera: bool) -> Result<(), String> {
        if camera { camera::camera_allowed() } else { camera::microphone_allowed() }
    }

    fn open_mic(&self, id: &str, take: TakeSound) -> Result<Box<dyn Microphone>, String> {
        let mic = forge_app::mic::Mic::open(id, take)
            .map_err(|e| format!("The microphone did not start: {e}"))?;
        log::info!(target: "audio", "microphone: echo cancelled: {}", mic.echo_cancelled());
        Ok(Box::new(mic))
    }

    fn open_camera(&self, id: &str, take: camera::Take) -> Result<Box<dyn Camera>, String> {
        camera::open(id, take)
    }
}

/// Whether rooms get made pictures and sound ([`use_generated`]).
static GENERATED: AtomicBool = AtomicBool::new(false);

/// **For development** (`--test-media`): a made picture and tone take the place of this device's
/// camera and microphone, which are never opened.
pub fn use_generated() {
    GENERATED.store(true, Relaxed);
}

/// **A camera and a microphone that are not there**: a bar that moves over four colours, and a tone
/// that comes and goes. Each has two devices, which differ in their colours' order and pitch.
pub struct Generated;

/// A thread that makes something until it is dropped.
struct Making {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Camera for Making {}
impl Microphone for Making {}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Making {
    fn start(every: Duration, mut make: impl FnMut(u64) + Send + 'static) -> Self {
        let stop = Arc::<AtomicBool>::default();
        let stops = stop.clone();
        let thread = std::thread::Builder::new().name("generated".into()).spawn(move || {
            let start = Instant::now();
            for n in 0u64.. {
                let at = start + every * n as u32;
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                if stops.load(Relaxed) {
                    return;
                }
                make(n);
            }
        });
        Self { stop, thread: thread.ok() }
    }
}

impl Generated {
    /// The size of its pictures.
    pub const SIZE: (usize, usize) = (320, 240);
    /// The colours from left to right, as Y, Cb and Cr from 16 to 235: red, green, blue and grey.
    pub const COLOURS: [[u8; 3]; 4] =
        [[81, 90, 240], [145, 54, 34], [41, 240, 110], [126, 128, 128]];
    /// The tones of its microphones, in hertz.
    pub const TONES: [f32; 2] = [440.0, 660.0];

    /// Picture `n` of a camera, as YUYV.
    #[must_use]
    pub fn picture(second: bool, n: u64) -> Vec<u8> {
        let (w, h) = Self::SIZE;
        let bar = (n * 8 % h as u64) as usize;
        let mut out = Vec::with_capacity(w * h * 2);
        for y in 0..h {
            for x in 0..w / 2 {
                let at = x * 8 / w;
                let [l, cb, cr] = Self::COLOURS[if second { 3 - at } else { at }];
                let l = if (bar..bar + 8).contains(&y) { 235 } else { l };
                out.extend([l, cb, l, cr]);
            }
        }
        out
    }

    /// 10 ms of a microphone's sound: a tone for one second, and nothing for the next.
    #[must_use]
    pub fn sound(second: bool, n: u64) -> Vec<i16> {
        let len = RATE as usize / 100;
        if n % 200 >= 100 {
            return vec![0; len];
        }
        let pitch = Self::TONES[usize::from(second)];
        let from = n as usize * len;
        (from..from + len)
            .map(|at| {
                let turns = (at as f64 * f64::from(pitch) / f64::from(RATE)).fract();
                ((turns * std::f64::consts::TAU).sin() * 8000.0) as i16
            })
            .collect()
    }

    fn devices(names: [&str; 2]) -> Vec<Device> {
        names.map(|name| Device { id: name.to_lowercase(), name: name.to_owned() }).to_vec()
    }
}

impl Sources for Generated {
    fn mics(&self) -> Vec<Device> {
        Self::devices(["Tone", "Second tone"])
    }

    fn cameras(&self) -> Vec<Device> {
        Self::devices(["Colours", "Second colours"])
    }

    fn open_mic(&self, id: &str, mut take: TakeSound) -> Result<Box<dyn Microphone>, String> {
        let second = id.starts_with("second");
        Ok(Box::new(Making::start(Duration::from_millis(10), move |n| {
            take(&Self::sound(second, n));
        })))
    }

    fn open_camera(&self, id: &str, mut take: camera::Take) -> Result<Box<dyn Camera>, String> {
        let second = id.starts_with("second");
        let mut pace = camera::Pace::default();
        Ok(Box::new(Making::start(Duration::from_secs(1) / 30, move |n| {
            if pace.due(Instant::now())
                && let Some(shot) =
                    Shot::yuyv(&Self::picture(second, n), Self::SIZE.0 * 2, Self::SIZE)
            {
                take(&shot);
            }
        })))
    }
}

/// What the window asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The microphone on or off.
    Mic(bool),
    /// The camera on or off.
    Camera(bool),
    /// Another microphone, by its id; empty for the system's choice. One that is on is switched.
    MicDevice(String),
    /// Another camera.
    CameraDevice(String),
    /// Which devices there are ([`Said::Devices`]).
    Devices,
    /// The app is behind another one, or the screen is off: both are let go. Back in front, those
    /// that were on come on again.
    Away(bool),
}

/// What came of it.
#[derive(Clone, Debug)]
pub enum Said {
    /// What runs now.
    Media {
        /// The camera.
        camera: bool,
        /// The microphone.
        mic: bool,
    },
    /// The devices, and the ids of the chosen ones.
    Devices {
        /// The microphones.
        mics: Vec<Device>,
        /// The chosen one, or empty.
        mic: String,
        /// The cameras.
        cameras: Vec<Device>,
        /// The chosen one, or empty.
        camera: String,
    },
    /// Something for the player to read.
    Words(String),
}

/// What the threads leave for the window.
#[derive(Default)]
struct Shared {
    said: Vec<Said>,
    face: Option<Arc<Image>>,
    speaking: bool,
}

/// What each thread has.
#[derive(Clone)]
struct Common {
    shared: Arc<Mutex<Shared>>,
    out: Arc<Outbox>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Common {
    fn with(&self, change: impl FnOnce(&mut Shared)) {
        change(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner));
        (self.wake)();
    }

    fn say(&self, said: Said) {
        self.with(|shared| shared.said.push(said));
    }
}

/// **This device's microphone and camera**, off until they are asked for. Dropping it lets both go.
pub struct RoomCapture {
    asks: Sender<Ask>,
    common: Common,
}

impl RoomCapture {
    /// Off, with the devices that were chosen before. `wake` wakes the window.
    #[must_use]
    pub fn new(
        out: Arc<Outbox>,
        (mic, camera): (String, String),
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        if GENERATED.load(Relaxed) {
            Self::with_sources(Box::new(Generated), out, (mic, camera), wake)
        } else {
            Self::with_sources(Box::new(System), out, (mic, camera), wake)
        }
    }

    /// The same with other sources.
    #[must_use]
    pub fn with_sources(
        sources: Box<dyn Sources>,
        out: Arc<Outbox>,
        chosen: (String, String),
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let common = Common { shared: Arc::default(), out, wake: Arc::new(wake) };
        let (asks, asked) = channel();
        let devices = Devices {
            sources,
            common: common.clone(),
            chosen,
            mic: None,
            camera: None,
            away: None,
        };
        let _ = std::thread::Builder::new()
            .name("room-devices".into())
            .spawn(move || devices.run(&asked));
        Self { asks, common }
    }

    /// Asks something; [`RoomCapture::said`] has what came of it, later.
    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    /// What was said since the last call.
    #[must_use]
    pub fn said(&self) -> Vec<Said> {
        let mut shared = self.common.shared.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut shared.said)
    }

    /// The camera's newest picture, if there is one since the last call.
    #[must_use]
    pub fn take_face(&self) -> Option<Arc<Image>> {
        self.common.shared.lock().unwrap_or_else(PoisonError::into_inner).face.take()
    }

    /// Whether this person speaks.
    #[must_use]
    pub fn speaking(&self) -> bool {
        self.common.shared.lock().unwrap_or_else(PoisonError::into_inner).speaking
    }
}

/// The thread that has the devices.
struct Devices {
    sources: Box<dyn Sources>,
    common: Common,
    /// The ids of the chosen microphone and camera.
    chosen: (String, String),
    mic: Option<Box<dyn Microphone>>,
    camera: Option<Box<dyn Camera>>,
    /// While the app is away: whether the microphone and the camera come on when it is back.
    away: Option<(bool, bool)>,
}

impl Devices {
    fn run(mut self, asked: &Receiver<Ask>) {
        loop {
            // While one is on, it is looked after: it can be unplugged.
            let ask = if self.mic.is_some() || self.camera.is_some() {
                match asked.recv_timeout(Duration::from_secs(1)) {
                    Ok(ask) => Some(ask),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match asked.recv() {
                    Ok(ask) => Some(ask),
                    Err(_) => return,
                }
            };
            match (ask, self.away.as_mut()) {
                (Some(Ask::Away(true)), None) => {
                    self.away = Some((self.mic.is_some(), self.camera.is_some()));
                    self.set_mic(false);
                    self.set_camera(false);
                }
                (Some(Ask::Away(false)), Some(&mut (mic, camera))) => {
                    self.away = None;
                    if camera {
                        self.set_camera(true);
                    }
                    if mic {
                        self.set_mic(true);
                    }
                }
                (Some(Ask::Away(_)), _) => {}
                (Some(Ask::Mic(on)), Some(back)) => back.0 = on,
                (Some(Ask::Camera(on)), Some(back)) => back.1 = on,
                (Some(Ask::Mic(on)), _) => self.set_mic(on),
                (Some(Ask::Camera(on)), _) => self.set_camera(on),
                (Some(Ask::MicDevice(id)), _) => {
                    self.chosen.0 = id;
                    if self.mic.is_some() {
                        self.set_mic(true);
                    }
                }
                (Some(Ask::CameraDevice(id)), _) => {
                    self.chosen.1 = id;
                    if self.camera.is_some() {
                        self.set_camera(true);
                    }
                }
                (Some(Ask::Devices), _) => self.common.say(Said::Devices {
                    mics: self.sources.mics(),
                    mic: self.chosen.0.clone(),
                    cameras: self.sources.cameras(),
                    camera: self.chosen.1.clone(),
                }),
                (None, _) => {}
            }
            // A phone closes it when a headset is plugged in or out, and has another then.
            if cfg!(target_os = "android") && self.mic.as_ref().is_some_and(|mic| mic.is_gone()) {
                self.set_mic(true);
            }
            if self.mic.as_ref().is_some_and(|mic| mic.is_gone()) {
                self.set_mic(false);
                self.common.say(Said::Words("The microphone was disconnected".to_owned()));
            }
            if self.camera.as_ref().is_some_and(|camera| camera.is_gone()) {
                self.set_camera(false);
                self.common.say(Said::Words("The camera was disconnected".to_owned()));
            }
        }
    }

    fn say_media(&self) {
        let (camera, mic) = (self.camera.is_some(), self.mic.is_some());
        self.common.say(Said::Media { camera, mic });
    }

    fn set_mic(&mut self, on: bool) {
        // The last one's thread ends with it.
        self.mic = None;
        self.common.with(|shared| shared.speaking = false);
        if on {
            match self.open_mic() {
                Ok(mic) => self.mic = Some(mic),
                Err(why) => self.common.say(Said::Words(why)),
            }
        }
        if self.mic.is_none() {
            self.common.out.forget(MEDIA_AUDIO_OPUS);
        }
        self.say_media();
    }

    fn open_mic(&self) -> Result<Box<dyn Microphone>, String> {
        self.sources.allowed(false)?;
        let encoder = SoundEncoder::new()?;
        // A second of sound: more is not waited for.
        let (put, take) = sync_channel::<Vec<i16>>(100);
        let common = self.common.clone();
        std::thread::Builder::new()
            .name("room-voice".into())
            .spawn(move || send_sound(encoder, &take, &common))
            .map_err(|e| e.to_string())?;
        let put: SyncSender<Vec<i16>> = put;
        let sink = move |samples: &[i16]| drop(put.try_send(samples.to_vec()));
        self.with_fallback(&self.chosen.0, |id| {
            let sink = sink.clone();
            self.sources.open_mic(id, Box::new(sink))
        })
    }

    fn set_camera(&mut self, on: bool) {
        self.camera = None;
        if on {
            match self.open_camera() {
                Ok(camera) => self.camera = Some(camera),
                Err(why) => self.common.say(Said::Words(why)),
            }
        }
        if self.camera.is_none() {
            self.common.out.forget(MEDIA_VIDEO);
            self.common.with(|shared| shared.face = None);
        }
        self.say_media();
    }

    fn open_camera(&self) -> Result<Box<dyn Camera>, String> {
        self.sources.allowed(true)?;
        self.with_fallback(&self.chosen.1, |id| {
            let mut encoder = PictureEncoder::new()?;
            let common = self.common.clone();
            common.out.want_key();
            let mut frame = Vec::new();
            // Known once it is open, after its first pictures maybe.
            let mirrored = Arc::<AtomicBool>::default();
            let mirror = mirrored.clone();
            let take = move |shot: &Shot<'_>| {
                let key = common.out.key_wanted.swap(false, Relaxed);
                match encoder.encode(shot, key, &mut frame) {
                    Ok(_) if frame.is_empty() => {}
                    Ok(is_key) => common.out.put(MEDIA_VIDEO, u8::from(is_key), &frame),
                    Err(e) => log::warn!(target: "camera", "a picture was not encoded: {e}"),
                }
                let face = Arc::new(encoder.preview(mirror.load(Relaxed)));
                common.with(|shared| shared.face = Some(face));
            };
            let camera = self.sources.open_camera(id, Box::new(take))?;
            mirrored.store(camera.looks_at_player(), Relaxed);
            Ok(camera)
        })
    }

    /// Opens the chosen device, or the system's choice where the chosen one is not there today.
    fn with_fallback<T>(
        &self,
        id: &str,
        open: impl Fn(&str) -> Result<T, String>,
    ) -> Result<T, String> {
        match open(id) {
            Err(why) if !id.is_empty() => {
                log::warn!(target: "server", "{id}: {why}");
                open("")
            }
            other => other,
        }
    }
}

/// Encodes what the microphone hears until it is closed.
fn send_sound(mut encoder: SoundEncoder, take: &Receiver<Vec<i16>>, common: &Common) {
    let mut spoke = false;
    while let Ok(samples) = take.recv() {
        encoder.hear(&samples, |packet| common.out.put(MEDIA_AUDIO_OPUS, 0, packet));
        if encoder.speaks() != spoke {
            spoke = !spoke;
            common.with(|shared| shared.speaking = spoke);
        }
    }
    if spoke {
        common.with(|shared| shared.speaking = false);
    }
}
