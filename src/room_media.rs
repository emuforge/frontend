//! **Remote co-op camera and microphone receive** in the native app.
//!
//! Decodes incoming server-relayed binary frames (`forge_stream::room::decode_server_frame`):
//! - `MEDIA_VIDEO` (H.264 Annex-B): per-sender [`OpenH264`] decoder -> RGBA [`Image`] for the
//!   member's tile in [`crate::room_ui::RoomUi`].
//! - `MEDIA_AUDIO_OPUS`: per-sender `opus::Decoder` -> stereo `i16` at 48 kHz, mixed into the
//!   post-gain stream sound hook alongside [`crate::chime::Chimes`], with RMS speaking detection.
//! - `MEDIA_VIDEO_CONFIG`: accepted and safely ignored (OpenH264 reads inline Annex-B SPS/PPS).
//!
//! Note: native mic/camera *capture and send* (slice 2e) is deferred because Linux `forge-pulse`
//! is playback-only and no desktop camera capture crate is in the workspace yet.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_stream::native::{Decoder, OpenH264, SOUND_RATE};
use forge_stream::room::{
    MEDIA_AUDIO_OPUS, MEDIA_VIDEO, MEDIA_VIDEO_CONFIG, RoomState, decode_server_frame,
};

use crate::draw::Image;

/// Maximum buffered decoded voice samples (stereo interleaved): ~120 ms at 48 kHz.
const VOICE_QUEUE_MAX: usize = (SOUND_RATE as usize) * 2 * 12 / 100;
/// RMS threshold (in `i16` units) above which a remote sender counts as speaking.
const SPEAKING_RMS: f32 = 450.0;
/// How long the speaking ring stays lit after the last loud frame.
const SPEAKING_HOLD: Duration = Duration::from_millis(250);
/// Largest single Opus frame size we decode (20 ms..120 ms at 48 kHz stereo).
const OPUS_MAX_SAMPLES: usize = 5760;

/// Per-room decoder state for remote participants' video and voice frames.
#[derive(Default)]
pub struct RoomMedia {
    video: HashMap<u32, OpenH264>,
    audio: HashMap<u32, opus::Decoder>,
    faces: HashMap<u32, Arc<Image>>,
    dirty_faces: Vec<u32>,
    speaking: HashMap<u32, Instant>,
    voice_pcm: VecDeque<i16>,
    opus_buf: Vec<i16>,
}

impl RoomMedia {
    /// Creates an empty media receiver.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles one binary WebSocket message from the room socket.
    /// Returns `true` when a tile image or speaking indicator changed.
    pub fn on_binary(&mut self, bytes: &[u8]) -> bool {
        let Some((sender, kind, _flags, payload)) = decode_server_frame(bytes) else {
            return false;
        };
        match kind {
            MEDIA_VIDEO_CONFIG => false,
            MEDIA_VIDEO => self.decode_video(sender, _flags & 1 != 0, payload),
            MEDIA_AUDIO_OPUS => self.decode_audio(sender, payload),
            _ => false,
        }
    }

