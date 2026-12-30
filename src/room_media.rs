//! **What the others in a room send**: their cameras' pictures and their voices.
//!
//! The room's thread hands each frame here as it comes from the socket
//! ([`forge_stream::room::decode_server_frame`]). A picture is decoded there and then, by a decoder
//! of its sender's, and the window takes the newest of each ([`RoomMedia::take_faces`]);
//! a sound goes on to the voices' own thread ([`crate::voice::Voices`]). Neither the window nor the
//! game's sound ever waits for a decoder: what they share with them is a list of finished pictures
//! and of who speaks.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use forge_stream::native::{Decoder, OpenH264};
use forge_stream::room::{MEDIA_AUDIO_OPUS, MEDIA_VIDEO, RoomState, decode_server_frame};

use crate::draw::Image;
use crate::voice::{OpenOutput, Voices};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// **Decodes a frame of someone's camera.** The server leaves frames out for someone whose
/// connection is behind, and does not say so: openh264 sees the gap in the frames' numbers, and
/// gives no picture before the next key frame, so the last one stays rather than a smear.
fn decode(decoder: &mut OpenH264, key: bool, payload: &[u8]) -> Option<Image> {
    use forge_stream::selkies::{VideoFrame, wire};
    let mut message = Vec::with_capacity(wire::VIDEO_HEADER_LEN + payload.len());
    message.resize(wire::VIDEO_HEADER_LEN, 0);
    message.extend_from_slice(payload);
    let header = wire::VideoHeader {
        codec: wire::Codec::H264,
        key,
        id: 0,
        stripe_y: 0,
        width: 0,
        height: 0,
        reference: 0,
    };
    let picture = decoder.decode(&VideoFrame { header, message }).ok()??;
    let size = (picture.width, picture.height);
    if size.0 == 0 || size.1 == 0 {
        return None;
    }
    let mut rgba = vec![0; size.0 as usize * size.1 as usize * 4];
    picture.to_rgba(&mut rgba);
    Some(Image::new(rgba, size))
}

/// What the window takes, and what it wants.
#[derive(Default)]
struct Shared {
    /// Each camera's newest picture, or that it is off, since the window looked last.
    faces: HashMap<u32, Option<Arc<Image>>>,
    /// Whose cameras are not wanted here.
    hidden: HashSet<u32>,
    /// Everyone whose camera is on, and who turned theirs off: what comes of it after that is late.
    on: HashSet<u32>,
    off: HashSet<u32>,
}

/// **The others' cameras and voices** ([module docs](self)).
pub struct RoomMedia {
    decoders: Mutex<HashMap<u32, OpenH264>>,
    shared: Mutex<Shared>,
    voices: Voices,
    /// Whether there is a sound device to play on.
    audible: Arc<AtomicBool>,
}

impl RoomMedia {
    /// Nobody's yet. `changed` wakes the window.
    #[must_use]
    pub fn new(changed: impl Fn() + Send + 'static) -> Self {
        Self::with_output(crate::voice::device(), changed)
    }

    /// The same with another output for the voices.
    #[must_use]
    pub fn with_output(mut output: OpenOutput, changed: impl Fn() + Send + 'static) -> Self {
        let audible = Arc::<AtomicBool>::default();
        let allowed = audible.clone();
        let output: OpenOutput =
            Box::new(move || if allowed.load(Ordering::Relaxed) { output() } else { None });
        Self {
            decoders: Mutex::default(),
            shared: Mutex::default(),
            voices: Voices::new(output, changed),
            audible,
        }
    }

    /// The app plays sound: the voices may have an output. A headless run has none.
    pub fn set_audible(&self) {
        self.audible.store(true, Ordering::Relaxed);
    }

