//! Native background sync helper connecting [`crate::front::Front`] to a paired `emuserver`
//! instance via [`crate::server_client::ServerClient`] and managing the local disk cache under
//! `<data_dir>/server_cache/<server_id>/{cores,roms,art}`.
#![allow(missing_docs)]

use std::path::{Path, PathBuf};

use crate::library::Entry;
use crate::remote::RemoteGame;
use crate::server_client::ServerClient;
use crate::settings::ServerProfile;
use crate::setup::ServerInfo;

/// Per-bucket byte and file count totals for the native disk cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskCacheStats {
    pub entries: usize,
    pub bytes: u64,
    pub cores_bytes: u64,
    pub roms_bytes: u64,
    pub art_bytes: u64,
}

/// What a server was found to have. See [`sync`].
#[derive(Clone, Debug)]
pub struct ServerSyncSnapshot {
    /// The server's id in the settings.
    pub server_id: String,
    /// What its settings page shows.
    pub info: ServerInfo,
    /// Its games.
    pub games: Vec<RemoteGame>,
    /// Whether it streams games, and for which emulators (empty: every one it has).
    pub streams: Option<(bool, Vec<String>)>,
    /// Whether the server currently advertises WebTransport (UDP) streaming.
    pub webtransport: bool,
}

/// Returns `<data_dir>/server_cache/<server_id>` (creating nothing on read).
pub fn cache_root(data_dir: &Path, server_id: Option<&str>) -> PathBuf {
    let base = data_dir.join("server_cache");
    match server_id {
        Some(id) if !id.is_empty() => base.join(sanitize_id(id)),
        _ => base,
    }
}

fn sanitize_id(raw: &str) -> String {
    let out: String =
        raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    if out.is_empty() { "default".into() } else { out }
}

fn dir_stats(dir: &Path) -> (usize, u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut entries = 0usize;
    let mut bytes = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                entries += 1;
                bytes += on_disk(&meta);
            } else if meta.is_dir() {
                let (e, b) = dir_stats(&p);
                entries += e;
                bytes += b;
            }
        }
    }
    (entries, bytes)
}

/// Computes file counts and byte totals across `cores`, `roms`, and `art` cache buckets.
pub fn disk_cache_stats(data_dir: &Path, server_id: Option<&str>) -> DiskCacheStats {
    let root = cache_root(data_dir, server_id);
    if !root.exists() {
        return DiskCacheStats::default();
    }
    let (ce, cb) = dir_stats(&root.join("cores"));
    let (re, rb) = dir_stats(&root.join("roms"));
    let (ae, ab) = dir_stats(&root.join("art"));
    // If querying the aggregate root across multiple servers, walk each child server dir.
    if server_id.is_none() && ce == 0 && re == 0 && ae == 0 {
        let mut total = DiskCacheStats::default();
        if let Ok(rd) = std::fs::read_dir(&root) {
            for entry in rd.flatten() {
                if entry.path().is_dir() {
                    let sub = disk_cache_stats(data_dir, entry.file_name().to_str());
                    total.entries += sub.entries;
                    total.bytes += sub.bytes;
                    total.cores_bytes += sub.cores_bytes;
                    total.roms_bytes += sub.roms_bytes;
                    total.art_bytes += sub.art_bytes;
                }
            }
        }
        return total;
    }
    DiskCacheStats {
        entries: ce + re + ae,
        bytes: cb + rb + ab,
        cores_bytes: cb,
        roms_bytes: rb,
        art_bytes: ab,
    }
}

