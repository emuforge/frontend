//! **The voices of a room**: how each person's sound is known as speech, kept even and played.
//!
//! [`Speaking`] says who speaks, by SealSkin's measure. [`Voice`] evens out what comes from the
//! network in lumps and at another clock's rate. [`Voices`] has them all on a thread of its own,
//! which decodes, mixes and plays them through an output of their own beside the game's: a game
//! that is muted, held by its menu or changed leaves the people audible, and the game's sound
//! never waits for them. The thread and the output are there only while someone's sound comes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use forge_app::audio::Audio;
use forge_app::standalone::SoundFeed;

/// The samples of each second.
pub const RATE: u32 = 48_000;
/// The samples of a packet: 20 ms.
pub const PACKET: usize = RATE as usize / 50;
/// The most samples a packet of someone else's can have: 120 ms.
const LONGEST: usize = PACKET * 6;

/// **Whether someone speaks**, as SealSkin's room knows it: the browser's analyser over the last
/// 512 samples (a Blackman window, 256 bands, smoothed in time by 0.8 for each of 60 looks a
/// second), each band from -100 to -30 dB as 0 to 255, and their mean above 5. The smoothing is
/// what keeps it lit between words.
pub struct Speaking {
    window: [f32; Self::SIZE],
    recent: VecDeque<f32>,
    bands: [f32; Self::SIZE / 2],
    /// What the smoothing is worth for one look, which is a packet's 20 ms here.
    keep: f32,
    on: bool,
}

impl Default for Speaking {
    fn default() -> Self {
        let window = std::array::from_fn(|n| {
            let x = std::f32::consts::TAU * n as f32 / Self::SIZE as f32;
            0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()
        });
        Self {
            window,
            recent: VecDeque::from(vec![0.0; Self::SIZE]),
            bands: [0.0; Self::SIZE / 2],
            keep: 0.8f32.powf(60.0 * PACKET as f32 / RATE as f32),
            on: false,
        }
    }
}

impl Speaking {
    const SIZE: usize = 512;
    /// SealSkin's `speakingThreshold`.
    const THRESHOLD: f32 = 5.0;

    /// Hears a packet's samples, and says whether they speak now.
    pub fn hear(&mut self, samples: &[i16]) -> bool {
        self.recent.extend(samples.iter().map(|&s| f32::from(s) / 32768.0));
        self.look()
    }

    /// Hears nothing for as long as a packet lasts.
    pub fn silence(&mut self) -> bool {
        self.recent.extend([0.0; PACKET]);
        self.look()
    }

    /// Whether they spoke at the last look.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.on
    }

    fn look(&mut self) -> bool {
        self.recent.drain(..self.recent.len() - Self::SIZE);
        let mut re = [0.0f32; Self::SIZE];
        let mut im = [0.0f32; Self::SIZE];
        for ((to, &sample), window) in re.iter_mut().zip(&self.recent).zip(&self.window) {
            *to = sample * window;
        }
        transform(&mut re, &mut im);
        let mut sum = 0.0;
        for (band, (re, im)) in self.bands.iter_mut().zip(re.iter().zip(&im)) {
            let now = re.hypot(*im) / Self::SIZE as f32;
            *band = self.keep * *band + (1.0 - self.keep) * now;
            let db = 20.0 * band.max(1e-9).log10();
            sum += ((db + 100.0) * 255.0 / 70.0).clamp(0.0, 255.0).floor();
        }
        self.on = sum / self.bands.len() as f32 > Self::THRESHOLD;
        self.on
    }
}

/// The Fourier transform of a power of two of samples, in place.
fn transform(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let turn = -std::f32::consts::PI / half as f32;
        for k in 0..half {
            let (sin, cos) = (turn * k as f32).sin_cos();
            for i in (k..n).step_by(half * 2) {
                let j = i + half;
                let (x, y) = (re[j] * cos - im[j] * sin, re[j] * sin + im[j] * cos);
                (re[j], im[j]) = (re[i] - x, im[i] - y);
                re[i] += x;
                im[i] += y;
            }
        }
        half *= 2;
    }
}

/// **Someone's sound on its way to the speakers.** Packets come from the network early and late,
/// from a device whose clock is not this one's. Some of it is kept ready; when that ran out in the
/// middle of someone's speech a little more is kept from then on, and less again after a while. The
/// two clocks are kept together by playing it up to half a hundredth faster or slower, which nobody
/// hears.
pub struct Voice {
    queue: VecDeque<i16>,
    /// How many samples are kept ready.
    target: usize,
    playing: bool,
    /// How far the next sample out is after `last`.
    at: f32,
    last: f32,
    now: f32,
    /// When it ran out, and when it last went wrong or the target was changed.
    dry: Option<Instant>,
    changed: Instant,
    /// When a packet came last.
    came: Instant,
}

