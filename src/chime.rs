//! **The room's chime**: two short notes, one after the other, for a line of chat from someone
//! else, as a chat app says that a message came. It is made here, as numbers, with no sound file.
//!
//! [`tone`] makes it: left and right in turn, at a rate. [`Chimes`] plays it out: it is mixed into
//! the sound that plays anyway (the stream's), a little of it into each piece of sound as it goes
//! out, and when no sound goes out it is handed over whole ([`Chimes::quiet`], [`Chimes::take`]).
//! A chime that rings while one rings already is not rung again, so a burst of lines is one chime.

use std::time::Duration;

use forge_app::clock::Instant;

/// How loud it is at most, as a part of the loudest sound.
pub const AMPLITUDE: f32 = 0.15;

/// The notes: their pitch in hertz, when each starts and how long it lasts, in seconds. A rising
/// fifth, A5 then E6, the second a little longer.
const NOTES: [(f32, f32, f32); 2] = [(880.0, 0.0, 0.075), (1318.51, 0.065, 0.095)];
/// How long a note takes to rise, in seconds: a curve, with no step that clicks.
const ATTACK: f32 = 0.006;
/// How long a note takes to fall to nothing at its end, in seconds.
const RELEASE: f32 = 0.015;
/// How fast a note dies away after it rises, per second.
const DECAY: f32 = 14.0;
/// How much of the note's octave is in it, which makes it rounder than a bare sine.
const OCTAVE: f32 = 0.18;

/// How long it is, in seconds.
#[must_use]
pub fn length() -> f32 {
    NOTES.iter().map(|&(_, start, len)| start + len).fold(0.0, f32::max)
}

/// One note at a time `t` after it starts, from -1 to 1.
fn note(pitch: f32, len: f32, t: f32) -> f32 {
    if !(0.0..len).contains(&t) {
        return 0.0;
    }
    let rise = if t < ATTACK { 0.5 - 0.5 * (std::f32::consts::PI * t / ATTACK).cos() } else { 1.0 };
    let left = len - t;
    let fall = if left < RELEASE {
        0.5 - 0.5 * (std::f32::consts::PI * left / RELEASE).cos()
    } else {
        1.0
    };
    let phase = std::f32::consts::TAU * pitch * t;
    let wave = (phase.sin() + OCTAVE * (2.0 * phase).sin()) / (1.0 + OCTAVE);
    wave * rise * fall * (-DECAY * t).exp()
}

/// **The chime as sound**: left and right in turn (the same in both), at `rate` samples a second.
#[must_use]
pub fn tone(rate: u32) -> Vec<i16> {
    let rate = rate.max(1) as f32;
    let frames = (length() * rate).ceil() as usize;
    let mut out = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let t = frame as f32 / rate;
        let v: f32 = NOTES.iter().map(|&(pitch, start, len)| note(pitch, len, t - start)).sum();
        let sample = (v * AMPLITUDE * f32::from(i16::MAX)).round().clamp(-32768.0, 32767.0) as i16;
        out.extend([sample, sample]);
    }
    out
}

/// **The chime as it plays out** beside other sound: what is left of it, and when sound went out
/// last that it could be mixed into.
pub struct Chimes {
    tone: Vec<i16>,
    /// How far it has played, in samples; at the tone's end it is not ringing.
    at: usize,
    /// When sound went out last ([`Chimes::mix`]).
    heard: Option<Instant>,
}

impl Chimes {
    /// How long sound can stop before the chime is played alone.
    pub const QUIET: Duration = Duration::from_millis(150);

