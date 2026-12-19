//! Cached byte-range reader for streaming large disc images (ISO/BIN/CHD) over HTTP `Range`
//! requests (`206 Partial Content`) without downloading multi-GB files up front.
//!
//! Splits the backing file into fixed-size chunks (default `256 KiB`), keeps hot chunks in a
//! bounded LRU cache, and optionally coalesces sequential read-ahead requests. Implements
//! [`std::io::Read`] and [`std::io::Seek`] so disc parsers and emulators can treat a remote
//! `emuserver` image like a local file.
#![allow(missing_docs)]

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Seek, SeekFrom};

/// Default chunk size (`256 KiB`), balancing HTTP round-trips against random-seek latency.
pub const DEFAULT_BLOCK_SIZE: usize = 256 * 1024;
/// Default maximum cached chunks (`64 * 256 KiB = 16 MiB` RAM).
pub const DEFAULT_MAX_BLOCKS: usize = 64;

/// Backing byte source supporting arbitrary slice fetches.
pub trait RangeSource {
    /// Total length of the remote resource in bytes.
    fn total_len(&self) -> u64;
    /// Reads up to `len` bytes starting at `offset`.
    /// May return fewer bytes only when hitting EOF.
    fn read_range(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>>;
}

/// Statistics describing cache efficiency for diagnostics and benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RangeStats {
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub bytes_fetched: u64,
    pub evictions: u64,
    pub cached_blocks: usize,
}

/// Fixed-block LRU cache implementing `Read + Seek` over any [`RangeSource`].
pub struct RangeReader<S: RangeSource> {
    source: S,
    block_size: usize,
    max_blocks: usize,
    read_ahead: usize,
    pos: u64,
    blocks: HashMap<u64, Vec<u8>>,
    /// LRU order: front = oldest (evict first), back = most recently used.
    order: VecDeque<u64>,
    last_miss_block: Option<u64>,
    stats: RangeStats,
}

impl<S: RangeSource> RangeReader<S> {
    /// Creates a reader with `256 KiB` blocks and a `16 MiB` LRU budget.
    pub fn new(source: S) -> Self {
        Self::with_config(source, DEFAULT_BLOCK_SIZE, DEFAULT_MAX_BLOCKS, 1)
    }

    /// Creates a reader with explicit block size, LRU block limit, and sequential read-ahead
    /// block count (fetched in a single coalesced range request when sequential reads occur).
    pub fn with_config(source: S, block_size: usize, max_blocks: usize, read_ahead: usize) -> Self {
        assert!(block_size > 0, "block_size must be non-zero");
        assert!(max_blocks > 0, "max_blocks must be non-zero");
        Self {
            source,
            block_size,
            max_blocks,
            read_ahead,
            pos: 0,
            blocks: HashMap::with_capacity(max_blocks.min(256)),
            order: VecDeque::with_capacity(max_blocks.min(256)),
            last_miss_block: None,
            stats: RangeStats::default(),
        }
    }

    /// Total length of the underlying file in bytes.
    pub fn total_len(&self) -> u64 {
        self.source.total_len()
    }

    /// Returns cumulative hit/miss/fetch/eviction statistics.
    pub fn stats(&self) -> RangeStats {
        let mut s = self.stats;
        s.cached_blocks = self.blocks.len();
        s
    }

    /// Drops all cached chunks (e.g. after switching games or releasing memory).
    pub fn clear_cache(&mut self) {
        self.blocks.clear();
        self.order.clear();
        self.last_miss_block = None;
    }

    fn touch_lru(&mut self, block_idx: u64) {
        if let Some(pos) = self.order.iter().position(|&b| b == block_idx) {
            self.order.remove(pos);
        }
        self.order.push_back(block_idx);
    }

    fn insert_block(&mut self, block_idx: u64, data: Vec<u8>) {
        if self.blocks.contains_key(&block_idx) {
            self.blocks.insert(block_idx, data);
            self.touch_lru(block_idx);
            return;
        }
        while self.blocks.len() >= self.max_blocks {
            if let Some(evict) = self.order.pop_front() {
                self.blocks.remove(&evict);
                self.stats.evictions += 1;
            } else {
                break;
            }
        }
        self.blocks.insert(block_idx, data);
        self.order.push_back(block_idx);
    }

    fn ensure_block(&mut self, block_idx: u64) -> io::Result<()> {
        if self.blocks.contains_key(&block_idx) {
            self.stats.cache_hits += 1;
            self.touch_lru(block_idx);
            return Ok(());
        }
        self.stats.cache_misses += 1;

        let total = self.source.total_len();
        let bs = self.block_size as u64;
        let start = block_idx.saturating_mul(bs);
        if start >= total {
            return Ok(());
        }

        // Coalesce sequential read-ahead into a single HTTP Range fetch when access is advancing.
        let sequential = self.last_miss_block == block_idx.checked_sub(1);
        let mut fetch_blocks = 1usize;
        if sequential && self.read_ahead > 0 {
            for ahead in 1..=self.read_ahead {
                let next_idx = block_idx + ahead as u64;
                if next_idx.saturating_mul(bs) >= total || self.blocks.contains_key(&next_idx) {
                    break;
                }
                fetch_blocks += 1;
            }
        }
        self.last_miss_block = Some(block_idx + (fetch_blocks as u64 - 1));

        let max_len = (fetch_blocks as u64).saturating_mul(bs);
        let want = max_len.min(total - start);
        let fetched = self.source.read_range(start, want)?;
        self.stats.bytes_fetched += fetched.len() as u64;

        let mut off = 0usize;
        let mut idx = block_idx;
        while off < fetched.len() {
            let end = (off + self.block_size).min(fetched.len());
            self.insert_block(idx, fetched[off..end].to_vec());
            off = end;
            idx += 1;
        }
        Ok(())
    }
}