impl Voice {
    /// 40 ms.
    const LEAST: usize = PACKET * 2;
    /// 140 ms.
    const MOST: usize = PACKET * 7;
    /// 20 ms.
    const STEP: usize = PACKET;
    /// The packets after a pause this long are a new sentence, and not late ones.
    const PAUSE: Duration = Duration::from_millis(200);
    /// How long it has to go well before less is kept.
    const WELL: Duration = Duration::from_secs(20);
    /// How much faster or slower it is played at most.
    const BEND: f32 = 0.005;
    /// How long a sound that starts or ends in the middle takes to fade: 2 ms.
    const FADE: usize = 96;

    fn new(now: Instant) -> Self {
        Self {
            queue: VecDeque::new(),
            target: Self::LEAST,
            playing: false,
            at: 1.0,
            last: 0.0,
            now: 0.0,
            dry: None,
            changed: now,
            came: now,
        }
    }

    /// A packet's samples came.
    fn put(&mut self, samples: &[i16], now: Instant) {
        if let Some(dry) = self.dry.take()
            && now.duration_since(dry) < Self::PAUSE
        {
            self.target = (self.target + Self::STEP).min(Self::MOST);
            self.changed = now;
        }
        self.came = now;
        self.queue.extend(samples);
        // After a stop of the network everything comes at once: only the newest is of use.
        if self.queue.len() > self.target + Self::MOST {
            let late = self.queue.len() - self.target;
            self.queue.drain(..late);
        }
    }

    /// Whether there is nothing left to play.
    fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Adds what comes next of it to `out`.
    fn mix(&mut self, out: &mut [i32], now: Instant) {
        if !self.playing {
            // What is shorter than that is played too, once nothing more comes.
            let ended = !self.is_empty() && now.duration_since(self.came) >= Self::PAUSE;
            if self.queue.len() < self.target && !ended {
                return;
            }
            self.playing = true;
        }
        let off = (self.queue.len() as f32 - self.target as f32) / self.target as f32;
        let step = 1.0 + off.clamp(-1.0, 1.0) * Self::BEND;
        for to in out {
            while self.at >= 1.0 {
                let Some(next) = self.queue.pop_front() else {
                    self.playing = false;
                    self.dry = Some(now);
                    (self.last, self.now, self.at) = (0.0, 0.0, 1.0);
                    return;
                };
                self.last = self.now;
                // Its last samples fade, should nothing come after them.
                let left = self.queue.len().min(Self::FADE) as f32 / Self::FADE as f32;
                self.now = f32::from(next) * left;
                self.at -= 1.0;
            }
            *to += (self.last + (self.now - self.last) * self.at) as i32;
            self.at += step;
        }
        if self.target > Self::LEAST && now.duration_since(self.changed) >= Self::WELL {
            self.target -= Self::STEP;
            self.changed = now;
        }
    }
}

/// What the voices' thread is told.
enum Told {
    Packet(u32, Vec<u8>),
    /// Everyone who is in the room with their microphone on.
    People(HashSet<u32>),
    Mute(u32, bool),
}

/// Someone whose sound comes.
struct Person {
    decoder: opus::Decoder,
    voice: Voice,
    speaking: Speaking,
    /// Up to when [`Speaking`] has heard them, or their silence.
    heard: Instant,
}

/// **Everyone's sound but this device's own**, on a thread of its own. It ends with this.
pub struct Voices {
    tell: Sender<Told>,
    speaking: Arc<Mutex<HashSet<u32>>>,
}

/// What takes the mixed voices: how many samples of a side it still has, and more of them.
pub trait Output {
    /// How many it has not played yet.
    fn queued(&self) -> usize;
    /// How many it wants to have at least.
    fn wants(&self) -> usize;
    /// Takes more: left and right in turn.
    fn push(&self, samples: &[i16]);
}

/// A sound device of their own.
struct Device {
    feed: SoundFeed,
    _audio: Audio,
}

impl Output for Device {
    fn queued(&self) -> usize {
        self.feed.queued()
    }

    fn wants(&self) -> usize {
        // What the device takes at once, what it waits for before it starts, and a turn of the
        // thread's.
        self.feed.period() + PACKET + PACKET / 2
    }

    fn push(&self, samples: &[i16]) {
        self.feed.push(samples);
    }
}

/// Opens the output when the first sound comes.
pub type OpenOutput = Box<dyn FnMut() -> Option<Box<dyn Output>> + Send>;