    /// Handles a binary message of the room's socket, on the room's thread. Whether the window has
    /// something new to show.
    pub fn on_binary(&self, bytes: &[u8]) -> bool {
        let Some((sender, kind, flags, payload)) = decode_server_frame(bytes) else {
            return false;
        };
        match kind {
            MEDIA_VIDEO if !payload.is_empty() => {
                {
                    let shared = lock(&self.shared);
                    if shared.hidden.contains(&sender) || shared.off.contains(&sender) {
                        return false;
                    }
                }
                let mut decoders = lock(&self.decoders);
                let decoder = match decoders.entry(sender) {
                    std::collections::hash_map::Entry::Occupied(decoder) => decoder.into_mut(),
                    std::collections::hash_map::Entry::Vacant(place) => match OpenH264::new() {
                        Ok(decoder) => place.insert(decoder),
                        Err(_) => return false,
                    },
                };
                let Some(image) = decode(decoder, flags & 1 != 0, payload) else { return false };
                drop(decoders);
                let mut shared = lock(&self.shared);
                if shared.hidden.contains(&sender) {
                    return false;
                }
                shared.faces.insert(sender, Some(Arc::new(image)));
                true
            }
            MEDIA_AUDIO_OPUS => {
                self.voices.packet(sender, payload);
                false
            }
            // A stream in Annex B has its parameters in it.
            _ => false,
        }
    }

    /// The cameras' pictures that are new since the last call; `None` for one that went off.
    pub fn take_faces(&self) -> HashMap<u32, Option<Arc<Image>>> {
        std::mem::take(&mut lock(&self.shared).faces)
    }

    /// Who speaks now.
    #[must_use]
    pub fn speaking(&self) -> HashSet<u32> {
        self.voices.speaking()
    }

    /// Someone's voice is off here, or on again.
    pub fn mute(&self, member: u32, off: bool) {
        self.voices.mute(member, off);
    }

    /// Someone's camera is off here, or on again from its next key frame.
    pub fn hide(&self, member: u32, off: bool) {
        if off {
            lock(&self.shared).hidden.insert(member);
            self.forget(member);
        } else {
            lock(&self.shared).hidden.remove(&member);
        }
    }

    fn forget(&self, member: u32) {
        lock(&self.decoders).remove(&member);
        lock(&self.shared).faces.insert(member, None);
    }

    /// The room as it is now, on the room's thread: who left, or turned their camera or microphone
    /// off, has no decoder any more.
    pub fn people(&self, room: &RoomState) {
        {
            let mut shared = lock(&self.shared);
            let on = room.members.iter().filter(|m| m.camera).map(|m| m.id).collect();
            let before = std::mem::replace(&mut shared.on, on);
            let Shared { on, off, .. } = &mut *shared;
            off.extend(before);
            off.retain(|id| !on.contains(id));
        }
        let off: Vec<u32> = lock(&self.decoders)
            .keys()
            .copied()
            .filter(|&id| room.member(id).is_none_or(|m| !m.camera))
            .collect();
        for id in off {
            self.forget(id);
        }
        self.voices.people(room.members.iter().filter(|m| m.mic).map(|m| m.id).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{self, Shot};
    use crate::room_capture::{Ask, Said, SoundEncoder};
    use crate::room_capture::{Generated, Outbox, PictureEncoder, RoomCapture};
    use crate::voice::{Output, PACKET};
    use forge_stream::room::{Game, Member, Role, encode_client_frame, prefix_sender};
    use std::time::{Duration, Instant};

    fn member(id: u32, camera: bool, mic: bool) -> Member {
        Member {
            id,
            name: format!("m{id}"),
            role: Role::Player,
            client: "app".into(),
            plays: None,
            stuck: None,
            camera,
            mic,
            transport: None,
        }
    }

    fn room(members: Vec<Member>) -> RoomState {
        RoomState { id: "r".into(), game: Game::default(), members, ..RoomState::default() }
    }

    /// The colours of [`Generated`]'s first camera, from left to right.
    const SEEN: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [128, 128, 128]];

    fn is(image: &Image, second: bool) -> bool {
        let (pixels, w, h) = image.pixels();
        // Away from the bar that moves, in one row at least.
        (0..h).step_by(20).any(|y| {
            (0..4usize).all(|at| {
                let x = w as usize * (at * 2 + 1) / 8;
                let dot = &pixels[(y as usize * w as usize + x) * 4..][..3];
                let expected = SEEN[if second { 3 - at } else { at }];
                dot.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 40)
            })
        })
    }

