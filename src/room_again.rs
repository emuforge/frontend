//! **Coming back into a room whose connection was lost**: the network was away for a moment, or a
//! phone took it from the app while another app was in front. The server keeps the room of a host who
//! was alone for five minutes, with its game paused, and says when it is gone (`Times` in
//! emuserver's `rooms.rs`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forge_stream::native::Socket;
use forge_stream::room::FromRoom;
use tungstenite::Message;

use crate::stream_play::{ANSWER, Address, NotIn, socket};

/// How long it is tried while the app runs: somewhat longer than the server keeps a room without
/// its host.
const WITHIN: Duration = Duration::from_secs(330);
/// The time between two tries, at first and later.
const TURNS: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(3)];
/// How long the tries come soon after one another.
const SOON: Duration = Duration::from_secs(30);
/// The most that one try takes. What is over it is time in which the app did not run.
const TRY: Duration = Duration::from_secs(30);

/// How long it was tried. A phone stops an app that is not in front, for minutes: that time does
/// not count, so an app that is in front again always tries.
struct Tried {
    all: Duration,
    seen: Instant,
}

impl Tried {
    fn new(now: Instant) -> Self {
        Self { all: Duration::ZERO, seen: now }
    }

    fn at(&mut self, now: Instant) -> Duration {
        let since = now.saturating_duration_since(self.seen);
        self.seen = now;
        if since > TRY {
            // There is time for more tries, as its network comes back a moment after it.
            self.all = self.all.min(WITHIN - SOON);
        } else {
            self.all += since;
        }
        self.all
    }
}

/// What a try came to.
enum Try {
    In(Box<FromRoom>),
    /// The room said no, or that it ended, and why.
    Over(String),
    Lost,
}

/// The room's socket again and its new welcome, from the path that opened it first; or why it is
/// not to be had: the room is gone or says no, it takes too long, or `still` is no more.
pub(crate) fn again(
    address: &Address,
    path: &str,
    still: &AtomicBool,
) -> Result<(Socket, FromRoom), String> {
    let mut tried = Tried::new(Instant::now());
    while still.load(Ordering::Acquire) {
        match socket(address, path) {
            Ok(mut socket) => match welcome(&mut socket, still) {
                Try::In(welcome) => return Ok((socket, *welcome)),
                Try::Over(why) => return Err(why),
                Try::Lost => {}
            },
            Err(NotIn::Gone) => return Err("The server no longer has this room".into()),
            Err(_) => {}
        }
        let all = tried.at(Instant::now());
        if all >= WITHIN {
            break;
        }
        std::thread::sleep(TURNS[usize::from(all > SOON)]);
    }
    Err("The connection to the server was lost".into())
}

fn welcome(socket: &mut Socket, still: &AtomicBool) -> Try {
    let mut until = Instant::now() + ANSWER;
    while still.load(Ordering::Acquire) && Instant::now() < until {
        match socket.read() {
            Ok(Message::Text(text)) => match FromRoom::parse(text.as_str()) {
                Some(welcome @ FromRoom::Welcome { .. }) => return Try::In(Box::new(welcome)),
                // Its host is asked first.
                Some(FromRoom::Waiting { .. }) => until = Instant::now() + WITHIN,
                Some(FromRoom::Ended { reason }) => return Try::Over(reason),
                _ => return Try::Lost,
            },
            Ok(Message::Close(_)) => return Try::Lost,
            Ok(_) => {}
            Err(e) if crate::stream_play::timed_out(&e) => {}
            Err(_) => return Try::Lost,
        }
    }
    Try::Lost
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_that_an_app_was_stopped_does_not_count() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut tried = Tried::new(start);
        assert_eq!(tried.at(after(3)), Duration::from_secs(3));
        // Another app was in front for three minutes.
        assert_eq!(tried.at(after(183)), Duration::from_secs(3));
        // All of the time was tried, and it is stopped again: there is a while left.
        for second in (203..603).step_by(20) {
            tried.at(after(second));
        }
        assert!(tried.at(after(603)) >= WITHIN);
        assert_eq!(tried.at(after(903)), WITHIN - SOON);
    }
}
