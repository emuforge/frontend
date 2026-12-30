//! **A game's files on a server, read as they are needed**: what a disc's core reads comes from the
//! server in blocks, is kept in the app's cache, and is read from there the next time. Nothing has
//! to be downloaded before a game starts, and a file that came whole is a file like any other.
//!
//! A read waits until its block is there, so the game waits too. The blocks after it are asked for
//! ahead.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use forge_disc::opened::{self, ReadAt, SourceOpener};

use crate::server_client::ServerClient;

/// Delay before a blocking disc read surfaces the buffering indicator (avoids flashing on LAN).
const BUFFER_SHOW_DELAY_MS: u64 = 250;
/// Minimum visibility hold after a qualifying stall ends (prevents single-frame flicker).
const BUFFER_HOLD_MS: u64 = 650;

/// Lock-free tracker for blocking streamed-disc reads with debounce + anti-flicker hold.
struct WaitTracker {
    depth: AtomicU32,
    since_ms: AtomicU64,
    hold_until_ms: AtomicU64,
    warming: AtomicU32,
}

impl WaitTracker {
    const fn new() -> Self {
        Self {
            depth: AtomicU32::new(0),
            since_ms: AtomicU64::new(0),
            hold_until_ms: AtomicU64::new(0),
            warming: AtomicU32::new(0),
        }
    }

    fn enter_wait(&'static self) -> WaitGuard {
        self.enter_wait_ref()
    }

    fn enter_wait_ref<'a>(&'a self) -> WaitGuardRef<'a> {
        if self.warming.load(Ordering::Relaxed) > 0 {
            return WaitGuardRef { tracker: self, started_ms: 0, active: false };
        }
        let now = wait_now_ms();
        if self.depth.fetch_add(1, Ordering::AcqRel) == 0 {
            self.since_ms.store(now, Ordering::Release);
        }
        WaitGuardRef { tracker: self, started_ms: now, active: true }
    }

    fn reset(&self) {
        self.hold_until_ms.store(0, Ordering::Release);
    }

    fn is_buffering(&self) -> bool {
        let now = wait_now_ms();
        if self.depth.load(Ordering::Acquire) > 0 {
            let since = self.since_ms.load(Ordering::Acquire);
            if since > 0 && now.saturating_sub(since) >= BUFFER_SHOW_DELAY_MS {
                return true;
            }
        }
        now < self.hold_until_ms.load(Ordering::Acquire)
    }

    fn next_check(&self) -> Option<forge_app::clock::Instant> {
        let now = wait_now_ms();
        if self.is_buffering() {
            return Some(forge_app::clock::Instant::now() + Duration::from_millis(33));
        }
        if self.depth.load(Ordering::Acquire) > 0 {
            let since = self.since_ms.load(Ordering::Acquire);
            if since > 0 {
                let elapsed = now.saturating_sub(since);
                let wait_ms = BUFFER_SHOW_DELAY_MS.saturating_sub(elapsed).clamp(16, 120);
                return Some(forge_app::clock::Instant::now() + Duration::from_millis(wait_ms));
            }
        }
        None
    }
}

static WAIT_EPOCH: OnceLock<Instant> = OnceLock::new();
static TRACKER: WaitTracker = WaitTracker::new();

fn wait_now_ms() -> u64 {
    let origin = *WAIT_EPOCH.get_or_init(Instant::now);
    (Instant::now().saturating_duration_since(origin).as_millis() as u64).max(1)
}

type WaitGuard = WaitGuardRef<'static>;

struct WaitGuardRef<'a> {
    tracker: &'a WaitTracker,
    started_ms: u64,
    active: bool,
}

impl Drop for WaitGuardRef<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let now = wait_now_ms();
        let elapsed = now.saturating_sub(self.started_ms);
        if elapsed >= BUFFER_SHOW_DELAY_MS {
            let until = now.saturating_add(BUFFER_HOLD_MS);
            self.tracker.hold_until_ms.fetch_max(until, Ordering::AcqRel);
        }
        if self.tracker.depth.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.tracker.since_ms.store(0, Ordering::Release);
        }
    }
}