    fn frames(n: u64) -> Vec<(bool, Vec<u8>)> {
        let mut encoder = PictureEncoder::new().unwrap();
        (0..n)
            .map(|n| {
                let picture = Generated::picture(false, n);
                let shot = Shot::yuyv(&picture, Generated::SIZE.0 * 2, Generated::SIZE).unwrap();
                let mut out = Vec::new();
                let key = encoder.encode(&shot, false, &mut out).unwrap();
                (key, out)
            })
            .collect()
    }

    #[test]
    fn a_camera_is_a_key_frame_every_four_seconds_at_about_its_bitrate() {
        let all = frames(130);
        let keys: Vec<usize> =
            all.iter().enumerate().filter(|(_, (key, _))| *key).map(|(at, _)| at).collect();
        assert_eq!(keys, [0, 60, 120]);
        // Constrained baseline, and its parameters with each key frame.
        for key in keys {
            let start = all[key].1.windows(3).position(|w| w == [0, 0, 1]).unwrap();
            let first = &all[key].1[start + 3..];
            assert_eq!((first[0] & 0x1f, first[1]), (7, 66));
            assert!(first[2] & 0x40 != 0, "constrained");
        }
        let bits: usize = all.iter().map(|(_, frame)| frame.len() * 8).sum();
        let rate = bits as f64 * f64::from(camera::RATE) / all.len() as f64;
        assert!(rate < 400_000.0, "{rate}");
    }

    #[test]
    fn a_frame_that_never_came_leaves_the_last_picture_until_the_next_key_frame() {
        let all = frames(70);
        let mut decoder = OpenH264::new().unwrap();
        let mut shown = Vec::new();
        for (at, (key, frame)) in all.iter().enumerate() {
            if at == 20 {
                continue;
            }
            if let Some(image) = decode(&mut decoder, *key, frame) {
                assert!(is(&image, false), "{at}");
                shown.push(at);
            }
        }
        assert_eq!(shown, (0..20).chain(60..70).collect::<Vec<_>>());
        // Someone who comes later starts at a key frame as well.
        let mut late = OpenH264::new().unwrap();
        let first = (30..70).find(|&at| decode(&mut late, all[at].0, &all[at].1).is_some());
        assert_eq!(first, Some(60));
        // And what is no stream at all is nothing.
        assert!(decode(&mut late, true, &[0, 0, 1, 0x65, 1, 2, 3]).is_none());
        assert!(decode(&mut late, false, &[7; 50]).is_none());
    }

    /// Keeps what is played.
    struct Kept(Arc<Mutex<Vec<i16>>>, Instant);

    impl Output for Kept {
        fn queued(&self) -> usize {
            let played = (self.1.elapsed().as_secs_f64() * 48_000.0) as usize;
            (lock(&self.0).len() / 2).saturating_sub(played)
        }
        fn wants(&self) -> usize {
            PACKET * 2
        }
        fn push(&self, samples: &[i16]) {
            lock(&self.0).extend(samples);
        }
    }

    /// The pitch of the loudest second of what was played.
    fn pitch(played: &[i16]) -> f32 {
        let left: Vec<f32> = played.iter().step_by(2).map(|&s| f32::from(s)).collect();
        let loud = left.chunks(4800).filter(|c| {
            c.len() == 4800 && c.chunks(480).all(|c| c.iter().any(|s| s.abs() > 2000.0))
        });
        let pitches: Vec<f32> = loud
            .map(|c| c.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 * 10.0)
            .collect();
        pitches.iter().sum::<f32>() / pitches.len().max(1) as f32
    }

