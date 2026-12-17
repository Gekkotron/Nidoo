//! A guard for the JSON API: a time limit per request and a cap on concurrent requests.
//!
//! Over the cap a request is refused at once (no queue); a request that runs past the time
//! limit is cut. Both answer `503` with the usual `{"error": ...}` body.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::OriginalUri;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header::RETRY_AFTER};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use tokio::sync::Semaphore;

use super::api::HttpError;

/// The limits applied to the API.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How long one request may run.
    pub time: Duration,
    /// How many requests may run at once.
    pub concurrent: usize,
    /// How many `/ws` streams may be open at once.
    pub ws_clients: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(30),
            concurrent: 64,
            ws_clients: 64,
        }
    }
}

/// The biggest request body the API accepts.
pub(super) const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// The biggest flow file `POST /flow-files/import` takes: what an export of a full flow store
/// can weigh, `MAX_FLOWS` flows of `MAX_PAYLOAD_BYTES` each, plus 1 MiB for the bundle around
/// them. A flow over `MAX_PAYLOAD_BYTES` is refused by the store anyway, so no file an export
/// produces is turned away at the door.
pub(super) const FLOW_FILE_LIMIT: usize =
    crate::flows::MAX_FLOWS * crate::flows::MAX_PAYLOAD_BYTES + 1024 * 1024;

pub(super) const BUSY: &str = "the hub is busy, try again";
pub(super) const TOO_LONG: &str = "the request took too long";

#[derive(Clone)]
struct GuardState {
    permits: Arc<Semaphore>,
    time: Duration,
}

/// Wrap `router` so every request holds one of `limits.concurrent` permits while it runs and
/// is cut after `limits.time`.
pub(super) fn guard<S: Clone + Send + Sync + 'static>(
    router: Router<S>,
    limits: Limits,
) -> Router<S> {
    let state = GuardState {
        permits: Arc::new(Semaphore::new(limits.concurrent)),
        time: limits.time,
    };
    router.layer(from_fn_with_state(state, run))
}

/// The 503 for a refused or cut request; `Retry-After` tells the UI it is the guard's.
fn refused(message: &'static str) -> Response {
    let mut response = HttpError::new(StatusCode::SERVICE_UNAVAILABLE, message).into_response();
    response
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from_static("5"));
    response
}

async fn run(State(state): State<GuardState>, req: Request, next: Next) -> Response {
    let path = req
        .extensions()
        .get::<OriginalUri>()
        .map_or_else(|| req.uri().path(), |original| original.0.path())
        .to_owned();
    let Ok(_permit) = state.permits.try_acquire() else {
        tracing::warn!(%path, limit = "concurrency", "request refused: too many in flight");
        return refused(BUSY);
    };
    match tokio::time::timeout(state.time, next.run(req)).await {
        Ok(response) => response,
        Err(_) => {
            tracing::warn!(%path, limit = "time", "request cut: it ran past the time limit");
            refused(TOO_LONG)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use futures_util::{StreamExt, stream};
    use tokio::sync::Notify;

    /// Serve a small guarded router; returns its base URL and the two signals the `/block`
    /// handler uses: `entered` (it is running) and `release` (let it finish).
    async fn serve(limits: Limits) -> (String, Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (e, r) = (entered.clone(), release.clone());
        let router = Router::new()
            .route("/fast", get(|| async { "ok" }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    "late"
                }),
            )
            .route(
                "/block",
                get(move || {
                    let (e, r) = (e.clone(), r.clone());
                    async move {
                        e.notify_one();
                        r.notified().await;
                        "released"
                    }
                }),
            )
            .route(
                "/endless",
                get(|| async {
                    let chunks = stream::once(async { Ok::<_, std::io::Error>("first") })
                        .chain(stream::pending());
                    Body::from_stream(chunks)
                }),
            );
        let app = guard(router, limits);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), entered, release)
    }

    async fn assert_503(resp: reqwest::Response, message: &str) {
        assert_eq!(resp.status(), 503);
        assert_eq!(resp.headers()["retry-after"], "5");
        let content_type = resp.headers()["content-type"].to_str().unwrap().to_owned();
        assert!(
            content_type.starts_with("application/json"),
            "{content_type}"
        );
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body, serde_json::json!({ "error": message }));
    }

    fn limits(time_ms: u64, concurrent: usize) -> Limits {
        Limits {
            time: Duration::from_millis(time_ms),
            concurrent,
            ..Limits::default()
        }
    }

    #[tokio::test]
    async fn over_the_time_limit_is_503_json() {
        let (base, _, _) = serve(limits(100, 4)).await;
        let start = std::time::Instant::now();
        let resp = reqwest::get(format!("{base}/slow")).await.unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_503(resp, TOO_LONG).await;
    }

    #[tokio::test]
    async fn over_the_cap_is_503_at_once() {
        let (base, entered, release) = serve(limits(30_000, 1)).await;
        let blocked = tokio::spawn(reqwest::get(format!("{base}/block")));
        entered.notified().await;
        let resp =
            tokio::time::timeout(Duration::from_secs(1), reqwest::get(format!("{base}/fast")))
                .await
                .expect("a refused request answers at once")
                .unwrap();
        assert_503(resp, BUSY).await;
        release.notify_one();
        assert_eq!(blocked.await.unwrap().unwrap().status(), 200);
        let resp = reqwest::get(format!("{base}/fast")).await.unwrap();
        assert_eq!(resp.status(), 200);
    }

    #[tokio::test]
    async fn a_timed_out_request_frees_its_permit() {
        let (base, _, _) = serve(limits(100, 1)).await;
        let resp = reqwest::get(format!("{base}/slow")).await.unwrap();
        assert_503(resp, TOO_LONG).await;
        let resp = reqwest::get(format!("{base}/fast")).await.unwrap();
        assert_eq!(resp.status(), 200);
    }

    #[tokio::test]
    async fn a_dropped_client_frees_its_permit() {
        let (base, entered, _release) = serve(limits(30_000, 1)).await;
        let blocked = tokio::spawn(reqwest::get(format!("{base}/block")));
        entered.notified().await;
        blocked.abort();
        let mut status = 0;
        for _ in 0..40 {
            status = reqwest::get(format!("{base}/fast"))
                .await
                .unwrap()
                .status()
                .as_u16();
            if status == 200 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(status, 200);
    }

    #[tokio::test]
    async fn a_streamed_body_holds_no_permit() {
        let (base, _, _) = serve(limits(30_000, 1)).await;
        let resp = reqwest::get(format!("{base}/endless")).await.unwrap();
        assert_eq!(resp.status(), 200);
        let mut chunks = resp.bytes_stream();
        let first = chunks.next().await.unwrap().unwrap();
        assert_eq!(&first[..], b"first");
        let resp = reqwest::get(format!("{base}/fast")).await.unwrap();
        assert_eq!(resp.status(), 200);
    }

    #[test]
    fn the_defaults() {
        let l = Limits::default();
        assert_eq!(l.time, Duration::from_secs(30));
        assert_eq!(l.concurrent, 64);
        assert_eq!(BODY_LIMIT, 2 * 1024 * 1024);
    }
}