/// The system's sound device.
pub fn device() -> OpenOutput {
    Box::new(|| match Audio::open_stereo(f64::from(RATE), 100) {
        Ok(audio) => Some(Box::new(Device { feed: audio.feed(), _audio: audio })),
        Err(e) => {
            log::warn!(target: "audio", "the room's voices have no output: {e}");
            None
        }
    })
}

impl Voices {
    /// Everyone's sound goes to what `output` opens. `changed` is called when someone starts or
    /// stops speaking.
    #[must_use]
    pub fn new(output: OpenOutput, changed: impl Fn() + Send + 'static) -> Self {
        let (tell, told) = channel();
        let speaking = Arc::<Mutex<HashSet<u32>>>::default();
        let shared = speaking.clone();
        let _ = std::thread::Builder::new()
            .name("voices".into())
            .spawn(move || Mixer::new(output, shared, Box::new(changed)).run(&told));
        Self { tell, speaking }
    }

    /// A packet of someone's came.
    pub fn packet(&self, sender: u32, payload: &[u8]) {
        let _ = self.tell.send(Told::Packet(sender, payload.to_vec()));
    }

    /// Who is in the room with their microphone on: anyone else's sound is let go.
    pub fn people(&self, ids: HashSet<u32>) {
        let _ = self.tell.send(Told::People(ids));
    }

    /// Someone is not heard here from now on, and not decoded, or heard again.
    pub fn mute(&self, member: u32, off: bool) {
        let _ = self.tell.send(Told::Mute(member, off));
    }