/// Ensures artwork for `art_key` is cached under `<data_dir>/server_cache/<server_id>/art/`
/// and returns its local path (skipping the network when already cached).
pub fn ensure_cached_art(
    client: &ServerClient,
    data_dir: &Path,
    server_id: &str,
    art_key: &str,
) -> Result<PathBuf, String> {
    if art_key.contains("..") || art_key.starts_with('/') {
        return Err(format!("invalid art key: {art_key}"));
    }
    let clean_name = art_key.replace(['/', '\\'], "_");
    let dest = cache_root(data_dir, Some(server_id)).join("art").join(clean_name);
    if dest.is_file() {
        return Ok(dest);
    }
    let bytes = client.fetch_art(art_key)?;
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = dest.with_extension("part");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("write art cache {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &dest)
        .map_err(|e| format!("rename art cache {}: {e}", dest.display()))?;
    Ok(dest)
}

/// The place of a server's game in the cache. Its file keeps its name, as some cores know a game
/// by it, and a file that changed on the server is another one.
pub fn cached_rom(data_dir: &Path, server_id: &str, game: &RemoteGame) -> PathBuf {
    let file = game.file.replace(['/', '\\'], "_");
    let folder = format!("{}-{}-{}", sanitize_id(&game.id), game.size, game.modified);
    cache_root(data_dir, Some(server_id)).join("roms").join(folder).join(file)
}

/// A server's game on this computer: from the cache, or downloaded into it now. `told` hears how
/// many bytes are there, and stops it with `false`.
pub fn ensure_cached_rom(
    client: &ServerClient,
    data_dir: &Path,
    server_id: &str,
    game: &RemoteGame,
    told: &mut dyn FnMut(u64) -> bool,
) -> Result<PathBuf, String> {
    let dest = cached_rom(data_dir, server_id, game);
    if !dest.metadata().is_ok_and(|m| m.len() == game.size) {
        client.download_rom_told(&game.id, &dest, told)?;
    }
    Ok(dest)
}

/// Puts the sets that an arcade set can need beside it ([`crate::remote::sets_beside`]), under
/// their own names.
pub fn ensure_beside(
    client: &ServerClient,
    here: &Path,
    sets: &[RemoteGame],
    told: &mut dyn FnMut(u64) -> bool,
) -> Result<(), String> {
    for set in sets {
        let dest = here.with_file_name(set.file.replace(['/', '\\'], "_"));
        if !dest.metadata().is_ok_and(|m| m.len() == set.size) {
            client.download_rom_told(&set.id, &dest, told)?;
        }
    }
    Ok(())
}

/// The most that games of servers take on the disk, in bytes.
pub const MOST_CACHED: u64 = 64 << 30;

/// Makes room in the cache: the games that were not played for longest go first, until what is left
/// is no more than [`MOST_CACHED`]. The one in `keep` stays.
pub fn make_room(data_dir: &Path, keep: &Path) {
    trim(&cache_root(data_dir, None), keep, MOST_CACHED);
}

fn trim(root: &Path, keep: &Path, most: u64) {
    let folders =
        |of: &Path| std::fs::read_dir(of).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut games: Vec<(std::time::SystemTime, u64, PathBuf)> = folders(root)
        .flat_map(|server| folders(&server.join("roms")).collect::<Vec<_>>())
        .filter(|game| game.is_dir())
        .map(|game| {
            let files: Vec<std::fs::Metadata> =
                folders(&game).filter_map(|file| file.metadata().ok()).collect();
            let used = files.iter().map(on_disk).sum();
            let last = files.iter().flat_map(|m| [m.accessed(), m.modified()]).flatten();
            (last.max().unwrap_or(std::time::UNIX_EPOCH), used, game)
        })
        .collect();
    games.sort();
    let mut all: u64 = games.iter().map(|(_, used, _)| used).sum();
    for (_, used, game) in games {
        if all <= most {
            return;
        }
        if game != keep && std::fs::remove_dir_all(&game).is_ok() {
            log::info!(target: "server", "{} made room", game.display());
            all -= used;
        }
    }
}

/// What a file takes: one that did not come whole is as long as the whole one, with holes in it.
fn on_disk(file: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        file.len().min(std::os::unix::fs::MetadataExt::blocks(file) * 512)
    }
    #[cfg(not(unix))]
    {
        file.len()
    }
}

