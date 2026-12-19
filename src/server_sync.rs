//! Native background sync helper connecting [`crate::front::Front`] to a paired `emuserver`
//! instance via [`crate::server_client::ServerClient`] and managing the local disk cache under
//! `<data_dir>/server_cache/<server_id>/{cores,roms,art}`.
#![allow(missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use crate::identify::Identity;
use crate::library::Entry;
use crate::server_client::{RemoteCore, RemoteGame, ServerClient};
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

/// Snapshot fetched off the main UI thread when connecting to or refreshing an `emuserver`.
#[derive(Clone, Debug)]
pub struct ServerSyncSnapshot {
    pub server_id: String,
    pub server_name: String,
    pub info: ServerInfo,
    pub cores: Vec<RemoteCore>,
    pub games: Vec<RemoteGame>,
    pub settings_text: Option<String>,
    pub hotkeys_text: Option<String>,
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
    let out: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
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
                bytes += meta.len();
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
    std::fs::rename(&tmp, &dest).map_err(|e| format!("rename art cache {}: {e}", dest.display()))?;
    Ok(dest)
}

/// Ensures a game ROM is cached under `<data_dir>/server_cache/<server_id>/roms/`
/// using versioned filename `<id>-<size>-<modified>-<filename>` so repeat launches skip download.
pub fn ensure_cached_rom(
    client: &ServerClient,
    data_dir: &Path,
    server_id: &str,
    game: &RemoteGame,
) -> Result<PathBuf, String> {
    let safe_file: String = game
        .filename
        .chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    let name = format!("{}-{}-{}-{}", sanitize_id(&game.id), game.size, game.modified, safe_file);
    let dest = cache_root(data_dir, Some(server_id)).join("roms").join(name);
    if dest.is_file()
        && dest.metadata().is_ok_and(|m| m.len() == game.size)
    {
        return Ok(dest);
    }
    client.download_rom(&game.id, &dest)?;
    Ok(dest)
}

/// Clears cached cores, ROMs, and artwork for one server (or all servers when `None`).
pub fn clear_disk_cache(data_dir: &Path, server_id: Option<&str>) -> Result<(), String> {
    let root = cache_root(data_dir, server_id);
    if !root.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&root).map_err(|e| format!("clear cache {}: {e}", root.display()))
}

/// Applies local disk cache stats onto a [`ServerInfo`] struct.
pub fn apply_cache_stats(info: &mut ServerInfo, stats: DiskCacheStats) {
    info.cache_entries = stats.entries;
    info.cache_bytes = stats.bytes;
    info.cache_cores_bytes = stats.cores_bytes;
    info.cache_roms_bytes = stats.roms_bytes;
    info.cache_art_bytes = stats.art_bytes;
}

/// Converts remote `emuserver` game entries into [`Entry`] rows displayed directly by `Home`.
pub fn to_entries(games: &[RemoteGame]) -> Vec<Entry> {
    let mut entries = Vec::with_capacity(games.len());
    for g in games {
        let Some(sys_idx) = crate::system(&g.system) else {
            continue;
        };
        let virtual_path = format!("/server/{}/{}", g.id, g.filename);
        let mut label = g.title.clone();
        if !g.tags.is_empty() {
            label.push(' ');
            label.push_str(&g.tags);
        }
        entries.push(Entry {
            system: sys_idx,
            path: PathBuf::from(virtual_path),
            size: g.size,
            modified: g.modified,
            identity: Some(Identity {
                id: g.id.clone(),
                label: Some(label),
                ..Identity::default()
            }),
            failed: None,
            title: None,
            plays: g.plays,
            played: g.played,
        });
    }
    entries
}

/// Spawns a non-blocking sync thread pulling server info, cores, games, settings, and hotkeys.
pub fn spawn_sync(
    data_dir: PathBuf,
    server_id: String,
    server_name: String,
    url: String,
    key: String,
) -> Receiver<Result<ServerSyncSnapshot, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let client = ServerClient::new(&url, &key);
        let result = (|| {
            let mut info = client.server_info()?;
            let cores = client.list_cores()?;
            let games = client.list_games()?;
            let settings_text = client.get_settings().ok().filter(|s| !s.trim().is_empty());
            let hotkeys_text = client.get_hotkeys().ok().filter(|s| !s.trim().is_empty());
            apply_cache_stats(&mut info, disk_cache_stats(&data_dir, Some(&server_id)));
            Ok(ServerSyncSnapshot {
                server_id,
                server_name,
                info,
                cores,
                games,
                settings_text,
                hotkeys_text,
            })
        })();
        let _ = tx.send(result);
    });
    rx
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
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn remote_games_convert_to_home_entries() {
        let games = vec![RemoteGame {
            id: "g42".into(),
            meta_id: "m42".into(),
            system: "gb".into(),
            emulator_id: "gbemu".into(),
            title: "Aevilia".into(),
            tags: "(World)".into(),
            filename: "Aevilia.gb".into(),
            size: 65536,
            modified: 12345,
            has_core: true,
            rom_url: "/api/games/g42/rom".into(),
            description: None,
            year: None,
            developer: None,
            genre: None,
            box_art: None,
            hero: None,
            logo: None,
            plays: 3,
            played: Some(999),
        }];
        let entries = to_entries(&games);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, PathBuf::from("/server/g42/Aevilia.gb"));
        assert_eq!(entries[0].plays, 3);
        assert_eq!(entries[0].played, Some(999));
        assert_eq!(entries[0].identity.as_ref().unwrap().id, "g42");
    }

    #[test]
    fn ensure_cached_art_hits_disk_on_second_call_and_rejects_traversal() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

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