    /// Who speaks now.
    #[must_use]
    pub fn speaking(&self) -> HashSet<u32> {
        self.speaking.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The voices' thread.
struct Mixer {
    open: OpenOutput,
    output: Option<Box<dyn Output>>,
    /// When a sound came last, and when the output was tried last in vain.
    came: Instant,
    failed: Option<Instant>,
    people: HashMap<u32, Person>,
    muted: HashSet<u32>,
    speaking: Arc<Mutex<HashSet<u32>>>,
    changed: Box<dyn Fn() + Send>,
    pcm: Vec<i16>,
    sum: Vec<i32>,
}

impl Mixer {
    /// How often it looks while there is sound.
    const TURN: Duration = Duration::from_millis(10);
    /// How long the output stays open after the last sound.
    const LINGER: Duration = Duration::from_secs(5);
    /// How long after it did not open it is tried again.
    const AGAIN: Duration = Duration::from_secs(1);

    fn new(
        open: OpenOutput,
        speaking: Arc<Mutex<HashSet<u32>>>,
        changed: Box<dyn Fn() + Send>,
    ) -> Self {
        Self {
            open,
            output: None,
            came: Instant::now(),
            failed: None,
            people: HashMap::new(),
            muted: HashSet::new(),
            speaking,
            changed,
            pcm: vec![0; LONGEST],
            sum: Vec::new(),
        }
    }

    fn run(mut self, told: &Receiver<Told>) {
        loop {
            let busy = self.output.is_some() || self.people.values().any(|p| p.speaking.is_on());
            let message = if busy {
                match told.recv_timeout(Self::TURN) {
                    Ok(message) => Some(message),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match told.recv() {
                    Ok(message) => Some(message),
                    Err(_) => return,
                }
            };
            let now = Instant::now();
            for message in message.into_iter().chain(told.try_iter()) {
                self.hear(message, now);
            }
            self.play(now);
            self.look(now);
            if self.output.is_some() && now.duration_since(self.came) >= Self::LINGER {
                self.output = None;
            }
        }
    }

    fn hear(&mut self, message: Told, now: Instant) {
        match message {
            Told::Packet(sender, payload) => self.packet(sender, &payload, now),
            Told::People(ids) => self.people.retain(|id, _| ids.contains(id)),
            Told::Mute(member, true) => {
                self.muted.insert(member);
                self.people.remove(&member);
            }
            Told::Mute(member, false) => {
                self.muted.remove(&member);
            }
        }
    }

    fn packet(&mut self, sender: u32, payload: &[u8], now: Instant) {
        if payload.is_empty() || self.muted.contains(&sender) {
            return;
        }
        let person = match self.people.entry(sender) {
            std::collections::hash_map::Entry::Occupied(person) => person.into_mut(),
            std::collections::hash_map::Entry::Vacant(place) => {
                let Ok(decoder) = opus::Decoder::new(RATE, opus::Channels::Mono) else { return };
                place.insert(Person {
                    decoder,
                    voice: Voice::new(now),
                    speaking: Speaking::default(),
                    heard: now,
                })
            }
        };
        let Ok(samples) = person.decoder.decode(payload, &mut self.pcm, false) else { return };
        for packet in self.pcm[..samples].chunks(PACKET) {
            person.speaking.hear(packet);
        }
        person.heard = now;
        person.voice.put(&self.pcm[..samples], now);
        self.came = now;
        let retry = self.failed.is_none_or(|at| now.duration_since(at) >= Self::AGAIN);
        if self.output.is_none() && retry {
            self.output = (self.open)();
            self.failed = self.output.is_none().then_some(now);
        }
    }

    /// Gives the output what it wants.
    fn play(&mut self, now: Instant) {
        let Some(output) = &self.output else {
            // Nobody hears them, and nothing piles up.
            for person in self.people.values_mut() {
                person.voice.queue.clear();
            }
            return;
        };
        let missing = output.wants().saturating_sub(output.queued());
        if missing == 0 || self.people.values().all(|p| p.voice.is_empty()) {
            return;
        }
        self.sum.clear();
        self.sum.resize(missing, 0);
        for person in self.people.values_mut() {
            person.voice.mix(&mut self.sum, now);
        }
        let mixed: Vec<i16> = self
            .sum
            .iter()
            .map(|&s| s.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
            .flat_map(|s| [s, s])
            .collect();
        output.push(&mixed);
    }

    /// Lets the light of who stopped go out, and tells what changed.
    fn look(&mut self, now: Instant) {
        let packet = Duration::from_millis(20);
        for person in self.people.values_mut() {
            // A packet's time and some more is not a pause.
            while person.speaking.is_on() && now.duration_since(person.heard) >= packet * 3 {
                person.heard += packet;
                person.speaking.silence();
            }
        }
        let on: HashSet<u32> =
            self.people.iter().filter(|(_, p)| p.speaking.is_on()).map(|(&id, _)| id).collect();
        let mut shared = self.speaking.lock().unwrap_or_else(PoisonError::into_inner);
        if *shared != on {
            *shared = on;
            drop(shared);
            (self.changed)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    /// A tone from sample `from` on.
    fn tone(pitch: f32, loud: f32, from: usize, len: usize) -> Vec<i16> {
        (from..from + len)
            .map(|n| {
                let t = n as f32 / RATE as f32;
                (loud * 32767.0 * (std::f32::consts::TAU * pitch * t).sin()) as i16
            })
            .collect()
    }

    fn rises(samples: &[i32]) -> usize {
        samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count()
    }

    #[test]
    fn the_bands_are_the_transforms() {
        let mut re: Vec<f32> =
            (0..64).map(|n| (std::f32::consts::TAU * 5.0 * n as f32 / 64.0).cos()).collect();
        let mut im = vec![0.0; 64];
        transform(&mut re, &mut im);
        for (band, (re, im)) in re.iter().zip(&im).enumerate() {
            let expected = if band == 5 || band == 59 { 32.0 } else { 0.0 };
            assert!((re.hypot(*im) - expected).abs() < 1e-3, "{band}");
        }
    }

    #[test]
    fn speech_lights_at_once_and_goes_out_a_moment_after_it() {
        let mut speaking = Speaking::default();
        assert!(!speaking.hear(&[0; PACKET]));
        // Something like a voice: a low tone and its overtones, quiet.
        let voice: Vec<i16> = tone(150.0, 0.03, 0, PACKET * 10)
            .iter()
            .zip(tone(900.0, 0.02, 0, PACKET * 10))
            .zip(tone(2700.0, 0.01, 0, PACKET * 10))
            .map(|((a, b), c)| a + b + c)
            .collect();
        let packets: Vec<bool> = voice.chunks(PACKET).map(|p| speaking.hear(p)).collect();
        assert!(packets[1..].iter().all(|&on| on), "{packets:?}");
        // The browser's smoothing holds it through a word's gap, and not for a second.
        let held = (0..50).take_while(|_| speaking.silence()).count() * 20;
        assert!((60..700).contains(&held), "{held} ms");
    }

    #[test]
    fn a_voice_keeps_its_pitch_through_a_network_that_is_uneven_and_another_clock() {
        // The sender's clock is 0.2% fast, and its packets come up to 15 ms late.
        for fast in [1.002, 0.998] {
            let start = Instant::now();
            let mut voice = Voice::new(start);
            let (mut sent, mut out) = (0usize, Vec::new());
            for turn in 0..3000u64 {
                let now = start + Duration::from_millis(turn * 10);
                loop {
                    let late = [0.0, 11.0, 4.0, 15.0, 2.0][sent % 5];
                    if (sent as f64 * 20.0 / fast + late) > turn as f64 * 10.0 {
                        break;
                    }
                    voice.put(&tone(440.0, 0.3, sent * PACKET, PACKET), now);
                    sent += 1;
                }
                let mut piece = vec![0i32; PACKET / 2];
                voice.mix(&mut piece, now);
                out.extend(piece);
            }
            // The last ten seconds: nothing missing in them, and at the pitch.
            let end = &out[out.len() - RATE as usize * 10..];
            let gaps = end.windows(200).step_by(100).filter(|w| w.iter().all(|&s| s == 0)).count();
            assert_eq!(gaps, 0, "{fast}");
            let pitch = rises(end) as f32 / 10.0;
            assert!((pitch - 440.0).abs() < 2.5, "{fast}: {pitch}");
            assert!(voice.queue.len() <= Voice::LEAST + PACKET * 3, "{}", voice.queue.len());
        }
    }

    #[test]
    fn a_burst_after_a_stop_of_the_network_is_not_heard_late() {
        let now = Instant::now();
        let mut voice = Voice::new(now);
        voice.put(&tone(440.0, 0.3, 0, PACKET * 100), now);
        assert_eq!(voice.queue.len(), voice.target);
    }

    #[test]
    fn a_sound_shorter_than_what_is_kept_ready_is_played_and_ends_softly() {
        let start = Instant::now();
        let mut voice = Voice::new(start);
        voice.put(&[10_000; PACKET], start);
        let mut out = vec![0; PACKET];
        voice.mix(&mut out, start + Duration::from_millis(10));
        assert!(out.iter().all(|&s| s == 0));
        let mut out = vec![0; PACKET * 2];
        voice.mix(&mut out, start + Duration::from_millis(300));
        assert!(out.iter().filter(|&&s| s == 10_000).count() > PACKET / 2);
        assert!(out.windows(2).skip(1).all(|w| (w[1] - w[0]).abs() < 200), "no step at its end");
        assert!(voice.is_empty());
    }

    /// An output that plays at the right rate, and keeps what it played.
    struct Kept(Arc<Mutex<Vec<i16>>>, Instant);

    impl Output for Kept {
        fn queued(&self) -> usize {
            let played = (self.1.elapsed().as_secs_f32() * RATE as f32) as usize;
            (self.0.lock().unwrap().len() / 2).saturating_sub(played)
        }
        fn wants(&self) -> usize {
            PACKET * 2
        }
        fn push(&self, samples: &[i16]) {
            self.0.lock().unwrap().extend(samples);
        }
    }

    #[test]
    fn a_muted_person_is_not_heard_or_lit_and_the_others_are() {
        let played = Arc::<Mutex<Vec<i16>>>::default();
        let (kept, changes) = (played.clone(), Arc::new(AtomicUsize::new(0)));
        let counted = changes.clone();
        let voices = Voices::new(
            Box::new(move || Some(Box::new(Kept(kept.clone(), Instant::now())))),
            move || {
                counted.fetch_add(1, SeqCst);
            },
        );
        voices.mute(2, true);
        let mut encoders: Vec<_> = (0..2)
            .map(|_| {
                opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).unwrap()
            })
            .collect();
        let start = Instant::now();
        for packet in 0..25usize {
            for (at, pitch) in [(0usize, 500.0), (1, 1300.0)] {
                let samples = tone(pitch, 0.4, packet * PACKET, PACKET);
                let bytes = encoders[at].encode_vec(&samples, 400).unwrap();
                voices.packet(at as u32 + 1, &bytes);
            }
            let next = start + Duration::from_millis(20) * (packet as u32 + 1);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        assert_eq!(voices.speaking(), HashSet::from([1]));
        assert!(changes.load(SeqCst) >= 1);
        let left: Vec<i32> = played
            .lock()
            .unwrap()
            .iter()
            .step_by(2)
            .map(|&s| i32::from(s))
            .skip_while(|&s| s == 0)
            .collect();
        // Only the first one's pitch is in it, however evenly this machine ran.
        let strength = |pitch: f32| {
            let (mut x, mut y) = (0.0f32, 0.0f32);
            for (n, &s) in left.iter().enumerate() {
                let turn = std::f32::consts::TAU * (n as f32 * pitch / RATE as f32).fract();
                x += s as f32 * turn.cos();
                y += s as f32 * turn.sin();
            }
            x.hypot(y) / left.len() as f32
        };
        let (heard, muted) = (strength(500.0), strength(1300.0));
        assert!(heard > 1000.0 && muted < heard / 50.0, "{heard} {muted}");
        // Whoever left goes out at once.
        voices.people(HashSet::new());
        std::thread::sleep(Duration::from_millis(60));
        assert!(voices.speaking().is_empty());
    }
}
