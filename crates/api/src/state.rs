//! Shared application state and the two caches behind the projection
//! endpoints.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::GameId;
use courtside_projection::History;
use courtside_scorecard::{GameCard, load_history};
use courtside_store::Store;

/// Source of "now"; injectable so tests can pin the date.
pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Everything a handler needs. Cheap to clone: all parts are shared.
#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub clock: Clock,
    pub history: HistoryCache,
    pub days: DayCache,
}

impl AppState {
    pub fn new(store: Store, clock: Clock) -> Self {
        Self {
            store,
            clock,
            history: HistoryCache::default(),
            days: DayCache::default(),
        }
    }
}

impl axum::extract::FromRef<AppState> for Store {
    fn from_ref(state: &AppState) -> Store {
        state.store.clone()
    }
}

type HistorySlot = (Option<DateTime<Utc>>, Arc<History>);

/// The projection history, rebuilt only when a new final box score has landed.
#[derive(Clone, Default)]
pub struct HistoryCache {
    /// `(version, history)` where version is `latest_final_box_at()` at build time.
    slot: Arc<tokio::sync::Mutex<Option<HistorySlot>>>,
}

impl HistoryCache {
    /// The current history and its version. The version check and any rebuild
    /// happen under one lock, so concurrent requests trigger a single build.
    pub async fn get(
        &self,
        store: &Store,
    ) -> anyhow::Result<(Arc<History>, Option<DateTime<Utc>>)> {
        let mut slot = self.slot.lock().await;
        let latest = store.latest_final_box_at().await?;
        if let Some((ver, history)) = slot.as_ref()
            && *ver == latest
        {
            return Ok((history.clone(), latest));
        }
        let history = Arc::new(load_history(store).await?);
        *slot = Some((latest, history.clone()));
        Ok((history, latest))
    }
}

/// Cache key for one projected day: the date, the history version, the latest
/// injury observation and each game's id and status. Any change in those
/// inputs yields a new key, so entries never need explicit invalidation.
pub type DayKey = (
    NaiveDate,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Vec<(GameId, String)>,
);

const DAY_CACHE_CAP: usize = 32;

/// Projected slates by [`DayKey`]. Holds at most 32 entries; when full the
/// whole map is cleared (stale keys are never hit again, so this is enough).
#[derive(Clone, Default)]
pub struct DayCache {
    map: Arc<Mutex<HashMap<DayKey, Arc<Vec<GameCard>>>>>,
}

impl DayCache {
    /// Return the cached value for `key`, or compute and store it. `f` runs
    /// without the lock held, so concurrent misses may compute twice; both
    /// results are equal for an equal key.
    pub async fn get_or_compute<F, Fut>(
        &self,
        key: DayKey,
        f: F,
    ) -> anyhow::Result<Arc<Vec<GameCard>>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = anyhow::Result<Vec<GameCard>>>,
    {
        if let Some(hit) = self.lock().get(&key) {
            return Ok(hit.clone());
        }
        let value = Arc::new(f().await?);
        let mut map = self.lock();
        if map.len() >= DAY_CACHE_CAP && !map.contains_key(&key) {
            map.clear();
        }
        map.insert(key, value.clone());
        Ok(value)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<DayKey, Arc<Vec<GameCard>>>> {
        // A panic while holding the lock cannot leave the map inconsistent.
        self.map.lock().unwrap_or_else(|p| p.into_inner())
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn key(day: u32, status: &str) -> DayKey {
        (
            NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
            None,
            None,
            vec![(GameId(1), status.to_string())],
        )
    }

    async fn compute(cache: &DayCache, k: DayKey, calls: &AtomicUsize) {
        cache
            .get_or_compute(k, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(Vec::new())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn same_key_computes_once_and_changed_status_recomputes() {
        let cache = DayCache::default();
        let calls = AtomicUsize::new(0);
        compute(&cache, key(8, "STATUS_SCHEDULED"), &calls).await;
        compute(&cache, key(8, "STATUS_SCHEDULED"), &calls).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        compute(&cache, key(8, "STATUS_FINAL"), &calls).await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn clears_everything_when_full() {
        let cache = DayCache::default();
        let calls = AtomicUsize::new(0);
        for i in 0..32 {
            compute(&cache, key(8, &format!("S{i}")), &calls).await;
        }
        assert_eq!(cache.len(), 32);
        compute(&cache, (key(1, "S").0, None, None, Vec::new()), &calls).await;
        assert_eq!(cache.len(), 1);
    }

    #[tokio::test]
    async fn errors_are_not_cached() {
        let cache = DayCache::default();
        let err = cache
            .get_or_compute(key(8, "S"), || async { Err(anyhow::anyhow!("boom")) })
            .await;
        assert!(err.is_err());
        assert_eq!(cache.len(), 0);
    }
}