impl<S: RangeSource> Read for RangeReader<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let total = self.source.total_len();
        if buf.is_empty() || self.pos >= total {
            return Ok(0);
        }
        let bs = self.block_size as u64;
        let block_idx = self.pos / bs;
        let in_block = (self.pos % bs) as usize;
        self.ensure_block(block_idx)?;
        let Some(data) = self.blocks.get(&block_idx) else {
            return Ok(0);
        };
        if in_block >= data.len() {
            return Ok(0);
        }
        let n = buf.len().min(data.len() - in_block);
        buf[..n].copy_from_slice(&data[in_block..in_block + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl<S: RangeSource> Seek for RangeReader<S> {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let total = self.source.total_len() as i128;
        let next: i128 = match style {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => total + d as i128,
        };
        if next < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start of file"));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

/// Native HTTP `Range` (`206`) backing source using [`crate::server_client::ServerClient`].
#[cfg(not(target_family = "wasm"))]
pub struct HttpRangeSource {
    client: crate::server_client::ServerClient,
    game_id: String,
    total_len: u64,
}

#[cfg(not(target_family = "wasm"))]
impl HttpRangeSource {
    /// Creates a range source pointing at an indexed game ROM/disc on `emuserver`.
    pub fn new(
        client: crate::server_client::ServerClient,
        game_id: impl Into<String>,
        total_len: u64,
    ) -> Self {
        Self { client, game_id: game_id.into(), total_len }
    }
}

#[cfg(not(target_family = "wasm"))]
impl RangeSource for HttpRangeSource {
    fn total_len(&self) -> u64 {
        self.total_len
    }

    fn read_range(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.client
            .fetch_rom_range(&self.game_id, offset, len)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemSource {
        data: Vec<u8>,
        calls: Vec<(u64, u64)>,
    }

    impl RangeSource for MemSource {
        fn total_len(&self) -> u64 {
            self.data.len() as u64
        }

        fn read_range(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
            self.calls.push((offset, len));
            let start = (offset as usize).min(self.data.len());
            let end = start.saturating_add(len as usize).min(self.data.len());
            Ok(self.data[start..end].to_vec())
        }
    }

    #[test]
    fn sequential_read_coalesces_and_matches_backing_bytes() {
        let data: Vec<u8> = (0..(10 * 1024 + 37)).map(|i| ((i * 73 + 11) & 0xff) as u8).collect();
        let src = MemSource { data: data.clone(), calls: Vec::new() };
        let mut reader = RangeReader::with_config(src, 1024, 4, 2);

        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, data);

        let stats = reader.stats();
        // With block_size=1024 and read_ahead=2, sequential misses fetch 3 blocks in one call.
        assert!(
            reader.source.calls.len() < 8,
            "expected coalescing, got {:?}",
            reader.source.calls
        );
        assert!(stats.evictions > 0, "expected LRU eviction with max_blocks=4");
        assert_eq!(stats.cached_blocks, 4);
        assert_eq!(stats.bytes_fetched, data.len() as u64);
    }

    #[test]
    fn random_seeks_hit_lru_and_reject_negative_seek() {
        let data: Vec<u8> = (0..4096).map(|i| (i & 0xff) as u8).collect();
        let src = MemSource { data: data.clone(), calls: Vec::new() };
        let mut reader = RangeReader::with_config(src, 512, 2, 0);

        // Read block 0 and block 3 (cache holds [0, 3]).
        let mut b = [0u8; 16];
        reader.seek(SeekFrom::Start(10)).unwrap();
        reader.read_exact(&mut b).unwrap();
        assert_eq!(&b, &data[10..26]);

        reader.seek(SeekFrom::Start(3 * 512 + 4)).unwrap();
        reader.read_exact(&mut b).unwrap();
        assert_eq!(&b, &data[3 * 512 + 4..3 * 512 + 20]);

        // Re-reading block 0 should be a cache hit and promote block 0 ahead of block 3.
        let misses_before = reader.stats().cache_misses;
        reader.seek(SeekFrom::Start(10)).unwrap();
        reader.read_exact(&mut b).unwrap();
        assert_eq!(reader.stats().cache_misses, misses_before);

        // Negative seek returns InvalidInput.
        assert_eq!(
            reader.seek(SeekFrom::Current(-1000)).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        // Seek from end works cleanly.
        assert_eq!(reader.seek(SeekFrom::End(-4)).unwrap(), data.len() as u64 - 4);
        let mut tail = [0u8; 4];
        reader.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, &data[data.len() - 4..]);
    }
}