    /// A chime for sound at `rate` samples a second, left and right in turn, that does not ring yet.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let tone = tone(rate);
        let at = tone.len();
        Self { tone, at, heard: None }
    }

    /// Whether it is ringing: some of it is still to play.
    #[must_use]
    pub fn ringing(&self) -> bool {
        self.at < self.tone.len()
    }

    /// Rings it from its start, unless it rings already.
    pub fn ring(&mut self) {
        if !self.ringing() {
            self.at = 0;
        }
    }

    /// Mixes what comes next of it into sound that goes out (left and right in turn), and notes
    /// that sound goes out now.
    pub fn mix(&mut self, pcm: &mut [i16]) {
        self.heard = Some(Instant::now());
        let rest = &self.tone[self.at.min(self.tone.len())..];
        let n = rest.len().min(pcm.len());
        for (out, &add) in pcm.iter_mut().zip(rest) {
            *out = out.saturating_add(add);
        }
        self.at += n;
    }

    /// Whether no sound went out for a while ([`Chimes::QUIET`]), or ever: then nothing would carry
    /// it, and it is played alone ([`Chimes::take`]).
    #[must_use]
    pub fn quiet(&self, now: Instant) -> bool {
        self.heard.is_none_or(|at| now.saturating_duration_since(at) >= Self::QUIET)
    }

    /// What is left of it, to play alone; it stops ringing.
    pub fn take(&mut self) -> Vec<i16> {
        let rest = self.tone[self.at.min(self.tone.len())..].to_vec();
        self.at = self.tone.len();
        rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn full_scale(part: f32) -> i32 {
        (part * f32::from(i16::MAX)) as i32
    }

    #[test]
    fn the_chime_is_short_and_the_same_on_both_sides() {
        let pcm = tone(RATE);
        assert!(!pcm.is_empty());
        assert_eq!(pcm.len() % 2, 0, "left and right in turn");
        let frames = pcm.len() / 2;
        assert_eq!(frames, (length() * RATE as f32).ceil() as usize);
        assert!((0.12..0.25).contains(&length()), "a short chime, not {} s", length());
        assert!(pcm.chunks(2).all(|lr| lr[0] == lr[1]));
    }

    #[test]
    fn the_chime_is_heard_but_not_loud() {
        let pcm = tone(RATE);
        let peak = pcm.iter().map(|&s| i32::from(s).abs()).max().unwrap_or(0);
        assert!(peak >= full_scale(0.08), "too quiet: {peak}");
        assert!(peak <= full_scale(AMPLITUDE * 1.1), "too loud: {peak}");
    }

    #[test]
    fn the_chime_starts_and_ends_at_nothing_and_never_jumps() {
        let pcm = tone(RATE);
        let left: Vec<i32> = pcm.iter().step_by(2).map(|&s| i32::from(s)).collect();
        assert!(left[..4].iter().all(|s| s.abs() <= 8), "it starts with a click: {:?}", &left[..4]);
        assert!(
            left[left.len() - 4..].iter().all(|s| s.abs() <= 8),
            "it ends with a click: {:?}",
            &left[left.len() - 4..]
        );
        // No step between samples bigger than the highest note itself makes at its loudest.
        let most = left.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap_or(0);
        assert!(most <= full_scale(0.06), "a step of {most}");
    }

    #[test]
    fn a_chime_is_mixed_into_sound_as_it_goes_out() {
        let mut chimes = Chimes::new(RATE);
        assert!(!chimes.ringing());
        let mut silent = vec![0i16; 960];
        chimes.mix(&mut silent);
        assert!(silent.iter().all(|&s| s == 0), "nothing rings until it is rung");

        chimes.ring();
        assert!(chimes.ringing());
        let whole = tone(RATE);
        let mut played = Vec::new();
        while chimes.ringing() {
            let mut piece = vec![0i16; 960];
            chimes.mix(&mut piece);
            played.extend_from_slice(&piece);
        }
        assert_eq!(&played[..whole.len()], &whole[..]);
        assert!(played[whole.len()..].iter().all(|&s| s == 0));

        // Loud sound under it is held at the loudest, not wrapped round.
        chimes.ring();
        let mut loud = vec![i16::MAX; whole.len()];
        chimes.mix(&mut loud);
        assert!(loud.iter().all(|&s| s >= i16::MAX - full_scale(AMPLITUDE * 1.1) as i16));
    }

    #[test]
    fn a_chime_that_rings_already_is_not_rung_again() {
        let mut chimes = Chimes::new(RATE);
        chimes.ring();
        let mut piece = vec![0i16; 960];
        chimes.mix(&mut piece);
        chimes.ring();
        let rest = chimes.take();
        assert_eq!(rest.len(), tone(RATE).len() - 960, "it went on from where it was");
        assert!(!chimes.ringing());
        assert!(chimes.take().is_empty());
    }

    #[test]
    fn a_chime_is_played_alone_when_no_sound_goes_out() {
        let mut chimes = Chimes::new(RATE);
        let now = Instant::now();
        assert!(chimes.quiet(now), "no sound ever went out");
        chimes.mix(&mut [0i16; 4]);
        assert!(!chimes.quiet(Instant::now()));
        assert!(chimes.quiet(Instant::now() + Chimes::QUIET));
    }
}
