use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::Mutex;

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn allow(&self, action: &str, subject_id: i64, limit: u32, window: Duration) -> bool {
        let key = format!("{action}:{subject_id}");
        let now = Instant::now();
        let mut storage = self.inner.lock().await;
        let timestamps = storage.entry(key).or_default();
        while timestamps
            .front()
            .map(|timestamp| now.duration_since(*timestamp) >= window)
            .unwrap_or(false)
        {
            timestamps.pop_front();
        }
        if timestamps.len() >= limit as usize {
            return false;
        }
        timestamps.push_back(now);
        true
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}
