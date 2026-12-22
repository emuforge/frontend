//! **Coming back into a room whose connection was lost**: the network was away for a moment, or a
//! phone took it from the app while another app was in front. The server keeps a host's room for a
//! short time (`Times` in emuserver's `rooms.rs`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forge_stream::native::Socket;
use forge_stream::room::FromRoom;
use tungstenite::Message;

use crate::stream_play::{Address, NotIn, socket};

/// How long it is tried: somewhat longer than the server keeps a room without its host.
const WITHIN: Duration = Duration::from_secs(70);
/// The time between two tries.
const TURN: Duration = Duration::from_millis(500);

/// What a try came to.
enum Try {
    In(Box<FromRoom>),
    /// The room said no, or that it ended.
    Over,
    Lost,
}

/// The room's socket again and its new welcome, from the path that opened it first; none when the
/// room is gone or says no, when it takes too long, or when `still` is no more.
pub(crate) fn again(
    address: &Address,
    path: &str,
    still: &AtomicBool,
) -> Option<(Socket, FromRoom)> {
    let until = Instant::now() + WITHIN;
    while still.load(Ordering::Acquire) && Instant::now() < until {
        match socket(address, path) {
            Ok(mut socket) => match welcome(&mut socket, still, until) {
                Try::In(welcome) => return Some((socket, *welcome)),
                Try::Over => return None,
                Try::Lost => {}
            },
            Err(NotIn::Gone) => return None,
            Err(_) => {}
        }
        std::thread::sleep(TURN);
    }
    None
}

fn welcome(socket: &mut Socket, still: &AtomicBool, until: Instant) -> Try {
    while still.load(Ordering::Acquire) && Instant::now() < until {
        match socket.read() {
            Ok(Message::Text(text)) => match FromRoom::parse(text.as_str()) {
                Some(welcome @ FromRoom::Welcome { .. }) => return Try::In(Box::new(welcome)),
                // Its host is asked first.
                Some(FromRoom::Waiting { .. }) => {}
                Some(FromRoom::Ended { .. }) => return Try::Over,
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
