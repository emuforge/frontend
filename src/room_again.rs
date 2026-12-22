//! **Coming back into a room whose connection was lost**: the network was away for a moment, or a
//! phone took it from the app while another app was in front. The server keeps a host's room for a
//! short time (`HOST_GRACE` in emuserver's `rooms.rs`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forge_stream::native::Socket;
use forge_stream::room::FromRoom;
use tungstenite::Message;

use crate::stream_play::{Address, socket};

/// How long it is tried: somewhat longer than the server keeps a room without its host.
const WITHIN: Duration = Duration::from_secs(30);
/// The time between two tries.
const TURN: Duration = Duration::from_millis(500);

/// The room's socket again and its new welcome, from the path that opened it first; none when it
/// is not to be had, or `still` is no more.
pub(crate) fn again(
    address: &Address,
    path: &str,
    still: &AtomicBool,
) -> Option<(Socket, FromRoom)> {
    let until = Instant::now() + WITHIN;
    while still.load(Ordering::Acquire) && Instant::now() < until {
        if let Ok(mut socket) = socket(address, path)
            && let Some(welcome) = welcome(&mut socket, still, until)
        {
            return Some((socket, welcome));
        }
        std::thread::sleep(TURN);
    }
    None
}

fn welcome(socket: &mut Socket, still: &AtomicBool, until: Instant) -> Option<FromRoom> {
    while still.load(Ordering::Acquire) && Instant::now() < until {
        match socket.read() {
            Ok(Message::Text(text)) => match FromRoom::parse(text.as_str())? {
                welcome @ FromRoom::Welcome { .. } => return Some(welcome),
                // Its host is asked first.
                FromRoom::Waiting { .. } => {}
                _ => return None,
            },
            Ok(Message::Close(_)) => return None,
            Ok(_) => {}
            Err(e) if crate::stream_play::timed_out(&e) => {}
            Err(_) => return None,
        }
    }
    None
}
