//! A rate limit on the connection tests of the setup API.
//!
//! Every route that connects to an address taken from the request body (the `test` routes and
//! the probe a `PUT /setup/{mqtt,database}` makes before saving) shares one budget: a burst of
//! [`BURST`], then one more every [`EVERY`]. Without it, the routes, which have no login, let
//! any LAN client scan ports through the hub. The budget is spent only right before a
//! connection, so a request refused for its input costs nothing.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header::RETRY_AFTER};
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// How many connection tests may run back to back.
pub const BURST: u32 = 10;
/// How often one more comes back once the burst is spent.
pub const EVERY: Duration = Duration::from_secs(6);

/// The message of the `429`.
pub const TOO_MANY: &str = "Too many connection tests: wait a moment and try again";

/// The shared budget (a GCRA token bucket: one instant stands for the whole state).
#[derive(Debug)]
pub struct ProbeLimit {
    burst: u32,
    every: Duration,
    /// When the bucket is full again; `None` until the first test.
    full_at: Mutex<Option<Instant>>,
}

impl Default for ProbeLimit {
    fn default() -> Self {
        Self::new(BURST, EVERY)
    }
}

impl ProbeLimit {
    pub fn new(burst: u32, every: Duration) -> Self {
        Self {
            burst: burst.max(1),
            every,
            full_at: Mutex::new(None),
        }
    }

    /// Takes one test from the budget at `now`, or says how long until one comes back.
    pub fn take_at(&self, now: Instant) -> Result<(), Duration> {
        let mut full_at = self.full_at.lock().unwrap_or_else(|e| e.into_inner());
        let start = full_at.map_or(now, |t| t.max(now));
        let after = start + self.every;
        // The bucket holds `burst` tests: refuse when taking one would need more.
        let window = self.every * self.burst;
        if after > now + window {
            return Err(after - (now + window));
        }
        *full_at = Some(after);
        Ok(())
    }

    /// [`ProbeLimit::take_at`] now, as the `429` to answer when the budget is spent.
    // The `Err` side is the axum `Response` the handler returns, built at most once.
    #[allow(clippy::result_large_err)]
    pub fn take(&self) -> Result<(), Response> {
        self.take_at(Instant::now()).map_err(too_many)
    }
}

/// The `429` with a `Retry-After` in whole seconds (at least one).
fn too_many(wait: Duration) -> Response {
    let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({ "error": TOO_MANY })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(secs.max(1)));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    const S6: Duration = Duration::from_secs(6);

    #[test]
    fn a_burst_passes_then_the_next_is_refused() {
        let limit = ProbeLimit::new(3, S6);
        let t = Instant::now();
        for _ in 0..3 {
            assert_eq!(limit.take_at(t), Ok(()));
        }
        assert_eq!(limit.take_at(t), Err(S6));
    }

    #[test]
    fn one_comes_back_every_period() {
        let limit = ProbeLimit::new(3, S6);
        let t = Instant::now();
        for _ in 0..3 {
            limit.take_at(t).unwrap();
        }
        assert_eq!(
            limit.take_at(t + Duration::from_secs(4)),
            Err(Duration::from_secs(2))
        );
        assert_eq!(limit.take_at(t + S6), Ok(()));
        assert!(limit.take_at(t + S6).is_err(), "only one came back");
    }

    #[test]
    fn a_refusal_spends_nothing() {
        let limit = ProbeLimit::new(1, S6);
        let t = Instant::now();
        limit.take_at(t).unwrap();
        for _ in 0..5 {
            assert!(limit.take_at(t + Duration::from_secs(1)).is_err());
        }
        assert_eq!(limit.take_at(t + S6), Ok(()));
    }

    #[test]
    fn an_idle_bucket_refills_to_the_burst_only() {
        let limit = ProbeLimit::new(2, S6);
        let t = Instant::now();
        limit.take_at(t).unwrap();
        let later = t + Duration::from_secs(3600);
        assert_eq!(limit.take_at(later), Ok(()));
        assert_eq!(limit.take_at(later), Ok(()));
        assert!(limit.take_at(later).is_err());
    }

    #[test]
    fn the_429_carries_retry_after_in_whole_seconds() {
        let r = too_many(Duration::from_millis(1500));
        assert_eq!(r.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(r.headers()[RETRY_AFTER], "2");
        assert_eq!(too_many(Duration::ZERO).headers()[RETRY_AFTER], "1");
    }
}