/// Clears cached cores, ROMs, and artwork for one server (or all servers when `None`).
pub fn clear_disk_cache(data_dir: &Path, server_id: Option<&str>) -> Result<(), String> {
    let root = cache_root(data_dir, server_id);
    if !root.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&root).map_err(|e| format!("clear cache {}: {e}", root.display()))?;
    if server_id.is_some() {
        let base = cache_root(data_dir, None);
        if std::fs::read_dir(&base).is_ok_and(|mut rd| rd.next().is_none()) {
            let _ = std::fs::remove_dir(&base);
        }
    }
    Ok(())
}

/// Removes cached server directories under `<data_dir>/server_cache/` whose server IDs are no
/// longer present in `keep_server_ids`, returning total freed bytes.
pub fn prune_orphan_caches(data_dir: &Path, keep_server_ids: &[&str]) -> u64 {
    let base = cache_root(data_dir, None);
    let Ok(rd) = std::fs::read_dir(&base) else {
        return 0;
    };
    let keep: std::collections::HashSet<String> =
        keep_server_ids.iter().map(|id| sanitize_id(id)).collect();
    let mut freed = 0u64;
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if keep.contains(name) {
            continue;
        }
        let (_, bytes) = dir_stats(&path);
        if std::fs::remove_dir_all(&path).is_ok() {
            freed += bytes;
        }
    }
    if std::fs::read_dir(&base).is_ok_and(|mut d| d.next().is_none()) {
        let _ = std::fs::remove_dir(&base);
    }
    freed
}

/// Applies local disk cache stats onto a [`ServerInfo`] struct.
pub fn apply_cache_stats(info: &mut ServerInfo, stats: DiskCacheStats) {
    info.cache_entries = stats.entries;
    info.cache_bytes = stats.bytes;
    info.cache_cores_bytes = stats.cores_bytes;
    info.cache_roms_bytes = stats.roms_bytes;
    info.cache_art_bytes = stats.art_bytes;
}

/// A server's games as entries that `Home` shows.
pub fn to_entries(games: &[RemoteGame]) -> Vec<Entry> {
    games.iter().filter_map(RemoteGame::entry).collect()
}

/// Why a server was not reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Nobody vouches for its certificate, and the player did not accept it yet.
    Certificate {
        /// Its SHA-256.
        sha256: String,
        /// The server's address.
        url: String,
        /// The key that it is for.
        key: String,
        /// Whether another one was accepted before.
        changed: bool,
    },
    /// Anything else.
    Other(String),
}

impl From<String> for Failed {
    fn from(e: String) -> Self {
        Self::Other(e)
    }
}

impl Failed {
    fn of(client: &ServerClient, url: &str, key: &str, error: String) -> Self {
        let Some(sha256) = client.unknown_certificate() else { return Self::Other(error) };
        let (url, accepted) = crate::server_tls::split(url);
        Self::Certificate {
            sha256,
            url: url.to_owned(),
            key: key.to_owned(),
            changed: accepted.is_some(),
        }
    }
}

/// The server's library, and what its settings page shows.
pub fn sync(data_dir: &Path, server: &ServerProfile) -> Result<ServerSyncSnapshot, Failed> {
    let client = ServerClient::new(&server.url, &server.key);
    let mut info =
        (client.server_info()).map_err(|e| Failed::of(&client, &server.url, &server.key, e))?;
    let games = client.list_games()?;
    apply_cache_stats(&mut info, disk_cache_stats(data_dir, None));
    let (streams, webtransport) = match client.stream_capabilities().ok() {
        Some((avail, cores, wt)) => (Some((avail, cores)), wt),
        None => (None, false),
    };
    Ok(ServerSyncSnapshot { server_id: server.id.clone(), info, games, streams, webtransport })
}

