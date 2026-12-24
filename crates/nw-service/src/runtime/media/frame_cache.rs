//! Byte-budgeted LRU frame cache for decoded timeline preview frames.
use nw_domain::{
    preview::{FrameOrigin, TimelineObservation},
    projects::Revision,
    scopes::SignalStatistics,
    time::Rational,
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};

pub(in crate::runtime) const DEFAULT_FRAME_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::runtime) struct FrameCacheKey {
    pub project_id: String,
    pub sequence_id: String,
    pub revision: u64,
    pub at_num: i64,
    pub at_den: i64,
    pub output_kind: u8,
}

impl FrameCacheKey {
    pub(in crate::runtime) fn new(
        project_id: &str,
        sequence_id: &str,
        revision: Revision,
        at: Rational,
        output_kind: u8,
    ) -> Self {
        Self {
            project_id: project_id.to_owned(),
            sequence_id: sequence_id.to_owned(),
            revision: revision.0,
            at_num: at.numerator(),
            at_den: at.denominator(),
            output_kind,
        }
    }
}

#[derive(Clone)]
pub(in crate::runtime) struct CachedSourceGuard {
    pub asset_id: String,
    pub stream_index: u32,
    pub record_hash: String,
}

pub(in crate::runtime) struct CachedEncodedTimeline {
    pub component_sha256: String,
    pub graph_sha256: String,
    pub observation: TimelineObservation,
    pub monitor_rgba_sha256: Option<String>,
    pub statistics: Option<SignalStatistics>,
}

impl Clone for CachedEncodedTimeline {
    fn clone(&self) -> Self {
        Self {
            component_sha256: self.component_sha256.clone(),
            graph_sha256: self.graph_sha256.clone(),
            observation: TimelineObservation {
                interval: self.observation.interval,
                origin: self.observation.origin.clone(),
                original_source_pts: self.observation.original_source_pts,
                mapped_source_pts: self.observation.mapped_source_pts,
            },
            monitor_rgba_sha256: self.monitor_rgba_sha256.clone(),
            statistics: self.statistics,
        }
    }
}

#[derive(Clone)]
pub(in crate::runtime) struct CachedFrame {
    pub bytes: Vec<u8>,
    pub origin: FrameOrigin,
    pub encoded: Option<CachedEncodedTimeline>,
    pub source_guard: Option<CachedSourceGuard>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(in crate::runtime) struct FrameCacheStats {
    pub entries: usize,
    pub bytes: usize,
    pub budget_bytes: usize,
    pub hits: u64,
    pub misses: u64,
}

struct Inner {
    budget_bytes: usize,
    bytes: usize,
    hits: u64,
    misses: u64,
    entries: HashMap<FrameCacheKey, CachedFrame>,
    order: VecDeque<FrameCacheKey>,
}

impl Inner {
    fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes,
            bytes: 0,
            hits: 0,
            misses: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn trim_to_budget(&mut self) {
        if self.bytes <= self.budget_bytes {
            return;
        }
        let target = self.budget_bytes.saturating_mul(9) / 10;
        while self.bytes > target {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(removed.bytes.len());
            }
        }
    }
}

pub(in crate::runtime) struct FrameCache {
    inner: Mutex<Inner>,
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new(DEFAULT_FRAME_CACHE_BYTES)
    }
}

impl FrameCache {
    pub(in crate::runtime) fn new(budget_bytes: usize) -> Self {
        Self {
            inner: Mutex::new(Inner::new(budget_bytes)),
        }
    }

    pub(in crate::runtime) fn get(&self, key: &FrameCacheKey) -> Option<CachedFrame> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(frame) = inner.entries.get(key).cloned() {
            inner.hits = inner.hits.saturating_add(1);
            if inner.order.back() != Some(key) {
                inner.order.retain(|existing| existing != key);
                inner.order.push_back(key.clone());
            }
            Some(frame)
        } else {
            inner.misses = inner.misses.saturating_add(1);
            None
        }
    }

    pub(in crate::runtime) fn insert(&self, key: FrameCacheKey, frame: CachedFrame) {
        let entry_bytes = frame.bytes.len();
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if entry_bytes > inner.budget_bytes {
            return;
        }
        if let Some(previous) = inner.entries.remove(&key) {
            inner.bytes = inner.bytes.saturating_sub(previous.bytes.len());
            inner.order.retain(|existing| existing != &key);
        }
        inner.bytes = inner.bytes.saturating_add(entry_bytes);
        inner.order.push_back(key.clone());
        inner.entries.insert(key, frame);
        inner.trim_to_budget();
    }

    pub(in crate::runtime) fn stats(&self) -> FrameCacheStats {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        FrameCacheStats {
            entries: inner.entries.len(),
            bytes: inner.bytes,
            budget_bytes: inner.budget_bytes,
            hits: inner.hits,
            misses: inner.misses,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(rev: u64, num: i64) -> FrameCacheKey {
        FrameCacheKey::new(
            "proj",
            "seq",
            Revision(rev),
            Rational::new(num, 24).expect("valid rational"),
            0,
        )
    }

    fn frame(size: usize, fill: u8) -> CachedFrame {
        CachedFrame {
            bytes: vec![fill; size],
            origin: FrameOrigin::Gap {},
            encoded: None,
            source_guard: None,
        }
    }

    #[test]
    fn lru_evicts_oldest_down_to_ninety_percent_budget() {
        let cache = FrameCache::new(100);
        for i in 0..4u8 {
            cache.insert(key(1, i64::from(i)), frame(25, i));
        }
        assert_eq!(cache.stats().entries, 4);
        assert_eq!(cache.stats().bytes, 100);

        // Touch frame 0 so frame 1 becomes least recently used.
        assert_eq!(cache.get(&key(1, 0)).unwrap().bytes[0], 0);
        // Adding 1 byte pushes total to 101 > 100, trimming oldest entries until <= 90 bytes.
        cache.insert(key(1, 4), frame(1, 4));
        assert!(cache.get(&key(1, 1)).is_none());
        assert!(cache.get(&key(1, 0)).is_some());
        assert!(cache.stats().bytes <= 90);
    }

    #[test]
    fn tracks_hits_misses_and_separates_revisions() {
        let cache = FrameCache::new(256);
        let r1 = key(1, 12);
        let r2 = key(2, 12);

        assert!(cache.get(&r1).is_none());
        cache.insert(r1.clone(), frame(16, 1));
        assert_eq!(cache.get(&r1).unwrap().bytes[0], 1);
        assert!(cache.get(&r2).is_none());
        cache.insert(r2.clone(), frame(16, 2));
        assert_eq!(cache.get(&r1).unwrap().bytes[0], 1);
        assert_eq!(cache.get(&r2).unwrap().bytes[0], 2);

        let stats = cache.stats();
        assert_eq!(stats.entries, 2);
        assert_eq!(stats.bytes, 32);
        assert_eq!(stats.hits, 3);
        assert_eq!(stats.misses, 2);
    }

    #[test]
    fn skips_oversized_entries_without_evicting_existing_frames() {
        let cache = FrameCache::new(64);
        cache.insert(key(1, 1), frame(32, 7));
        cache.insert(key(1, 2), frame(65, 9));
        assert_eq!(cache.stats().entries, 1);
        assert_eq!(cache.stats().bytes, 32);
        assert!(cache.get(&key(1, 1)).is_some());
        assert!(cache.get(&key(1, 2)).is_none());
    }
}
