//! Decompressed chunks kept by the index they were read through, so files that share a chunk cost one decompression.

use super::bundle::Bundle;
use lru::LruCache;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most bytes of chunks held at once.
const MOST_BYTES: usize = 128 << 20;
/// The most bundle headers held; one is a few kilobytes at most.
const MOST_HEADERS: usize = 1024;

struct Held {
    headers: LruCache<u32, Arc<Bundle>>,
    chunks: LruCache<(u32, usize), Arc<Vec<u8>>>,
    bytes: usize,
}

/// Shared by every reader of one index; a clone of the index starts with none.
pub struct ChunkCache(Mutex<Held>);

impl Default for ChunkCache {
    fn default() -> Self {
        let headers = LruCache::new(std::num::NonZeroUsize::new(MOST_HEADERS).expect("not zero"));
        Self(Mutex::new(Held { headers, chunks: LruCache::unbounded(), bytes: 0 }))
    }
}

impl Clone for ChunkCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ChunkCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChunkCache({} bytes)", self.held().bytes)
    }
}

impl ChunkCache {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn header(&self, bundle: u32) -> Option<Arc<Bundle>> {
        self.held().headers.get(&bundle).cloned()
    }

    pub fn keep_header(&self, bundle: u32, header: Arc<Bundle>) {
        self.held().headers.put(bundle, header);
    }

    /// The chunks asked for in order, `None` where one is not held.
    pub fn chunks(&self, bundle: u32, wanted: RangeInclusive<usize>) -> Vec<Option<Arc<Vec<u8>>>> {
        let mut held = self.held();
        wanted.map(|chunk| held.chunks.get(&(bundle, chunk)).cloned()).collect()
    }

    /// Holds a chunk, letting go of the ones used longest ago when there are too many.
    pub fn keep_chunk(&self, bundle: u32, chunk: usize, data: Arc<Vec<u8>>) {
        let mut held = self.held();
        held.bytes += data.len();
        if let Some(before) = held.chunks.put((bundle, chunk), data) {
            held.bytes -= before.len();
        }
        while held.bytes > MOST_BYTES {
            let Some((_, oldest)) = held.chunks.pop_lru() else { break };
            held.bytes -= oldest.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chunks_used_longest_ago_go_first() {
        let cache = ChunkCache::default();
        let size = MOST_BYTES / 4;
        let held = |bundle| cache.chunks(bundle, 0..=0)[0].is_some();
        (0..4).for_each(|bundle| cache.keep_chunk(bundle, 0, Arc::new(vec![0; size])));
        cache.keep_chunk(3, 0, Arc::new(vec![0; size]));
        assert!(held(0), "a chunk kept twice counts once");
        cache.keep_chunk(4, 0, Arc::new(vec![0; size]));
        assert_eq!((0..5).map(held).collect::<Vec<_>>(), [true, false, true, true, true]);
        assert!(cache.held().bytes <= MOST_BYTES);
    }
}