struct WarmGuard;
impl WarmGuard {
    fn enter() -> Self {
        TRACKER.warming.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for WarmGuard {
    fn drop(&mut self) {
        TRACKER.warming.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Clears any lingering disc-buffering indicator hold when a game starts or ends.
pub fn reset_buffering() {
    TRACKER.reset();
}

/// Returns `true` when a streamed disc read is currently stalled past the debounce threshold
/// or a qualifying stall just occurred within the brief anti-flicker hold window.
#[must_use]
pub fn is_buffering() -> bool {
    TRACKER.is_buffering()
}

/// Normalized spinner rotation phase (`0.0..1.0`) for the disc-buffering indicator.
#[must_use]
pub fn buffering_phase() -> f32 {
    ((wait_now_ms() % 720) as f32) / 720.0
}

/// Next wake-up instant needed to animate or check the disc-buffering indicator (`None` when idle).
#[must_use]
pub fn next_buffer_check() -> Option<forge_app::clock::Instant> {
    TRACKER.next_check()
}

/// How much is asked for at least.
const BLOCK: u64 = 256 << 10;

/// How many blocks one request has at most.
const TOGETHER: usize = 8;

/// How many requests are on their way at once.
const REQUESTS: usize = 4;

/// How many blocks are asked for after one that is read: where a game reads on, and where it jumped.
const AHEAD: (u64, u64) = (32, 4);

/// How long a read waits for a server that says nothing, before the disc cannot be read.
const PATIENCE: Duration = Duration::from_secs(60);

/// How often it is noted which blocks are there.
const NOTE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct State {
    /// A bit for each block that is in the cache.
    have: Vec<u64>,
    missing: u64,
    wanted: VecDeque<u64>,
    coming: HashSet<u64>,
    last: u64,
    noted: Option<Instant>,
    closed: bool,
    /// When something last came.
    heard: Option<Instant>,
}

impl State {
    fn has(&self, block: u64) -> bool {
        self.have[(block / 64) as usize] >> (block % 64) & 1 == 1
    }

    fn want(&mut self, block: u64, first: bool) {
        if self.has(block) || self.coming.contains(&block) {
            return;
        }
        if first {
            self.wanted.retain(|b| *b != block);
            self.wanted.push_front(block);
        } else if !self.wanted.contains(&block) {
            self.wanted.push_back(block);
        }
    }

    /// The next blocks to ask for, which follow each other.
    fn next(&mut self) -> Option<std::ops::Range<u64>> {
        let first = loop {
            let block = self.wanted.pop_front()?;
            if !self.has(block) && !self.coming.contains(&block) {
                break block;
            }
        };
        let mut end = first + 1;
        while end < first + TOGETHER as u64
            && let Some(at) = self.wanted.iter().position(|b| *b == end)
        {
            self.wanted.remove(at);
            end += 1;
        }
        self.coming.extend(first..end);
        Some(first..end)
    }
}

/// Where a file's bytes come from.
type Fetch = Box<dyn Fn(u64, u64) -> Result<Vec<u8>, String> + Send + Sync>;

struct Shared {
    /// The bytes that are there, each at its place.
    cache: File,
    /// The cache's path while something is missing, and when nothing is.
    part: PathBuf,
    whole: PathBuf,
    size: u64,
    fetch: Fetch,
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn blocks(&self) -> u64 {
        self.size.div_ceil(BLOCK)
    }

    fn map(&self) -> PathBuf {
        with_end(&self.part, "map")
    }

    /// Notes which blocks are there, once what they have is on the disk.
    fn note(&self) {
        let have = self.state().have.clone();
        let bytes: Vec<u8> = have.iter().flat_map(|word| word.to_le_bytes()).collect();
        let new = with_end(&self.part, "map-new");
        let noted = self
            .cache
            .sync_data()
            .and_then(|()| std::fs::write(&new, bytes))
            .and_then(|()| std::fs::rename(&new, self.map()));
        if let Err(e) = noted {
            log::warn!(target: "server", "{}: {e}", self.part.display());
        }
    }

    fn work(&self) {
        let mut failed = 0;
        loop {
            let blocks = {
                let mut state = self.state();
                loop {
                    if state.closed {
                        return;
                    }
                    if let Some(blocks) = state.next() {
                        break blocks;
                    }
                    state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
            };
            let from = blocks.start * BLOCK;
            let length = (blocks.end * BLOCK).min(self.size) - from;
            let came = (self.fetch)(from, length).and_then(|bytes| {
                if bytes.len() as u64 != length {
                    return Err(format!("{} bytes instead of {length}", bytes.len()));
                }
                write_at(&self.cache, from, &bytes).map_err(|e| e.to_string())
            });
            let mut state = self.state();
            for block in blocks.clone() {
                state.coming.remove(&block);
            }
            match came {
                Ok(()) => {
                    failed = 0;
                    for block in blocks {
                        if !state.has(block) {
                            state.have[(block / 64) as usize] |= 1 << (block % 64);
                            state.missing -= 1;
                        }
                    }
                    let now = Instant::now();
                    state.heard = Some(now);
                    let note = state.noted.is_none_or(|at| now - at >= NOTE);
                    if note {
                        state.noted = Some(now);
                    }
                    drop(state);
                    self.changed.notify_all();
                    if note {
                        self.note();
                    }
                }
                Err(e) => {
                    log::warn!(target: "server", "{}: {e}", self.whole.display());
                    for block in blocks.rev() {
                        state.want(block, true);
                    }
                    failed += 1;
                    let wait = Duration::from_millis(250 << u32::min(failed, 4));
                    let _ = self.changed.wait_timeout_while(state, wait, |s| !s.closed);
                }
            }
        }
    }
}

/// A file on a server that is read through the cache.
pub struct Streamed(Arc<Shared>);

impl Streamed {
    fn open(whole: PathBuf, size: u64, fetch: Fetch) -> io::Result<Self> {
        let part = with_end(&whole, "part");
        if let Some(folder) = whole.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let cache =
            OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part)?;
        let words = size.div_ceil(BLOCK).div_ceil(64) as usize;
        let known = std::fs::read(with_end(&part, "map")).unwrap_or_default();
        let mut state = State { missing: size.div_ceil(BLOCK), ..State::default() };
        if cache.metadata()?.len() == size && known.len() == words * 8 {
            state.have = known.as_chunks().0.iter().map(|word| u64::from_le_bytes(*word)).collect();
            state.missing -= state.have.iter().map(|w| u64::from(w.count_ones())).sum::<u64>();
        } else {
            cache.set_len(0)?;
            cache.set_len(size)?;
            state.have = vec![0; words];
        }
        let shared = Arc::new(Shared {
            cache,
            part,
            whole,
            size,
            fetch,
            state: Mutex::new(state),
            changed: Condvar::new(),
        });
        for n in 0..REQUESTS {
            let shared = shared.clone();
            std::thread::Builder::new().name(format!("disc-{n}")).spawn(move || shared.work())?;
        }
        Ok(Self(shared))
    }
}

impl ReadAt for Streamed {
    fn size(&self) -> u64 {
        self.0.size
    }

    fn read_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        let shared = &*self.0;
        let end = offset.checked_add(bytes.len() as u64).filter(|end| *end <= shared.size);
        let end = end.ok_or(io::ErrorKind::UnexpectedEof)?;
        if bytes.is_empty() {
            return Ok(());
        }
        let (first, last) = (offset / BLOCK, (end - 1) / BLOCK);
        let mut state = shared.state();
        if state.missing > 0 {
            let reads_on = first == state.last || first == state.last + 1;
            state.last = last;
            for block in (first..=last).rev() {
                state.want(block, true);
            }
            let ahead = if reads_on { AHEAD.0 } else { AHEAD.1 };
            let mut asked = !state.wanted.is_empty();
            for block in last + 1..=(last + ahead).min(shared.blocks() - 1) {
                if !state.has(block) {
                    state.want(block, false);
                    asked = true;
                }
            }
            if asked {
                shared.changed.notify_all();
            }
            if (first..=last).any(|block| !state.has(block)) {
                let _wait = TRACKER.enter_wait();
                let started = Instant::now();
                while (first..=last).any(|block| !state.has(block)) {
                    let heard = state.heard.map_or(started, |at| at.max(started));
                    if state.closed || heard.elapsed() > PATIENCE {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    state = shared
                        .changed
                        .wait_timeout(state, Duration::from_secs(1))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
        }
        drop(state);
        read_exact_at(&shared.cache, offset, bytes)
    }
}

impl Drop for Streamed {
    fn drop(&mut self) {
        let missing = {
            let mut state = self.0.state();
            state.closed = true;
            state.missing
        };
        self.0.changed.notify_all();
        self.0.note();
        if missing == 0 && std::fs::rename(&self.0.part, &self.0.whole).is_ok() {
            let _ = std::fs::remove_file(self.0.map());
        }
    }
}

/// **The files of one game of a server**, under its path in the library, for as long as this is.
pub struct GameFiles {
    root: PathBuf,
    opener: SourceOpener,
}

impl GameFiles {
    /// The files beside the game's on the server, under the folder of `game` in the library, with
    /// their cache in `cache`.
    pub fn open(client: ServerClient, id: String, game: &Path, cache: PathBuf) -> Self {
        let root = game.parent().unwrap_or(game).to_owned();
        let open: Mutex<HashMap<PathBuf, Arc<dyn ReadAt>>> = Mutex::default();
        let under = root.clone();
        let opener: SourceOpener = Arc::new(move |path: &Path| {
            let name = path.strip_prefix(&under).map_err(io::Error::other)?.to_owned();
            let mut open = open.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(file) = open.get(&name) {
                return Ok(file.clone());
            }
            let file = find(&client, &id, &name, &cache)?;
            open.insert(name, file.clone());
            Ok(file)
        });
        opened::provide_sources(&root, opener.clone());
        Self { root, opener }
    }
}

impl Drop for GameFiles {
    fn drop(&mut self) {
        opened::withdraw_sources(&self.root, &self.opener);
    }
}

fn find(client: &ServerClient, id: &str, name: &Path, cache: &Path) -> io::Result<Arc<dyn ReadAt>> {
    let name = name.to_string_lossy().replace('\\', "/");
    let kept = cache.join(&name);
    let size = match client.file_size(id, &name) {
        Ok(size) => size.ok_or(io::ErrorKind::NotFound)?,
        // Without the server, a file that is here whole is played all the same.
        Err(e) => kept.metadata().map(|m| m.len()).map_err(|_| io::Error::other(e))?,
    };
    if kept.metadata().is_ok_and(|m| m.len() == size) {
        return opened::open_at(&kept);
    }
    let (client, id) = (client.clone(), id.to_owned());
    let fetch = move |from, length| client.file_part(&id, &name, from, length);
    Ok(Arc::new(Streamed::open(kept, size, Box::new(fetch))?))
}

/// **Reads what a core reads first**, so that the game then starts without waiting: a disc's list
/// of tracks and its map, which can be at its end.
///
/// # Errors
/// It cannot be read, in words for the player.
pub fn warm(game: &Path) -> Result<(), String> {
    let _warming = WarmGuard::enter();
    let says = |e: io::Error| format!("{}: {e}", game.file_name().unwrap_or_default().display());
    let end = game.extension().unwrap_or_default().to_ascii_lowercase();
    if matches!(end.to_str(), Some("rvz" | "wia" | "gcm" | "ciso" | "gcz")) {
        // Generic byte-range warmup only (format-specific parsing stays in the core).
        read_start(game).map_err(says)?;
        if end == "rvz" || end == "wia" {
            read_tail(game).map_err(says)?;
        }
        return Ok(());
    }
    if end != "cci" && end != "xiso" {
        return match forge_disc::Disc::open(game) {
            Ok(_) => Ok(()),
            // An Xbox's image is no disc that forge knows.
            Err(_) if end == "iso" => read_start(game).map_err(says),
            // The player knows it by its name.
            Err(e) => Err(match game.parent() {
                Some(folder) => e.replace(&format!("{}/", folder.display()), ""),
                None => e,
            }),
        };
    }
    read_start(game).map_err(says)?;
    if end == "cci" {
        // The map of a CCI is from the place in its header to its end.
        let file = opened::open_at(game).map_err(says)?;
        let mut header = [0; 32];
        file.read_at(0, &mut header).map_err(says)?;
        let from = u64::from_le_bytes(header[16..24].try_into().expect("8 bytes"));
        if &header[..4] == b"CCIM" && from < file.size() && file.size() - from < 64 << 20 {
            let mut map = vec![0; (file.size() - from) as usize];
            file.read_at(from, &mut map).map_err(says)?;
        }
    }
    Ok(())
}

fn read_start(game: &Path) -> io::Result<()> {
    let file = opened::open_at(game)?;
    let mut start = vec![0; file.size().min(4 * BLOCK) as usize];
    file.read_at(0, &mut start)
}

/// Pre-warms the final bytes of a container whose trailing index table sits near EOF.
fn read_tail(game: &Path) -> io::Result<()> {
    let file = opened::open_at(game)?;
    let size = file.size();
    let len = size.min(2 * BLOCK) as usize;
    if len == 0 {
        return Ok(());
    }
    let mut tail = vec![0; len];
    file.read_at(size - len as u64, &mut tail)
}

fn with_end(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(end);
    name.into()
}

#[cfg(unix)]
fn read_exact_at(file: &File, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, offset)
}

#[cfg(unix)]
fn write_at(file: &File, offset: u64, bytes: &[u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut offset: u64, mut bytes: &mut [u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, bytes, offset)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => (offset, bytes) = (offset + n as u64, &mut bytes[n..]),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn write_at(file: &File, mut offset: u64, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, bytes, offset)?;
        (offset, bytes) = (offset + n as u64, &bytes[n..]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    fn made(size: usize) -> Vec<u8> {
        (0..size as u64).map(|n| (n.wrapping_mul(0x9e37_79b9) >> 11) as u8).collect()
    }

    struct Server {
        bytes: Vec<u8>,
        sent: AtomicU64,
        away: AtomicBool,
    }

    fn server(size: usize) -> Arc<Server> {
        Arc::new(Server { bytes: made(size), sent: 0.into(), away: false.into() })
    }

    fn open(server: &Arc<Server>, to: &Path) -> Streamed {
        let there = server.clone();
        let fetch = move |from: u64, length: u64| {
            if there.away.load(Ordering::Relaxed) {
                return Err("away".into());
            }
            there.sent.fetch_add(length, Ordering::Relaxed);
            Ok(there.bytes[from as usize..(from + length) as usize].to_vec())
        };
        Streamed::open(to.into(), server.bytes.len() as u64, Box::new(fetch)).expect("a file")
    }

    #[test]
    fn only_what_is_read_comes_and_it_comes_once() {
        let folder = tempfile::tempdir().expect("a folder");
        let size = 40 << 20;
        let server = server(size + 777);
        let to = folder.path().join("a.chd");
        let file = open(&server, &to);
        let read = |file: &Streamed, at: usize, count: usize| {
            let mut bytes = vec![0; count];
            file.read_at(at as u64, &mut bytes).expect("read");
            assert!(bytes == server.bytes[at..at + count], "{at}");
        };
        read(&file, size + 700, 77);
        read(&file, 3 * BLOCK as usize - 5, 10);
        std::thread::sleep(Duration::from_millis(50));
        let sent = server.sent.load(Ordering::Relaxed);
        assert!(sent < 8 << 20, "{sent} bytes for two small reads");
        assert!(file.read_at(size as u64, &mut [0; 778]).is_err());
        drop(file);
        assert!(!to.exists(), "it is not whole");

        // The next time, what came is there without the server.
        server.away.store(true, Ordering::Relaxed);
        let file = open(&server, &to);
        read(&file, size + 700, 77);
        read(&file, 3 * BLOCK as usize - 5, 10);
        server.away.store(false, Ordering::Relaxed);
        let mut at = 0;
        while at < server.bytes.len() {
            let count = 100_000.min(server.bytes.len() - at);
            read(&file, at, count);
            at += count;
        }
        assert_eq!(server.sent.load(Ordering::Relaxed), server.bytes.len() as u64);
        drop(file);
        assert!(std::fs::read(&to).expect("a whole file") == server.bytes);
        assert_eq!(std::fs::read_dir(folder.path()).expect("a folder").count(), 1);
    }

    #[test]
    fn a_read_waits_for_a_server_that_is_away_for_a_while() {
        let folder = tempfile::tempdir().expect("a folder");
        let server = server(3 << 20);
        server.away.store(true, Ordering::Relaxed);
        let file = open(&server, &folder.path().join("a.chd"));
        std::thread::scope(|scope| {
            let reads = scope.spawn(|| {
                let mut bytes = [0; 64];
                file.read_at(1 << 20, &mut bytes).map(|()| bytes)
            });
            std::thread::sleep(Duration::from_millis(300));
            assert!(!reads.is_finished());
            server.away.store(false, Ordering::Relaxed);
            let bytes = reads.join().expect("a thread").expect("read");
            assert_eq!(bytes[..], server.bytes[1 << 20..(1 << 20) + 64]);
        });
    }

    #[test]
    fn many_threads_read_the_right_bytes() {
        let folder = tempfile::tempdir().expect("a folder");
        let server = server(12 << 20);
        let file = open(&server, &folder.path().join("a.chd"));
        std::thread::scope(|scope| {
            for seed in 1..=6u64 {
                let (file, server) = (&file, &server);
                scope.spawn(move || {
                    let mut at = seed * 7919;
                    for _ in 0..300 {
                        at = at.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(seed);
                        let from = (at % ((12 << 20) - 5000)) as usize;
                        let mut bytes = [0; 5000];
                        file.read_at(from as u64, &mut bytes).expect("read");
                        assert!(bytes[..] == server.bytes[from..from + 5000]);
                    }
                });
            }
        });
    }

    #[test]
    fn warm_streams_gamecube_containers_without_full_download() {
        let folder = tempfile::tempdir().expect("a folder");
        // Generic 40 MiB backing image: warm() pre-fetches only start (+ tail for .rvz/.wia)
        // via byte-range ReadAt without parsing container internals or downloading the full file.
        let size = 40 << 20;
        let server = server(size);
        let cached = folder.path().join("game.rvz");
        let streamed = Arc::new(open(&server, &cached));
        let root = folder.path().join("virtual-rvz");
        let vpath = root.join("game.rvz");
        let target = vpath.clone();
        let opener: SourceOpener = Arc::new(move |p| {
            if p == target {
                Ok(streamed.clone() as Arc<dyn ReadAt>)
            } else {
                Err(io::ErrorKind::NotFound.into())
            }
        });
        opened::provide_sources(&root, opener.clone());
        warm(&vpath).expect("warm RVZ");
        opened::withdraw_sources(&root, &opener);

        let sent = server.sent.load(Ordering::Relaxed);
        assert!(sent >= 6 * BLOCK, "warm should pre-fetch start and tail blocks, got {sent}");
        assert!(
            sent < 16 << 20,
            "warm fetched {sent} / {size} bytes (should not download whole file)"
        );
    }

    #[test]
    fn buffering_indicator_debounces_short_waits_and_surfaces_stalls() {
        let tracker = WaitTracker::new();
        assert!(!tracker.is_buffering());
        assert!(tracker.next_check().is_none());
        {
            let _short = tracker.enter_wait_ref();
            assert!(!tracker.is_buffering(), "sub-threshold read must not flash buffering");
            assert!(tracker.next_check().is_some(), "active wait should schedule threshold check");
        }
        assert!(!tracker.is_buffering(), "fast read must not trigger hold window");
        assert!(tracker.next_check().is_none(), "idle tracker must schedule zero wakeups");

        {
            let _stall = tracker.enter_wait_ref();
            std::thread::sleep(Duration::from_millis(BUFFER_SHOW_DELAY_MS + 30));
            assert!(tracker.is_buffering(), "stall past threshold must activate buffering");
        }
        assert!(tracker.is_buffering(), "qualifying stall should hold briefly to prevent flicker");
        tracker.reset();
        assert!(!tracker.is_buffering());
    }
}