/// The server that a pairing text is for, once it took the key. Its id is still to be given.
pub fn pair(text: &str) -> Result<ServerProfile, Failed> {
    let (client, spec) = ServerClient::from_pairing(text)?;
    let me = client.me().map_err(|e| Failed::of(&client, &spec.url, &spec.key, e))?;
    if !me.authenticated {
        let msg = me
            .message
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| "The server did not accept this server key".into());
        return Err(Failed::Other(msg));
    }
    let name = crate::server_tls::split(&spec.url)
        .0
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_owned();
    Ok(ServerProfile {
        id: String::new(),
        name,
        url: spec.url,
        profile: me.user.unwrap_or_else(|| "Player".into()),
        key: spec.key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn disk_cache_stats_and_clear_handle_buckets_and_aggregate_root() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let tmp = std::env::temp_dir().join(format!("ef-cache-{}-{nanos}", std::process::id()));
        let s1 = cache_root(&tmp, Some("home-nas"));
        std::fs::create_dir_all(s1.join("cores")).unwrap();
        std::fs::create_dir_all(s1.join("roms")).unwrap();
        std::fs::create_dir_all(s1.join("art")).unwrap();
        std::fs::write(s1.join("cores/nesemu.wasm"), vec![0u8; 100]).unwrap();
        std::fs::write(s1.join("roms/game.nes"), vec![1u8; 250]).unwrap();
        std::fs::write(s1.join("art/box.webp"), vec![2u8; 50]).unwrap();

        let st = disk_cache_stats(&tmp, Some("home-nas"));
        assert_eq!(st.entries, 3);
        assert_eq!(st.bytes, 400);
        assert_eq!(st.cores_bytes, 100);
        assert_eq!(st.roms_bytes, 250);
        assert_eq!(st.art_bytes, 50);

        let agg = disk_cache_stats(&tmp, None);
        assert_eq!(agg, st);

        clear_disk_cache(&tmp, Some("home-nas")).unwrap();
        assert_eq!(disk_cache_stats(&tmp, Some("home-nas")), DiskCacheStats::default());
        assert!(!cache_root(&tmp, None).exists(), "empty server_cache dir is removed");

        // Orphaned server cache dirs are pruned while saved servers remain intact.
        let kept = cache_root(&tmp, Some("keep-srv")).join("roms");
        let orphan = cache_root(&tmp, Some("removed-srv")).join("roms");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::write(kept.join("a.bin"), vec![1u8; 64]).unwrap();
        std::fs::write(orphan.join("b.bin"), vec![2u8; 128]).unwrap();
        let freed = prune_orphan_caches(&tmp, &["keep-srv"]);
        assert_eq!(freed, 128);
        assert!(cache_root(&tmp, Some("keep-srv")).exists());
        assert!(!cache_root(&tmp, Some("removed-srv")).exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_games_that_were_not_played_for_longest_make_room() {
        let data = tempfile::tempdir().expect("a folder");
        let root = cache_root(data.path(), None);
        let game = |server: &str, name: &str| root.join(server).join("roms").join(name);
        for (server, name) in [("a", "old"), ("b", "middle"), ("a", "new")] {
            let folder = game(server, name);
            std::fs::create_dir_all(&folder).expect("a folder");
            std::fs::write(folder.join("disc.chd"), vec![7; 100_000]).expect("a file");
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        trim(&root, Path::new(""), 1 << 20);
        assert!(game("a", "old").exists());
        trim(&root, &game("b", "middle"), 150_000);
        let left = [("a", "old"), ("b", "middle"), ("a", "new")].map(|(s, n)| game(s, n).exists());
        assert_eq!(left, [false, true, false], "the one that is played stays");
    }

    #[test]
    fn ensure_cached_art_hits_disk_on_second_call_and_rejects_traversal() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf);
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nWEBP";
            sock.write_all(resp.as_bytes()).unwrap();
        });

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let tmp = std::env::temp_dir().join(format!("ef-artcache-{}-{nanos}", std::process::id()));
        let client = ServerClient::new(&format!("http://{addr}"), "efk_test");

        assert!(ensure_cached_art(&client, &tmp, "srv1", "../etc/passwd").is_err());
        let p1 = ensure_cached_art(&client, &tmp, "srv1", "box1.webp").unwrap();
        let p2 = ensure_cached_art(&client, &tmp, "srv1", "box1.webp").unwrap();
        assert_eq!(p1, p2);
        assert_eq!(std::fs::read(&p1).unwrap(), b"WEBP");
        handle.join().unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