    #[test]
    fn what_one_device_captures_another_shows_and_plays() {
        let outbox = Arc::<Outbox>::default();
        let sender = RoomCapture::with_sources(
            Box::new(Generated),
            outbox.clone(),
            (String::new(), String::new()),
            || {},
        );
        let played = Arc::<Mutex<Vec<i16>>>::default();
        let kept = played.clone();
        let receiver = RoomMedia::with_output(
            Box::new(move || Some(Box::new(Kept(kept.clone(), Instant::now())))),
            || {},
        );
        receiver.set_audible();
        let mut heard = Vec::new();
        // Carries what is sent to the other side for a while.
        let mut carry = |seconds: f32, until: &mut dyn FnMut() -> bool| {
            let end = Instant::now() + Duration::from_secs_f32(seconds);
            while Instant::now() < end {
                while let Some(frame) = outbox.take() {
                    receiver.on_binary(&prefix_sender(7, &frame));
                }
                heard.extend(sender.said());
                if until() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        };
        // Nothing is captured before it is asked for.
        assert!(!carry(0.2, &mut || !receiver.take_faces().is_empty()));
        assert!(sender.take_face().is_none());

        sender.ask(Ask::Camera(true));
        sender.ask(Ask::Mic(true));
        let mut lit = (false, false);
        let mut face = None;
        carry(1.5, &mut || {
            lit = (lit.0 | sender.speaking(), lit.1 | receiver.speaking().contains(&7));
            if let Some(Some(new)) = receiver.take_faces().remove(&7) {
                face = Some(new);
            }
            false
        });
        assert_eq!(lit, (true, true), "both sides see who speaks");
        assert!(is(&face.expect("a picture came"), false));
        assert!(is(&sender.take_face().expect("one's own picture"), false));
        let first = pitch(&lock(&played));
        assert!((first - Generated::TONES[0]).abs() < 12.0, "{first}");

        // The other camera and microphone, while they run.
        sender.ask(Ask::CameraDevice("second colours".into()));
        sender.ask(Ask::MicDevice("second tone".into()));
        assert!(carry(3.0, &mut || {
            receiver.take_faces().remove(&7).flatten().is_some_and(|face| is(&face, true))
        }));
        lock(&played).clear();
        carry(1.2, &mut || false);
        let second = pitch(&lock(&played));
        assert!((second - Generated::TONES[1]).abs() < 12.0, "{second}");

        // Hidden and muted here: nothing is shown or lit, and shown again from a key frame on.
        receiver.hide(7, true);
        assert!(matches!(receiver.take_faces().remove(&7), Some(None)));
        assert!(!carry(0.5, &mut || !receiver.take_faces().is_empty()));
        assert!(lock(&receiver.decoders).is_empty(), "nothing is decoded for it");
        receiver.hide(7, false);
        outbox.want_key();
        assert!(carry(1.0, &mut || receiver.take_faces().contains_key(&7)));

        sender.ask(Ask::Camera(false));
        sender.ask(Ask::Mic(false));
        carry(0.5, &mut || false);
        assert!(outbox.take().is_none());
        receiver.people(&room(vec![member(7, false, false)]));
        assert!(matches!(receiver.take_faces().remove(&7), Some(None)));
        let media: Vec<_> = heard
            .iter()
            .filter_map(|said| match said {
                Said::Media { camera, mic } => Some((*camera, *mic)),
                _ => None,
            })
            .collect();
        assert_eq!(
            media,
            [
                (true, false),
                (true, true),
                (true, true),
                (true, true),
                (false, true),
                (false, false)
            ]
        );
    }

    #[test]
    fn behind_another_app_both_are_let_go_and_come_back_if_they_were_on() {
        let outbox = Arc::<Outbox>::default();
        let chosen = (String::new(), String::new());
        let capture = RoomCapture::with_sources(Box::new(Generated), outbox.clone(), chosen, || {});
        let runs = |wanted: (bool, bool)| {
            let end = Instant::now() + Duration::from_secs(3);
            let mut last = None;
            while Instant::now() < end && last != Some(wanted) {
                for said in capture.said() {
                    if let Said::Media { camera, mic } = said {
                        last = Some((camera, mic));
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            last == Some(wanted)
        };
        capture.ask(Ask::Camera(true));
        assert!(runs((true, false)));
        capture.ask(Ask::Away(true));
        assert!(runs((false, false)));
        while outbox.take().is_some() {}
        std::thread::sleep(Duration::from_millis(200));
        assert!(outbox.take().is_none(), "nothing is taken meanwhile");
        capture.ask(Ask::Away(false));
        assert!(runs((true, false)), "the camera alone was on");
        // Off before it went away: it stays off.
        capture.ask(Ask::Camera(false));
        assert!(runs((false, false)));
        capture.ask(Ask::Away(true));
        capture.ask(Ask::Away(false));
        assert!(!runs((true, false)));
    }

    #[test]
    fn a_microphones_quiet_is_not_sent_and_no_word_is_cut() {
        let mut encoder = SoundEncoder::new().unwrap();
        let mut decoder = opus::Decoder::new(48_000, opus::Channels::Mono).unwrap();
        // A fan's noise, then a word in it, then the fan again.
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) as i32 - 32768) / 256
        };
        let mut sent = Vec::new();
        for packet in 0..600usize {
            let word = (400..430).contains(&packet);
            let samples: Vec<i16> = (0..PACKET)
                .map(|n| {
                    let t = (packet * PACKET + n) as f32 / 48_000.0;
                    let voice =
                        if word { 4000.0 * (std::f32::consts::TAU * 200.0 * t).sin() } else { 0.0 };
                    (noise() + voice as i32) as i16
                })
                .collect();
            encoder.hear(&samples, |bytes| {
                let mut pcm = [0i16; PACKET];
                assert_eq!(decoder.decode(bytes, &mut pcm, false).unwrap(), PACKET);
                sent.push((packet, pcm.iter().any(|s| s.abs() > 2000)));
            });
        }
        // The fan alone is not sent once it is known, and the word is, whole.
        let word: Vec<_> = sent.iter().filter(|(at, _)| *at >= 390).collect();
        assert_eq!(word.first().unwrap().0, 400);
        assert!(word.last().unwrap().0 < 460, "{word:?}");
        assert!(word.iter().filter(|(_, loud)| *loud).count() >= 30);
        assert!(!sent.iter().any(|(at, _)| (300..390).contains(at)));
    }

    #[test]
    fn a_connection_that_is_behind_loses_pictures_before_sound() {
        let outbox = Outbox::default();
        for _ in 0..3 {
            for (kind, n) in [(MEDIA_VIDEO, 6), (MEDIA_AUDIO_OPUS, 20)] {
                for at in 0..n {
                    outbox.put_for_test(kind, at);
                }
            }
        }
        let left: Vec<u8> = std::iter::from_fn(|| outbox.take()).map(|f| f[0]).collect();
        assert!(left.iter().filter(|&&k| k == MEDIA_VIDEO).count() <= 4);
        assert_eq!(left.iter().filter(|&&k| k == MEDIA_AUDIO_OPUS).count(), 25);
    }

    #[test]
    fn a_picture_that_comes_after_its_camera_went_off_is_not_shown() {
        let media = RoomMedia::with_output(Box::new(|| None), || {});
        let frame = encode_client_frame(MEDIA_VIDEO, 1, &frames(1)[0].1).unwrap();
        let frame = prefix_sender(7, &frame);
        // The first one can be here before the room says that the camera is on.
        assert!(media.on_binary(&frame));
        media.people(&room(vec![member(7, true, false)]));
        assert!(matches!(media.take_faces().remove(&7), Some(Some(_))));
        media.people(&room(vec![member(7, false, false)]));
        assert!(!media.on_binary(&frame));
        assert!(matches!(media.take_faces().remove(&7), Some(None)));
        media.people(&room(vec![member(7, true, false)]));
        assert!(media.on_binary(&frame));
    }

    #[test]
    fn what_is_malformed_is_ignored() {
        let media = RoomMedia::with_output(Box::new(|| None), || {});
        assert!(!media.on_binary(&[]));
        assert!(!media.on_binary(&[0, 0, 0, 1, 0x99, 0]));
        let config = encode_client_frame(3, 0, &[0, 0, 0, 1, 0x67]).unwrap();
        assert!(!media.on_binary(&prefix_sender(7, &config)));
        let empty = encode_client_frame(MEDIA_VIDEO, 1, &[]).unwrap();
        assert!(!media.on_binary(&prefix_sender(7, &empty)));
        assert!(media.take_faces().is_empty());
    }
}