    fn decode_video(&mut self, sender: u32, key: bool, payload: &[u8]) -> bool {
        if payload.is_empty() {
            return false;
        }
        let decoder = match self.video.entry(sender) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => match OpenH264::new() {
                Ok(d) => e.insert(d),
                Err(_) => return false,
            },
        };
        let mut message =
            Vec::with_capacity(forge_stream::selkies::wire::VIDEO_HEADER_LEN + payload.len());
        message.resize(forge_stream::selkies::wire::VIDEO_HEADER_LEN, 0);
        message.extend_from_slice(payload);
        let frame = forge_stream::selkies::VideoFrame {
            header: forge_stream::selkies::wire::VideoHeader {
                codec: forge_stream::selkies::wire::Codec::H264,
                key,
                id: 0,
                stripe_y: 0,
                width: 0,
                height: 0,
                reference: 0,
            },
            message,
        };
        let Ok(Some(pic)) = decoder.decode(&frame) else {
            return false;
        };
        if pic.width == 0 || pic.height == 0 {
            return false;
        }
        let mut rgba = vec![0u8; (pic.width as usize) * (pic.height as usize) * 4];
        pic.to_rgba(&mut rgba);
        let img = Arc::new(Image::new(rgba, (pic.width, pic.height)));
        self.faces.insert(sender, img);
        if !self.dirty_faces.contains(&sender) {
            self.dirty_faces.push(sender);
        }
        true
    }

    fn decode_audio(&mut self, sender: u32, payload: &[u8]) -> bool {
        if payload.is_empty() {
            return false;
        }
        let decoder = match self.audio.entry(sender) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                match opus::Decoder::new(SOUND_RATE, opus::Channels::Mono) {
                    Ok(d) => e.insert(d),
                    Err(_) => return false,
                }
            }
        };
        if self.opus_buf.len() < OPUS_MAX_SAMPLES {
            self.opus_buf.resize(OPUS_MAX_SAMPLES, 0);
        }
        let Ok(samples) = decoder.decode(payload, &mut self.opus_buf, false) else {
            return false;
        };
        if samples == 0 {
            return false;
        }
        let mono = &self.opus_buf[..samples];
        let mut sum_sq = 0.0f64;
        for &s in mono {
            let v = f64::from(s);
            sum_sq += v * v;
            self.voice_pcm.push_back(s);
            self.voice_pcm.push_back(s);
        }
        while self.voice_pcm.len() > VOICE_QUEUE_MAX {
            self.voice_pcm.pop_front();
        }
        let rms = (sum_sq / samples as f64).sqrt() as f32;
        if rms >= SPEAKING_RMS {
            let was = self.speaking.contains_key(&sender);
            self.speaking.insert(sender, Instant::now() + SPEAKING_HOLD);
            !was
        } else {
            false
        }
    }

    /// Mixes queued decoded voice samples into `out` (stereo interleaved `i16`), saturating.
    pub fn mix_into(&mut self, out: &mut [i16]) {
        for sample in out {
            let Some(v) = self.voice_pcm.pop_front() else { break };
            *sample = sample.saturating_add(v);
        }
    }

    /// Drains newly decoded camera faces since the last call.
    pub fn take_faces(&mut self) -> Vec<(u32, Option<Arc<Image>>)> {
        let mut out = Vec::with_capacity(self.dirty_faces.len());
        for id in self.dirty_faces.drain(..) {
            out.push((id, self.faces.get(&id).cloned()));
        }
        out
    }

    /// Returns active speaking member ids, pruning expired holds.
    pub fn speaking_now(&mut self) -> Vec<u32> {
        let now = Instant::now();
        self.speaking.retain(|_, until| *until > now);
        self.speaking.keys().copied().collect()
    }

    /// Removes decoders and cached faces for members who left or turned their camera off.
    pub fn retain_members(&mut self, room: &RoomState) {
        self.video.retain(|id, _| room.member(*id).is_some_and(|m| m.camera));
        self.faces.retain(|id, _| room.member(*id).is_some_and(|m| m.camera));
        self.audio.retain(|id, _| room.member(*id).is_some());
        self.speaking.retain(|id, _| room.member(*id).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_stream::room::{Game, Member, Role, encode_client_frame, prefix_sender};

    #[test]
    fn rejects_malformed_and_ignores_video_config() {
        let mut media = RoomMedia::new();
        assert!(!media.on_binary(&[]));
        assert!(!media.on_binary(&[0, 0, 0, 1, 0x99, 0]));
        let cfg = encode_client_frame(MEDIA_VIDEO_CONFIG, 0, &[0, 0, 0, 1, 0x67]).unwrap();
        let pkt = prefix_sender(7, &cfg);
        assert!(!media.on_binary(&pkt));
        assert!(media.take_faces().is_empty());
    }

    #[test]
    fn mix_into_saturates_and_retain_cleans_departed() {
        let mut media = RoomMedia::new();
        media.voice_pcm.extend([20_000, 20_000, -20_000, -20_000]);
        let mut out = [20_000i16, 0, -20_000, 0];
        media.mix_into(&mut out);
        assert_eq!(out, [i16::MAX, 20_000, i16::MIN, -20_000]);

        media.faces.insert(2, Arc::new(Image::new(vec![255; 16], (2, 2))));
        media.speaking.insert(2, Instant::now() + SPEAKING_HOLD);
        let state = RoomState {
            id: "r".into(),
            game: Game::default(),
            seats: [Some(1), None, None, None],
            members: vec![Member {
                id: 1,
                name: "Host".into(),
                role: Role::Host,
                client: "app".into(),
                plays: None,
                camera: false,
                mic: false,
            }],
            changing: None,
            listed: false,
            theme: None,
            encoder: None,
            speaker: None,
        };
        media.retain_members(&state);
        assert!(!media.faces.contains_key(&2));
        assert!(!media.speaking.contains_key(&2));
    }
}
